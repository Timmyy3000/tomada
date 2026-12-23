//! Picture and sound as one: placed together, and moved, trimmed, cut, joined
//! and removed together, to the exact time. Needs ffmpeg.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::{Clip, Code, Request, Stream, Time, Workspace};

const P: &str = "film.toma";

struct Studio {
    ws: Workspace,
    root: PathBuf,
    head: i64,
}

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn t(n: i64, d: i64) -> Time {
    Time::new(n, d).unwrap()
}

impl Studio {
    /// A film of 8 s at 23.976 frames a second, whose sound is over sooner, on a timeline of 30.
    fn new(name: &str) -> (Studio, String) {
        let dir = std::env::temp_dir().join(format!("tomada-linked-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let ffmpeg = |args: &[&str]| assert!(Command::new("ffmpeg").current_dir(&root).args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).status().expect("run ffmpeg").success());
        let (picture, sound) = ("testsrc2=size=64x36:rate=24000/1001:duration=8", "sine=frequency=330:sample_rate=48000:duration=7.9");
        ffmpeg(&["-f", "lavfi", "-i", picture, "-f", "lavfi", "-i", sound, "-c:v", "ffv1", "-c:a", "pcm_s16le", "film.mkv"]);
        ffmpeg(&["-f", "lavfi", "-i", picture, "-c:v", "ffv1", "mute.mkv"]);
        ffmpeg(&["-f", "lavfi", "-i", "color=red:s=64x36:d=1", "-frames:v", "1", "photo.png"]);
        let mut ws = Workspace::without_cache(&root).unwrap();
        ws.project_create_timeline(P, 64, 36, Time::int(30), Some(48000)).unwrap();
        let mut s = Studio { ws, root, head: 0 };
        let film = s.import("film.mkv");
        (s, film)
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        self.ws.execute(serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).expect("a call a client may send"))
    }

    fn import(&mut self, file: &str) -> String {
        self.call("media_import", json!({ "path": file })).unwrap()["hash"].as_str().unwrap().to_string()
    }

    fn edit(&mut self, ops: Value) -> Value {
        let done = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap();
        self.head = done["revision"].as_i64().unwrap();
        done["ops"].clone()
    }

    fn refused(&mut self, ops: Value) -> String {
        let before = self.hash();
        let e = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap_err();
        assert!(e.code == Code::InvalidOp && self.hash() == before, "{e}");
        e.message
    }

    fn step(&mut self, tool: &str) {
        self.head = self.call(tool, json!({ "expected_revision": self.head })).unwrap()["revision"].as_i64().unwrap();
    }

    fn hash(&mut self) -> String {
        self.ws.project_status(P, None).unwrap().state_hash
    }

    fn clips(&mut self) -> Vec<Clip> {
        self.ws.project_status(P, None).unwrap().state.timeline.unwrap().clips
    }

    fn clip(&mut self, id: &str) -> Clip {
        self.clips().into_iter().find(|c| c.id == id).unwrap_or_else(|| panic!("no clip {id}"))
    }

    /// The clips that go with one.
    fn with(&mut self, id: &str) -> Vec<String> {
        let link = self.clip(id).link;
        self.clips().into_iter().filter(|c| c.id != id && c.link.is_some() && c.link == link).map(|c| c.id).collect()
    }

    /// Start, end and place in the source of a clip.
    fn at(&mut self, id: &str) -> (Time, Time, Time) {
        let c = self.clip(id);
        (c.start, c.start.plus(c.duration).unwrap(), c.source_in)
    }

    /// Every linked clip plays each moment of the file at the same time as those it is linked with.
    fn in_step(&mut self, pairs: usize) {
        let clips = self.clips();
        let mut found = 0;
        for a in clips.iter().filter(|c| c.stream == Stream::Video) {
            for b in clips.iter().filter(|c| c.stream == Stream::Audio && c.link.is_some() && c.link == a.link) {
                assert_eq!(a.start.minus(a.source_in).unwrap(), b.start.minus(b.source_in).unwrap(), "{} and {}", a.id, b.id);
                found += 1;
            }
        }
        assert_eq!(found, pairs, "{clips:?}");
    }
}

fn film(id: &str, media: &str, start: Value, more: Value) -> Value {
    let mut op = json!({ "op": "add_clip", "id": id, "media": media, "stream": "video", "start": start, "duration": 8, "sound": true });
    more.as_object().unwrap().iter().for_each(|(k, v)| op[k] = v.clone());
    op
}

#[test]
fn a_file_is_placed_with_its_sound() {
    let (mut s, media) = Studio::new("placed");
    let stored = s.edit(json!([film("v", &media, json!(1), json!({ "gains": [{ "id": "g", "offset": 1, "duration": 1, "gain_db": -6 }] }))]));
    assert_eq!(stored.as_array().unwrap().len(), 2, "{stored}");
    let (v, a) = (s.clip("v"), s.clip("v-sound"));
    assert_eq!((v.track, a.track, v.link.clone(), a.stream, a.gains.len(), v.gains.len()), (0, 0, a.link.clone(), Stream::Audio, 1, 0));
    assert!(v.link.is_some() && stored[0].get("sound").is_none() && stored[0].get("alone").is_none());
    // The sound is over before the picture, and is as long as it is.
    assert_eq!((v.duration, a.duration), (Time::int(8), t(79, 10)));
    // The next takes the lowest tracks that are free there, past one that is locked, or those that are named.
    s.edit(json!([{ "op": "set_track", "track": 1, "locked": true }, film("w", &media, json!(5), json!({})), film("x", &media, json!(5), json!({ "track": 4, "sound": 3 })), film("y", &media, json!(20), json!({}))]));
    let on = |s: &mut Studio, id: &str| (s.clip(id).track, s.clip(&format!("{id}-sound")).track);
    assert_eq!((on(&mut s, "w"), on(&mut s, "x"), on(&mut s, "y")), ((1, 2), (4, 3), (0, 0)));
    s.in_step(4);
    // One undo takes both away, and one redo brings both back.
    let before = s.hash();
    s.step("edit_undo");
    assert_eq!(s.clips().len(), 2);
    s.step("edit_redo");
    assert_eq!(s.hash(), before);
    // What has no sound says so, and a taken track is named.
    let (mute, photo) = (s.import("mute.mkv"), s.import("photo.png"));
    for media in [&mute, &photo] {
        assert!(s.refused(json!([film("n", media, json!(40), json!({}))])).contains("has no sound; leave sound out"));
    }
    assert!(s.refused(json!([film("n", &media, json!(1), json!({ "track": 9, "sound": 0 }))])).contains("would overlap \"v-sound\""));
    let set = s.refused(json!([film("n", &media, json!(60), json!({ "link": "mine" }))]));
    assert!(set.contains("link is set by the engine"), "{set}");
    // Without sound, as ever: one clip, on track 0 when none is named, with no link.
    s.edit(json!([film("alone", &media, json!(60), json!({ "sound": false }))]));
    assert_eq!((s.clip("alone").link, s.clip("alone").track, s.clips().len()), (None, 0, 9));
}

#[test]
fn a_row_of_edits_keeps_them_in_step() {
    let (mut s, media) = Studio::new("row");
    s.edit(json!([film("v", &media, json!(2), json!({}))]));
    let mut states = vec![s.hash()];
    let mut edit = |s: &mut Studio, op: Value, pairs: usize| {
        s.edit(json!([op]));
        s.in_step(pairs);
        states.push(s.hash());
    };
    edit(&mut s, json!({ "op": "move_clip", "id": "v", "delta_frames": 7 }), 1);
    edit(&mut s, json!({ "op": "move_clip", "id": "v-sound", "start": "10/3" }), 1);
    assert_eq!(s.at("v").0, t(10, 3));
    // Trimmed inward the shorter sound is level with the picture, and outward each goes as far as its file.
    edit(&mut s, json!({ "op": "trim_clip", "id": "v", "edge": "end", "to": "28/3" }), 1);
    assert_eq!((s.at("v").1, s.at("v-sound").1), (t(28, 3), t(28, 3)));
    edit(&mut s, json!({ "op": "trim_clip", "id": "v", "edge": "end", "to": "34/3" }), 1);
    assert_eq!((s.clip("v").duration, s.clip("v-sound").duration), (Time::int(8), t(79, 10)));
    edit(&mut s, json!({ "op": "trim_clip", "id": "v-sound", "edge": "end", "to": 11 }), 1);
    assert_eq!((s.at("v").1, s.at("v-sound").1), (Time::int(11), Time::int(11)), "from the shorter side too");
    edit(&mut s, json!({ "op": "trim_clip", "id": "v-sound", "edge": "start", "delta_frames": 11 }), 1);
    edit(&mut s, json!({ "op": "split_clip", "id": "v", "frame": 200, "new_id": "w" }), 2);
    assert_eq!((s.at("v").1, s.at("v-sound").1, s.at("w").0, s.at("w-sound").0), (t(20, 3), t(20, 3), t(20, 3), t(20, 3)));
    // Each half goes with its own.
    edit(&mut s, json!({ "op": "move_clip", "id": "w-sound", "delta_frames": 90 }), 2);
    assert_eq!((s.at("v").1, s.at("w").0), (t(20, 3), t(29, 3)));
    edit(&mut s, json!({ "op": "split_clip", "id": "w-sound", "at": "31/3" }), 3);
    edit(&mut s, json!({ "op": "move_clip", "id": "w", "delta_frames": -90 }), 3);
    edit(&mut s, json!({ "op": "join_clips", "id": "v-sound", "next": "w-sound" }), 2);
    assert!(s.clips().iter().all(|c| c.id != "w"));
    edit(&mut s, json!({ "op": "move_clip", "id": "v", "track": 3 }), 2);
    assert_eq!((s.clip("v").track, s.clip("v-sound").track), (3, 0), "the track is that of the one that is named");
    edit(&mut s, json!({ "op": "remove_clip", "id": "v-sound" }), 1);
    assert_eq!(s.clips().len(), 2);
    // Back to the first and on to the last, each step the state it was.
    for state in states.iter().rev().skip(1) {
        s.step("edit_undo");
        assert_eq!(s.hash(), *state);
    }
    for state in states.iter().skip(1) {
        s.step("edit_redo");
        assert_eq!(s.hash(), *state);
    }
    s.call("project_replay", json!({})).unwrap();
}

#[test]
fn one_can_be_changed_alone_and_the_offset_stays() {
    let (mut s, media) = Studio::new("alone");
    s.edit(json!([film("v", &media, json!(2), json!({ "source_in": 1, "duration": 5 }))]));
    // An L cut: the sound goes on under what comes after the picture.
    s.edit(json!([{ "op": "trim_clip", "id": "v", "edge": "end", "to": 6, "alone": true }]));
    assert_eq!((s.at("v").1, s.at("v-sound").1), (Time::int(6), Time::int(7)));
    s.in_step(1);
    // Trimmed further, both by as much; and moved, both.
    s.edit(json!([{ "op": "trim_clip", "id": "v", "edge": "end", "delta_frames": -15 }, { "op": "move_clip", "id": "v", "start": 3 }]));
    assert_eq!((s.at("v").1, s.at("v-sound").1), (t(13, 2), t(15, 2)));
    // A cut where there is only sound cuts the sound, and the picture stays with what is under it.
    s.edit(json!([{ "op": "split_clip", "id": "v-sound", "at": 7, "new_id": "tail" }]));
    assert_eq!((s.with("v"), s.with("tail").len(), s.clip("tail").link.is_some()), (vec!["v-sound".to_string()], 0, true));
    s.edit(json!([{ "op": "move_clip", "id": "v", "delta_frames": -30 }]));
    assert_eq!((s.at("v-sound").0, s.at("tail").0), (Time::int(2), Time::int(7)));
    // Moved apart on purpose they stay linked, and go on from there.
    s.edit(json!([{ "op": "move_clip", "id": "v-sound", "delta_frames": 3, "alone": true }, { "op": "move_clip", "id": "v", "delta_frames": 12 }]));
    assert_eq!((s.at("v").0, s.at("v-sound").0), (t(12, 5), t(5, 2)));
    s.edit(json!([{ "op": "split_clip", "id": "v", "at": 5, "new_id": "w", "alone": true }]));
    assert_eq!((s.with("w").len(), s.with("v").len(), s.clips().len()), (0, 1, 4));
    s.edit(json!([{ "op": "remove_clip", "id": "v", "alone": true }]));
    // The one that is left goes by itself.
    s.edit(json!([{ "op": "move_clip", "id": "v-sound", "start": 0 }, { "op": "split_clip", "id": "v-sound", "at": 1 }, { "op": "remove_clip", "id": "v-sound" }]));
    assert_eq!(s.clips().len(), 3);
    s.call("project_replay", json!({})).unwrap();
}

/// Linked again after one was moved, they keep that distance through everything.
#[test]
fn clips_linked_at_a_distance_keep_it() {
    let (mut s, media) = Studio::new("distance");
    s.edit(json!([film("v", &media, json!(2), json!({}))]));
    // To separate and to link again moves neither, and each is one step.
    let place = |s: &mut Studio| (s.at("v"), s.at("v-sound"));
    let (linked, there) = (s.hash(), place(&mut s));
    s.edit(json!([{ "op": "link_clips", "clips": ["v", "v-sound"], "linked": false }]));
    assert_eq!((place(&mut s), s.with("v").len()), (there, 0));
    // Separated on purpose is told from never linked.
    assert!(s.clip("v").link.is_some() && s.clip("v-sound").link.is_some());
    s.edit(json!([{ "op": "move_clip", "id": "v-sound", "delta_frames": 45 }]));
    let apart = place(&mut s);
    s.edit(json!([{ "op": "link_clips", "clips": ["v", "v-sound"] }]));
    assert_eq!(place(&mut s), apart);
    let by = |s: &mut Studio| {
        let (v, a) = (s.clip("v"), s.clip("v-sound"));
        a.start.minus(a.source_in).unwrap().minus(v.start.minus(v.source_in).unwrap()).unwrap()
    };
    let ends = |s: &mut Studio| s.at("v-sound").1.minus(s.at("v").1).unwrap();
    assert_eq!((by(&mut s), ends(&mut s)), (t(3, 2), t(7, 5)));
    // Both end where their files do, and it is still a distance and not a shorter sound.
    for op in [
        json!({ "op": "trim_clip", "id": "v", "edge": "end", "delta_frames": -30 }),
        json!({ "op": "trim_clip", "id": "v-sound", "edge": "start", "delta_frames": 20 }),
        json!({ "op": "move_clip", "id": "v", "delta_frames": 11 }),
        json!({ "op": "trim_clip", "id": "v-sound", "edge": "end", "delta_frames": -7 }),
    ] {
        s.edit(json!([op]));
        assert_eq!((by(&mut s), ends(&mut s), s.at("v-sound").0.minus(s.at("v").0).unwrap()), (t(3, 2), t(7, 5), t(3, 2)), "{op}");
    }
    // Cut at one moment, the halves go on as they were, and each pair by itself.
    s.edit(json!([{ "op": "split_clip", "id": "v", "at": 6, "new_id": "w" }]));
    s.edit(json!([{ "op": "move_clip", "id": "w", "delta_frames": 60 }]));
    assert_eq!((s.at("w").0, s.at("w-sound").0, s.at("v").1, s.at("v-sound").1), (Time::int(8), Time::int(8), Time::int(6), Time::int(6)));
    assert_eq!(by(&mut s), t(3, 2));
    while s.hash() != linked {
        s.step("edit_undo");
    }
}

#[test]
fn a_partner_that_cannot_follow_is_named() {
    let (mut s, media) = Studio::new("blocked");
    s.edit(json!([film("v", &media, json!(2), json!({ "duration": 4 })), film("w", &media, json!(8), json!({ "duration": 4, "track": 1, "sound": 0 }))]));
    let blocked = s.refused(json!([{ "op": "move_clip", "id": "v", "delta_frames": 90 }]));
    assert!(blocked.contains("clip \"v-sound\", which is linked to \"v\": ") && blocked.contains("would overlap \"w-sound\"") && blocked.contains("give alone true"), "{blocked}");
    s.edit(json!([{ "op": "set_track", "track": 0, "locked": true }]));
    for op in [json!({ "op": "move_clip", "id": "v", "delta_frames": -3 }), json!({ "op": "trim_clip", "id": "v", "edge": "start", "to": 3 }), json!({ "op": "split_clip", "id": "v", "at": 3 }), json!({ "op": "remove_clip", "id": "v" })] {
        let said = s.refused(json!([op]));
        assert!(said.contains("\"v-sound\", which is linked to \"v\": audio track 0 is locked"), "{said}");
    }
    s.edit(json!([{ "op": "move_clip", "id": "v", "delta_frames": -3, "alone": true }]));
    s.edit(json!([{ "op": "set_track", "track": 0, "locked": false }, { "op": "set_fade", "clip": "v-sound", "fade_in": 1 }]));
    let fade = s.refused(json!([{ "op": "split_clip", "id": "v", "at": "5/2" }]));
    assert!(fade.contains("\"v-sound\"") && fade.contains("fade in"), "{fade}");
    let early = s.refused(json!([{ "op": "move_clip", "id": "v-sound", "start": 0 }]));
    assert!(early.contains("\"v\", which is linked to \"v-sound\"") && early.contains("before the start"), "{early}");
}

/// An app that moves both itself, as one did before there were links, moves neither twice.
#[test]
fn a_batch_that_names_both_does_what_it_says() {
    let (mut s, media) = Studio::new("both");
    s.edit(json!([film("v", &media, json!(2), json!({ "duration": 6 }))]));
    let both = |op: Value| json!(["v", "v-sound"].map(|id| { let mut op = op.clone(); op["id"] = json!(id); op }));
    let stored = s.edit(both(json!({ "op": "move_clip", "delta_frames": 30 })));
    assert_eq!((stored.as_array().unwrap().len(), s.at("v").0, s.at("v-sound").0), (2, Time::int(3), Time::int(3)));
    s.edit(both(json!({ "op": "trim_clip", "edge": "start", "delta_frames": 15 })));
    s.edit(both(json!({ "op": "trim_clip", "edge": "end", "delta_frames": -15 })));
    assert_eq!((s.at("v"), s.at("v-sound")), ((t(7, 2), t(17, 2), t(1, 2)), (t(7, 2), t(17, 2), t(1, 2))));
    let cut = s.edit(json!([{ "op": "split_clip", "id": "v-sound", "at": 5, "new_id": "w-sound" }, { "op": "split_clip", "id": "v", "frame": 150, "new_id": "w" }]));
    assert_eq!((cut.as_array().unwrap().len(), s.clips().len()), (2, 4));
    s.in_step(2);
    assert!(s.clip("w").link == s.clip("w-sound").link && s.clip("w").link != s.clip("v").link);
    let gone = s.edit(json!([{ "op": "remove_clip", "id": "w" }, { "op": "remove_clip", "id": "w-sound" }]));
    assert_eq!((gone.as_array().unwrap().len(), s.clips().len()), (2, 2));
    // Another kind of edit of the partner is no reason to leave it behind.
    s.edit(json!([{ "op": "move_clip", "id": "v", "start": 0 }, { "op": "set_clip_gain", "clip": "v-sound", "gain_db": -3 }]));
    assert_eq!((s.at("v-sound").0, s.clip("v-sound").gain_db), (Time::ZERO, -3.0));
}

#[test]
fn clips_are_linked_and_unlinked_when_asked_and_never_by_themselves() {
    let (mut s, media) = Studio::new("asked");
    let clip = |id: &str, stream: &str, start: i64| json!({ "op": "add_clip", "id": id, "media": media, "stream": stream, "start": start, "duration": 2 });
    s.edit(json!([clip("v", "video", 0), clip("v-sound", "audio", 0), clip("w", "video", 4), clip("m", "audio", 4)]));
    // As from an older engine: alike in every way, and not linked.
    let state = s.call("project_status", json!({ "detail": "full" })).unwrap()["state"].to_string();
    assert!(!state.contains("link"), "{state}");
    s.edit(json!([{ "op": "move_clip", "id": "v", "start": 1 }]));
    assert_eq!(s.at("v-sound").0, Time::ZERO);
    s.step("edit_undo");
    let before = s.hash();
    s.edit(json!([{ "op": "link_clips", "clips": ["v", "v-sound"] }, { "op": "link_clips", "clips": ["w", "m"] }]));
    s.edit(json!([{ "op": "move_clip", "id": "m", "start": 6 }]));
    assert_eq!((s.at("w").0, s.at("v").0), (Time::int(6), Time::ZERO));
    s.step("edit_undo");
    s.step("edit_undo");
    assert_eq!(s.hash(), before, "undone, there is no trace of it");
    s.step("edit_redo");
    s.edit(json!([{ "op": "link_clips", "clips": ["v", "v-sound"], "linked": false }, { "op": "remove_clip", "id": "v" }]));
    assert_eq!(s.clips().len(), 3);
    for (ops, why) in [
        (json!([{ "op": "link_clips", "clips": ["w", "m"] }]), "changes nothing"),
        (json!([{ "op": "link_clips", "clips": ["v-sound"], "linked": false }]), "changes nothing"),
        (json!([{ "op": "link_clips", "clips": ["w"] }]), "2 to 8 clips"),
        (json!([{ "op": "link_clips", "clips": ["w", "w"] }]), "twice"),
        (json!([{ "op": "link_clips", "clips": ["w", "gone"] }]), "no clip with id"),
        (json!([{ "op": "link_clips", "clips": ["w", "m"], "links": [null, "x"] }]), "set by the engine"),
    ] {
        let said = s.refused(ops);
        assert!(said.contains(why), "{why}: {said}");
    }
    s.call("project_replay", json!({})).unwrap();
}

#[test]
fn an_agent_is_told_what_goes_together() {
    let (mut s, media) = Studio::new("told");
    s.edit(json!([film("v", &media, json!(0), json!({})), film("w", &media, json!(9), json!({ "sound": false }))]));
    let start = s.call("project_status", json!({ "detail": "start" })).unwrap();
    let linked = |id: &str| start["clips"].as_array().unwrap().iter().find(|c| c["id"] == json!(id)).unwrap().get("linked").cloned();
    assert_eq!((linked("v"), linked("v-sound"), linked("w")), (Some(json!(["v-sound"])), Some(json!(["v"])), None));
}

/// An overlay with its sound: the picture stays see-through through all of it.
#[test]
fn a_video_with_transparency_keeps_it_with_its_sound() {
    let (mut s, _) = Studio::new("clear");
    let args = ["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "color=red@0.5:s=64x36:r=30:d=4,format=rgba", "-f", "lavfi", "-i", "sine=frequency=330:sample_rate=48000:duration=4"];
    assert!(Command::new("ffmpeg").current_dir(&s.root).args(args).args(["-c:v", "prores_ks", "-profile:v", "4444", "-pix_fmt", "yuva444p10le", "-c:a", "pcm_s16le", "over.mov"]).status().unwrap().success());
    let over = s.import("over.mov");
    s.edit(json!([film("v", &over, json!(1), json!({ "duration": 4 }))]));
    let clear = |s: &mut Studio| s.clips().iter().map(|c| c.clear == (c.stream == Stream::Video)).collect::<Vec<_>>();
    assert_eq!(clear(&mut s), [true; 2]);
    let states = [
        json!([{ "op": "split_clip", "id": "v-sound", "at": 3, "new_id": "w" }]),
        json!([{ "op": "move_clip", "id": "v", "delta_frames": -9 }, { "op": "trim_clip", "id": "v", "edge": "start", "delta_frames": 5 }]),
        json!([{ "op": "link_clips", "clips": ["v", "v-sound"], "linked": false }, { "op": "link_clips", "clips": ["v", "v-sound"] }]),
        json!([{ "op": "remove_clip", "id": "v" }]),
    ]
    .map(|ops| {
        s.edit(ops);
        assert!(clear(&mut s).iter().all(|c| *c), "{:?}", s.clips());
        s.hash()
    });
    s.step("edit_undo");
    assert!(s.hash() == states[2] && clear(&mut s) == [true; 4], "put back as it was");
    s.call("project_replay", json!({})).unwrap();
}

/// A picture and two sounds of it, each on a track of its own.
fn three(name: &str) -> (Studio, String) {
    let (mut s, media) = Studio::new(name);
    let a2 = json!({ "op": "add_clip", "id": "a2", "media": media, "stream": "audio", "track": 1, "start": 2, "duration": 6 });
    s.edit(json!([film("v", &media, json!(2), json!({ "duration": 6 })), a2, { "op": "link_clips", "clips": ["v", "v-sound", "a2"] }]));
    (s, media)
}

#[test]
fn of_three_each_moves_once_however_many_are_named() {
    let (mut s, _) = three("three");
    let starts = |s: &mut Studio| ["v", "v-sound", "a2"].map(|id| s.at(id).0);
    let ends = |s: &mut Studio| ["v", "v-sound", "a2"].map(|id| s.at(id).1);
    s.edit(json!([{ "op": "move_clip", "id": "a2", "delta_frames": 30 }]));
    assert_eq!(starts(&mut s), [Time::int(3); 3], "one named");
    s.edit(json!([{ "op": "move_clip", "id": "v", "delta_frames": 30 }, { "op": "move_clip", "id": "v-sound", "delta_frames": 30 }]));
    assert_eq!(starts(&mut s), [Time::int(4); 3], "two named");
    s.edit(json!([{ "op": "move_clip", "id": "v", "delta_frames": 30 }, { "op": "move_clip", "id": "v", "delta_frames": 30 }]));
    assert_eq!(starts(&mut s), [Time::int(6); 3], "one named twice");
    s.edit(json!([{ "op": "trim_clip", "id": "v-sound", "edge": "start", "delta_frames": 15 }, { "op": "trim_clip", "id": "a2", "edge": "start", "delta_frames": 15 }, { "op": "trim_clip", "id": "a2", "edge": "end", "delta_frames": -15 }]));
    assert_eq!((starts(&mut s), ends(&mut s)), ([t(13, 2); 3], [t(23, 2); 3]));
    s.in_step(2);
    // Two apart from each other: the third goes with the first that is named.
    s.edit(json!([{ "op": "move_clip", "id": "v", "delta_frames": 30 }, { "op": "move_clip", "id": "v-sound", "delta_frames": 60 }]));
    assert_eq!(starts(&mut s), [t(15, 2), t(17, 2), t(15, 2)]);
}

#[test]
fn a_change_of_track_is_no_move_in_time() {
    let (mut s, media) = Studio::new("track");
    s.edit(json!([film("v", &media, json!(2), json!({}))]));
    for ops in [json!([{ "op": "move_clip", "id": "v", "start": 5 }, { "op": "move_clip", "id": "v-sound", "track": 2 }]), json!([{ "op": "move_clip", "id": "v-sound", "track": 3 }, { "op": "move_clip", "id": "v", "start": 7 }])] {
        s.edit(ops);
        s.in_step(1);
        assert_eq!(s.at("v").0, s.at("v-sound").0);
    }
    assert_eq!((s.at("v").0, s.clip("v-sound").track), (Time::int(7), 3));
}

/// The middle taken out as it is written by hand: all of the picture first, then all of the sound.
#[test]
fn the_middle_is_cut_out_picture_first() {
    let split = |id: &str, at: i64, new: &str| json!({ "op": "split_clip", "id": id, "at": at, "new_id": new });
    let remove = |id: &str| json!({ "op": "remove_clip", "id": id });
    let to = |id: &str| json!({ "op": "move_clip", "id": id, "start": 4 });
    for (name, removed_at_once) in [("middle", true), ("middle-late", false)] {
        let (mut s, media) = Studio::new(name);
        s.edit(json!([film("v", &media, json!(2), json!({ "duration": 7 }))]));
        let of = |v: &str, a: &str, b: &str| if removed_at_once { vec![split(v, 4, a), split(a, 6, b), remove(a), to(b)] } else { vec![split(v, 4, a), split(a, 6, b)] };
        let mut ops = of("v", "v2", "v3");
        ops.extend(of("v-sound", "s2", "s3"));
        if !removed_at_once {
            ops.extend([remove("v2"), remove("s2"), to("v3"), to("s3")]);
        }
        s.edit(json!(ops));
        assert_eq!((s.clips().len(), s.with("v"), s.with("v3")), (4, vec!["v-sound".to_string()], vec!["s3".to_string()]), "{name}");
        s.in_step(2);
        s.edit(json!([{ "op": "move_clip", "id": "s3", "delta_frames": 30 }]));
        assert_eq!((s.at("v3").0, s.at("v").0), (Time::int(5), Time::int(2)));
    }
}

#[test]
fn a_sound_that_is_not_cut_goes_with_the_joined_picture() {
    let (mut s, media) = Studio::new("orphan");
    s.edit(json!([film("v", &media, json!(0), json!({ "duration": 6 })), { "op": "split_clip", "id": "v", "at": 3, "new_id": "w" }]));
    // The second sound begins later than its picture, so only the pictures meet.
    s.edit(json!([{ "op": "trim_clip", "id": "w-sound", "edge": "start", "to": 4, "alone": true }]));
    let before = s.hash();
    s.edit(json!([{ "op": "join_clips", "id": "v", "next": "w" }]));
    assert_eq!(s.with("v").len(), 2);
    s.edit(json!([{ "op": "move_clip", "id": "v", "start": 1 }]));
    assert_eq!((s.at("v-sound").0, s.at("w-sound").0), (Time::int(1), Time::int(5)));
    s.step("edit_undo");
    s.step("edit_undo");
    assert_eq!(s.hash(), before);
}

#[test]
fn of_three_what_lies_behind_a_cut_goes_with_the_second_part() {
    let (mut s, _) = three("behind");
    s.edit(json!([{ "op": "trim_clip", "id": "a2", "edge": "start", "to": 6, "alone": true }]));
    // One sound is cut too, the other begins after the cut.
    s.edit(json!([{ "op": "split_clip", "id": "v", "at": 5, "new_id": "w" }]));
    let mut with = s.with("w");
    with.sort();
    assert_eq!((s.with("v"), with), (vec!["v-sound".to_string()], vec!["a2".to_string(), "w-sound".to_string()]));
    s.step("edit_undo");
    // One lies before it and one after it, and neither is cut.
    s.edit(json!([{ "op": "trim_clip", "id": "v-sound", "edge": "end", "to": 4, "alone": true }, { "op": "split_clip", "id": "v", "at": 5, "new_id": "w" }]));
    assert_eq!((s.with("v"), s.with("w")), (vec!["v-sound".to_string()], vec!["a2".to_string()]));
    s.call("project_replay", json!({})).unwrap();
}

#[test]
fn the_parts_of_a_separated_clip_stay_separated() {
    let (mut s, media) = Studio::new("parts");
    s.edit(json!([film("v", &media, json!(0), json!({})), { "op": "link_clips", "clips": ["v", "v-sound"], "linked": false }]));
    s.edit(json!([{ "op": "split_clip", "id": "v", "at": 4, "new_id": "w" }, { "op": "split_clip", "id": "v-sound", "at": 4, "new_id": "w-sound" }]));
    let links: std::collections::HashSet<_> = s.clips().into_iter().map(|c| c.link.expect("separated, and not never linked")).collect();
    assert_eq!(links.len(), 4);
    s.edit(json!([{ "op": "remove_clip", "id": "w-sound" }]));
    assert_eq!((s.clips().len(), s.at("w").0), (3, Time::int(4)));
}

#[test]
fn a_sound_goes_where_it_can_be_heard() {
    let (mut s, media) = Studio::new("where");
    let set = |track: u32, what: Value| { let mut op = json!({ "op": "set_track", "track": track }); what.as_object().unwrap().iter().for_each(|(k, v)| op[k] = v.clone()); op };
    s.edit(json!([set(0, json!({ "role": "music" })), set(1, json!({ "role": "effects" })), { "op": "set_duck", "track": 1, "by": ["voiceover"], "depth_db": -9 }, set(2, json!({ "muted": true })), set(3, json!({ "locked": true })), film("v", &media, json!(0), json!({}))]));
    assert_eq!(s.clip("v-sound").track, 4);
    for (track, why) in [(3, "audio track 3 is locked"), (4, "would overlap \"v-sound\"")] {
        let said = s.refused(json!([film("w", &media, json!(1), json!({ "track": 1, "sound": track }))]));
        assert!(said.contains("the sound of \"w\"") && said.contains(why) && said.contains("Give sound another audio track") && !said.contains("alone"), "{said}");
    }
    // A track that is named is taken as it is.
    s.edit(json!([film("w", &media, json!(1), json!({ "sound": 0 }))]));
    assert_eq!(s.clip("w-sound").track, 0);
}

#[test]
fn a_reply_says_who_came_along() {
    let (mut s, media) = Studio::new("notes");
    s.edit(json!([film("v", &media, json!(0), json!({}))]));
    let mut notes = |ops: Value| {
        let done = s.call("edit_apply", json!({ "expected_revision": s.head, "ops": ops })).unwrap();
        s.head = done["revision"].as_i64().unwrap();
        done.get("notes").cloned().unwrap_or(json!([]))
    };
    assert_eq!(notes(json!([{ "op": "move_clip", "id": "v", "start": 1 }])), json!(["clip \"v-sound\" moved with \"v\", which it is linked to"]));
    assert_eq!(notes(json!([{ "op": "move_clip", "id": "v", "start": 2 }, { "op": "move_clip", "id": "v-sound", "start": 2 }])), json!([]), "both named");
    assert_eq!(notes(json!([{ "op": "remove_clip", "id": "v-sound" }])), json!(["clip \"v\" was removed with \"v-sound\", which it is linked to"]));
}

/// A project that Tomada 0.4.1 wrote, with cuts, trims, undos and a picture cut in two.
#[test]
fn a_project_of_0_4_1_is_as_it_was() {
    let (mut s, _) = Studio::new("older");
    for ending in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(s.root.join(format!("{P}{ending}")));
    }
    std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/made-by-0.4.1.toma"), s.root.join(P)).unwrap();
    // Every revision comes to the hash that 0.4.1 stored with it.
    assert_eq!(s.call("project_replay", json!({})).unwrap()["revisions_verified"], json!(15));
    let status = s.ws.project_status(P, None).unwrap();
    s.head = status.revision;
    assert_eq!(status.state_hash, "00461b0122420dd54eebc4326cbf60554883944f55a65faac76ceb1ca9349e13");
    assert!(s.clips().iter().all(|c| c.link.is_none()));
    // What lies alike is not linked: an edit of one is one of one, until it is asked for.
    let (at, stored) = (s.at("v-sound"), s.edit(json!([{ "op": "trim_clip", "id": "v", "edge": "end", "to": 1 }])));
    assert_eq!((stored.as_array().unwrap().len(), s.at("v-sound")), (1, at));
    s.step("edit_undo");
    assert_eq!(s.hash(), "00461b0122420dd54eebc4326cbf60554883944f55a65faac76ceb1ca9349e13");
}
