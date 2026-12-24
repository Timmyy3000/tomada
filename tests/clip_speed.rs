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

    /// Samples of the mix, left and right.
    fn samples(&mut self, first: i64, count: i64) -> Vec<(f32, f32)> {
        let pcm = self.ws.render_pcm_window(P, self.head, first, count, None, None, false).unwrap().pcm;
        let six = |c: u8| b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/".iter().position(|b| *b == c).unwrap_or(0) as u32;
        let bytes: Vec<u8> = pcm.as_bytes().chunks(4).flat_map(|four| four.iter().fold(0, |all, c| all << 6 | six(*c)).to_be_bytes()[1..].to_vec()).collect();
        let float = |b: &[u8]| f32::from_le_bytes(b.try_into().unwrap());
        bytes.chunks_exact(8).map(|b| (float(&b[..4]), float(&b[4..]))).collect()
    }

    /// The source time of the sound at a time of the timeline, and `None` where there is silence.
    fn hears(&mut self, at: f64) -> Option<f64> {
        let first = (at * 48000.0).round() as i64;
        let v = f64::from(self.samples(first, 1)[0].0) * 8.0;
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
    assert!(done["notes"].as_array().unwrap().iter().any(|n| n.as_str().unwrap().contains("1 captions, the first at 5 s")), "{}", done["notes"]);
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
    s.refused(json!({ "op": "set_speed", "clip": "a", "speed": 2, "pitch": "keep" }), "pitch \"follow\"");
    s.refused(json!({ "op": "set_speed", "clip": "a", "speed": 2, "duration": 1, "pitch": "follow" }), "not both");
    s.refused(json!({ "op": "set_speed", "clip": "a", "speed": "-1/101", "pitch": "follow" }), "the same below 0 for backwards");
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
    assert!(done["notes"].to_string().contains("1 captions, the first at 4 s, are no longer over what they were"), "{}", done["notes"]);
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

fn backwards(speed: Value) -> Value {
    json!({ "op": "set_speed", "clip": "a", "speed": speed, "pitch": "follow" })
}

#[test]
fn a_clip_goes_backwards_frame_by_frame_and_sample_by_sample() {
    let mut s = Studio::new("back");
    let before = s.hash();
    let forwards = [s.samples(0, 48_000), s.samples(100_000, 48_000)];
    // At its own speed the sound needs no word about its pitch.
    s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": -1 }]));
    let of = |s: &mut Studio, id: &str| s.clips().into_iter().find(|c| c["id"] == id).unwrap();
    for id in ["a", "a-sound"] {
        let c = of(&mut s, id);
        assert_eq!((&c["start"], &c["source_in"], &c["duration"], &c["speed"], &c["resampler"]), (&json!("0"), &json!("4"), &json!("4"), &json!("-1"), &Value::Null), "{id}");
    }
    assert_eq!([0, 1, 59, 60, 118].map(|k| s.shows(k)), [119, 118, 60, 59, 1].map(Some));
    // The very samples, from the last to the first.
    for (first, was) in [(0, &forwards[0]), (100_000, &forwards[1])] {
        let mut now = s.samples(192_000 - first - 48_000, 48_000);
        now.reverse();
        assert!(now.iter().zip(was).all(|(a, b)| (a.0.to_bits(), a.1.to_bits()) == (b.0.to_bits(), b.1.to_bits())), "from {first}");
    }
    // Twice it is the clip it was.
    s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": 1 }]));
    assert_eq!(s.hash(), before);
    s.undo();
    s.undo();
    assert_eq!(s.hash(), before);
    s.ws.project_replay(P).unwrap();
}

#[test]
fn backwards_and_fast_it_is_cut_trimmed_and_held_like_any_clip() {
    let mut s = Studio::new("back-cuts");
    // From 1 s to 4 s of the source, backwards at twice the speed.
    s.edit(json!([{ "op": "trim_clip", "id": "a", "edge": "start", "to": 1 }, { "op": "move_clip", "id": "a", "start": 0 }, backwards(json!(-2))]));
    assert_eq!([0, 1, 22, 44].map(|k| s.shows(k)), [119, 117, 75, 31].map(Some));
    close(s.hears(0.5), 3.0);
    close(s.hears(1.25), 1.5);
    let (whole, frames, sound) = (s.hash(), [3, 14, 15, 40].map(|k| s.shows(k)), [0.2, 0.49, 0.51, 1.4].map(|t| s.hears(t)));
    s.edit(json!([{ "op": "split_clip", "id": "a", "at": "1/2", "new_id": "b" }]));
    assert_eq!(([3, 14, 15, 40].map(|k| s.shows(k)), [0.2, 0.49, 0.51, 1.4].map(|t| s.hears(t))), (frames, sound));
    s.edit(json!([{ "op": "join_clips", "id": "a", "next": "b" }]));
    assert_eq!(s.hash(), whole);
    // Its end reaches back to the beginning of the file, and no further.
    s.edit(json!([{ "op": "trim_clip", "id": "a", "edge": "end", "to": 2 }]));
    assert_eq!(s.shows(59), Some(1));
    s.refused(json!({ "op": "trim_clip", "id": "a", "edge": "end", "to": 3 }), "it can last at most 2 s");
    // Its start, to the end of the file at 6 s.
    s.edit(json!([{ "op": "move_clip", "id": "a", "start": 3 }]));
    s.refused(json!({ "op": "trim_clip", "id": "a", "edge": "start", "to": 1 }), "it can start no earlier than 2 s");
    s.edit(json!([{ "op": "trim_clip", "id": "a", "edge": "start", "to": 2 }]));
    assert_eq!((s.shows(60), s.shows(90)), (Some(179), Some(119)));
    // A frame is held where it shows, and what comes after goes on backwards.
    s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": 0, "at": 3, "duration": "1/3", "sound": "pause" }]));
    assert_eq!([89, 90, 99, 100, 101].map(|k| s.shows(k)), [121, 119, 119, 119, 117].map(Some));
}

#[test]
fn what_has_a_place_in_the_clip_keeps_it_backwards() {
    let mut s = Studio::new("back-places");
    s.edit(json!([{ "op": "set_keyframes", "clip": "a", "property": "opacity", "keys": [{ "at": 1, "value": 0 }, { "at": 3, "value": 1, "ease": "ease_in" }] },
        { "op": "set_gain", "clip": "a-sound", "id": "g", "start": 1, "end": 2, "gain_db": -6, "ramp": "1/4" }]));
    let before = s.hash();
    let was = [0.5, 1.1, 1.5, 3.5].map(|t| s.hears(t).unwrap());
    let picture = |s: &mut Studio, k: i64| s.ws.render_frame_pixels_clean(P, None, k).unwrap().1[(H / 2 * W + W / 2) * 3];
    let half = picture(&mut s, 60);
    s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": -1 }]));
    for (at, was) in [3.5, 2.9, 2.5, 0.5].into_iter().zip(was) {
        close(s.hears(at), was);
    }
    // Frame 60 shows at 59 now, from 61/30 s of the source down: the key is a frame on, at (31/60)² of 120.
    assert!(half.abs_diff(30) <= 1 && picture(&mut s, 59).abs_diff(32) <= 1, "{} and {half}", picture(&mut s, 59));
    s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": 1 }]));
    assert_eq!(s.hash(), before);
}

#[test]
fn a_file_with_one_key_frame_goes_backwards_in_every_way_it_is_drawn() {
    let mut s = Studio::new("back-long");
    // H.264 that starts anew only every ten seconds, and refers to frames on both sides.
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "color=black:s=640x360:r=30:d=6,format=gray,geq=lum='16+N'", "-c:v", "libx264", "-preset", "veryfast", "-crf", "12", "-g", "300", "-keyint_min", "300", "-sc_threshold", "0", "-bf", "3", "-pix_fmt", "yuv420p", "long.mp4"]);
    let long = s.call("media_import", json!({ "path": "long.mp4" })).unwrap()["hash"].clone();
    s.edit(json!([{ "op": "remove_clip", "id": "a" }, { "op": "add_clip", "id": "l", "media": long, "stream": "video", "track": 0, "start": 0, "duration": 6 }]));
    let level = |rgb: &[u8]| rgb[(H / 2 * W + W / 2) * 3];
    let forwards: Vec<u8> = [0, 50, 100, 179].map(|k| level(&s.ws.render_frame_pixels_clean(P, None, k).unwrap().1)).into();
    s.edit(json!([{ "op": "set_speed", "clip": "l", "speed": -1 }, { "op": "set_transform", "clip": "l", "opacity": 0.999 }]));
    s.ws.render_range_clean(P, "c.mkv", None, None, None, false, true).unwrap();
    let film = ffmpeg(&s.root.0, &["-i", "c.mkv", "-map", "0:v:0", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
    let frame = |k: usize| &film[k * W * H * 3..][..W * H * 3];
    assert_eq!(film.len(), 180 * W * H * 3);
    for (k, was) in [179, 129, 79, 0].into_iter().zip(&forwards) {
        assert!(level(frame(k)).abs_diff(*was) <= 1, "frame {k}: {} and {was}", level(frame(k)));
    }
    assert!((1..180).all(|k| level(frame(k)) <= level(frame(k - 1))), "never a step forwards");
    // A single picture is the same, and so is each frame while it plays live.
    let film_of = s.ws.live_film(P, None).unwrap();
    s.ws.watch_live();
    s.ws.live_playing(true);
    let decoders = s.ws.frame_decoders_started();
    for k in 60..100 {
        let live = s.ws.live_frame(&film_of, k, (W as u32, H as u32)).unwrap();
        assert!(live[(H / 2 * W + W / 2) * 4].abs_diff(level(frame(k as usize))) <= 1, "frame {k} live");
    }
    let started = s.ws.frame_decoders_started() - decoders;
    assert!(started <= 8, "{started} decoders for 40 frames");
    s.ws.live_rest();
    for k in [0, 90, 179] {
        assert!(s.ws.render_frame_pixels_clean(P, None, k).unwrap().1 == frame(k as usize), "frame {k}");
    }
}

/// Where every clip is, from and to, by its id.
fn places(s: &mut Studio) -> std::collections::BTreeMap<String, (f64, f64)> {
    let time = |v: &Value| serde_json::from_value::<Time>(v.clone()).unwrap().as_f64();
    s.clips().iter().map(|c| (c["id"].as_str().unwrap().to_string(), (time(&c["start"]), time(&c["start"]) + time(&c["duration"])))).collect()
}

fn pushed(speed: Value) -> Value {
    let mut op = at_speed(speed);
    op["push"] = json!(true);
    op
}

/// After `a` a clip `b` of a second with its sound on `track`, whose cut in the sound is at `cut`.
fn staggered(s: &mut Studio, cut: &str, track: u32) {
    let (media, end) = (s.media.clone(), if cut == "9/2" { "end" } else { "start" });
    let sound = json!({ "op": "trim_clip", "id": "a-sound", "edge": "end", "to": cut, "alone": true });
    let b = json!({ "op": "add_clip", "id": "b", "media": media, "stream": "video", "track": 0, "start": 4, "source_in": 1, "duration": 1, "sound": track });
    let begins = json!({ "op": "trim_clip", "id": "b-sound", "edge": "start", "to": cut, "alone": true });
    s.edit(match (end, track) {
        // Out of the way first.
        ("end", _) => json!([b, begins, sound]),
        (_, 0) => json!([sound, b, begins]),
        _ => json!([b, begins]),
    });
}

#[test]
fn pictures_and_sounds_cut_apart_stay_together() {
    let mut s = Studio::new("staggered");
    let apart = |s: &mut Studio, clip: &str| { let at = places(s); at[&format!("{clip}-sound")].0 - at[clip].0 };
    // The sound of `b` begins under the picture of `a`, or that of `a` ends under the picture of `b`.
    for (cut, slower, faster) in [("7/2", 8.0, 2.25), ("9/2", 8.5, 2.0)] {
        staggered(&mut s, cut, 0);
        let lead = apart(&mut s, "b");
        s.refused(at_speed(json!("1/2")), "Give push true");
        for (speed, to) in [("1/2", slower), ("2", faster)] {
            s.edit(json!([pushed(json!(speed))]));
            assert_eq!((places(&mut s)["b"].0, apart(&mut s, "b")), (to, lead), "cut at {cut}, speed {speed}: {:?}", places(&mut s));
            s.undo();
        }
        // Shorter without push, everything else is where it was.
        let b = places(&mut s)["b"];
        s.edit(json!([at_speed(json!(2))]));
        assert_eq!((places(&mut s)["b"], places(&mut s)["a"].1), (b, 2.0));
        s.undo();
        // A frame held with the sound waiting moves both as well.
        let mut hold = freeze(json!(4), json!(1));
        (hold["sound"], hold["push"]) = (json!("pause"), json!(true));
        s.edit(json!([hold]));
        assert_eq!((places(&mut s)["b"].0, apart(&mut s, "b")), (5.0, lead), "cut at {cut}, held");
        s.undo();
        s.undo();
    }
    // Its sound on a track of its own, under `a` from 7/2 s: it goes along, whatever is on that track.
    staggered(&mut s, "7/2", 1);
    s.edit(json!([pushed(json!("1/2"))]));
    assert_eq!((places(&mut s)["b"].0, places(&mut s)["b-sound"].0), (8.0, 7.5));
    s.undo();
    // One that cannot is named, and nothing has moved.
    let media = s.media.clone();
    s.edit(json!([{ "op": "add_clip", "id": "x", "media": media, "stream": "audio", "track": 1, "start": "5/2", "duration": 1 }]));
    let before = s.hash();
    s.refused(pushed(json!(2)), "clip \"b-sound\", which is linked to \"b\", has to move along to 3/2 s, where clip \"x\" is in the way");
    s.edit(json!([{ "op": "move_clip", "id": "x", "start": 7 }]));
    s.refused(pushed(json!("1/2")), "where clip \"x\" is in the way");
    s.undo();
    assert_eq!(s.hash(), before);
    // Nor what is on a locked track.
    s.edit(json!([{ "op": "remove_clip", "id": "x" }, { "op": "set_track", "stream": "audio", "track": 1, "locked": true }]));
    s.refused(pushed(json!("1/2")), "audio track 1 is locked");
    s.edit(json!([{ "op": "set_track", "stream": "audio", "track": 1, "locked": false }, { "op": "set_track", "stream": "audio", "track": 0, "locked": true }]));
    s.refused(at_speed(json!(2)), "audio track 0 is locked");
    s.refused(freeze(json!(1), json!(1)), "audio track 0 is locked");
}

#[test]
fn three_linked_clips_go_together() {
    let mut s = Studio::new("three");
    let media = s.media.clone();
    s.edit(json!([{ "op": "add_clip", "id": "m", "media": media, "stream": "audio", "track": 1, "start": 1, "source_in": 2, "duration": 2 }, { "op": "link_clips", "clips": ["a", "a-sound", "m"] }]));
    let before = s.hash();
    s.edit(json!([at_speed(json!(2))]));
    assert_eq!(places(&mut s), [("a", (0.0, 2.0)), ("a-sound", (0.0, 2.0)), ("m", (0.5, 1.5))].map(|(id, at)| (id.to_string(), at)).into());
    // The one that is named keeps its start, and the others their place by it.
    let mut back = at_speed(json!(1));
    back["clip"] = json!("m");
    s.refused(back.clone(), "before the timeline");
    back["clip"] = json!("a-sound");
    s.edit(json!([back]));
    assert_eq!(s.hash(), before);
    s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": -1 }]));
    assert_eq!(places(&mut s)["m"], (1.0, 3.0));
    s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": 1 }]));
    assert_eq!(s.hash(), before);
}

#[test]
fn a_file_at_other_rates_shows_and_sounds_as_its_time_says() {
    let mut s = Studio::new("rates");
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "color=black:s=160x90:r=24000/1001:d=6,format=gbrp,geq=r='mod(N,120)*2':g='N':b=0", "-f", "lavfi", "-i", "aevalsrc='t/8':s=44100:d=6", "-c:v", "ffv1", "-pix_fmt", "bgr0", "-c:a", "pcm_f32le", "film.mov"]);
    let film = s.call("media_import", json!({ "path": "film.mov" })).unwrap()["hash"].clone();
    s.edit(json!([{ "op": "remove_clip", "id": "a" }, { "op": "add_clip", "id": "a", "media": film, "stream": "video", "track": 0, "start": 0, "source_in": 1, "duration": 4, "sound": 0 }]));
    for (speed, rate) in [("3/2", 1.5), ("2/3", 2.0 / 3.0)] {
        s.edit(json!([at_speed(json!(speed))]));
        for k in [0, 7, 31, 64] {
            let at = 1.0 + k as f64 / 30.0 * rate;
            assert_eq!(s.shows(k), Some((at * 24000.0 / 1001.0 + 1e-9).floor() as u8), "frame {k} at {speed}");
            close(s.hears((k as f64 + 0.5) / 30.0), at + rate / 60.0);
        }
    }
    assert!(s.ws.render_verify(P, Some(s.head), None, None).unwrap().identical);
}

#[test]
fn a_matte_an_effect_and_a_dissolve_go_by_the_source() {
    let mut s = Studio::new("source");
    // Everything shows up to 1 s of the matte, and nothing from there on.
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "color=white:s=160x90:r=30:d=6,format=gray,geq=lum='if(lt(N,30),255,0)'", "-c:v", "ffv1", "matte.mov"]);
    let matte = s.call("media_import", json!({ "path": "matte.mov" })).unwrap()["hash"].clone();
    let red = |s: &mut Studio, k: i64| s.ws.render_frame_pixels_clean(P, None, k).unwrap().1[(H / 2 * W + W / 2) * 3];
    s.edit(json!([{ "op": "set_mask", "clip": "a", "mask": { "matte": matte } }, at_speed(json!(2))]));
    assert_eq!([5, 14, 15, 40].map(|k| red(&mut s, k)), [20, 56, 0, 0]);
    s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": -2, "pitch": "follow" }]));
    assert_eq!([5, 44, 45, 59].map(|k| red(&mut s, k)), [0, 0, 58, 2]);
    s.undo();
    s.undo();
    // An effect that shows the time: a quarter of a second is a quarter of the red there is.
    let clock = "/* tomada effect\n{ \"name\": \"clock\", \"version\": \"1\", \"description\": \"d\", \"use_when\": \"u\", \"fails_when\": \"f\", \"kind\": \"filter\", \"inputs\": [\"picture\", \"time\"], \"params\": [] }\n*/\nfn effect(uv: vec2f) -> vec4f {\n    let c = sample(uv);\n    return vec4f(vec3f(time / 8.0), c.a);\n}\n";
    s.call("effect_create", json!({ "source": clock })).unwrap();
    s.edit(json!([{ "op": "add_effect", "clip": "a", "effect": "clock" }]));
    let at = red(&mut s, 60);
    s.edit(json!([at_speed(json!(2))]));
    assert_eq!((red(&mut s, 30), red(&mut s, 45)), (at, 96));
    s.edit(json!([freeze(json!(1), json!("1/2"))]));
    assert_eq!([30, 37, 44].map(|k| red(&mut s, k)), [at; 3]);
    s.undo();
    s.undo();
    s.undo();
    // A dissolve from a fast clip into one that is not: each goes on at its own speed.
    let media = s.media.clone();
    s.edit(json!([at_speed(json!(2)), { "op": "add_clip", "id": "b", "media": media, "stream": "video", "track": 0, "start": 2, "source_in": 1, "duration": 1, "sound": 0 },
        { "op": "add_transition", "id": "t", "transition": "dissolve", "from": "a", "to": "b", "before": "1/6", "after": "1/6" }]));
    let mut last = -0.01;
    for k in 55..65 {
        let rgb = s.ws.render_frame_pixels_clean(P, None, k).unwrap().1;
        let (from, to) = (2 * k, 30 + k - 60);
        let (red, green) = (f64::from(rgb[(H / 2 * W + W / 2) * 3]), f64::from(rgb[(H / 2 * W + W / 2) * 3 + 1]));
        let part = (from as f64 - green) / (from - to) as f64;
        let want = 2.0 * ((from % 120) as f64 * (1.0 - part) + to as f64 * part);
        assert!((red - want).abs() <= 3.0 && part > last && part < 1.0, "frame {k}: {red}, {green}, {part}");
        last = part;
    }
    assert!(last > 0.85 && s.ws.render_verify(P, Some(s.head), None, None).unwrap().identical);
}

#[test]
fn an_easing_past_its_key_is_held_as_it_is_drawn() {
    let mut s = Studio::new("past");
    let past = json!({ "cubic_bezier": [0.3, 3.0, 0.7, 3.0] });
    s.edit(json!([{ "op": "add_effect", "clip": "a", "effect": "blur", "radius": 90, "id": "soft" },
        { "op": "set_keyframes", "clip": "a", "effect": "soft", "property": "effect", "param": "radius", "keys": [{ "at": 0, "value": 80 }, { "at": 4, "value": 100, "ease": past }] },
        { "op": "set_keyframes", "clip": "a", "property": "opacity", "keys": [{ "at": 0, "value": 0.5 }, { "at": 4, "value": 1, "ease": past }] }]));
    let whole = s.ws.render_frame_pixels_clean(P, None, 60).unwrap().1;
    s.edit(json!([freeze(json!(2), json!(1))]));
    for k in [60, 75, 89] {
        assert!(s.ws.render_frame_pixels_clean(P, None, k).unwrap().1 == whole, "frame {k}");
    }
    let hold = s.clips().into_iter().find(|c| c["id"] == "a-hold").unwrap();
    let values: Vec<f64> = hold["keyframes"].as_array().unwrap().iter().map(|l| l["keys"][0]["value"].as_f64().unwrap()).collect();
    assert!(values.len() == 2 && values.contains(&1.0) && values.contains(&100.0), "{hold}");
}

#[test]
fn captions_are_named_when_what_they_were_over_has_moved() {
    let mut s = Studio::new("captions");
    s.edit(json!([{ "op": "add_cue", "id": "one", "start": 0, "end": 1, "text": "one" }, { "op": "add_cue", "id": "two", "start": 2, "end": 3, "text": "two" }]));
    let told = |s: &mut Studio, op: Value| {
        let notes = s.edit(json!([op]))["notes"].to_string();
        s.undo();
        notes
    };
    // The sound goes on under the frame: every word is where it was.
    let on = told(&mut s, freeze(json!(1), json!(2)));
    assert!(!on.contains("captions"), "{on}");
    let mut hold = freeze(json!("3/2"), json!(1));
    hold["sound"] = json!("pause");
    assert!(told(&mut s, hold.clone()).contains("1 captions, the first at 2 s"));
    // All of the first is spoken by then, and of a hold behind both nothing is said.
    hold["at"] = json!(4);
    assert!(!told(&mut s, hold).contains("captions"));
    assert!(told(&mut s, at_speed(json!(2))).contains("2 captions, the first at 0 s"));
    // Without sound it is the picture they go by, and under a held frame they stay.
    s.edit(json!([{ "op": "remove_clip", "id": "a-sound", "alone": true }]));
    assert!(!told(&mut s, freeze(json!(2), json!(1))).contains("captions"));
}

#[test]
fn what_is_so_already_is_left_out_and_a_fade_is_not_cut() {
    let mut s = Studio::new("already");
    let done = s.edit(json!([at_speed(json!(1)), { "op": "set_transform", "clip": "a", "opacity": 0.5 }]));
    assert!(done["notes"].to_string().contains("ops[0] was left out: set_speed changes nothing"), "{done}");
    s.edit(json!([{ "op": "set_fade", "clip": "a-sound", "fade_in": 1, "fade_out": 1 }]));
    s.refused(freeze(json!("1/2"), json!(2)), "\"a-sound\" fades in until 1 s: hold another frame or for another duration, or shorten the fade with set_fade first");
    s.refused(freeze(json!(2), json!("3/2")), "fades out from 3 s on");
    s.edit(json!([freeze(json!(1), json!(2))]));
}

#[test]
fn a_speed_goes_through_history_a_branch_and_a_comparison() {
    let mut s = Studio::new("history");
    let base = s.head;
    s.edit(json!([at_speed(json!(2))]));
    let (fast, clips) = (s.head, s.clips());
    let compared = s.ws.render_compare(P, base, fast, None, None).unwrap();
    // The first frame is the same one, and so nothing about it is affected.
    assert_eq!((&compared.differing_frames, &compared.affected_frames), (&vec![[1, 120]], &vec![[1, 120]]), "{compared:?}");
    s.edit(json!([freeze(json!(1), json!("1/2"))]));
    let held = s.head;
    assert!(s.ws.render_compare(P, fast, held, None, None).unwrap().unexpected_frames.is_empty());
    for (to, shows) in [(base, 40), (held, 60), (fast, 80)] {
        s.head = s.call("edit_undo", json!({ "expected_revision": s.head, "to": to })).unwrap()["revision"].as_i64().unwrap();
        assert_eq!(s.shows(40), Some(shows), "back to {to}");
    }
    assert_eq!(s.clips(), clips);
    s.ws.branch_create(P, "alt", base).unwrap();
    let there = s.call("edit_apply", json!({ "branch": "alt", "expected_revision": base, "ops": [at_speed(json!("1/2"))] })).unwrap();
    assert_eq!(s.ws.render_frame_pixels(P, there["revision"].as_i64(), 90).unwrap().1[(H / 2 * W + W / 2) * 3 + 1], 45);
    s.ws.project_replay(P).unwrap();
}

#[test]
fn a_long_fast_clip_is_read_in_parts() {
    let mut s = Studio::new("long");
    // Over 400 frames apart from each other, and sound that is read in more than one part.
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "color=black:s=160x90:r=30:d=60,format=gbrp,geq=r=0:g='mod(N,250)':b=0", "-f", "lavfi", "-i", "aevalsrc='t/64':s=48000:d=60", "-c:v", "ffv1", "-pix_fmt", "bgr0", "-c:a", "pcm_f32le", "long.mov"]);
    let long = s.call("media_import", json!({ "path": "long.mov" })).unwrap()["hash"].clone();
    s.edit(json!([{ "op": "remove_clip", "id": "a" }, { "op": "add_clip", "id": "a", "media": long, "stream": "video", "track": 0, "start": 0, "duration": 60, "sound": 0 }, at_speed(json!(4))]));
    s.ws.render_range_clean(P, "c.mkv", None, None, None, false, true).unwrap();
    let film = ffmpeg(&s.root.0, &["-i", "c.mkv", "-map", "0:v:0", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
    assert_eq!(film.len(), 450 * W * H * 3);
    for k in 0..450 {
        assert_eq!(film[(k * W * H + H / 2 * W + W / 2) * 3 + 1] as usize, k * 4 % 250, "frame {k}");
    }
    let sound = ffmpeg(&s.root.0, &["-i", "c.mkv", "-map", "0:a:0", "-f", "f32le", "-c:a", "pcm_f32le", "-"]);
    let sound: Vec<f32> = sound.chunks_exact(8).map(|b| f32::from_le_bytes(b[..4].try_into().unwrap())).collect();
    assert_eq!(sound.len(), 720_000);
    // Steady all along, and the samples a player is given.
    for (n, v) in sound.iter().enumerate().skip(100).take(719_800) {
        assert!((f64::from(*v) - n as f64 / 48000.0 * 4.0 / 64.0).abs() < 1e-5, "sample {n}: {v}");
    }
    for first in [250_000, 262_000, 530_000] {
        let window = s.samples(first, 48_000);
        assert!(window.iter().zip(&sound[first as usize..]).all(|(a, b)| a.0.to_bits() == b.to_bits()), "from {first}");
    }
}

/// A file of six seconds like the other, whose sound is a frame shorter than its picture, as that of most is.
fn short_sound(s: &mut Studio) -> Value {
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "color=black:s=160x90:r=30:d=6,format=gbrp,geq=r='mod(N,120)*2':g='N+1':b=0", "-f", "lavfi", "-i", "aevalsrc='t/8':s=48000:d=5.96", "-c:v", "ffv1", "-pix_fmt", "bgr0", "-c:a", "pcm_f32le", "short.mov"]);
    s.edit(json!([{ "op": "remove_clip", "id": "a" }]));
    s.call("media_import", json!({ "path": "short.mov" })).unwrap()["hash"].clone()
}

#[test]
fn a_sound_a_little_short_leaves_no_gap_in_the_picture() {
    let mut s = Studio::new("short");
    let short = short_sound(&mut s);
    s.edit(json!([{ "op": "add_clip", "id": "a", "media": short, "stream": "video", "track": 0, "start": 0, "source_in": 1, "duration": 5, "sound": 0 },
        { "op": "add_clip", "id": "b", "media": short, "stream": "video", "track": 0, "start": 5, "source_in": 1, "duration": 1, "sound": 0 },
        { "op": "add_transition", "id": "t", "transition": "dissolve", "from": "a", "to": "b", "before": "1/6", "after": 0 }]));
    let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
    assert!(near(places(&mut s)["a-sound"].1, 4.96), "{:?}", places(&mut s));
    let mut by_sound = pushed(json!(2));
    by_sound["clip"] = json!("a-sound");
    for (op, cut) in [(pushed(json!(2)), 2.5), (by_sound, 2.5), (pushed(json!(-1)), 5.0), (pushed(json!("1/2")), 10.0)] {
        s.edit(json!([op]));
        let at = places(&mut s);
        assert!(at["a"].1 == cut && at["b"].0 == cut && at["b-sound"].0 == cut, "{op}: {at:?}");
        let state = s.call("project_status", json!({ "detail": "full" })).unwrap()["state"].clone();
        assert_eq!(state["timeline"]["transitions"].as_array().map_or(0, Vec::len), 1, "{op}");
        for k in [-1, 0] {
            let rgb = s.ws.render_frame_pixels_clean(P, None, (cut * 30.0) as i64 + k).unwrap().1;
            assert!(rgb[(H / 2 * W + W / 2) * 3 + 1] > 0, "{op}: black at the cut");
        }
        s.undo();
    }
}

#[test]
fn the_start_of_a_backwards_pair_is_trimmed_in_and_out() {
    let mut s = Studio::new("back-start");
    let short = short_sound(&mut s);
    s.edit(json!([{ "op": "add_clip", "id": "a", "media": short, "stream": "video", "track": 0, "start": 2, "duration": 6, "sound": 0 }, { "op": "set_speed", "clip": "a", "speed": -1 }]));
    let (whole, at) = (s.hash(), places(&mut s));
    assert!(at["a"] == (2.0, 8.0) && (at["a-sound"].0 - 2.04).abs() < 1e-9 && at["a-sound"].1 == 8.0, "{at:?}");
    s.edit(json!([{ "op": "trim_clip", "id": "a", "edge": "start", "to": 4 }]));
    assert_eq!((places(&mut s)["a"].0, places(&mut s)["a-sound"].0), (4.0, 4.0));
    s.edit(json!([{ "op": "trim_clip", "id": "a", "edge": "start", "to": 2 }]));
    assert_eq!(s.hash(), whole);
}

#[test]
fn a_curve_there_and_back_is_the_same_curve() {
    let mut s = Studio::new("curve");
    let keys = |ease: Value| json!({ "op": "set_keyframes", "clip": "a", "property": "opacity", "keys": [{ "at": 0, "value": 0 }, { "at": 2, "value": 1, "ease": ease }, { "at": 4, "value": 0.5, "ease": "ease_out" }] });
    s.edit(json!([keys(json!({ "cubic_bezier": [0.3, 0.1, 0.7, 1.35] }))]));
    let before = s.hash();
    for speed in [-1, 1] {
        s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": speed }]));
    }
    assert_eq!(s.hash(), before);
    s.edit(json!([keys(json!({ "cubic_bezier": [0.3, -9.5, 0.7, 1] }))]));
    s.refused(json!({ "op": "set_speed", "clip": "a", "speed": -1 }), "y1 and y2 from -9 to 10");
}

#[test]
fn sound_deep_in_a_file_goes_backwards_without_reading_it_all_each_time() {
    let mut s = Studio::new("back-deep");
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "aevalsrc='t/128':s=48000:d=120", "-c:a", "pcm_f32le", "deep.wav"]);
    let deep = s.call("media_import", json!({ "path": "deep.wav" })).unwrap()["hash"].clone();
    s.edit(json!([{ "op": "remove_clip", "id": "a" }, { "op": "add_clip", "id": "a", "media": deep, "stream": "audio", "track": 0, "start": 0, "duration": 120 }]));
    for (speed, times) in [("-1", 1.0), ("-3/2", 1.5)] {
        s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": speed, "pitch": "follow" }]));
        let started = s.ws.sound_decoders_started();
        for second in 5..75 {
            let window = s.samples(second * 48_000, 48_000);
            for i in [0, 1, 23_456, 47_999] {
                // At -1 the sample before the place, and with a pitch what is at it.
                let from = 120.0 - (second as f64 + i as f64 / 48_000.0) * times;
                assert!((f64::from(window[i].0) * 128.0 - from).abs() < 1e-3, "{speed}, {second} s and {i}: {} and {from}", window[i].0 * 128.0);
            }
        }
        let started = s.ws.sound_decoders_started() - started;
        assert!(started <= 4, "{started} decoders at {speed}");
    }
}

#[test]
fn a_live_preview_goes_backwards_from_small_copies() {
    let mut s = Studio::new("back-live");
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "color=black:s=640x360:r=30:d=6,format=gray,geq=lum='16+N'", "-c:v", "libx264", "-preset", "veryfast", "-crf", "12", "-g", "300", "-keyint_min", "300", "-sc_threshold", "0", "-bf", "3", "-pix_fmt", "yuv420p", "long.mp4"]);
    let long = s.call("media_import", json!({ "path": "long.mp4" })).unwrap()["hash"].clone();
    // A matte of its own goes backwards with it: bright times bright, over black.
    s.edit(json!([{ "op": "remove_clip", "id": "a" }, { "op": "add_clip", "id": "l", "media": long, "stream": "video", "track": 0, "start": 0, "duration": 6 },
        { "op": "set_mask", "clip": "l", "mask": { "matte": long } }, { "op": "set_speed", "clip": "l", "speed": -1 }]));
    let level = |rgb: &[u8], bytes: usize| rgb[(H / 2 * W + W / 2) * bytes];
    let sharp: Vec<u8> = (0..60).map(|k| level(&s.ws.render_frame_pixels_clean(P, None, k * 3).unwrap().1, 3)).collect();
    let film = s.ws.live_film(P, None).unwrap();
    s.ws.watch_live();
    // It opens no decoder that nobody would read on from.
    let started = s.ws.frame_decoders_started();
    s.ws.live_ahead(&film, 10, || false).unwrap();
    assert!(!s.ws.live_leap(&film, 60).unwrap());
    assert_eq!((s.ws.frame_decoders_started(), s.ws.live_held().0), (started, 0));
    // The copies are made while it plays as well.
    s.ws.live_playing(true);
    s.ws.live_copies(&film, 0).unwrap();
    let begun = std::time::Instant::now();
    while s.ws.live_copied().0 < 180 {
        assert!(begun.elapsed().as_secs() < 60, "{:?}", s.ws.live_copied());
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    for (k, sharp) in (0..).step_by(3).zip(&sharp) {
        let live = s.ws.live_frame(&film, k, (W as u32, H as u32)).unwrap();
        assert!(level(&live, 4).abs_diff(*sharp) <= 4, "frame {k}: {} and {sharp}", level(&live, 4));
    }
    assert_eq!(s.ws.frame_decoders_started(), started, "nothing was read from the file");
    // A copy that is being made is waited for.
    s.ws.live_closed();
    s.ws.live_copies(&film, 0).unwrap();
    s.ws.live_playing(true);
    let live = s.ws.live_frame(&film, 0, (W as u32, H as u32)).unwrap();
    assert!(level(&live, 4).abs_diff(sharp[0]) <= 4);
    let started = s.ws.frame_decoders_started();
    // Stopped, it is sharp again.
    s.ws.live_playing(false);
    let live = s.ws.live_frame(&film, 90, (W as u32, H as u32)).unwrap();
    assert!(level(&live, 4).abs_diff(sharp[30]) <= 1 && s.ws.frame_decoders_started() > started);
    s.ws.live_rest();
}

#[test]
fn sound_read_in_parts_has_no_seam_whatever_the_rate_and_speed() {
    let mut s = Studio::new("parts");
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "aevalsrc='0.4*sin(t*700)+t/200':s=44100:d=60", "-c:a", "pcm_f32le", "long.wav"]);
    let long = s.call("media_import", json!({ "path": "long.wav" })).unwrap()["hash"].clone();
    for (n, speed) in ["7/3", "-7/3", "1000/997"].into_iter().enumerate() {
        let id = format!("s{n}");
        s.edit(json!([{ "op": "remove_clip", "id": if n == 0 { "a".into() } else { format!("s{}", n - 1) } }, { "op": "add_clip", "id": id, "media": long, "stream": "audio", "track": 0, "start": 0, "duration": 60 },
            { "op": "set_speed", "clip": id, "speed": speed, "pitch": "follow" }]));
        let name = format!("{id}.mkv");
        s.ws.render_range_clean(P, &name, None, None, None, false, true).unwrap();
        let sound = ffmpeg(&s.root.0, &["-i", &name, "-map", "0:a:0", "-f", "f32le", "-c:a", "pcm_f32le", "-"]);
        let sound: Vec<f32> = sound.chunks_exact(8).map(|b| f32::from_le_bytes(b[..4].try_into().unwrap())).collect();
        // A part is 1048576 samples of the source; these windows lie over where they meet, and elsewhere.
        for first in [100_000, 256_000, 465_000, 730_000, 954_000, 1_120_000] {
            let window = s.samples(first, 48_000);
            assert!(window.iter().zip(&sound[first as usize..]).all(|(a, b)| a.0.to_bits() == b.to_bits()), "at {speed} from {first}");
        }
    }
}

#[test]
fn level_keys_stay_on_the_sound_they_were_set_on() {
    let mut s = Studio::new("level");
    s.edit(json!([{ "op": "set_keyframes", "clip": "a-sound", "property": "gain", "keys": [{ "at": 1, "value": 0 }, { "at": 3, "value": -20 }] }]));
    let before = s.hash();
    let was = [0.5, 2.0, 3.5].map(|t| s.hears(t).unwrap());
    for (speed, places) in [(json!(2), [0.25, 1.0, 1.75]), (json!(-1), [3.5, 2.0, 0.5])] {
        s.edit(json!([at_speed(speed)]));
        for (at, was) in places.into_iter().zip(was) {
            close(s.hears(at), was);
        }
        s.edit(json!([at_speed(json!(1))]));
        assert_eq!(s.hash(), before);
    }
}

/// There is one thing that can become of the pitch yet, so nobody has to ask for it: the reply says what it was.
#[test]
fn the_pitch_follows_unasked_and_is_told() {
    let mut s = Studio::new("unasked");
    let before = s.hash();
    let notes = |s: &mut Studio, ops: Value| s.edit(ops)["notes"].to_string();
    for (op, says) in [(json!({ "speed": 2 }), "higher"), (json!({ "speed": "1/2", "push": true }), "lower"), (json!({ "speed": -2 }), "higher"), (json!({ "duration": 2 }), "higher")] {
        let whole = |more: Value| {
            let mut whole = json!({ "op": "set_speed", "clip": "a" });
            whole.as_object_mut().unwrap().extend(op.as_object().unwrap().clone());
            whole.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            json!([whole])
        };
        let told = notes(&mut s, whole(json!({})));
        assert!(told.contains("the sound of clip") && told.contains(says) && told.contains("keeping the pitch is not possible yet"), "{op}: {told}");
        let unasked = s.hash();
        s.undo();
        assert_eq!(s.hash(), before);
        let told = notes(&mut s, whole(json!({ "pitch": "follow" })));
        assert!(!told.contains("the sound of clip"), "{told}");
        assert_eq!(s.hash(), unasked, "asked for, it is the same");
        s.undo();
    }
    // Where no pitch changes there is nothing to tell.
    let told = notes(&mut s, json!([{ "op": "set_speed", "clip": "a", "speed": -1 }]));
    assert!(!told.contains("the sound of clip"), "{told}");
}

/// A jump comes at the same picture and the same sample the other way round, and back again it is
/// the clip it was.
#[test]
fn a_held_key_jumps_at_the_same_place_backwards() {
    let mut s = Studio::new("held");
    let sound = s.clips().iter().find(|c| c["stream"] == "audio").unwrap()["id"].clone();
    s.edit(json!([
        { "op": "set_keyframes", "clip": "a", "property": "opacity", "keys": [{ "at": 0, "value": 1 }, { "at": 1, "value": 0, "ease": "hold" }, { "at": 2, "value": 1, "ease": "hold" }, { "at": 3, "value": 1 }, { "at": "7/2", "value": 0, "ease": "hold" }] },
        { "op": "set_keyframes", "clip": sound, "property": "gain", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": -20, "ease": "hold" }, { "at": 2, "value": 0, "ease": "linear" }, { "at": 3, "value": -6, "ease": "hold" }] }
    ]));
    let edges = [1, 29, 30, 31, 59, 60, 61, 89, 104, 105, 118];
    let shown = edges.map(|k| s.shows(k));
    assert_eq!(shown, [Some(1), Some(29), None, None, None, Some(60), Some(61), Some(89), Some(104), None, None]);
    let level = |s: &mut Studio, n: i64| s.samples(n, 1)[0].0;
    let near = [1_000, 47_999, 48_000, 48_001, 95_999, 96_000, 96_001, 143_999, 144_000, 191_000];
    let heard = near.map(|n| level(&mut s, n));
    // To the sample: the last one before a key has the level before it.
    assert!((heard[1] - 0.125).abs() < 1e-4 && (heard[2] - 0.0125).abs() < 1e-4 && heard[7] / heard[8] > 1.99, "{heard:?}");
    let was = s.hash();
    s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": -1 }]));
    assert_eq!(edges.map(|k| s.shows(119 - k)), shown);
    let back = near.map(|n| level(&mut s, 191_999 - n));
    // The keys a curve leads to are where the time is, a sample aside, as they always were.
    assert!(heard.iter().zip(&back).all(|(a, b)| (a - b).abs() < 2e-5), "{heard:?} {back:?}");
    s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": 1 }]));
    assert_eq!(s.hash(), was);
}

/// Motion blur does not reach across a jump: what stands before a held key and after it is drawn
/// sharp. It holds as soon as there is a `set_shutter`; without one there is nothing to look at.
#[test]
fn motion_blur_does_not_reach_over_a_held_key() {
    let shutter = json!({ "op": "set_shutter", "clip": "a", "shutter": 360 });
    if serde_json::from_value::<tomada::Op>(shutter.clone()).is_err() {
        return;
    }
    let mut s = Studio::new("held-shutter");
    let place = |x: i32| json!({ "x": x, "y": 0 });
    // Far and near, in the middle of a frame and at its start.
    s.edit(json!([{ "op": "set_transform", "clip": "a", "scale": 0.25 }, { "op": "set_keyframes", "clip": "a", "property": "position", "keys": [
        { "at": 0, "value": place(-50) }, { "at": 1, "value": place(50), "ease": "hold" }, { "at": "91/60", "value": place(47), "ease": "hold" }, { "at": 2, "value": place(-50), "ease": "hold" }] }]));
    for speed in [1, -1] {
        if speed < 0 {
            s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": speed }]));
        }
        let looks = |s: &mut Studio| [29, 30, 45, 46, 59, 60, 61, 73, 74, 75, 89, 90].map(|k| s.ws.render_frame_pixels_clean(P, None, k).unwrap().1);
        let sharp = looks(&mut s);
        s.edit(json!([shutter]));
        assert!(looks(&mut s) == sharp, "at speed {speed}");
        s.undo();
    }
}
