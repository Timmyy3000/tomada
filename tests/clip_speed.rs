//! `set_speed`: a frame that is held, with the sound of the clip going on or
//! waiting. Needs ffmpeg and a graphics adapter.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};
use tomada::{CacheConfig, Request, Time, Workspace};

const P: &str = "film.toma";
const W: usize = 160;
const H: usize = 90;

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ffmpeg(root: &Path, args: &[&str]) -> Vec<u8> {
    let done = Command::new("ffmpeg").current_dir(root).args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).output().expect("run ffmpeg");
    assert!(done.status.success(), "{args:?}: {}", String::from_utf8_lossy(&done.stderr));
    done.stdout
}

struct Studio {
    ws: Workspace,
    root: Root,
    head: i64,
    media: String,
}

impl Studio {
    /// A clip `a` of four seconds with its sound, from a file of six seconds in which frame `n` is
    /// `2 n` bright and the sound rises all the way.
    fn new(name: &str) -> Studio {
        let dir = std::env::temp_dir().join(format!("tomada-speed-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = Root(dir.canonicalize().unwrap());
        // MOV, whose clock tells 30 frames a second exactly.
        ffmpeg(&root.0, &["-f", "lavfi", "-i", "color=black:s=160x90:r=30:d=6,format=gbrp,geq=r='mod(N,120)*2':g='N':b=0", "-f", "lavfi", "-i", "aevalsrc='t/8':s=48000:d=6", "-c:v", "ffv1", "-pix_fmt", "bgr0", "-c:a", "pcm_f32le", "count.mov"]);
        let mut ws = Workspace::with_cache(&root.0, CacheConfig { dir: Some(root.0.join("cache")), ..Default::default() }).unwrap();
        ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), Some(48000)).unwrap();
        let media = ws.media_import(P, "count.mov").unwrap().hash;
        let mut s = Studio { ws, root, head: 0, media };
        let media = s.media.clone();
        s.edit(json!([{ "op": "add_clip", "id": "a", "media": media, "stream": "video", "track": 0, "start": 0, "duration": 4, "sound": 0 }]));
        s
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        let request: Request = serde_json::from_value(json!({ "tool": tool, "args": args })).expect("a call a client may send");
        self.ws.execute(request)
    }

    fn try_edit(&mut self, ops: Value) -> tomada::Result<Value> {
        self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops }))
    }

    fn edit(&mut self, ops: Value) -> Value {
        let done = self.try_edit(ops.clone()).unwrap_or_else(|e| panic!("{ops}: {e}"));
        self.head = done["revision"].as_i64().unwrap();
        done
    }

    fn refused(&mut self, op: Value, needle: &str) {
        let e = self.try_edit(json!([op])).expect_err("refused");
        assert!(e.message.contains(needle), "{op}: {}", e.message);
    }

    fn undo(&mut self) {
        self.head = self.call("edit_undo", json!({ "expected_revision": self.head })).unwrap()["revision"].as_i64().unwrap();
    }

    /// Which source frame an output frame shows, with the cache and without. `None`: black.
    fn shows(&mut self, k: i64) -> Option<u8> {
        let (_, clean) = self.ws.render_frame_pixels_clean(P, None, k).unwrap();
        assert!(self.ws.render_frame_pixels(P, None, k).unwrap().1 == clean, "frame {k} from the cache");
        let at = (H / 2 * W + W / 2) * 3;
        assert!(clean[at + 1] == 0 || clean[at] == (clean[at + 1] % 120) * 2, "frame {k}: {:?}", &clean[at..at + 3]);
        (clean[at + 1] > 0).then_some(clean[at + 1])
    }

    /// The source time of the sound at a time of the timeline, and `None` where there is silence.
    fn hears(&mut self, at: f64) -> Option<f64> {
        let first = (at * 48000.0).round() as i64;
        let pcm = self.ws.render_pcm_window(P, self.head, first, 1, None, None, false).unwrap().pcm;
        // The left one of the pair of floats, out of their base64.
        let six = |c: u8| b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/".iter().position(|b| *b == c).unwrap() as u64;
        let bits = pcm.bytes().take(8).fold(0, |all, c| all << 6 | six(c));
        let v = f64::from(f32::from_le_bytes(bits.to_be_bytes()[2..6].try_into().unwrap())) * 8.0;
        (v > 1e-6).then_some(v)
    }

    /// Id, start, duration and link of every clip, by track and time.
    fn clips(&mut self) -> Vec<Value> {
        let state = self.call("project_status", json!({ "detail": "full" })).unwrap()["state"].clone();
        state["timeline"]["clips"].as_array().unwrap().clone()
    }

    fn hash(&mut self) -> String {
        self.ws.project_status(P, None).unwrap().state_hash
    }
}

fn close(got: Option<f64>, want: f64) {
    assert!(got.is_some_and(|g| (g - want).abs() < 1e-3), "{got:?}, not {want}");
}

fn freeze(at: Value, duration: Value) -> Value {
    json!({ "op": "set_speed", "clip": "a", "speed": 0, "at": at, "duration": duration })
}

#[test]
fn a_frame_is_held_while_the_sound_goes_on() {
    let mut s = Studio::new("on");
    let before = s.hash();
    let whole: Vec<_> = [0.5, 1.5, 2.5, 3.5].map(|t| s.hears(t)).into();
    s.edit(json!([freeze(json!(1), json!(2))]));
    // The picture is back where it would have been, and nothing has moved.
    assert_eq!([29, 30, 31, 60, 89, 90, 91, 119].map(|k| s.shows(k)), [29, 30, 30, 30, 30, 90, 91, 119].map(Some));
    assert_eq!([0.5, 1.5, 2.5, 3.5].map(|t| s.hears(t)).to_vec(), whole, "the very samples");
    let clips = s.clips();
    let of = |id: &str| clips.iter().find(|c| c["id"] == id).unwrap_or_else(|| panic!("{id} in {clips:?}")).clone();
    assert_eq!((&of("a-hold")["speed"], &of("a-hold")["source_in"], &of("a-hold")["duration"]), (&json!("0"), &json!("1"), &json!("2")));
    // Each part goes with its own sound.
    for (picture, sound) in [("a", "a-sound"), ("a-hold", "a-sound-during"), ("a-after", "a-sound-after")] {
        assert_eq!(of(picture)["link"], of(sound)["link"], "{picture}");
        assert_eq!((&of(picture)["start"], &of(picture)["duration"]), (&of(sound)["start"], &of(sound)["duration"]), "{picture}");
    }
    // One step, taken back by one.
    s.undo();
    assert_eq!(s.hash(), before);
    s.head = s.call("edit_redo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
    assert_eq!(s.clips(), clips);
    s.ws.project_replay(P).unwrap();
}

#[test]
fn a_frame_is_held_while_the_sound_waits() {
    let mut s = Studio::new("pause");
    let mut op = freeze(json!("3/2"), json!(1));
    op["sound"] = json!("pause");
    s.edit(json!([op]));
    assert_eq!([44, 45, 60, 74, 75, 76, 149].map(|k| s.shows(k)), [44, 45, 45, 45, 45, 46, 119].map(Some));
    close(s.hears(1.4), 1.4);
    assert_eq!((s.hears(1.6), s.hears(2.4)), (None, None));
    close(s.hears(2.6), 1.6);
    // An export has it so, and the live preview.
    let range = s.ws.render_range(P, "r.mkv", None, None, None, false, true).unwrap();
    let clean = s.ws.render_range_clean(P, "c.mkv", None, None, None, false, true).unwrap();
    assert_eq!((range.frame_hashes.as_ref().map(Vec::len), &range.frame_hashes), (Some(150), &clean.frame_hashes));
    let film = ffmpeg(&s.root.0, &["-i", "c.mkv", "-map", "0:v:0", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
    let shown = |k: usize| film[(k * W * H + H / 2 * W + W / 2) * 3 + 1];
    assert_eq!([44, 45, 60, 75, 76].map(shown), [44, 45, 45, 45, 46]);
    let film = s.ws.live_film(P, None).unwrap();
    for (k, want) in [(60, 45), (76, 46)] {
        let live = s.ws.live_frame(&film, k, (W as u32, H as u32)).unwrap();
        assert!(live[(H / 2 * W + W / 2) * 4 + 1].abs_diff(want) <= 1, "frame {k} live");
    }
    s.ws.live_rest();
}

#[test]
fn the_ends_of_a_clip_are_held_too() {
    let mut s = Studio::new("ends");
    // Past the end, over sound that goes on as far as the file: two seconds.
    s.edit(json!([freeze(json!(4), json!(3))]));
    assert_eq!([119, 120, 209].map(|k| s.shows(k)), [Some(119); 3]);
    close(s.hears(5.9), 5.9);
    assert_eq!(s.hears(6.1), None);
    s.undo();
    // Before the start, everything after it moves.
    let mut op = freeze(json!(0), json!(1));
    op["sound"] = json!("pause");
    s.edit(json!([{ "op": "trim_clip", "id": "a", "edge": "start", "to": "1/3" }, { "op": "move_clip", "id": "a", "start": 0 }, op]));
    assert_eq!([0, 29, 30, 31].map(|k| s.shows(k)), [10, 10, 10, 11].map(Some));
    assert_eq!(s.hears(0.5), None);
    close(s.hears(1.5), 0.5 + 1.0 / 3.0);
    // Longer than what is left of the clip.
    s.undo();
    s.edit(json!([freeze(json!(3), json!(2))]));
    assert_eq!([89, 90, 149].map(|k| s.shows(k)), [89, 90, 90].map(Some));
    close(s.hears(3.9), 3.9);
}

#[test]
fn later_clips_are_in_the_way_or_move_along() {
    let mut s = Studio::new("push");
    let media = s.media.clone();
    s.edit(json!([{ "op": "add_clip", "id": "b", "media": media, "stream": "video", "track": 0, "start": 4, "source_in": 1, "duration": 2, "sound": 0 },
        { "op": "add_clip", "id": "c", "media": media, "stream": "video", "track": 0, "start": 6, "duration": 1 },
        { "op": "add_clip", "id": "over", "media": media, "stream": "video", "track": 3, "start": 5, "duration": 1 },
        { "op": "add_transition", "id": "t", "transition": "dissolve", "from": "b", "to": "c", "before": "1/6", "after": "1/6" },
        { "op": "add_cue", "id": "cue", "start": 5, "end": 6, "text": "later" }]));
    let before = s.hash();
    let mut op = freeze(json!(2), json!("1/2"));
    op["sound"] = json!("pause");
    s.refused(op.clone(), "1/2 s more room before clip \"b\" at 4 s. Give push true");
    op["push"] = json!(true);
    let done = s.edit(json!([op]));
    let starts: Vec<(Value, Value)> = s.clips().iter().filter(|c| c["stream"] == "video").map(|c| (c["id"].clone(), c["start"].clone())).collect();
    let want = [("a", "0"), ("a-hold", "2"), ("a-after", "5/2"), ("b", "9/2"), ("c", "13/2"), ("over", "5")];
    assert_eq!(starts, want.map(|(id, at)| (json!(id), json!(at))).to_vec());
    let sound = s.clips().into_iter().find(|c| c["id"] == "b-sound").unwrap();
    assert_eq!(sound["start"], json!("9/2"), "what a later clip is linked with goes along");
    // Moved all at once, the cut is still one, and its dissolve stays.
    let state = s.call("project_status", json!({ "detail": "full" })).unwrap()["state"].clone();
    assert_eq!(state["timeline"]["transitions"].as_array().unwrap().len(), 1);
    assert!(done["notes"].as_array().unwrap().iter().any(|n| n.as_str().unwrap().contains("1 captions from 2 s on stay")), "{}", done["notes"]);
    s.undo();
    assert_eq!(s.hash(), before);
}

#[test]
fn what_moves_and_goes_by_the_time_stands_still() {
    let mut s = Studio::new("still");
    s.edit(json!([{ "op": "set_keyframes", "clip": "a", "property": "opacity", "keys": [{ "at": 0, "value": 0 }, { "at": 4, "value": 1 }] }, freeze(json!(2), json!(1))]));
    let pixel = |s: &mut Studio, k: i64| s.ws.render_frame_pixels_clean(P, None, k).unwrap().1[(H / 2 * W + W / 2) * 3];
    // Frame 60 at half its strength, all along; then the clip is where it would have been.
    let held = pixel(&mut s, 60);
    assert!(held.abs_diff(60) <= 1 && pixel(&mut s, 75) == held && pixel(&mut s, 89) == held, "{held}");
    assert!(pixel(&mut s, 90).abs_diff(135) <= 1, "{}", pixel(&mut s, 90));
    // The hold is as long as it is wanted, is cut and joined, and holds on.
    let at = s.hash();
    s.edit(json!([{ "op": "split_clip", "id": "a-hold", "at": "5/2", "new_id": "h2" }]));
    assert_eq!((pixel(&mut s, 70), pixel(&mut s, 80)), (held, held));
    s.edit(json!([{ "op": "join_clips", "id": "a-hold", "next": "h2" }]));
    let hold = |s: &mut Studio| s.clips().into_iter().find(|c| c["id"] == "a-hold").unwrap();
    assert_eq!((hold(&mut s)["duration"].clone(), hold(&mut s)["source_in"].clone()), (json!("1"), json!("2")));
    s.undo();
    s.undo();
    assert_eq!(s.hash(), at);
    s.edit(json!([{ "op": "trim_clip", "id": "a-hold", "edge": "start", "to": "9/4", "alone": true }]));
    assert_eq!((hold(&mut s)["source_in"].clone(), pixel(&mut s, 70)), (json!("2"), held));
}

#[test]
fn what_cannot_be_held_is_refused_with_what_to_do() {
    let mut s = Studio::new("refused");
    s.refused(json!({ "op": "set_speed", "clip": "a", "speed": 0 }), "\"speed\": 0, \"at\": 12, \"duration\": 2");
    s.refused(json!({ "op": "set_speed", "clip": "a", "speed": 0, "at": 1 }), "give at and duration");
    s.refused(json!({ "op": "set_speed", "clip": "a" }), "set_speed needs speed");
    s.refused(json!({ "op": "set_speed", "clip": "a", "speed": 2 }), "pitch \"follow\"");
    s.refused(json!({ "op": "set_speed", "clip": "a", "speed": 2, "pitch": "keep" }), "pitch \"follow\"");
    s.refused(json!({ "op": "set_speed", "clip": "a", "speed": 2, "duration": 1, "pitch": "follow" }), "not both");
    s.refused(json!({ "op": "set_speed", "clip": "a", "speed": -1, "pitch": "follow" }), "backwards");
    s.refused(json!({ "op": "set_speed", "clip": "a", "speed": 101, "pitch": "follow" }), "from 1/100 to 100");
    s.refused(json!({ "op": "set_speed", "clip": "a", "speed": 1, "pitch": "follow" }), "changes nothing");
    s.refused(json!({ "op": "set_speed", "clip": "a", "speed": 2, "at": 1, "pitch": "follow" }), "for a frame that is held");
    s.refused(json!({ "op": "set_speed", "clip": "a-sound", "speed": 0, "at": 1, "duration": 1 }), "name the video clip");
    s.refused(freeze(json!(5), json!(1)), "covers 0 .. 4 s");
    s.refused(freeze(json!(1), json!(0)), "greater than zero");
    s.edit(json!([freeze(json!(1), json!(1))]));
    s.refused(json!({ "op": "set_speed", "clip": "a-hold", "speed": 0, "at": 1, "duration": 1 }), "trim_clip");
    // A cut handed to another editor says that it is a freeze frame.
    let file = s.call("timeline_export", json!({ "output": "cut.otio" })).unwrap();
    let otio = std::fs::read_to_string(s.root.0.join("cut.otio")).unwrap();
    assert!(otio.contains("FreezeFrame.1") && file.to_string().contains("held"), "{file}");
}

fn at_speed(speed: Value) -> Value {
    json!({ "op": "set_speed", "clip": "a", "speed": speed, "pitch": "follow" })
}

#[test]
fn a_clip_goes_faster_and_slower_with_its_sound() {
    let mut s = Studio::new("fast");
    let before = s.hash();
    s.edit(json!([{ "op": "trim_clip", "id": "a", "edge": "start", "to": 1 }]));
    let trimmed = s.hash();
    // From 1 s on, at twice the speed: 3 s of the source in 3/2.
    s.edit(json!([at_speed(json!(2))]));
    let clips = s.clips();
    assert!(clips.iter().all(|c| (&c["start"], &c["source_in"], &c["duration"], &c["speed"]) == (&json!("1"), &json!("1"), &json!("3/2"), &json!("2"))), "{clips:?}");
    assert_eq!([29, 30, 31, 45, 74].map(|k| s.shows(k)), [None, Some(30), Some(32), Some(60), Some(118)]);
    for (at, want) in [(1.25, 1.5), (2.0, 3.0), (2.4, 3.8)] {
        close(s.hears(at), want);
    }
    assert!(s.ws.render_frame_pixels(P, None, 75).is_err(), "the film ends with it, at 5/2 s");
    // Half as fast, from there: each frame twice.
    s.edit(json!([at_speed(json!("1/2"))]));
    assert_eq!([30, 31, 32, 33, 209].map(|k| s.shows(k)), [30, 30, 31, 31, 119].map(Some));
    close(s.hears(3.0), 2.0);
    // As filmed again it is the clip it was.
    s.edit(json!([at_speed(json!(1))]));
    assert_eq!(s.hash(), trimmed);
    for _ in 0..4 {
        s.undo();
    }
    assert_eq!(s.hash(), before);
    s.ws.project_replay(P).unwrap();
}

#[test]
fn a_clip_lasts_exactly_as_long_as_it_is_to() {
    let mut s = Studio::new("exact");
    // Four seconds in 37 / 13: a speed of 52 / 37, which no table of filters has.
    s.edit(json!([{ "op": "set_speed", "clip": "a", "duration": "37/13", "pitch": "follow" }]));
    assert!(s.clips().iter().all(|c| (&c["duration"], &c["speed"]) == (&json!("37/13"), &json!("52/37"))));
    let speed = 52.0 / 37.0;
    for k in [1, 20, 44, 85] {
        assert_eq!(s.shows(k), Some((k as f64 * speed).floor() as u8), "frame {k}");
    }
    for at in [0.5, 1.7, 2.8] {
        close(s.hears(at), at * speed);
    }
    // Any window of it is that of the whole mix, bit for bit, and a mix without the cache.
    let whole: String = [0, 48_000].map(|first| s.ws.render_pcm_window(P, s.head, first, 48_000, None, None, true).unwrap().pcm).concat();
    for first in [0i64, 10_000, 15_900, 30_000] {
        // Three samples are 24 bytes, and 32 letters.
        let part = s.ws.render_pcm_window(P, s.head, first * 3, 3_000, None, None, false).unwrap().pcm;
        assert!(whole[first as usize * 32..][..32_000] == part[..], "from sample {}", first * 3);
    }
}

#[test]
fn cuts_trims_and_joins_of_a_fast_clip_lose_nothing() {
    let mut s = Studio::new("cuts");
    s.edit(json!([at_speed(json!("3/2"))]));
    let (whole, frames) = (s.hash(), [10, 40, 41, 70].map(|k| s.shows(k)));
    let sound = [0.3, 1.32, 1.34, 2.5].map(|t| s.hears(t));
    s.edit(json!([{ "op": "split_clip", "id": "a", "at": "4/3", "new_id": "b" }]));
    let of = |s: &mut Studio, id: &str| s.clips().into_iter().find(|c| c["id"] == id).unwrap();
    assert_eq!((of(&mut s, "b")["source_in"].clone(), of(&mut s, "b")["speed"].clone()), (json!("2"), json!("3/2")));
    assert_eq!([10, 40, 41, 70].map(|k| s.shows(k)), frames);
    assert_eq!([0.3, 1.32, 1.34, 2.5].map(|t| s.hears(t)), sound, "the very samples");
    s.edit(json!([{ "op": "join_clips", "id": "a", "next": "b" }]));
    assert_eq!(s.hash(), whole);
    // An edge that moves shows the source by the speed, up to the end of the file: 6 s, 4 s of the clip.
    s.edit(json!([{ "op": "trim_clip", "id": "a", "edge": "start", "to": "2/3" }]));
    assert_eq!((of(&mut s, "a")["source_in"].clone(), s.shows(20)), (json!("1"), Some(30)));
    s.edit(json!([{ "op": "trim_clip", "id": "a", "edge": "end", "to": 4 }]));
    close(s.hears(3.9), 5.85);
    s.refused(json!({ "op": "trim_clip", "id": "a", "edge": "end", "to": 5 }), "shorten the clip to at most 10/3 s");
    // Two parts are joined only at one speed.
    s.edit(json!([{ "op": "split_clip", "id": "a", "at": 2, "new_id": "c" }, { "op": "set_speed", "clip": "c", "speed": 3, "pitch": "follow" }]));
    s.refused(json!({ "op": "join_clips", "id": "a", "next": "c", "alone": true }), "different speeds");
    // A frame is held of a fast clip too.
    s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": 0, "at": 1, "duration": "1/2" }]));
    assert_eq!((s.shows(30), s.shows(40), s.shows(45)), (Some(45), Some(45), Some(67)));
}

#[test]
fn what_has_a_place_in_the_clip_keeps_it() {
    let mut s = Studio::new("places");
    s.edit(json!([{ "op": "set_keyframes", "clip": "a", "property": "opacity", "keys": [{ "at": 1, "value": 0 }, { "at": 3, "value": 1 }] },
        { "op": "set_gain", "clip": "a-sound", "id": "g", "start": 1, "end": 2, "gain_db": -6, "ramp": "1/4" }, { "op": "set_fade", "clip": "a-sound", "fade_out": 1 }]));
    let was = [0.5, 1.1, 1.5, 3.5].map(|t| s.hears(t).unwrap());
    let picture = |s: &mut Studio, k: i64| s.ws.render_frame_pixels_clean(P, None, k).unwrap().1[(H / 2 * W + W / 2) * 3];
    let half = picture(&mut s, 60);
    s.edit(json!([at_speed(json!(2))]));
    for (at, was) in [0.25, 0.55, 0.75, 1.75].into_iter().zip(was) {
        close(s.hears(at), was);
    }
    assert_eq!(picture(&mut s, 30), half, "the key's value on the same source frame");
    let clip = s.clips().into_iter().find(|c| c["id"] == "a-sound").unwrap();
    assert_eq!((&clip["fade_out"], &clip["gains"][0]["offset"], &clip["gains"][0]["ramp"]), (&json!("1/2"), &json!("1/2"), &json!("1/8")));
}

#[test]
fn a_change_of_length_needs_room_or_moves_what_follows() {
    let mut s = Studio::new("room");
    let media = s.media.clone();
    s.edit(json!([{ "op": "add_clip", "id": "b", "media": media, "stream": "video", "track": 0, "start": 4, "source_in": 1, "duration": 1, "sound": 0 },
        { "op": "add_transition", "id": "t", "transition": "dissolve", "from": "a", "to": "b", "before": "1/6", "after": "1/6" },
        { "op": "add_cue", "id": "cue", "start": 4, "end": 5, "text": "later" }]));
    let before = s.hash();
    let starts = |s: &mut Studio| s.clips().iter().map(|c| format!("{} {}", c["id"].as_str().unwrap(), c["start"].as_str().unwrap())).collect::<Vec<_>>();
    s.refused(at_speed(json!("1/2")), "needs 4 s more room before clip \"b\" at 4 s. Give push true");
    let mut op = at_speed(json!("1/2"));
    op["push"] = json!(true);
    let done = s.edit(json!([op]));
    assert_eq!(starts(&mut s), ["a 0", "b 8", "a-sound 0", "b-sound 8"]);
    assert!(done["notes"].to_string().contains("1 captions from 0 s on stay"), "{}", done["notes"]);
    let cuts = |s: &mut Studio| s.call("project_status", json!({ "detail": "full" })).unwrap()["state"]["timeline"]["transitions"].as_array().map_or(0, Vec::len);
    assert_eq!(cuts(&mut s), 1, "the cut is still one, with its dissolve");
    s.undo();
    assert_eq!(s.hash(), before);
    // Shorter, what follows stays, or closes up.
    let mut op = at_speed(json!(2));
    s.edit(json!([op.clone()]));
    assert_eq!(starts(&mut s), ["a 0", "b 4", "a-sound 0", "b-sound 4"]);
    s.undo();
    op["push"] = json!(true);
    s.edit(json!([op]));
    assert_eq!((starts(&mut s), cuts(&mut s)), (["a 0", "b 2", "a-sound 0", "b-sound 2"].map(String::from).to_vec(), 1));
}

#[test]
fn an_export_and_the_live_preview_have_the_speed() {
    let mut s = Studio::new("export");
    s.edit(json!([at_speed(json!("5/2"))]));
    assert!(s.ws.render_verify(P, Some(s.head), None, None).unwrap().identical);
    s.ws.render_range_clean(P, "c.mkv", None, None, None, false, true).unwrap();
    let film = ffmpeg(&s.root.0, &["-i", "c.mkv", "-map", "0:v:0", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
    let shown = |k: usize| film[(k * W * H + H / 2 * W + W / 2) * 3 + 1];
    assert_eq!((film.len() / (W * H * 3), [1, 2, 3, 47].map(shown)), (48, [2, 5, 7, 117]));
    let film = s.ws.live_film(P, None).unwrap();
    for (k, want) in [(2, 5), (30, 75)] {
        let live = s.ws.live_frame(&film, k, (W as u32, H as u32)).unwrap();
        assert!(live[(H / 2 * W + W / 2) * 4 + 1].abs_diff(want) <= 1, "frame {k} live");
    }
    s.ws.live_rest();
    s.call("timeline_export", json!({ "output": "cut.otio" })).unwrap();
    let otio = std::fs::read_to_string(s.root.0.join("cut.otio")).unwrap();
    assert!(otio.contains("LinearTimeWarp.1") && otio.contains("2.5"));
}
