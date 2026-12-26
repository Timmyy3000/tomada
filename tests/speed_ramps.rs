//! `set_speed` with `at`: a clip that goes over from one speed to another.
//! Needs ffmpeg and a graphics adapter.

mod studio;

use serde_json::{json, Value};
use studio::*;
use tomada::Time;

/// Where a clip that begins at `source` and `speed` is in its file `t` seconds after its start, by the
/// curve itself, added up: when each ramp begins, how long it takes, to what.
fn expected(source: f64, speed: f64, ramps: &[(f64, f64, f64)], t: f64) -> f64 {
    let (mut place, mut now, mut last) = (source, speed, 0.0);
    for &(at, lasts, to) in ramps {
        if t <= at {
            break;
        }
        let x = ((t - at) / lasts).min(1.0);
        place += now * (at - last) + lasts * (now * x + (to - now) * (x.powi(3) - x.powi(4) / 2.0));
        (now, last) = (to, at + lasts * x);
        if x < 1.0 {
            return place;
        }
    }
    place + now * (t - last)
}

fn ramp(speed: Value, at: Value, duration: Value) -> Value {
    json!({ "op": "set_speed", "clip": "a", "speed": speed, "at": at, "duration": duration })
}

/// Slow from 3 s on, and back to as filmed at 6 s, both times of the finished film.
const THERE_AND_BACK: [(f64, f64, f64); 2] = [(3.0, 1.0, 0.25), (6.0, 1.0, 1.0)];

fn there_and_back() -> Value {
    json!([ramp(json!("1/4"), json!(3), json!(1)), ramp(json!(1), json!(6), json!(1))])
}

/// The clip of all six seconds of the file.
fn six(name: &str) -> Studio {
    let mut s = Studio::new(name);
    s.edit(json!([{ "op": "trim_clip", "id": "a", "edge": "end", "to": 6 }]));
    s
}

fn of(s: &mut Studio, id: &str) -> Value {
    let clips = s.clips();
    clips.iter().find(|c| c["id"] == id).unwrap_or_else(|| panic!("{id} in {clips:?}")).clone()
}

/// Picture and sound at these frames are where the curve says, and so together.
fn in_place(s: &mut Studio, frames: &[i64], place: impl Fn(f64) -> f64) {
    for k in frames {
        let t = *k as f64 / 30.0;
        let at = place(t);
        // A place on the very edge of two frames may be either in doubles.
        let shown = s.shows(*k).map(f64::from).unwrap_or(0.0);
        assert!((at * 30.0 + 1e-6).floor() == shown || (at * 30.0 - 1e-6).floor() == shown, "frame {k}: {shown}, not {}", at * 30.0);
        if at > 0.02 && at < 5.98 {
            let heard = s.hears(t);
            assert!(heard.is_some_and(|h| (h - at).abs() < 1e-4), "at {t} s: {heard:?}, not {at}");
        }
    }
}

const ALL: [i64; 16] = [0, 45, 89, 90, 95, 104, 105, 111, 119, 120, 150, 180, 185, 195, 210, 247];

/// A few stretches of the sound, over the ramps and beside them.
fn stretches(s: &mut Studio) -> Vec<Vec<(u32, u32)>> {
    let bits = |v: Vec<(f32, f32)>| v.into_iter().map(|(l, r)| (l.to_bits(), r.to_bits())).collect();
    [0, 143_000, 168_000, 191_000, 287_000, 311_000, 380_000].map(|first| bits(s.samples(first, 3_000))).into()
}

#[test]
fn slow_at_three_and_back_up_at_six_in_one_batch() {
    let mut s = six("batch");
    let before = s.hash();
    let done = s.edit(there_and_back());
    // 3 s as filmed, 5/8 and two seconds of 1/4, 5/8, and what is left.
    for id in ["a", "a-sound"] {
        let c = of(&mut s, id);
        assert_eq!((&c["start"], &c["source_in"], &c["duration"], &c["speed"]), (&json!("0"), &json!("0"), &json!("33/4"), &Value::Null), "{c}");
        assert_eq!(c["ramps"], json!([{ "at": "3", "duration": "1", "to": "1/4", "from": "3" }, { "at": "6", "duration": "1", "to": "1", "from": "33/8" }]));
    }
    in_place(&mut s, &ALL, |t| expected(0.0, 1.0, &THERE_AND_BACK, t));
    let notes = done["notes"].to_string();
    for part in ["goes from speed 1 to 1/4 from 3 to 4 s, and stays at it until its end. It is 13.5 s long now and ends at 13.5 s", "goes from speed 1/4 to 1 from 6 to 7 s, and stays at it until its end. It is 8.25 s long now", "less than one new frame of its file", "gets lower and higher with its speed"] {
        assert!(notes.contains(part), "{part}: {notes}");
    }
    // One speed again, and it is the clip it was; so does undo.
    s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": 1 }]));
    assert_eq!(s.hash(), before);
    s.undo();
    s.undo();
    assert_eq!(s.hash(), before);
    s.ws.project_replay(P).unwrap();
}

#[test]
fn in_the_other_order_the_batch_says_what_to_do() {
    let mut s = six("order");
    s.refused(ramp(json!(1), json!(6), json!(1)), "it is not there to change speed");
    s.refused(ramp(json!(1), json!(5), json!(1)), "goes at speed 1 already at 5 s. In a batch each edit goes by what the ones before it have made: give the ramps in order of time");
}

#[test]
fn a_cut_inside_a_ramp_changes_no_frame_and_no_sample() {
    let mut s = six("cuts");
    s.edit(there_and_back());
    let (whole, frames, sound) = (s.hash(), ALL.map(|k| s.shows(k)), stretches(&mut s));
    // In each ramp, beside them, and where one begins.
    for (n, at) in ["7/2", "101/30", "3", "5", "619/100", "7"].into_iter().enumerate() {
        s.edit(json!([{ "op": "split_clip", "id": "a", "at": at, "new_id": format!("b{n}") }]));
        assert_eq!(ALL.map(|k| s.shows(k)), frames, "cut at {at}");
        assert!(stretches(&mut s) == sound, "cut at {at}");
        s.edit(json!([{ "op": "join_clips", "id": "a", "next": format!("b{n}") }]));
        assert_eq!(s.hash(), whole, "joined at {at}");
    }
    // Each edge into a ramp and out again.
    for (edge, to, back) in [("start", "7/2", "0"), ("end", "13/2", "33/4"), ("start", "20/3", "0"), ("end", "10/3", "33/4")] {
        s.edit(json!([{ "op": "trim_clip", "id": "a", "edge": edge, "to": to }]));
        let inside = if edge == "start" { 200 } else { 99 };
        assert_eq!(s.shows(inside), Some((expected(0.0, 1.0, &THERE_AND_BACK, inside as f64 / 30.0) * 30.0) as u8), "{edge} to {to}");
        s.edit(json!([{ "op": "trim_clip", "id": "a", "edge": edge, "to": back }]));
        assert_eq!(s.hash(), whole, "{edge} to {to} and back");
    }
    s.refused(json!({ "op": "trim_clip", "id": "a", "edge": "end", "to": 9 }), "shorten the clip to at most 33/4 s");
    // Parts that were changed since are not one clip.
    s.edit(json!([{ "op": "split_clip", "id": "a", "at": 5, "new_id": "b" }, { "op": "set_speed", "clip": "b", "speed": 2, "at": "15/2", "duration": "1/4" }]));
    s.refused(json!({ "op": "join_clips", "id": "a", "next": "b", "alone": true }), "speed ramps differ");
    s.ws.project_replay(P).unwrap();
}

#[test]
fn a_ramp_moves_and_is_cut_with_its_clip() {
    let mut s = six("moved");
    s.edit(there_and_back());
    s.edit(json!([{ "op": "move_clip", "id": "a", "start": "7/3" }]));
    for k in [70, 160, 165, 175, 190, 255, 270, 300] {
        let at = expected(0.0, 1.0, &THERE_AND_BACK, k as f64 / 30.0 - 7.0 / 3.0);
        let shown = f64::from(s.shows(k).unwrap_or(0));
        assert!((at * 30.0 - 1e-6).floor() == shown || (at * 30.0 + 1e-6).floor() == shown, "frame {k}: {shown}, {}", at * 30.0);
        close(s.hears(k as f64 / 30.0).or(Some(0.0)), at);
    }
    // Taken away and put back by undo with all it had.
    let whole = s.hash();
    s.edit(json!([{ "op": "remove_clip", "id": "a" }]));
    s.undo();
    assert_eq!(s.hash(), whole);
}

#[test]
fn without_a_duration_it_takes_half_a_second_or_what_there_is() {
    let mut s = six("short");
    let fast = json!({ "op": "set_speed", "clip": "a", "speed": 2, "at": 3 });
    let done = s.edit(json!([fast]));
    assert!(done["notes"].to_string().contains("from 3 to 3.5 s, and stays at it until its end. It is 4.625 s long now and ends at 4.625 s. No duration was given, so the ramp takes 0.5 s"), "{}", done["notes"]);
    in_place(&mut s, &[89, 97, 104, 105, 120, 138], |t| expected(0.0, 1.0, &[(3.0, 0.5, 2.0)], t));
    s.undo();
    // 0.3 s of the source are 0.2 s of a ramp from 1 to 2: at its end the clip ends.
    let done = s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": 2, "at": "57/10" }]));
    assert!(done["notes"].to_string().contains("so the ramp takes 0.2 s, all there is room for"), "{}", done["notes"]);
    assert_eq!(of(&mut s, "a")["duration"], "59/10");
    s.undo();
    // One that is asked for and does not fit is refused, with what does.
    s.refused(ramp(json!(2), json!(5), json!(1)), "give duration 2/3 or less, or begin sooner");
    s.edit(json!([ramp(json!(2), json!(5), json!("2/3"))]));
    assert_eq!(of(&mut s, "a")["duration"], "17/3");
}

#[test]
fn a_ramp_is_replaced_taken_away_and_put_between_others() {
    let mut s = six("between");
    s.edit(there_and_back());
    let two = s.hash();
    // Another in the place of the first: the second stays on its place in the file, 33/8 s.
    s.edit(json!([ramp(json!("1/2"), json!(3), json!(1))]));
    // 3/4 s are covered by 4 s, and 3/8 s take 3/4 s more.
    let now = [(3.0, 1.0, 0.5), (4.75, 1.0, 1.0)];
    in_place(&mut s, &[89, 100, 125, 142, 150, 165, 180], |t| expected(0.0, 1.0, &now, t));
    s.edit(json!([ramp(json!("1/4"), json!(3), json!(1))]));
    // The second begins at 6 s once more, but goes up from 1/4 again: all as it was.
    assert_eq!(s.hash(), two);
    // One between them, and what is behind it goes on from there.
    s.edit(json!([ramp(json!(2), json!("9/2"), json!("1/10"))]));
    let c = of(&mut s, "a");
    let ramps = c["ramps"].as_array().unwrap();
    assert_eq!((ramps.len(), &ramps[2]["from"], &ramps[2]["to"]), (3, &json!("33/8"), &json!("1")));
    s.undo();
    // To the speed it had before: that ramp is gone, and so is the next, which would go from 1 to 1.
    let done = s.edit(json!([ramp(json!(1), json!(3), json!(1))]));
    assert!(done["notes"].to_string().contains("has no ramp at 3 s any more"), "{}", done["notes"]);
    let c = of(&mut s, "a");
    assert_eq!((c.get("ramps"), &c["duration"]), (None, &json!("6")));
    s.undo();
    // Inside one there is no other.
    s.refused(ramp(json!(3), json!("7/2"), json!("1/4")), "is on its way to speed 1/4 from 3 to 4 s: begin at 4 s or later, or begin at 3 s");
    // And none that leaves too little for the next.
    s.refused(ramp(json!(4), json!(4), json!(1)), "before the next ramp, to speed 1, begins");
}

#[test]
fn what_cannot_ramp_says_why() {
    let mut s = six("not");
    s.refused(json!({ "op": "set_speed", "clip": "a", "at": 3, "duration": 1 }), "with at give speed too");
    s.refused(json!({ "op": "set_speed", "clip": "a", "at": 3, "speed": 2, "sound": "pause" }), "sound is for a frame that is held");
    s.refused(ramp(json!(-1), json!(3), json!(1)), "only forwards");
    s.refused(ramp(json!(101), json!(3), json!(1)), "from 1/100 to 100");
    s.refused(ramp(json!(2), json!(3), json!(0)), "duration must be greater than zero");
    s.refused(json!({ "op": "set_speed", "clip": "a", "at": 3, "speed": 2, "pitch": "keep" }), "only pitch \"follow\"");
    s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": -1 }]));
    s.refused(ramp(json!(2), json!(3), json!(1)), "only forwards");
    s.undo();
    s.edit(json!([{ "op": "set_speed", "clip": "a-sound", "speed": 2 }]));
    s.undo();
    // Linked, and not at one speed: neither can follow the other.
    s.edit(json!([{ "op": "link_clips", "clips": ["a", "a-sound"], "linked": false }, { "op": "set_speed", "clip": "a-sound", "speed": 2 }, { "op": "link_clips", "clips": ["a", "a-sound"] }]));
    s.refused(ramp(json!(2), json!(3), json!(1)), "does not go at the same speed all through: unlink it");
    s.undo();
    s.edit(there_and_back());
    s.refused(json!({ "op": "take_out", "stretches": [[1, 2]], "clips": ["a"] }), "has speed ramps, and taking a part out of it is not possible yet");
}

#[test]
fn sound_that_begins_later_or_ends_sooner_stays_with_its_picture() {
    // The sound from 3.4 s, inside the first ramp of the film to be, to 5 s of the file.
    let mut s = six("split-edit");
    s.edit(json!([{ "op": "trim_clip", "id": "a-sound", "edge": "start", "to": "17/5", "alone": true }, { "op": "trim_clip", "id": "a-sound", "edge": "end", "to": 5, "alone": true }]));
    let before = s.hash();
    let done = s.edit(there_and_back());
    let place = |t: f64| expected(0.0, 1.0, &THERE_AND_BACK, t);
    for k in [105, 112, 118, 140, 183, 200, 214] {
        let t = k as f64 / 30.0;
        let heard = s.hears(t);
        match place(t) {
            at if at > 3.401 && at < 4.999 => assert!(heard.is_some_and(|h| (h - at).abs() < 1e-4), "at {t} s: {heard:?}, not {at}"),
            _ => assert_eq!(heard, None, "at {t} s: {done}"),
        }
    }
    assert_eq!(ALL.map(|k| s.shows(k)).len(), 16);
    in_place_picture(&mut s, place);
    s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": 1 }]));
    let sound = of(&mut s, "a-sound");
    let near = |v: &Value, want: f64| { let t: Vec<f64> = v.as_str().unwrap().split('/').map(|n| n.parse().unwrap()).collect(); assert!((t[0] / t.get(1).unwrap_or(&1.0) - want).abs() < 2e-5, "{v}, not {want}") };
    near(&sound["start"], 3.4);
    near(&sound["duration"], 1.6);
    s.undo();
    s.undo();
    assert_eq!(s.hash(), before);
}

fn in_place_picture(s: &mut Studio, place: impl Fn(f64) -> f64) {
    for k in ALL {
        let at = place(k as f64 / 30.0) * 30.0;
        let shown = f64::from(s.shows(k).unwrap_or(0));
        assert!((at - 1e-6).floor() == shown || (at + 1e-6).floor() == shown, "frame {k}: {shown}, not {at}");
    }
}

#[test]
fn keys_fades_and_levels_stay_on_what_they_were_on() {
    let mut s = six("places");
    s.edit(json!([{ "op": "set_keyframes", "clip": "a", "property": "opacity", "keys": [{ "at": 1, "value": 0.2 }, { "at": "7/2", "value": 1 }, { "at": 5, "value": 0.5 }] },
        { "op": "set_gain", "clip": "a-sound", "id": "g", "start": "13/4", "end": "9/2", "gain_db": -6, "ramp": "1/4" }, { "op": "set_fade", "clip": "a-sound", "fade_in": "1/2", "fade_out": 1 }]));
    s.edit(there_and_back());
    let clip = of(&mut s, "a");
    let time = |v: &Value| { let t: Vec<f64> = v.as_str().unwrap().split('/').map(|n| n.parse().unwrap()).collect(); t[0] / t.get(1).unwrap_or(&1.0) };
    let place = |t: f64| expected(0.0, 1.0, &THERE_AND_BACK, t);
    for (key, was) in clip["keyframes"][0]["keys"].as_array().unwrap().iter().zip([1.0, 3.5, 5.0]) {
        assert!((place(time(&key["at"])) - was).abs() < 3e-6, "{key} was at {was}");
    }
    let sound = of(&mut s, "a-sound");
    let g = &sound["gains"][0];
    assert!((place(time(&g["offset"])) - 3.25).abs() < 3e-6 && (place(time(&g["offset"]) + time(&g["duration"])) - 4.5).abs() < 3e-6, "{g}");
    assert_eq!((&sound["fade_in"], &sound["fade_out"]), (&json!("1/2"), &json!("1")));
    s.ws.project_replay(P).unwrap();
}

#[test]
fn a_ramped_clip_goes_at_one_speed_backwards_or_holds_a_frame() {
    let mut s = six("after");
    s.edit(there_and_back());
    let whole = s.hash();
    // How long it is to last: all of its file in 3 s.
    let done = s.edit(json!([{ "op": "set_speed", "clip": "a", "duration": 3 }]));
    assert!(done["notes"].to_string().contains("its speed ramps are gone"), "{done}");
    let c = of(&mut s, "a");
    assert_eq!((&c["speed"], &c["duration"], c.get("ramps")), (&json!("2"), &json!("3"), None));
    s.undo();
    s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": -1 }]));
    assert_eq!([1, 30, 179].map(|k| s.shows(k)), [178, 149, 0].map(|n: u8| (n > 0).then_some(n)));
    s.undo();
    assert_eq!(s.hash(), whole);
    // A frame held in the middle of a ramp, over the sound and with it.
    for sound in ["on", "pause"] {
        s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": 0, "at": "7/2", "duration": "1/2", "sound": sound }]));
        let held = (expected(0.0, 1.0, &THERE_AND_BACK, 3.5) * 30.0) as u8;
        assert_eq!([105, 119].map(|k| s.shows(k)), [Some(held); 2], "{sound}");
        assert!(of(&mut s, "a-hold").get("ramps").is_none());
        let on = if sound == "on" { 4.5 } else { 4.0 };
        assert_eq!(s.shows(135), Some((expected(0.0, 1.0, &THERE_AND_BACK, on) * 30.0) as u8), "{sound}");
        close(s.hears(4.5), expected(0.0, 1.0, &THERE_AND_BACK, on));
        s.undo();
    }
    assert_eq!(s.hash(), whole);
}

#[test]
fn what_follows_makes_room() {
    let mut s = Studio::new("room");
    let media = s.media.clone();
    s.edit(json!([{ "op": "add_clip", "id": "b", "media": media, "stream": "video", "track": 0, "start": 4, "source_in": 1, "duration": 1, "sound": 0 },
        { "op": "add_transition", "id": "t", "transition": "dissolve", "from": "a", "to": "b", "before": "1/6", "after": "1/6" }]));
    let slow = ramp(json!("1/2"), json!(1), json!(1));
    // 3/4 s of the ramp, and 9/4 s that take twice as long.
    s.refused(slow.clone(), "needs 5/2 s more room before clip \"b\" at 4 s. Give push true");
    let mut op = slow;
    op["push"] = json!(true);
    s.edit(json!([op]));
    assert_eq!((&of(&mut s, "b")["start"], &of(&mut s, "b-sound")["start"]), (&json!("13/2"), &json!("13/2")));
    // The dissolve plays both on, each at its own speed.
    assert!(s.ws.render_verify(P, Some(s.head), None, None).unwrap().identical);
}

#[test]
fn an_export_the_live_preview_and_other_editors_get_it() {
    let mut s = six("export");
    s.edit(there_and_back());
    assert!(s.ws.render_verify(P, Some(s.head), None, None).unwrap().identical);
    s.ws.render_range_clean(P, "c.mkv", None, None, None, false, true).unwrap();
    let film = ffmpeg(&s.root.0, &["-i", "c.mkv", "-map", "0:v:0", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
    assert_eq!(film.len(), 248 * W * H * 3);
    for k in 0..248 {
        let at = expected(0.0, 1.0, &THERE_AND_BACK, k as f64 / 30.0) * 30.0;
        let shown = f64::from(film[(k * W * H + H / 2 * W + W / 2) * 3 + 1]);
        assert!((at - 1e-6).floor() == shown || (at + 1e-6).floor() == shown, "frame {k}: {shown}, not {at}");
    }
    // The export mixes in blocks and a player in windows: the same samples.
    let sound = ffmpeg(&s.root.0, &["-i", "c.mkv", "-map", "0:a:0", "-f", "f32le", "-c:a", "pcm_f32le", "-"]);
    let sound: Vec<u32> = sound.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
    assert_eq!(sound.len(), 248 * 1600 * 2);
    for (first, of) in [0usize, 143_000, 168_000, 191_000, 287_000, 311_000, 380_000].into_iter().zip(stretches(&mut s)) {
        assert!(of.iter().enumerate().all(|(i, (l, r))| (sound[(first + i) * 2], sound[(first + i) * 2 + 1]) == (*l, *r)), "from {first}");
    }
    let film = s.ws.live_film(P, None).unwrap();
    for k in [30, 97, 111, 150, 190, 200, 240] {
        let at = (expected(0.0, 1.0, &THERE_AND_BACK, k as f64 / 30.0) * 30.0 + 1e-6).floor() as u8;
        let live = s.ws.live_frame(&film, k, (W as u32, H as u32)).unwrap();
        assert!(live[(H / 2 * W + W / 2) * 4 + 1].abs_diff(at) <= 1, "frame {k} live");
    }
    s.ws.live_rest();
    let report = s.call("timeline_export", json!({ "output": "cut.otio" })).unwrap();
    assert!(report.to_string().contains("with 2 speed ramps") && report.to_string().contains("average speed instead, 0.727"), "{report}");
    let otio = std::fs::read_to_string(s.root.0.join("cut.otio")).unwrap();
    assert!(otio.contains("LinearTimeWarp.1") && otio.contains("0.727"));
}

#[test]
fn files_at_other_rates_keep_sound_and_picture_together() {
    let mut s = Studio::new("rates");
    // Its clock begins at some time of its own.
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "color=black:s=160x90:r=24:d=40,format=gbrp,geq=r='mod(N,120)*2':g='mod(N,120)':b=0", "-f", "lavfi", "-i", "aevalsrc='t/64|0.4*sin(t*2200)':s=44100:d=40", "-c:v", "ffv1", "-pix_fmt", "bgr0", "-c:a", "pcm_f32le", "other.mov"]);
    let other = s.call("media_import", json!({ "path": "other.mov" })).unwrap()["hash"].clone();
    s.edit(json!([{ "op": "remove_clip", "id": "a" }, { "op": "add_clip", "id": "a", "media": other, "stream": "video", "track": 0, "start": "1001/3000", "source_in": "5/3", "duration": 38, "sound": 0 },
        { "op": "set_speed", "clip": "a", "speed": 3, "at": 2, "duration": 2 }, { "op": "set_speed", "clip": "a", "speed": "2/7", "at": 9, "duration": "3/2" }]));
    let start = 1001.0 / 3000.0;
    let place = |t: f64| expected(5.0 / 3.0, 1.0, &[(2.0 - start, 2.0, 3.0), (9.0 - start, 1.5, 2.0 / 7.0)], t - start);
    for k in [20, 60, 75, 90, 119, 130, 260, 270, 290, 314, 320, 600] {
        let t = k as f64 / 30.0;
        let shown = s.shows(k).map_or(0, i64::from);
        assert_eq!(shown, (place(t) * 24.0 + 1e-6).floor() as i64 % 120, "frame {k}");
        let v = f64::from(s.samples((t * 48000.0).round() as i64, 1)[0].0) * 64.0;
        assert!((v - place(t)).abs() < 1e-3, "at {t}: {v}, not {}", place(t));
    }
    // Windows of any size, whether they are read from the cache, from the start, or by a player that jumps.
    let whole = s.ws.render_pcm_window(P, s.head, 90_000, 48_000, None, None, true).unwrap().pcm;
    for first in [0i64, 9_999, 30_003, 45_000] {
        let part = s.ws.render_pcm_window(P, s.head, 90_000 + first, 3_000, None, None, false).unwrap().pcm;
        assert!(whole[first as usize / 3 * 32..][..32_000] == part[..], "from {first}");
    }
    assert!(s.ws.render_verify(P, Some(s.head), None, None).unwrap().identical);
}

#[test]
fn a_matte_and_captions_go_along_with_the_source() {
    let mut s = six("source");
    // Everything shows up to 3.5 s of the matte, and nothing from there on.
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "color=white:s=160x90:r=30:d=6,format=gray,geq=lum='if(lt(N,105),255,0)'", "-c:v", "ffv1", "matte.mov"]);
    let matte = s.call("media_import", json!({ "path": "matte.mov" })).unwrap()["hash"].clone();
    s.edit(json!([{ "op": "set_mask", "clip": "a", "mask": { "matte": matte } }, { "op": "add_cue", "id": "one", "start": 1, "end": 2, "text": "one" }, { "op": "add_cue", "id": "two", "start": 4, "end": 5, "text": "two" }]));
    let done = s.edit(there_and_back());
    assert!(done["notes"].to_string().contains("1 captions, the first at 4 s, are no longer over what they were"), "{}", done["notes"]);
    let red = |s: &mut Studio, k: i64| s.ws.render_frame_pixels_clean(P, None, k).unwrap().1[(H / 2 * W + W / 2) * 3];
    let gone = (90..125).find(|k| red(&mut s, *k) == 0).unwrap();
    let first = (90..125).find(|k| (expected(0.0, 1.0, &THERE_AND_BACK, *k as f64 / 30.0) * 30.0 + 1e-6).floor() >= 105.0).unwrap();
    assert_eq!(gone, first);
    // It is known to who opens the project next.
    let status = s.call("project_status", json!({ "detail": "start" })).unwrap().to_string();
    assert!(status.contains(r#""ramps":[{"at":"3","duration":"1","to":"1/4"}"#), "{status}");
}

#[test]
fn many_ramps_cut_anywhere_are_the_same_film() {
    let mut s = six("many");
    // Six ramps one after the other, some that meet, and none with a length in whole frames.
    let ramps = [("3/7", "1/3", "5/2"), ("23/30", "2/11", "1/3"), ("3/2", "1/9", "3"), ("2", "1", "2/5"), ("3", "9/20", "1/100"), ("5", "1/7", "7/5")];
    let ops: Vec<Value> = ramps.iter().map(|(at, lasts, to)| ramp(json!(to), json!(at), json!(lasts))).collect();
    s.edit(json!(ops));
    let number = |t: &str| { let t: Vec<f64> = t.split('/').map(|n| n.parse().unwrap()).collect(); t[0] / t.get(1).unwrap_or(&1.0) };
    let all: Vec<(f64, f64, f64)> = ramps.iter().map(|(at, lasts, to)| (number(at), number(lasts), number(to))).collect();
    let length = number(of(&mut s, "a")["duration"].as_str().unwrap());
    assert!((expected(0.0, 1.0, &all, length) - 6.0).abs() < 1e-5);
    let sound = |s: &mut Studio| (0..5).flat_map(|n| s.samples(n * 48_000, 48_000)).collect::<Vec<_>>();
    let frames: Vec<i64> = (0..(length * 30.0) as i64).step_by(3).collect();
    in_place(&mut s, &frames, |t| expected(0.0, 1.0, &all, t));
    let (shown, heard) = (frames.iter().map(|k| s.shows(*k)).collect::<Vec<_>>(), sound(&mut s));
    // Seven cuts at places a number after a number gives, each in whichever part is there.
    let mut seed = 7u64;
    let mut parts = vec![("a".to_string(), 0.0)];
    for n in 0..7 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        let at = 1 + (seed >> 33) as i64 % ((length * 1000.0) as i64 - 2);
        let part = parts.iter().filter(|p| p.1 < at as f64 / 1000.0).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap().0.clone();
        s.edit(json!([{ "op": "split_clip", "id": part, "at": format!("{at}/1000"), "new_id": format!("p{n}") }]));
        parts.push((format!("p{n}"), at as f64 / 1000.0));
    }
    assert_eq!(frames.iter().map(|k| s.shows(*k)).collect::<Vec<_>>(), shown, "{parts:?}");
    let now = sound(&mut s);
    let differs = now.iter().zip(&heard).position(|(a, b)| (a.0.to_bits(), a.1.to_bits()) != (b.0.to_bits(), b.1.to_bits()));
    assert_eq!(differs, None, "{parts:?}");
    s.ws.project_replay(P).unwrap();
}

/// Frame after frame as a player asks for them, from a file with a key frame every ten seconds: slow, fast and
/// slow again, and no decoder is started for a ramp.
#[test]
fn a_live_preview_plays_through_ramps() {
    let mut s = Studio::new("live");
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "color=black:s=320x180:r=30:d=20,format=gray,geq=lum='16+mod(N,50)*4'", "-c:v", "libx264", "-preset", "veryfast", "-crf", "8", "-g", "300", "-keyint_min", "300", "-sc_threshold", "0", "-bf", "3", "-pix_fmt", "yuv420p", "long.mp4"]);
    let long = s.call("media_import", json!({ "path": "long.mp4" })).unwrap()["hash"].clone();
    s.edit(json!([{ "op": "remove_clip", "id": "a" }, { "op": "add_clip", "id": "a", "media": long, "stream": "video", "track": 0, "start": 0, "duration": 20 },
        ramp(json!("1/4"), json!(1), json!(1)), ramp(json!(3), json!(3), json!(1)), ramp(json!(1), json!(7), json!("1/2"))]));
    let place = |t: f64| expected(0.0, 1.0, &[(1.0, 1.0, 0.25), (3.0, 1.0, 3.0), (7.0, 0.5, 1.0)], t);
    let film = s.ws.live_film(P, None).unwrap();
    s.ws.watch_live();
    let level = |rgb: &[u8], bytes: usize| i32::from(rgb[(H / 2 * W + W / 2) * bytes]);
    let mut started = 0;
    for k in 0..270 {
        let live = s.ws.live_frame(&film, k, (W as u32, H as u32)).unwrap();
        if k == 0 {
            started = s.ws.frame_decoders_started();
        }
        if k % 10 == 0 {
            s.ws.live_ahead(&film, k, || false).unwrap();
        }
        let n = (place(k as f64 / 30.0) * 30.0 + 1e-6).floor() as i32 % 50;
        let want = 16 + n * 4;
        assert!((level(&live, 4) - want).abs() <= 1, "frame {k}: {}, not {want}", level(&live, 4));
    }
    assert_eq!(s.ws.frame_decoders_started(), started, "one decoder all through");
    s.ws.live_rest();
}

fn time(v: &Value) -> f64 {
    let t: Vec<f64> = v.as_str().unwrap().split('/').map(|n| n.parse().unwrap()).collect();
    t[0] / t.get(1).unwrap_or(&1.0)
}

#[test]
fn a_ramp_that_was_trimmed_off_is_as_if_it_were_not_there() {
    let mut s = six("hidden");
    s.edit(there_and_back());
    s.edit(json!([{ "op": "trim_clip", "id": "a", "edge": "end", "to": 5 }]));
    // An eighth of a second of the file is left at 9/2 s.
    s.refused(ramp(json!("1/2"), json!("9/2"), json!(1)), "before the clip ends: give duration 1/3 or less");
    let done = s.edit(json!([ramp(json!("1/2"), json!("9/2"), json!("1/6"))]));
    let notes = done["notes"].to_string();
    assert!(notes.contains("from 4.5 to 4.667 s, and stays at it until its end") && !notes.contains("its ramp to"), "{notes}");
    s.undo();
    // Without a duration it ends with the clip.
    s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": 2, "at": "49/10" }]));
    let c = of(&mut s, "a");
    let ends = time(&c["ramps"][1]["at"]) + time(&c["ramps"][1]["duration"]);
    assert!((ends - time(&c["duration"])).abs() < 1e-5, "{c}");
    s.undo();
    // The other side of a cut: a part before all ramps, and one that only had them.
    s.edit(json!([{ "op": "split_clip", "id": "a", "at": 2, "new_id": "b" }]));
    let done = s.edit(json!([ramp(json!(2), json!(1), json!("1/3"))]));
    assert!(done["notes"].to_string().contains("stays at it until its end. It is 1.583 s long now"), "{}", done["notes"]);
    let status = s.call("project_status", json!({ "detail": "start" })).unwrap();
    let ramps = |id: &str| status["clips"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap()["ramps"].as_array().map_or(0, Vec::len);
    assert_eq!((ramps("a"), ramps("b")), (1, 1), "{status}");
    s.ws.project_replay(P).unwrap();
}

#[test]
fn a_part_cut_inside_a_ramp_lasts_exactly_as_long_as_it_is_to() {
    let mut s = six("lasts");
    s.edit(json!([{ "op": "set_gain", "clip": "a-sound", "id": "g", "start": 1, "end": 6, "gain_db": -6, "ramp": "1/4" }, { "op": "set_fade", "clip": "a-sound", "fade_out": 2 }]));
    s.edit(there_and_back());
    s.edit(json!([{ "op": "split_clip", "id": "a", "at": "101/30", "new_id": "b" }]));
    let whole = s.hash();
    for lasts in ["1", "2", "5/2", "3"] {
        let cut = expected(0.0, 1.0, &THERE_AND_BACK, 101.0 / 30.0);
        for (id, sound, from, until) in [("a", "a-sound", 0.0, cut), ("b", "b-sound", cut, 6.0)] {
            let done = s.edit(json!([{ "op": "set_speed", "clip": id, "duration": lasts }]));
            let (c, heard) = (of(&mut s, id), of(&mut s, sound));
            assert_eq!((&c["duration"], &heard["duration"]), (&json!(lasts), &json!(lasts)), "{done}");
            assert!((time(&c["speed"]) * time(&json!(lasts)) - (until - from)).abs() < 2e-6, "{c}");
            s.undo();
        }
    }
    // At one speed first, it is the same.
    s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": 1 }, { "op": "set_speed", "clip": "a", "duration": 2 }]));
    assert_eq!(of(&mut s, "a")["duration"], "2");
    s.undo();
    assert_eq!(s.hash(), whole);
    s.ws.project_replay(P).unwrap();
}

#[test]
fn any_length_can_be_asked_of_a_cut_part_and_one_after_the_other() {
    let mut s = six("any");
    s.edit(there_and_back());
    // Places in a ramp with a small fraction too, and lengths of whole frames.
    for at in ["31/10", "7/2", "101/30"] {
        s.edit(json!([{ "op": "split_clip", "id": "a", "at": at, "new_id": "b" }]));
        let steps = s.head;
        for k in (40..240).step_by(17) {
            let lasts = Time::new(k, 30).unwrap().to_string();
            for id in ["a", "b"] {
                // On what the one before it made, without undo: `a` may only not run into `b`.
                s.edit(json!([{ "op": "set_speed", "clip": id, "duration": lasts, "push": true }]));
                assert_eq!(of(&mut s, id)["duration"], json!(lasts), "{id} cut at {at}");
            }
        }
        s.head = s.call("edit_undo", json!({ "expected_revision": s.head, "to": steps - 1 })).unwrap()["revision"].as_i64().unwrap();
    }
    s.undo();
    // A fade that is as long as the clip stays so.
    let mut s = six("fade");
    s.edit(json!([{ "op": "set_fade", "clip": "a-sound", "fade_in": 5 }, ramp(json!("1/4"), json!(3), json!(1))]));
    s.edit(json!([{ "op": "trim_clip", "id": "a", "edge": "end", "to": "101/30" }]));
    s.edit(json!([{ "op": "set_speed", "clip": "a", "duration": 2 }]));
    assert_eq!((&of(&mut s, "a-sound")["duration"], &of(&mut s, "a-sound")["fade_in"]), (&json!("2"), &json!("2")));
}

#[test]
fn a_part_behind_a_ramp_is_told_with_the_speed_it_has() {
    let mut s = six("part");
    s.edit(there_and_back());
    s.edit(json!([{ "op": "split_clip", "id": "a", "at": 5, "new_id": "b" }, { "op": "split_clip", "id": "b", "at": "11/2", "new_id": "c" }]));
    let status = s.call("project_status", json!({ "detail": "start" })).unwrap();
    let told = |id: &str| { let c = status["clips"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap(); (c["speed"].clone(), c["ramps"].as_array().map_or(0, Vec::len)) };
    assert_eq!([told("a"), told("b"), told("c")], [(Value::Null, 1), (json!("1/4"), 0), (json!("1/4"), 1)], "{status}");
    // Sound that begins behind the ramp has the speed the ramp goes to.
    let mut s = six("behind");
    s.edit(json!([{ "op": "trim_clip", "id": "a-sound", "edge": "start", "to": 5, "alone": true }]));
    let notes = s.edit(json!([ramp(json!("1/4"), json!(3), json!(1))]))["notes"].to_string();
    assert!(notes.contains("is lower with its speed"), "{notes}");
    s.undo();
    s.undo();
    s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": 2 }]));
    s.edit(json!([{ "op": "trim_clip", "id": "a-sound", "edge": "start", "to": 2, "alone": true }]));
    let notes = s.edit(json!([ramp(json!("1/2"), json!(1), json!("1/2"))]))["notes"].to_string();
    assert!(notes.contains("is lower with its speed"), "{notes}");
}

#[test]
fn a_ramp_behind_the_end_that_has_no_place_any_more_goes() {
    let mut s = six("dropped");
    s.edit(there_and_back());
    s.edit(json!([ramp(json!("1/4"), json!(7), json!(1))]));
    s.edit(json!([{ "op": "trim_clip", "id": "a", "edge": "end", "to": 5 }]));
    s.edit(json!([ramp(json!(2), json!("9/2"), json!("1/20"))]));
    assert_eq!(s.clips().iter().find(|c| c["id"] == "a").unwrap()["ramps"].as_array().unwrap().len(), 3);
    s.ws.project_replay(P).unwrap();
}

#[test]
fn keys_that_went_through_a_ramp_do_not_block_a_speed() {
    let mut s = six("keys");
    s.edit(json!([{ "op": "set_keyframes", "clip": "a", "property": "opacity", "keys": [{ "at": 1, "value": 0.2 }, { "at": "7/2", "value": 1 }, { "at": 5, "value": 0.5 }] }]));
    s.edit(there_and_back());
    for first in [json!(1), json!(null)] {
        if !first.is_null() {
            s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": first }]));
        }
        for speed in ["3", "7", "3/2", "-1", "-7/3"] {
            s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": speed }]));
            let pace = time(&json!(speed)).abs();
            let c = of(&mut s, "a");
            let keys: Vec<f64> = c["keyframes"][0]["keys"].as_array().unwrap().iter().map(|k| time(&k["at"])).collect();
            let at = |was: f64| if speed.starts_with('-') { (6.0 - was) / pace } else { was / pace };
            for was in [1.0, 3.5, 5.0] {
                assert!(keys.iter().any(|k| (k - at(was)).abs() < 3e-6), "{was} at {speed}: {keys:?}");
            }
            s.undo();
        }
        if !first.is_null() {
            s.undo();
        }
    }
}

#[test]
fn a_refusal_inside_a_ramp_names_only_what_works() {
    let mut s = six("advice");
    s.edit(there_and_back());
    s.edit(json!([{ "op": "trim_clip", "id": "a", "edge": "start", "to": "7/2" }]));
    s.refused(ramp(json!(1), json!("7/2"), json!("1/4")), "from 3 to 4 s: begin at 4 s or later");
    let e = s.try_edit(json!([ramp(json!(1), json!("7/2"), json!("1/4"))])).unwrap_err();
    assert!(!e.message.contains("in the place of that"), "{e}");
}

#[test]
fn sound_that_is_over_before_the_ramp_has_no_pitch_to_tell_of() {
    let mut s = six("over");
    s.edit(json!([{ "op": "trim_clip", "id": "a-sound", "edge": "end", "to": 2, "alone": true }]));
    let done = s.edit(json!([ramp(json!("1/4"), json!(3), json!(1))]));
    assert!(!done["notes"].to_string().contains("pitch"), "{}", done["notes"]);
}

/// At a hundred times the speed each part of the sound reaches far back into the one before it.
#[test]
fn a_very_fast_ramp_reads_its_file_once() {
    let mut s = Studio::new("once");
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "sine=f=300:r=96000:d=500", "-c:a", "flac", "long.flac"]);
    let long = s.call("media_import", json!({ "path": "long.flac" })).unwrap()["hash"].clone();
    s.edit(json!([{ "op": "remove_clip", "id": "a" }, { "op": "add_clip", "id": "a", "media": long, "stream": "audio", "track": 0, "start": 0, "duration": 500 }, ramp(json!(100), json!("1/2"), json!("1/2"))]));
    let before = s.ws.sound_decoders_started();
    s.ws.render_range_clean(P, "c.mkv", None, None, None, false, true).unwrap();
    assert_eq!(s.ws.sound_decoders_started() - before, 1);
}
