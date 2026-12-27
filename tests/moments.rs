//! Times with a name, and what hangs on them: a word, a place in a clip, a cut
//! or a time of the film, through every edit that moves them. A stand-in hears
//! the sounds made here. Needs ffmpeg.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::speech::{parakeet::Said, Ear};
use tomada::{audio, Animated, Error, Keyframe, Layer, Moment, Op, Request, SpeechOrder, State, Time, Workspace};

const P: &str = "talk.toma";
const RATE: usize = 16000;

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Says a word for each 80 ms frame that has a loud start: how loud says which.
struct Reads(Vec<&'static str>);

impl Ear for Reads {
    fn voice(&mut self, audio: &[f32], _: &dyn Fn() -> bool) -> tomada::Result<Vec<f32>> {
        Ok(audio.chunks(512).map(|c| if c.iter().any(|v| v.abs() > 0.05) { 0.9 } else { 0.0 }).collect())
    }

    fn words(&mut self, audio: &[f32], _: &dyn Fn() -> bool) -> tomada::Result<Vec<Said>> {
        let mut out: Vec<Said> = Vec::new();
        let mut last = usize::MAX;
        for (i, c) in audio.chunks(1280).enumerate() {
            let high = c.iter().fold(0f32, |m, v| m.max(v.abs()));
            if high < 0.195 {
                last = usize::MAX;
                continue;
            }
            let n = ((high - 0.2) / 0.02).round() as usize;
            match out.last_mut().filter(|_| n == last) {
                Some(w) => w.end = i + 1,
                None => out.push(Said { text: self.0[n].into(), first: i, end: i + 1, sure: 0.95 }),
            }
            last = n;
        }
        Ok(out)
    }
}

/// What is said, 320 ms a word, and the quiet after each in milliseconds.
type Line = [(&'static str, usize)];

const FIRST: &Line = &[("the", 160), ("big", 480), ("Explosion!", 800), ("ends", 800)];
/// The same with 800 ms more before the word.
const SLOWER: &Line = &[("the", 160), ("big", 1280), ("Explosion!", 800), ("ends", 800)];

struct Film {
    root: Root,
    ws: Workspace,
    head: i64,
}

fn t(n: i64, d: i64) -> Time {
    Time::new(n, d).unwrap()
}

/// The operations as a client writes them.
fn asked(ops: Value) -> Vec<Op> {
    match serde_json::from_value(json!({ "tool": "edit_apply", "args": { "project": P, "expected_revision": 0, "ops": ops } })).unwrap() {
        Request::EditApply { ops, .. } => ops,
        _ => unreachable!(),
    }
}

impl Film {
    fn new(name: &str) -> Film {
        Film::at(name, Time::int(25))
    }

    fn at(name: &str, rate: Time) -> Film {
        let dir = std::env::temp_dir().join(format!("tomada-moments-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = Root(dir.canonicalize().unwrap());
        let ffmpeg = |args: &[&str]| assert!(Command::new("ffmpeg").current_dir(&root.0).args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).status().expect("run ffmpeg").success());
        ffmpeg(&["-f", "lavfi", "-i", "testsrc2=size=64x36:rate=25:duration=8", "-c:v", "ffv1", "shot.mkv"]);
        ffmpeg(&["-f", "lavfi", "-i", "sine=frequency=330:sample_rate=16000:duration=8", "-c:a", "pcm_s16le", "music.wav"]);
        let mut ws = Workspace::without_cache(&root.0).unwrap();
        ws.project_create_timeline(P, 64, 36, rate, Some(RATE as u32)).unwrap();
        Film { root, ws, head: 0 }
    }

    /// A take of a line, listened to or not.
    fn take(&mut self, file: &str, line: &Line, listen: bool) -> String {
        let mut pcm = Vec::new();
        for (i, (_, quiet)) in line.iter().enumerate() {
            let high = 0.2 + 0.02 * i as f32;
            pcm.extend((0..5120).flat_map(|n| [if n % 2 == 0 { high } else { -high }; 2]));
            pcm.extend(vec![0.0; quiet * RATE / 1000 * 2]);
        }
        std::fs::write(self.root.0.join(file), audio::wav(&pcm, RATE as u32)).unwrap();
        let hash = self.import(file);
        if listen {
            self.listen(&hash, line);
        }
        hash
    }

    fn listen(&mut self, media: &str, line: &Line) {
        let order = SpeechOrder { media: Some(media.into()), ..Default::default() };
        self.ws.transcribe_with(P, &order, &mut Reads(line.iter().map(|w| w.0).collect())).unwrap();
    }

    fn import(&mut self, file: &str) -> String {
        self.ws.media_import(P, file).unwrap().hash
    }

    fn try_edit(&mut self, ops: Value) -> Result<Vec<String>, Error> {
        let made = self.ws.edit_apply(P, self.head, &asked(ops), None, None)?;
        self.head = made.revision;
        Ok(made.notes)
    }

    fn edit(&mut self, ops: Value) -> Vec<String> {
        self.try_edit(ops).unwrap()
    }

    fn refused(&mut self, ops: Value, why: &str) {
        let e = self.try_edit(ops).unwrap_err();
        assert!(e.message.contains(why), "{}", e.message);
    }

    fn state(&mut self) -> State {
        self.ws.project_status(P, None).unwrap().state
    }

    fn hash(&mut self) -> String {
        self.ws.project_status(P, None).unwrap().state_hash
    }

    fn moment(&mut self, id: &str) -> Moment {
        self.state().moments.into_iter().find(|m| m.id == id).unwrap()
    }

    /// When a layer appears, and its keys of opacity, all in seconds of the film.
    fn layer(&mut self, id: &str) -> (Time, Vec<Time>) {
        let state = self.state();
        let s = state.layers.iter().find(|l| l.id() == id).and_then(Layer::staging).unwrap();
        (s.start, s.keyframes.iter().flat_map(|l| &l.keys).map(|k| s.start.plus(k.at).unwrap()).collect())
    }

    /// When a layer begins and ends.
    fn span(&mut self, id: &str) -> (Time, Time) {
        let state = self.state();
        let s = state.layers.iter().find(|l| l.id() == id).and_then(Layer::staging).unwrap();
        (s.start, s.start.plus(s.duration.unwrap()).unwrap())
    }

    /// The keys of a clip's property, in seconds of the film.
    fn keys(&mut self, clip: &str, of: Animated) -> Vec<Time> {
        let state = self.state();
        let c = state.timeline.unwrap().clips.into_iter().find(|c| c.id == clip).unwrap();
        let keys: Vec<Keyframe> = c.keyframes.into_iter().filter(|l| l.property == of).flat_map(|l| l.keys).collect();
        keys.iter().map(|k| c.start.plus(k.at).unwrap()).collect()
    }

    /// Played again from its history it is the same.
    fn replays(&mut self) {
        self.ws.project_replay(P).unwrap();
    }

    fn frame(&mut self, k: i64) -> Vec<u8> {
        self.ws.render_frame_pixels(P, None, k).unwrap().1
    }

    /// The voice, a shot, music, and all of it on the word: a line of text appears, the shot shakes, the music dips.
    fn explosion(name: &str) -> Film {
        Film::explosion_at(name, Time::int(25))
    }

    fn explosion_at(name: &str, rate: Time) -> Film {
        let mut f = Film::at(name, rate);
        let (voice, shot, music) = (f.take("first.wav", FIRST, true), f.import("shot.mkv"), f.import("music.wav"));
        f.edit(json!([
            { "op": "add_clip", "id": "voice", "media": voice, "stream": "audio", "track": 0, "start": 1, "duration": 3 },
            { "op": "add_clip", "id": "shot", "media": shot, "stream": "video", "track": 0, "start": 0, "duration": 8 },
            { "op": "add_clip", "id": "music", "media": music, "stream": "audio", "track": 1, "start": "1/2", "duration": 7 },
        ]));
        let on = |offset: &str| json!({ "moment": "boom", "offset": offset });
        f.edit(json!([
            { "op": "set_moment", "id": "boom", "word": "explosion", "clip": "voice" },
            { "op": "add_text", "id": "title", "text": "BOOM", "font": "DM Sans", "size_px": 20, "x": 4, "y": 30, "start": { "moment": "boom" }, "duration": 1 },
            { "op": "set_keyframes", "layer": "title", "property": "opacity", "keys": [{ "at": 0, "value": 0 }, { "at": on("1/5"), "value": 1 }] },
            { "op": "set_keyframes", "clip": "shot", "property": "position", "on": { "moment": "boom" }, "keys": [
                { "at": 0, "value": { "x": 0, "y": 0 } }, { "at": "1/25", "value": { "x": 6, "y": 0 } }, { "at": "2/25", "value": { "x": -6, "y": 0 } }, { "at": "3/25", "value": { "x": 0, "y": 0 } }] },
            { "op": "set_keyframes", "clip": "music", "property": "gain", "keys": [
                { "at": on("-1/10"), "value": 0 }, { "at": on("0"), "value": -12 }, { "at": on("1"), "value": -12 }, { "at": on("3/2"), "value": 0 }] },
        ]));
        f
    }

    /// All that hangs on "boom" is where it says.
    fn lands(&mut self, at: Time) {
        let off = |n, d| at.plus(t(n, d)).unwrap();
        assert_eq!((self.moment("boom").at, self.moment("boom").lost), (at, false));
        assert_eq!(self.layer("title"), (at, vec![at, off(1, 5)]));
        assert_eq!(self.keys("shot", Animated::Position), [at, off(1, 25), off(2, 25), off(3, 25)]);
        assert_eq!(self.keys("music", Animated::Gain), [off(-1, 10), at, off(1, 1), off(3, 2)]);
    }
}

/// Where the word is in the film with the first take, and with the slower one.
const WORD: (i64, i64) = (57, 25);
const LATER: (i64, i64) = (77, 25);

#[test]
fn a_new_take_with_a_longer_pause_takes_everything_along_and_one_undo_brings_it_back() {
    let mut f = Film::explosion("take");
    f.lands(t(WORD.0, WORD.1));
    let (hash, revision) = (f.hash(), f.head);
    let (before, resting) = (f.frame(58), f.frame(56));
    assert!(before != resting, "it is seen from the word on");

    let slower = f.take("slower.wav", SLOWER, true);
    let notes = f.edit(json!([
        { "op": "remove_clip", "id": "voice" },
        { "op": "add_clip", "id": "voice-2", "media": slower, "stream": "audio", "track": 0, "start": 1, "duration": "19/5" },
    ]));
    f.lands(t(LATER.0, LATER.1));
    assert!(notes.iter().any(|n| n.contains("moment \"boom\" went from 57/25 s to 77/25 s, and 10 times that hang on it")), "{notes:?}");
    assert_eq!(f.head, revision + 1, "one revision");
    f.replays();
    // The picture comes from the state alone: a project opened anew draws the same.
    let there = f.frame(78);
    let mut anew = Workspace::without_cache(&f.root.0).unwrap();
    assert!(anew.render_frame_pixels(P, None, 78).unwrap().1 == there);

    f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
    assert_eq!(f.hash(), hash);
    f.lands(t(WORD.0, WORD.1));
    assert!(f.frame(58) == before && f.frame(56) == resting);
    f.head = f.ws.edit_redo(P, f.head).unwrap().revision;
    f.lands(t(LATER.0, LATER.1));
    f.replays();
}

#[test]
fn a_take_nobody_listened_to_yet_says_so_and_is_found_after() {
    let mut f = Film::explosion("unheard");
    let slower = f.take("slower.wav", SLOWER, false);
    let notes = f.edit(json!([
        { "op": "remove_clip", "id": "voice" },
        { "op": "add_clip", "id": "voice", "media": slower, "stream": "audio", "track": 0, "start": 1, "duration": "19/5" },
    ]));
    assert!(notes.iter().any(|n| n.contains("\"boom\" is lost") && n.contains("call transcribe") && n.contains(&slower)), "{notes:?}");
    assert!(f.moment("boom").lost && f.moment("boom").at == t(WORD.0, WORD.1), "it stays where it was");
    assert_eq!(f.layer("title").0, t(WORD.0, WORD.1));
    // Said once, not with every edit.
    assert!(!f.edit(json!([{ "op": "set_master_gain", "gain_db": -1 }])).iter().any(|n| n.contains("lost")));
    f.listen(&slower, SLOWER);
    f.edit(json!([{ "op": "set_master_gain", "gain_db": -2 }]));
    f.lands(t(LATER.0, LATER.1));
    f.replays();
}

#[test]
fn it_stays_on_the_word_when_its_clip_is_moved_cut_and_slowed() {
    let mut f = Film::explosion("edits");
    f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 2 }]));
    f.lands(t(82, 25));
    // The picture under it moves, and the shake stays on the word.
    f.edit(json!([{ "op": "trim_clip", "id": "shot", "edge": "start", "to": 1 }, { "op": "move_clip", "id": "shot", "start": "3/2" }]));
    f.lands(t(82, 25));
    // Cut before the word it goes on with the second half.
    f.edit(json!([{ "op": "split_clip", "id": "voice", "at": 3, "new_id": "rest" }, { "op": "move_clip", "id": "rest", "start": 4 }]));
    f.lands(t(107, 25));
    // Half as fast it comes later.
    f.edit(json!([{ "op": "set_speed", "clip": "rest", "speed": "1/2", "pitch": "follow" }]));
    f.lands(t(114, 25));
    // Its end moves over the word: gone, and told.
    let notes = f.edit(json!([{ "op": "trim_clip", "id": "rest", "edge": "end", "to": "21/5" }]));
    assert!(notes.iter().any(|n| n.contains("is lost") && n.contains("cut out")), "{notes:?}");
    assert_eq!(f.layer("title").0, t(114, 25));
    f.edit(json!([{ "op": "trim_clip", "id": "rest", "edge": "end", "to": 6 }]));
    f.lands(t(114, 25));
    f.replays();
}

#[test]
fn a_key_that_was_there_is_free_again_once_its_moment_is_undone() {
    let mut f = Film::explosion("key-undo");
    // One where the word is, that hangs on nothing, and another beside it: in a clip and in a layer.
    f.edit(json!([{ "op": "set_keyframes", "clip": "shot", "property": "opacity", "keys": [{ "at": "57/25", "value": 1 }, { "at": 3, "value": 0 }] }]));
    for (of, id, property) in [("clip", "shot", "opacity"), ("layer", "title", "opacity")] {
        let hash = f.hash();
        f.edit(json!([{ "op": "set_keyframe", of: id, "property": property, "at": { "moment": "boom" }, "value": 0.5 }]));
        let tied = f.hash();
        f.replays();
        f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
        assert_eq!(f.hash(), hash, "{id}");
        f.head = f.ws.edit_redo(P, f.head).unwrap().revision;
        assert_eq!(f.hash(), tied, "{id}");
        f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
        assert_eq!(f.hash(), hash, "{id}");
        f.replays();
    }
    // So it stays where it is when the word goes.
    f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 2 }]));
    assert_eq!(f.keys("shot", Animated::Opacity), [t(WORD.0, WORD.1), Time::int(3)]);
}

#[test]
fn moved_by_hand_it_hangs_at_another_distance_and_without_the_moment_it_stays() {
    let mut f = Film::explosion("hand");
    f.edit(json!([{ "op": "set_layer", "layer": "title", "start": "5/2" }, { "op": "move_keyframe", "clip": "music", "property": "gain", "from": "139/50", "to": "14/5" }]));
    assert_eq!(f.layer("title").0, t(5, 2));
    assert_eq!(f.keys("music", Animated::Gain)[2..], [t(33, 10), t(189, 50)], "and the key beside it did not move");
    f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 2 }]));
    assert_eq!(f.layer("title").0, t(7, 2), "0.22 s after the word, as it was put");
    let there = (f.layer("title"), f.keys("shot", Animated::Position), f.keys("music", Animated::Gain));
    f.edit(json!([{ "op": "remove_moment", "id": "boom" }]));
    let state = f.state();
    assert!(state.moments.is_empty() && !serde_json::to_string(&state).unwrap().contains("\"moment\""));
    f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 1 }]));
    assert_eq!((f.layer("title"), f.keys("shot", Animated::Position), f.keys("music", Animated::Gain)), there);
    for _ in 0..2 {
        f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
    }
    assert_eq!(f.moment("boom").at, t(82, 25), "with its ties again");
    f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 1 }]));
    assert_eq!(f.layer("title").0, t(5, 2));
    // Untied it no longer goes along.
    f.edit(json!([{ "op": "set_layer", "layer": "title", "start_on": null }, { "op": "move_clip", "id": "voice", "start": 3 }]));
    assert_eq!(f.layer("title").0, t(5, 2));
    f.replays();
}

#[test]
fn a_place_a_cut_and_a_time_of_the_film_are_followed_too() {
    let mut f = Film::explosion("points");
    f.edit(json!([
        { "op": "set_moment", "id": "flash", "clip": "shot", "source": 6 },
        { "op": "set_moment", "id": "out", "clip": "shot", "edge": "end" },
        { "op": "set_moment", "id": "mark", "at": 5 },
        { "op": "set_moment", "id": "after", "word": "Explosion!", "edge": "end" },
        { "op": "set_layer", "layer": "title", "start": { "moment": "mark", "offset": "-1/2" } },
    ]));
    let at = |f: &mut Film| ["flash", "out", "mark", "after"].map(|id| f.moment(id).at);
    let end = t(WORD.0, WORD.1).plus(t(8, 25)).unwrap();
    assert_eq!(at(&mut f), [Time::int(6), Time::int(8), Time::int(5), end]);
    // A second is taken out before them: what follows nothing goes along too, once.
    f.edit(json!([{ "op": "take_out", "stretches": [[0, 1]], "clips": ["shot", "music"] }]));
    assert_eq!(at(&mut f), [Time::int(5), Time::int(7), Time::int(4), end.minus(Time::int(1)).unwrap()]);
    assert_eq!(f.layer("title").0, t(7, 2));
    f.replays();
    let notes = f.edit(json!([{ "op": "trim_clip", "id": "shot", "edge": "end", "to": 3 }]));
    assert!(notes.iter().any(|n| n.contains("\"flash\" is lost")), "{notes:?}");
    assert_eq!((f.moment("out").at, f.moment("flash").at), (Time::int(3), Time::int(5)));
}

#[test]
fn it_never_guesses() {
    let mut f = Film::new("guess");
    let twice: &Line = &[("go", 160), ("now", 480), ("go", 160), ("now", 800)];
    let voice = f.take("twice.wav", twice, true);
    f.edit(json!([{ "op": "add_clip", "id": "voice", "media": voice, "stream": "audio", "track": 0, "start": 0, "duration": 2 }]));
    f.refused(json!([{ "op": "set_moment", "id": "go", "word": "go" }]), "is said 2 times");
    f.refused(json!([{ "op": "set_moment", "id": "go", "word": "go", "nth": 2 }]), "from 0 to 1");
    f.refused(json!([{ "op": "set_moment", "id": "go", "word": "stop" }]), "is not said there");
    f.refused(json!([{ "op": "set_moment", "id": "go", "clip": "voice" }]), "follows one thing");
    f.refused(json!([{ "op": "set_moment", "id": "go", "at": 1 }, { "op": "follow_moments", "patch": { "to": 1 } }]), "what the engine stores");
    f.refused(json!([{ "op": "set_layer", "layer": "x", "start": { "moment": "go" } }]), "no moment \"go\"; there is none yet");
    f.edit(json!([{ "op": "set_moment", "id": "go", "word": "go", "nth": 1 }]));
    let was = f.moment("go").at;
    assert_eq!(was, t(32, 25));
    // Another take says it three times, and none of them is more like it.
    let more: &Line = &[("go", 160), ("go", 160), ("go", 160)];
    let other = f.take("more.wav", more, true);
    let notes = f.edit(json!([{ "op": "remove_clip", "id": "voice" }, { "op": "add_clip", "id": "voice", "media": other, "stream": "audio", "track": 0, "start": 0, "duration": "7/5" }]));
    assert!(notes.iter().any(|n| n.contains("fits at 3 places")), "{notes:?}");
    assert_eq!(f.moment("go").at, was);
}

#[test]
fn what_is_locked_does_not_go_along_and_keys_that_cross_are_told() {
    let mut f = Film::explosion("locked");
    f.edit(json!([{ "op": "set_layer", "layer": "title", "locked": true }]));
    f.refused(json!([{ "op": "move_clip", "id": "voice", "start": 2 }]), "locked");
    f.edit(json!([{ "op": "set_layer", "layer": "title", "locked": false }]));
    // A free key at 3 s of the film, which the tied ones go past, and one at the very time of one.
    f.edit(json!([{ "op": "set_keyframe", "clip": "shot", "property": "position", "at": "82/25", "value": { "x": 8, "y": 0 } }]));
    let notes = f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 2 }]));
    assert!(notes.iter().any(|n| n.contains("keys changed places in 1 lane")), "{notes:?}");
    let keys = f.keys("shot", Animated::Position);
    assert_eq!(keys[..2], [t(82, 25), t(3_280_001, 1_000_000)], "one steps aside, none is lost");
    assert_eq!(keys.len(), 5);
    f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 1 }]));
    assert_eq!(f.keys("shot", Animated::Position)[0], t(WORD.0, WORD.1), "and back at its place");
    f.replays();
}

#[test]
fn a_pause_taken_out_before_the_word_leaves_every_key_tied() {
    let mut f = Film::explosion("pause");
    // The stretch ends between the first key of the dip and the word, or on the word itself.
    for stretch in [["221/100", "9/4"], ["11/5", "224/100"]] {
        f.edit(json!([{ "op": "take_out", "stretches": [stretch], "clips": ["voice"] }]));
        let state = f.state();
        let music = state.timeline.unwrap().clips.into_iter().find(|c| c.id == "music").unwrap();
        let tied = music.keyframes[0].keys.iter().filter(|k| k.on.is_some()).count();
        assert_eq!(tied, 4, "{:?}", music.keyframes[0].keys);
        f.replays();
        f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
        f.lands(t(WORD.0, WORD.1));
    }
}

#[test]
fn the_end_of_a_clip_stays_its_end_when_it_is_cut_and_joined() {
    let mut f = Film::explosion("end");
    f.edit(json!([{ "op": "set_moment", "id": "out", "clip": "shot", "edge": "end" }, { "op": "set_moment", "id": "flash", "clip": "shot", "source": 6 }]));
    f.edit(json!([{ "op": "split_clip", "id": "shot", "at": 3, "new_id": "b" }]));
    assert_eq!(f.moment("out").at, Time::int(8));
    // On the very cut it is what the second half begins with.
    f.edit(json!([{ "op": "split_clip", "id": "b", "at": 6, "new_id": "c" }, { "op": "move_clip", "id": "c", "start": 10 }]));
    assert_eq!((f.moment("out").at, f.moment("flash").at), (Time::int(12), Time::int(10)));
    f.edit(json!([{ "op": "move_clip", "id": "c", "start": 6 }]));
    f.edit(json!([{ "op": "join_clips", "id": "b", "next": "c" }]));
    f.edit(json!([{ "op": "trim_clip", "id": "b", "edge": "end", "to": 7 }]));
    assert_eq!((f.moment("out").at, f.moment("out").lost), (Time::int(7), false));
    f.replays();
}

#[test]
fn a_time_set_by_hand_holds_in_the_edit_that_moves_the_word() {
    let mut f = Film::explosion("batch");
    f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 2 }, { "op": "set_layer", "layer": "title", "start": 4 }]));
    assert_eq!(f.layer("title").0, Time::int(4));
    f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 1 }]));
    assert_eq!(f.layer("title").0, Time::int(3));
    // Trimmed with its group it begins later and ends where it did.
    f.edit(json!([{ "op": "set_layer", "layer": "title", "group": "card" }]));
    f.edit(json!([{ "op": "trim_group", "group": "card", "edge": "start", "to": "13/4" }]));
    let state = f.state();
    assert_eq!(state.layers[0].time(), Some((t(13, 4), Some(t(3, 4)))));
    f.replays();
}

#[test]
fn a_word_in_another_sentence_is_not_the_word() {
    let mut f = Film::explosion("other");
    let loud: &Line = &[("the", 160), ("loud", 160), ("Explosion!", 800)];
    let old = f.take("loud.wav", loud, true);
    f.edit(json!([{ "op": "add_clip", "id": "old", "media": old, "stream": "audio", "track": 0, "start": 5, "duration": 2 }]));
    let notes = f.edit(json!([{ "op": "remove_clip", "id": "voice" }]));
    assert!(notes.iter().any(|n| n.contains("\"boom\" is lost")), "{notes:?}");
    assert_eq!(f.layer("title").0, t(WORD.0, WORD.1));
    // What comes later is known by the words beside it.
    let slower = f.take("slower.wav", SLOWER, true);
    f.edit(json!([{ "op": "add_clip", "id": "late", "media": slower, "stream": "audio", "track": 0, "start": 1, "duration": "19/5" }]));
    f.lands(t(LATER.0, LATER.1));
    f.replays();
}

#[test]
fn a_take_heard_later_is_found_by_its_word_alone_and_a_jingle_is_not_in_the_way() {
    let mut f = Film::explosion("jingle");
    let jingle = f.import("music.wav");
    f.edit(json!([{ "op": "add_clip", "id": "jingle", "media": jingle, "stream": "audio", "track": 0, "start": 6, "source_in": 1, "duration": 1 }]));
    let other: &Line = &[("an", 160), ("Explosion!", 160), ("happened", 800)];
    let media = f.take("other.wav", other, false);
    let notes = f.edit(json!([{ "op": "remove_clip", "id": "voice" }, { "op": "add_clip", "id": "voice-2", "media": media, "stream": "audio", "track": 0, "start": 1, "duration": 2 }]));
    assert!(notes.iter().any(|n| n.contains("is lost") && n.contains(&media)), "{notes:?}");
    f.listen(&media, other);
    f.edit(json!([{ "op": "set_master_gain", "gain_db": -1 }]));
    f.lands(t(37, 25));
    f.replays();
}

#[test]
fn a_reversed_picture_keeps_its_shake_and_room_made_takes_free_moments_along() {
    let mut f = Film::explosion("reverse");
    f.edit(json!([{ "op": "set_keyframes", "clip": "shot", "property": "scale", "on": { "moment": "boom" }, "keys": [{ "at": 0, "value": 1 }, { "at": "1/5", "value": 2, "ease": "hold" }, { "at": 1, "value": 1, "ease": "ease_in" }] }]));
    let eases = |f: &mut Film| f.state().timeline.unwrap().clips.into_iter().find(|c| c.id == "shot").unwrap().keyframes.into_iter().flat_map(|l| l.keys).map(|k| (k.value, k.ease)).collect::<Vec<_>>();
    let was = eases(&mut f);
    f.edit(json!([{ "op": "set_speed", "clip": "shot", "speed": -1 }]));
    f.lands(t(WORD.0, WORD.1));
    assert_eq!(eases(&mut f), was);

    // A later part with a title on a free moment makes room as a whole.
    let shot = f.import("shot.mkv");
    f.edit(json!([
        { "op": "add_clip", "id": "part", "media": shot, "stream": "video", "track": 0, "start": 8, "duration": 2 },
        { "op": "set_moment", "id": "mark", "at": 9 },
        { "op": "add_text", "id": "end", "text": "END", "font": "DM Sans", "size_px": 20, "x": 4, "y": 30, "start": { "moment": "mark" }, "duration": "1/2" },
        { "op": "group_range", "group": "last", "start": 8, "end": 10 },
    ]));
    f.edit(json!([{ "op": "set_speed", "clip": "shot", "duration": 10, "push": true }]));
    assert_eq!((f.moment("mark").at, f.layer("end").0), (Time::int(11), Time::int(11)));
    f.edit(json!([{ "op": "move_group", "group": "last", "by": 1 }]));
    assert_eq!((f.moment("mark").at, f.layer("end").0), (Time::int(12), Time::int(12)));
    f.replays();
}

#[test]
fn a_group_hangs_too_and_locked_it_refuses() {
    let mut f = Film::explosion("group");
    let key = |at: &str, value: f64| json!({ "at": { "moment": "boom", "offset": at }, "value": value });
    f.edit(json!([
        { "op": "set_layer", "layer": "title", "group": "card" },
        { "op": "set_group", "group": "card", "keyframes": [{ "property": "scale", "keys": [key("0", 1.0), key("1/2", 1.5)] }] },
    ]));
    let at = |f: &mut Film| f.state().layer_groups[0].keyframes[0].keys.iter().map(|k| k.at).collect::<Vec<_>>();
    f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 2 }]));
    assert_eq!(at(&mut f), [t(82, 25), t(189, 50)]);
    // Moved without the voice its layer stays on the word, and that is told.
    let notes = f.edit(json!([{ "op": "move_group", "group": "card", "by": 1 }]));
    assert!(notes.iter().any(|n| n.contains("stay on it")), "{notes:?}");
    assert_eq!((f.layer("title").0, at(&mut f)), (t(82, 25), vec![t(82, 25), t(189, 50)]));
    f.edit(json!([{ "op": "set_layer", "layer": "title", "group": null }, { "op": "set_layer", "layer": "title", "start_on": null }]));
    f.edit(json!([{ "op": "add_text", "id": "in", "text": "IN", "font": "DM Sans", "size_px": 20, "x": 4, "y": 30, "group": "card" }]));
    f.edit(json!([{ "op": "set_group", "group": "card", "locked": true }]));
    f.refused(json!([{ "op": "move_clip", "id": "voice", "start": 1 }]), "is locked");
}

#[test]
fn restored_retried_and_on_a_branch_it_is_the_same() {
    let mut f = Film::explosion("history");
    let (first, hash) = (f.head, f.hash());
    let ops = asked(json!([{ "op": "move_clip", "id": "voice", "start": 2 }]));
    let made = f.ws.edit_apply(P, f.head, &ops, Some("once"), None).unwrap();
    let again = f.ws.edit_apply(P, f.head, &ops, Some("once"), None).unwrap();
    assert_eq!((again.revision, &again.state_hash, &again.notes), (made.revision, &made.state_hash, &made.notes));
    f.head = f.ws.edit_restore(P, made.revision, first, None).unwrap().revision;
    assert_eq!(f.hash(), hash);
    f.lands(t(WORD.0, WORD.1));
    f.ws.branch_create(P, "other", first).unwrap();
    f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 3 }]));
    f.lands(t(107, 25));
    f.replays();
}

#[test]
fn at_other_frame_rates_a_trim_a_cut_and_a_join_are_undone_too() {
    for (name, rate) in [("30", Time::int(30)), ("2997", t(30000, 1001)), ("23976", t(24000, 1001))] {
        let mut f = Film::explosion_at(name, rate);
        // A free key at the time of a tied one, which steps aside by a millionth.
        f.edit(json!([{ "op": "set_keyframe", "clip": "shot", "property": "position", "at": "57/25", "value": { "x": 9, "y": 0 } }]));
        f.edit(json!([{ "op": "move_clip", "id": "voice", "start": "10001/10000" }]));
        f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 1 }]));
        let (hash, frame) = (f.hash(), Time::int(1).over(rate).unwrap());
        let at = |n: i64| frame.times(Time::int(n)).unwrap();
        f.edit(json!([{ "op": "trim_clip", "id": "shot", "edge": "start", "to": at(1) }]));
        f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
        assert_eq!(f.hash(), hash, "{name}");
        f.edit(json!([{ "op": "split_clip", "id": "shot", "at": at(7), "new_id": "rest" }]));
        f.edit(json!([{ "op": "join_clips", "id": "shot", "next": "rest" }]));
        f.edit(json!([{ "op": "trim_clip", "id": "shot", "edge": "start", "to": at(1) }, { "op": "remove_moment", "id": "boom" }]));
        for _ in 0..3 {
            f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
        }
        assert_eq!(f.hash(), hash, "{name}");
        f.replays();
    }
}

#[test]
fn keys_set_in_the_edit_that_moves_the_word_are_the_ones_meant() {
    let mut f = Film::explosion("same");
    f.edit(json!([
        { "op": "move_clip", "id": "voice", "start": 2 },
        { "op": "set_keyframe", "clip": "music", "property": "gain", "at": { "moment": "boom" }, "value": -20 },
        { "op": "set_keyframe", "layer": "title", "property": "opacity", "at": { "moment": "boom", "offset": "1/2" }, "value": 1 },
        { "op": "move_keyframe", "layer": "title", "property": "opacity", "from": "1/5", "to": "2/5" },
    ]));
    let word = t(82, 25);
    let off = |n, d| word.plus(t(n, d)).unwrap();
    assert_eq!(f.keys("music", Animated::Gain), [off(-1, 10), word, off(1, 1), off(3, 2)], "changed, and not one more");
    assert_eq!(f.layer("title"), (word, vec![word, off(2, 5), off(1, 2)]));
    // A layer that begins with a clip of its group is trimmed with it.
    f.edit(json!([
        { "op": "set_moment", "id": "in", "clip": "shot", "edge": "start" },
        { "op": "add_text", "id": "top", "text": "TOP", "font": "DM Sans", "size_px": 20, "x": 4, "y": 30, "start": { "moment": "in" }, "duration": 2 },
        { "op": "group_range", "group": "card", "start": 0, "end": 8 },
    ]));
    f.edit(json!([{ "op": "trim_group", "group": "card", "edge": "start", "to": 1 }]));
    assert_eq!(f.layer("top").0, Time::int(1));
    f.replays();
}

#[test]
fn a_place_stays_with_its_clip_when_another_plays_it_too_and_a_later_clip_needs_its_words() {
    let mut f = Film::explosion("which");
    let shot = f.import("shot.mkv");
    f.edit(json!([{ "op": "trim_clip", "id": "shot", "edge": "end", "to": 5 }, { "op": "add_clip", "id": "b", "media": shot, "stream": "video", "track": 0, "start": 20, "source_in": 4, "duration": 4 }]));
    f.edit(json!([{ "op": "set_moment", "id": "x", "clip": "shot", "source": 5 }]));
    assert_eq!(f.moment("x").at, Time::int(5));

    let other: &Line = &[("an", 160), ("Explosion!", 160), ("happened", 800)];
    let media = f.take("other.wav", other, false);
    f.edit(json!([{ "op": "remove_clip", "id": "voice" }]));
    f.edit(json!([{ "op": "add_clip", "id": "news", "media": media, "stream": "audio", "track": 0, "start": 1, "duration": 2 }]));
    f.listen(&media, other);
    f.edit(json!([{ "op": "set_master_gain", "gain_db": -1 }]));
    assert!(f.moment("boom").lost);
    assert_eq!(f.layer("title").0, t(WORD.0, WORD.1));
}

#[test]
fn a_take_in_one_piece_is_found_there_while_another_plays_the_old_one() {
    let mut f = Film::explosion("pieces");
    // The word is in the second piece, and the first goes on playing the old file.
    f.edit(json!([{ "op": "split_clip", "id": "voice", "at": "3/2", "new_id": "rest" }]));
    f.lands(t(WORD.0, WORD.1));
    let slower = f.take("slower.wav", SLOWER, true);
    let place = |duration: &str| json!([{ "op": "remove_clip", "id": "rest" }, { "op": "add_clip", "id": "rest", "media": slower, "stream": "audio", "track": 0, "start": "3/2", "source_in": "1/2", "duration": duration }]);
    // As long as a shorter take was, it ends before the word: that is said, and where the word is.
    let notes = f.edit(place("1"));
    assert!(notes.iter().any(|n| n.contains("is lost") && n.contains("is said at 2.080 s") && n.contains("trim_clip")), "{notes:?}");
    f.edit(json!([{ "op": "trim_clip", "id": "rest", "edge": "end", "to": 5 }]));
    f.lands(t(LATER.0, LATER.1));
    f.replays();
}

#[test]
fn a_place_in_a_picture_that_is_made_again_stays() {
    let mut f = Film::explosion("again");
    assert!(Command::new("ffmpeg").current_dir(&f.root.0).args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=64x36:rate=25:duration=5", "-c:v", "ffv1", "blue.mkv"]).status().unwrap().success());
    let blue = f.import("blue.mkv");
    f.edit(json!([{ "op": "set_moment", "id": "turn", "clip": "shot", "source": 4 }, { "op": "set_moment", "id": "late", "clip": "shot", "source": 6 }]));
    let hash = f.hash();
    let notes = f.edit(json!([{ "op": "remove_clip", "id": "shot" }, { "op": "add_clip", "id": "shot", "media": blue, "stream": "video", "track": 0, "start": 1, "duration": 5 }]));
    assert!(notes.iter().any(|n| n.contains("\"turn\" stays at 4 s of clip \"shot\"")), "{notes:?}");
    assert_eq!((f.moment("turn").at, f.moment("turn").lost), (Time::int(5), false));
    assert!(f.moment("late").lost && notes.iter().any(|n| n.contains("\"late\" is lost")), "{notes:?}");
    f.replays();
    f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
    assert_eq!(f.hash(), hash);
}

/// `replace_media` is a take in the place of another: what hangs on the word finds it there.
#[test]
fn another_take_in_the_same_clip_takes_everything_along() {
    let mut f = Film::explosion("retake");
    f.lands(t(WORD.0, WORD.1));
    let hash = f.hash();
    let slower = f.take("slower.wav", SLOWER, true);
    let notes = f.edit(json!([{ "op": "replace_media", "clip": "voice", "media": slower }]));
    f.lands(t(LATER.0, LATER.1));
    assert!(notes.iter().any(|n| n.contains("moment \"boom\" went from 57/25 s to 77/25 s")), "{notes:?}");
    f.replays();
    f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
    assert_eq!(f.hash(), hash, "one undo, and it is the film before");
    f.lands(t(WORD.0, WORD.1));

    // One nobody listened to: said, and found once somebody has.
    let unheard = f.take("unheard.wav", &[("the", 160), ("big", 880), ("Explosion!", 800), ("ends", 1200)], false);
    let notes = f.edit(json!([{ "op": "replace_media", "clip": "voice", "media": unheard }]));
    assert!(f.moment("boom").lost && notes.iter().any(|n| n.contains("\"boom\" is lost") && n.contains("call transcribe") && n.contains(&unheard)), "{notes:?}");
    assert_eq!(f.layer("title").0, t(WORD.0, WORD.1), "it stays where it was");
    f.listen(&unheard, &[("the", 160), ("big", 880), ("Explosion!", 800), ("ends", 1200)]);
    f.edit(json!([{ "op": "set_master_gain", "gain_db": -1 }]));
    f.lands(t(67, 25));

    // And one where it is not said at all.
    let other = f.take("other.wav", &[("quite", 160), ("another", 480), ("line", 1600)], true);
    let notes = f.edit(json!([{ "op": "replace_media", "clip": "voice", "media": other }]));
    assert!(f.moment("boom").lost && notes.iter().any(|n| n.contains("\"boom\" is lost")), "{notes:?}");
    f.replays();
}

#[test]
fn a_change_of_moments_alone_is_told_to_who_watches() {
    let mut f = Film::explosion("told");
    let made = f.head;
    f.edit(json!([{ "op": "set_moment", "id": "free", "at": "1/2" }]));
    let at = f.head;
    f.edit(json!([{ "op": "set_moment", "id": "free", "clip": "voice", "edge": "start" }]));
    for (from, to) in [(made, at), (at, f.head)] {
        assert_eq!(f.ws.timeline_diff(P, from, to).unwrap().sections, ["moments"]);
    }
}

/// A line that begins at 1 s and goes on the word.
fn leaves(name: &str) -> Film {
    let mut f = Film::explosion(name);
    f.edit(json!([{ "op": "add_text", "id": "hint", "text": "WAIT", "font": "DM Sans", "size_px": 20, "x": 4, "y": 30, "start": 1, "end": { "moment": "boom" } }]));
    f
}

#[test]
fn the_end_of_a_layer_stays_on_the_word_and_its_start_where_it_was() {
    let mut f = leaves("end-word");
    assert_eq!(f.span("hint"), (Time::int(1), t(WORD.0, WORD.1)));
    let (seen, gone) = (f.frame(56), f.frame(57));
    f.edit(json!([{ "op": "set_layer", "layer": "hint", "hidden": true }]));
    assert!(f.frame(56) != seen && f.frame(57) == gone, "it is seen until the word and not on it");
    f.edit(json!([{ "op": "set_layer", "layer": "hint", "hidden": false }]));

    let hash = f.hash();
    let slower = f.take("slower.wav", SLOWER, true);
    let notes = f.edit(json!([{ "op": "remove_clip", "id": "voice" }, { "op": "add_clip", "id": "voice", "media": slower, "stream": "audio", "track": 0, "start": 1, "duration": "19/5" }]));
    assert_eq!(f.span("hint"), (Time::int(1), t(LATER.0, LATER.1)));
    assert!(notes.iter().any(|n| n.contains("11 times that hang on it")), "{notes:?}");
    f.replays();
    f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
    assert_eq!((f.hash(), f.span("hint")), (hash, (Time::int(1), t(WORD.0, WORD.1))));

    // Both of a layer, on two moments; and a vector is added so too.
    f.edit(json!([
        { "op": "set_moment", "id": "from", "at": "1/2" },
        { "op": "set_layer", "layer": "hint", "start": { "moment": "from" }, "end": { "moment": "boom", "offset": "-1/5" } },
        { "op": "add_vector", "id": "bar", "path": "M0 0H4V4H0Z", "start": 2, "end": { "moment": "boom", "offset": 1 } },
    ]));
    assert_eq!((f.span("hint"), f.span("bar")), ((t(1, 2), t(52, 25)), (Time::int(2), t(82, 25))));
    f.edit(json!([{ "op": "set_moment", "id": "from", "at": "3/2" }, { "op": "move_clip", "id": "voice", "start": 2 }]));
    assert_eq!((f.span("hint"), f.span("bar")), ((t(3, 2), t(77, 25)), (Time::int(2), t(107, 25))));
    f.replays();
}

#[test]
fn an_end_changed_by_hand_hangs_at_another_distance() {
    let mut f = leaves("end-hand");
    let later = json!([{ "op": "move_clip", "id": "voice", "start": 2 }]);
    let back = json!([{ "op": "move_clip", "id": "voice", "start": 1 }]);
    // Trimmed at its end.
    f.edit(json!([{ "op": "set_layer", "layer": "hint", "duration": "3/2" }]));
    f.edit(later.clone());
    assert_eq!(f.span("hint"), (Time::int(1), t(7, 2)));
    f.edit(back.clone());
    assert_eq!(f.span("hint"), (Time::int(1), t(5, 2)));
    // Its start alone: the end stays.
    f.edit(json!([{ "op": "set_layer", "layer": "hint", "start": 2 }]));
    assert_eq!(f.span("hint"), (Time::int(2), t(5, 2)));
    // Moved whole.
    f.edit(json!([{ "op": "set_layer", "layer": "hint", "start": "1/2", "duration": "1/2" }]));
    assert_eq!(f.span("hint"), (t(1, 2), Time::int(1)));
    f.edit(later.clone());
    assert_eq!(f.span("hint"), (t(1, 2), Time::int(2)));
    // Off it the length stays, and to the end of the film it hangs on nothing.
    let ends = |f: &mut Film| f.state().layers.iter().find(|l| l.id() == "hint").and_then(Layer::staging).unwrap().end_on.is_some();
    f.edit(json!([{ "op": "set_layer", "layer": "hint", "end_on": null }]));
    f.edit(back.clone());
    assert_eq!((f.span("hint"), ends(&mut f)), ((t(1, 2), Time::int(2)), false));
    f.edit(json!([{ "op": "set_layer", "layer": "hint", "end": { "moment": "boom" } }]));
    assert!(ends(&mut f));
    f.edit(json!([{ "op": "set_layer", "layer": "hint", "duration": null }]));
    assert!(!ends(&mut f));
    // Without the moment it stays.
    f.edit(json!([{ "op": "set_layer", "layer": "hint", "end": { "moment": "boom" } }, { "op": "remove_moment", "id": "boom" }]));
    assert!(!ends(&mut f));
    assert_eq!(f.span("hint"), (t(1, 2), t(WORD.0, WORD.1)));
    f.replays();
}

#[test]
fn an_end_before_its_start_keeps_the_length_and_comes_back() {
    let mut f = leaves("end-early");
    f.edit(json!([{ "op": "set_layer", "layer": "hint", "start": 2 }]));
    let was = f.span("hint");
    // The word goes to 1.28 s: nobody asked for that end.
    let notes = f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 0 }]));
    assert!(notes.iter().any(|n| n.contains("\"hint\"") && n.contains("32/25 s") && n.contains("7/25 s long, as it was")), "{notes:?}");
    assert_eq!(f.span("hint"), was);
    assert!(!f.edit(json!([{ "op": "set_master_gain", "gain_db": -1 }])).iter().any(|n| n.contains("hint")), "said once");
    f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 2 }]));
    assert_eq!(f.span("hint"), (Time::int(2), t(82, 25)), "and it ends on the word again");
    // Asked for it is refused, whichever is put past the other.
    f.refused(json!([{ "op": "set_layer", "layer": "hint", "start": 4 }]), "begins at 4 s and would end at 82/25 s");
    f.refused(json!([{ "op": "set_layer", "layer": "hint", "end": { "moment": "boom", "offset": -2 } }]), "an end comes after the start");
    f.refused(json!([{ "op": "add_vector", "path": "M0 0H4V4H0Z", "start": 5, "end": { "moment": "boom" } }]), "an end comes after the start");
    // What counts is how it is when the edit is done.
    f.edit(json!([{ "op": "set_layer", "layer": "hint", "start": 4 }, { "op": "move_clip", "id": "voice", "start": 3 }]));
    assert_eq!(f.span("hint"), (Time::int(4), t(107, 25)));
    f.replays();
}

#[test]
fn an_end_goes_with_its_group_as_a_start_does() {
    let mut f = leaves("end-group");
    f.edit(json!([{ "op": "set_layer", "layer": "hint", "group": "card" }]));
    // Trimmed with the group it stays where it was trimmed to.
    f.edit(json!([{ "op": "trim_group", "group": "card", "edge": "end", "to": 2 }]));
    assert_eq!(f.span("hint"), (Time::int(1), Time::int(2)));
    f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 2 }]));
    assert_eq!(f.span("hint"), (Time::int(1), Time::int(3)));
    f.edit(json!([{ "op": "trim_group", "group": "card", "edge": "start", "to": "3/2" }]));
    assert_eq!(f.span("hint"), (t(3, 2), Time::int(3)));
    // Moved without the voice, its end stays on the word, and that is told.
    let notes = f.edit(json!([{ "op": "move_group", "group": "card", "by": "1/2" }]));
    assert!(notes.iter().any(|n| n.contains("stay on it")), "{notes:?}");
    assert_eq!(f.span("hint"), (Time::int(2), Time::int(3)));
    // A moment that follows nothing goes along.
    f.edit(json!([{ "op": "set_moment", "id": "mark", "at": 3 }, { "op": "set_layer", "layer": "hint", "end": { "moment": "mark" } }]));
    f.edit(json!([{ "op": "move_group", "group": "card", "by": 1 }]));
    assert_eq!((f.span("hint"), f.moment("mark").at), ((Time::int(3), Time::int(4)), Time::int(4)));
    // Time taken out before and within it.
    f.edit(json!([{ "op": "take_out", "stretches": [["1/2", 1], ["7/2", "15/4"]], "clips": ["shot"] }]));
    assert_eq!((f.span("hint"), f.moment("mark").at), ((t(5, 2), t(13, 4)), t(13, 4)));
    f.edit(json!([{ "op": "set_layer", "layer": "hint", "locked": true }]));
    f.refused(json!([{ "op": "set_moment", "id": "mark", "at": 5 }]), "locked");
    f.replays();
}

#[test]
fn an_end_is_a_moment_and_says_how_long_alone() {
    let read = |op: Value| serde_json::from_value::<Request>(json!({ "tool": "edit_apply", "args": { "project": P, "expected_revision": 0, "ops": [op] } })).unwrap_err().to_string();
    assert!(read(json!({ "op": "set_layer", "layer": "a", "end": 3 })).contains("give duration"));
    assert!(read(json!({ "op": "set_layer", "layer": "a", "end": { "moment": "m" }, "duration": 2 })).contains("leave out duration"));
    assert!(read(json!({ "op": "set_sound", "id": "a", "sound": "impact", "end": { "moment": "m" } })).contains("end"));
}

#[test]
fn an_end_in_a_batch_is_where_the_batch_has_put_it() {
    let mut f = leaves("end-batch");
    // A key on the word, once that has made the layer longer; and none past its end.
    f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 2 }, { "op": "set_keyframe", "layer": "hint", "property": "opacity", "at": { "moment": "boom" }, "value": 1 }]));
    assert_eq!(f.layer("hint").1, [t(82, 25)]);
    f.refused(json!([{ "op": "set_keyframe", "layer": "hint", "property": "opacity", "at": 3, "value": 0 }]), "is not on layer");
    f.refused(json!([{ "op": "move_clip", "id": "voice", "start": 1 }, { "op": "set_keyframe", "layer": "hint", "property": "opacity", "at": "3/2", "value": 0 }]), "is not on layer");
    f.edit(json!([{ "op": "set_keyframe", "layer": "hint", "property": "opacity", "at": 1, "value": 0 }]));
    f.refused(json!([{ "op": "move_keyframe", "layer": "hint", "property": "opacity", "from": 1, "to": 3 }]), "is not on layer");
    // Taken off, or left without its moment, it stays as long as it was, and goes where its start goes.
    f.edit(json!([{ "op": "set_moment", "id": "from", "at": "1/2" }, { "op": "set_layer", "layer": "hint", "start": { "moment": "from" } }]));
    for off in [json!({ "op": "set_layer", "layer": "hint", "end_on": null }), json!({ "op": "remove_moment", "id": "boom" })] {
        f.edit(json!([{ "op": "set_moment", "id": "from", "at": "3/2" }, { "op": "move_clip", "id": "voice", "start": 3 }, off]));
        assert_eq!(f.span("hint"), (t(3, 2), t(107, 25)));
        f.replays();
        f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
        assert_eq!(f.span("hint"), (t(1, 2), t(82, 25)));
    }
    // Let go of at both ends it stays whole.
    f.edit(json!([{ "op": "set_moment", "id": "from", "at": "3/2" }, { "op": "set_layer", "layer": "hint", "start_on": null, "end_on": null }]));
    assert_eq!(f.span("hint"), (t(1, 2), t(82, 25)));
}

/// A line from the word "big" to the word "explosion".
fn between(name: &str) -> Film {
    let mut f = leaves(name);
    f.edit(json!([{ "op": "set_moment", "id": "big", "word": "big", "clip": "voice" }, { "op": "set_layer", "layer": "hint", "start": { "moment": "big" }, "group": "g" }]));
    assert_eq!(f.span("hint"), (t(37, 25), t(WORD.0, WORD.1)));
    f
}

#[test]
fn a_layer_that_lets_go_of_its_end_stays_as_long_as_it_was_in_any_order() {
    let mut f = between("end-loose");
    f.edit(json!([{ "op": "trim_clip", "id": "shot", "edge": "end", "to": "6/5" }, { "op": "group_range", "group": "g", "clips": ["shot"] }]));
    let (hash, long, start) = (f.hash(), t(4, 5), t(37, 25));
    let voice = |at: &str| json!({ "op": "move_clip", "id": "voice", "start": at });
    let gone = |id: &str| json!({ "op": "remove_moment", "id": id });
    let set = |what: &str, v: Value| json!({ "op": "set_layer", "layer": "hint", what: v });
    let by = json!({ "op": "move_group", "group": "g", "by": 1 });
    let push = json!({ "op": "set_speed", "clip": "shot", "speed": "1/2", "push": true });
    let mut ends = |ops: Vec<Value>, from: Time, long: Time| {
        f.edit(json!(ops));
        assert_eq!(f.span("hint"), (from, from.plus(long).unwrap()), "{ops:?}");
        f.replays();
        f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
        assert_eq!(f.hash(), hash, "{ops:?}");
    };
    let later = |by: Time| start.plus(by).unwrap();
    for e in [gone("boom"), set("end_on", json!(null))] {
        for s in [gone("big"), set("start_on", json!(null))] {
            for at in ["3/2", "0", "4"] {
                // Let go of at both ends it stays where it was.
                ends(vec![voice(at), e.clone(), s.clone()], start, long);
                ends(vec![voice(at), s.clone(), e.clone()], start, long);
                ends(vec![e.clone(), voice(at), s.clone()], start, long);
            }
            ends(vec![by.clone(), e.clone(), s.clone()], later(Time::int(1)), long);
            ends(vec![by.clone(), s.clone(), e.clone()], later(Time::int(1)), long);
        }
        // With its start on the word it goes with the word, past where it ended too.
        for (at, moved) in [("3/2", t(1, 2)), ("4", Time::int(3))] {
            ends(vec![voice(at), e.clone()], later(moved), long);
            ends(vec![e.clone(), voice(at)], later(moved), long);
        }
        ends(vec![voice("3/2"), e.clone(), voice("1")], start, long);
        // What moves the others beside it doesn't take it off the word.
        for op in [&by, &push] {
            ends(vec![op.clone(), e.clone()], start, long);
            ends(vec![e.clone(), op.clone()], start, long);
        }
        ends(vec![by.clone(), voice("3/2"), e.clone()], later(t(1, 2)), long);
        // By hand it goes whole, and has the length it is given.
        ends(vec![voice("3/2"), e.clone(), set("start", json!(3))], Time::int(3), long);
        ends(vec![e.clone(), set("start", json!(1)), voice("3/2")], t(3, 2), long);
        ends(vec![voice("4"), set("start", json!(4)), e.clone()], Time::int(4), t(32, 25));
        ends(vec![voice("3/2"), set("duration", json!(2)), e.clone()], later(t(1, 2)), Time::int(2));
        ends(vec![voice("3/2"), e.clone(), set("duration", json!(2))], later(t(1, 2)), Time::int(2));
        // Trimmed, it is as long as that made it.
        ends(vec![json!({ "op": "trim_group", "group": "g", "edge": "end", "to": 2 }), e.clone()], start, t(13, 25));
        // A start by hand while the end still hangs leaves the end on the word, as in an edit of its own.
        ends(vec![voice("3/2"), set("start", json!(1)), e.clone()], Time::int(1), t(89, 50));
        ends(vec![set("start", json!(5)), set("start", json!(1)), e.clone()], Time::int(1), t(32, 25));
        ends(vec![by.clone(), set("start", json!(1)), e.clone()], Time::int(1), t(32, 25));
        ends(vec![voice("3/2"), set("start", json!({ "moment": "big" })), e.clone()], later(t(1, 2)), long);
        ends(vec![voice("7/4"), set("start", json!({ "moment": "big", "offset": "1/5" })), e.clone()], later(t(19, 20)), t(3, 5));
        ends(vec![voice("3/2"), set("duration", json!(2)), set("start", json!(1)), e.clone()], Time::int(1), t(149, 50));
        ends(vec![voice("3/2"), set("end", json!({ "moment": "boom", "offset": 1 })), set("start", json!(1)), e.clone()], Time::int(1), t(139, 50));
        // Another of that name has nothing of it.
        let new = json!({ "op": "add_vector", "id": "hint", "path": "M0 0H4V4H0Z", "start": { "moment": "big" }, "duration": 1 });
        ends(vec![e.clone(), json!({ "op": "remove_layer", "id": "hint" }), new, voice("3/2")], later(t(1, 2)), Time::int(1));
        // A key is judged by the length it has.
        let key = |at: &str| json!({ "op": "set_keyframe", "layer": "hint", "property": "opacity", "at": at, "value": 1 });
        ends(vec![voice("4"), e.clone(), key("4/5")], later(Time::int(3)), long);
    }
}

#[test]
fn an_end_let_go_of_in_the_edit_that_moves_the_word_is_told() {
    let mut f = leaves("end-told");
    let voice = |at: i64| json!({ "op": "move_clip", "id": "voice", "start": at });
    let set = |what: &str, v: Value| json!({ "op": "set_layer", "layer": "hint", what: v });
    let gone = json!({ "op": "remove_moment", "id": "boom" });
    let mut told = |ops: Value| {
        let notes = f.edit(ops);
        f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
        notes.into_iter().find(|n| n.contains("let go of the moment"))
    };
    let off = set("end_on", json!(null));
    for ops in [json!([voice(2), off]), json!([off, voice(2)]), json!([voice(2), gone]), json!([gone, voice(2)])] {
        let note = told(ops).unwrap();
        assert!(note.contains("\"hint\"") && note.contains("ends at 57/25 s") && note.contains("To end it at 82/25 s") && note.ends_with("duration 57/25"), "{note}");
    }
    // Where the word is before the layer there is no such length.
    assert!(told(json!([set("start", json!(2)), voice(0), off])).is_some_and(|n| !n.contains("duration")));
    // Nothing is said where nothing moved, or where it was asked to end.
    for ops in [json!([off]), json!([gone]), json!([voice(2)]), json!([voice(2), off, set("duration", json!(1))]), json!([voice(2), voice(1), off]), json!([voice(2), { "op": "remove_layer", "id": "hint" }])] {
        assert_eq!(told(ops.clone()), None, "{ops}");
    }
}

#[test]
fn both_ends_on_one_moment_come_off_it_in_any_order() {
    let mut f = leaves("end-one");
    f.edit(json!([{ "op": "set_layer", "layer": "hint", "start": { "moment": "boom", "offset": -1 }, "end": { "moment": "boom", "offset": "1/2" } }]));
    let was = f.span("hint");
    let (voice, gone) = (json!({ "op": "move_clip", "id": "voice", "start": 2 }), json!({ "op": "remove_moment", "id": "boom" }));
    let off = |what: &str| json!({ "op": "set_layer", "layer": "hint", what: null });
    f.edit(json!([voice, off("end_on")]));
    assert_eq!(f.span("hint"), (was.0.plus(Time::int(1)).unwrap(), was.1.plus(Time::int(1)).unwrap()), "with its start");
    f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
    for ops in [json!([voice, gone]), json!([voice, off("end_on"), gone]), json!([voice, off("start_on"), gone]), json!([voice, off("end_on"), off("start_on")])] {
        f.edit(ops);
        assert_eq!(f.span("hint"), was);
        f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
    }
}

#[test]
fn a_free_moment_that_goes_with_its_group_takes_the_layer_whole() {
    let mut f = leaves("end-free");
    f.edit(json!([{ "op": "set_moment", "id": "from", "at": 1 }, { "op": "set_layer", "layer": "hint", "start": { "moment": "from" }, "group": "g" }]));
    let (by, off) = (json!({ "op": "move_group", "group": "g", "by": 1 }), json!({ "op": "set_layer", "layer": "hint", "end_on": null }));
    for ops in [json!([by, off]), json!([off, by])] {
        f.edit(ops);
        assert_eq!(f.span("hint"), (Time::int(2), t(82, 25)));
        f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
    }
}

/// A line that starts later than it is to end.
fn late() -> Value {
    json!({ "op": "add_vector", "id": "late", "path": "M0 0H4V4H0Z", "start": 5, "end": { "moment": "boom" } })
}

#[test]
fn a_layer_that_never_could_end_does_not_stay_to_the_end_of_the_film() {
    let mut f = leaves("end-never");
    f.refused(json!([late(), { "op": "remove_moment", "id": "boom" }]), "an end comes after the start");
    f.refused(json!([late(), { "op": "set_layer", "layer": "late", "end_on": null }]), "an end comes after the start");
    // Given a length afterwards it is right.
    f.edit(json!([late(), { "op": "remove_moment", "id": "boom" }, { "op": "set_layer", "layer": "late", "duration": 2 }]));
    assert_eq!(f.span("late"), (Time::int(5), Time::int(7)));
    f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
    // Given a start before it, it has an end, also once that is let go of.
    f.edit(json!([late(), { "op": "set_layer", "layer": "late", "start": 1 }, { "op": "set_layer", "layer": "late", "end_on": null }]));
    assert_eq!(f.span("late"), (Time::int(1), t(WORD.0, WORD.1)));
    // Asked for by hand again it is refused, also in the place of one that had come there by itself.
    f.edit(json!([{ "op": "set_layer", "layer": "hint", "start": 2 }]));
    f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 0 }]));
    let was = f.span("hint");
    f.refused(json!([{ "op": "remove_layer", "id": "hint" }, { "op": "add_vector", "id": "hint", "path": "M0 0H4V4H0Z", "start": 2, "end": { "moment": "boom" } }]), "an end comes after the start");
    // So it is once it has had another length.
    let end = json!({ "op": "set_layer", "layer": "hint", "end": { "moment": "boom" } });
    f.refused(json!([{ "op": "set_layer", "layer": "hint", "end_on": null, "duration": 5 }, end]), "an end comes after the start");
    f.refused(json!([{ "op": "remove_layer", "id": "hint" }, { "op": "add_vector", "id": "hint", "path": "M0 0H4V4H0Z", "start": 2, "duration": 3 }, end]), "an end comes after the start");
    // One with a length keeps it.
    f.edit(json!([{ "op": "move_clip", "id": "voice", "start": "1/10" }, { "op": "remove_moment", "id": "boom" }]));
    assert_eq!(f.span("hint"), was);
    f.replays();
}

#[test]
fn a_moment_that_goes_in_a_batch_judges_nothing_of_the_others() {
    let mut f = leaves("other");
    let slower = f.take("slower.wav", SLOWER, true);
    f.edit(json!([{ "op": "set_moment", "id": "other", "at": 6 }, { "op": "set_layer", "layer": "title", "locked": true }]));
    let gone = json!({ "op": "remove_moment", "id": "other" });
    let voice = |at: i64| json!({ "op": "move_clip", "id": "voice", "start": at });
    let back = |f: &mut Film| f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
    // A lock that opens and an end that is right only once the batch is done.
    f.edit(json!([{ "op": "set_layer", "layer": "hint", "start": 4 }, gone, voice(3), { "op": "set_layer", "layer": "title", "locked": false }]));
    assert_eq!((f.span("hint"), f.layer("title").0), ((Time::int(4), t(107, 25)), t(107, 25)));
    back(&mut f);
    f.edit(json!([{ "op": "set_layer", "layer": "title", "locked": false }]));
    // The word is found in the take that comes after.
    let new = json!({ "op": "add_clip", "id": "take", "media": slower, "stream": "audio", "track": 0, "start": 1, "duration": "19/5" });
    f.edit(json!([{ "op": "remove_clip", "id": "voice" }, gone, new]));
    f.lands(t(LATER.0, LATER.1));
    back(&mut f);
    // And a clip that is gone is told.
    let notes = f.edit(json!([{ "op": "remove_clip", "id": "voice" }, gone]));
    assert!(notes.iter().any(|n| n.contains("\"boom\" is lost")), "{notes:?}");
    back(&mut f);
    // A key is still named by where it was.
    f.edit(json!([voice(2), gone, { "op": "set_keyframe", "clip": "shot", "property": "position", "at": "57/25", "value": { "x": 9, "y": 0 } }]));
    assert_eq!(f.keys("shot", Animated::Position), [t(82, 25), t(83, 25), t(84, 25), t(85, 25)]);
    f.replays();
}

#[test]
fn an_end_of_a_graph_that_came_before_its_start_lets_the_graph_be_changed() {
    let mut f = Film::explosion("end-graph");
    f.edit(json!([{ "op": "set_plot", "group": "g", "y": "sin(x)", "start": "3/2", "duration": 3 }]));
    f.edit(json!([{ "op": "set_layer", "layer": "g-formula", "end": { "moment": "boom" } }]));
    let was = f.span("g-formula");
    assert_eq!(was.1, t(WORD.0, WORD.1));
    f.edit(json!([{ "op": "set_plot", "group": "g", "color": "#00ff00" }]));
    assert_eq!(f.span("g-formula"), was);
    // Also where the graph is changed in the edit that moves the word.
    for ops in [json!([{ "op": "move_clip", "id": "voice", "start": 0 }]), json!([{ "op": "move_clip", "id": "voice", "start": 0 }, { "op": "set_plot", "group": "g", "color": "#0000ff" }]), json!([{ "op": "set_plot", "group": "g", "color": "#0000ff" }, { "op": "move_clip", "id": "voice", "start": 0 }])] {
        f.edit(ops);
        assert_eq!(f.span("g-formula"), was, "as long as it was");
        f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
    }
    f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 0 }]));
    f.edit(json!([{ "op": "set_plot", "group": "g", "color": "#ff0000" }]));
    assert_eq!(f.span("g-formula"), was, "and still");
    f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 2 }]));
    assert_eq!(f.span("g-formula"), (was.0, t(82, 25)));
    f.replays();
    // Its start on a moment too, that goes past the end; and another start by hand.
    f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 1 }, { "op": "set_moment", "id": "from", "at": "3/2" }, { "op": "set_layer", "layer": "g-formula", "start": { "moment": "from" } }]));
    let (color, past) = (json!({ "op": "set_plot", "group": "g", "color": "#0000ff" }), json!({ "op": "set_moment", "id": "from", "at": 3 }));
    for ops in [json!([color, past]), json!([past, color])] {
        let notes = f.edit(ops);
        assert_eq!(f.span("g-formula"), (Time::int(3), t(189, 50)));
        assert!(notes.iter().any(|n| n.contains("as it was")), "{notes:?}");
        f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
    }
    f.edit(json!([{ "op": "set_plot", "group": "g", "start": 1 }, { "op": "move_clip", "id": "voice", "start": 2 }, { "op": "remove_moment", "id": "boom" }]));
    assert_eq!(f.span("g-formula"), (Time::int(1), t(WORD.0, WORD.1)));
}

#[test]
fn an_end_is_the_same_redone_restored_and_on_a_branch() {
    let mut f = leaves("end-history");
    let (first, hash) = (f.head, f.hash());
    f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 2 }]));
    let moved = f.hash();
    f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
    assert_eq!(f.hash(), hash);
    f.head = f.ws.edit_redo(P, f.head).unwrap().revision;
    assert_eq!((f.hash(), f.span("hint").1), (moved, t(82, 25)));
    f.head = f.ws.edit_restore(P, f.head, first, None).unwrap().revision;
    assert_eq!((f.hash(), f.span("hint").1), (hash, t(WORD.0, WORD.1)));
    f.edit(json!([{ "op": "move_clip", "id": "voice", "start": 3 }]));
    assert_eq!(f.span("hint").1, t(107, 25));
    f.replays();
}

#[test]
fn a_moment_moved_and_removed_in_one_edit_leaves_all_of_it_where_it_was() {
    let mut f = Film::explosion("move-remove");
    f.edit(json!([{ "op": "set_sound", "id": "hit", "sound": "impact", "track": 2, "start": { "moment": "boom" } }]));
    let sound = |f: &mut Film| {
        let c = f.state().timeline.unwrap().clips.into_iter().find(|c| c.id == "hit").unwrap();
        (c.start, c.sound.unwrap().start_on.is_some())
    };
    let both = json!([{ "op": "move_clip", "id": "voice", "start": 2 }, { "op": "remove_moment", "id": "boom" }]);
    let (hash, there) = (f.hash(), (f.layer("title"), f.keys("shot", Animated::Position), f.keys("music", Animated::Gain)));
    f.edit(both.clone());
    assert_eq!(sound(&mut f), (t(WORD.0, WORD.1), false));
    assert_eq!((f.layer("title"), f.keys("shot", Animated::Position), f.keys("music", Animated::Gain)), there);
    f.replays();
    f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
    assert_eq!((f.hash(), sound(&mut f)), (hash, (t(WORD.0, WORD.1), true)));
    // A locked layer does not let go of it, moved or not.
    f.edit(json!([{ "op": "set_layer", "layer": "title", "locked": true }]));
    f.refused(both, "locked");
    f.refused(json!([{ "op": "remove_moment", "id": "boom" }]), "locked");
}
