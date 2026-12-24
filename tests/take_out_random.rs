//! Random films, cut at random places and where a talk has fillers and pauses:
//! everything is still there or was told of, linked clips are in step, every
//! word that stays is whole, the film away from the cuts is what it was, the
//! list is the cut, and undo gives the very same state back. What is compared
//! is the state, evaluated at times, and no pixels. Needs ffmpeg.
//!
//! `TAKE_OUT_SEEDS=2000 cargo test --release --test take_out_random` does more
//! of it, `TAKE_OUT_FROM` begins at another seed.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::speech::{parakeet::Said, Ear};
use tomada::timeline::value_at;
use tomada::{audio, CacheConfig, Clip, KeyValue, Keyframes, Layer, SpeechOrder, State, Stream, TightenOrder, Time, Workspace};

const RATE: usize = 16000;
const RATES: [(i64, i64); 4] = [(25, 1), (30, 1), (30000, 1001), (24000, 1001)];
const TALKS: usize = 3;

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Dice(u64);

impl Dice {
    fn new(seed: u64) -> Dice {
        Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 >> 11
    }
    /// `from .. to`
    fn int(&mut self, from: i64, to: i64) -> i64 {
        from + (self.next() % (to - from) as u64) as i64
    }
    fn one_in(&mut self, n: i64) -> bool {
        self.int(0, n) == 0
    }
    fn of<T: Clone>(&mut self, all: &[T]) -> T {
        all[self.int(0, all.len() as i64) as usize].clone()
    }
}

fn t(n: i64, d: i64) -> Time {
    Time::new(n, d).unwrap()
}

fn secs(ms: i64) -> String {
    format!("{ms}/1000")
}

/// Says a word for each level of loudness, as many as there are.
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
            let n = ((high - 0.2) / 0.01).round() as usize;
            match out.last_mut().filter(|_| n == last) {
                Some(w) => w.end = i + 1,
                None => out.push(Said { text: self.0[n].into(), first: i, end: i + 1, sure: 0.95 }),
            }
            last = n;
        }
        Ok(out)
    }
}

/// Words of 240 to 480 ms with quiet of 0 to 1.6 s after each: some are fillers, some are named in phrases.
fn speech(dice: &mut Dice) -> (Vec<f32>, Vec<&'static str>) {
    let (mut pcm, mut said) = (vec![0.0f32; RATE], Vec::new());
    for _ in 0..34 {
        let word = dice.of(&["the", "house", "you", "know", "like", "uhm", "uh", "went", "home,", "you", "know"]);
        let high = 0.2 + 0.01 * said.len() as f32;
        pcm.extend((0..1280 * dice.int(3, 7)).flat_map(|n| [if n % 2 == 0 { high } else { -high }; 2]));
        let quiet = dice.of(&[0, 80, 160, 160, 240, 400, 800, 1600]);
        pcm.extend(vec![0.0; quiet * RATE / 1000 * 2]);
        said.push(word);
    }
    pcm.extend(vec![0.0; RATE]);
    (pcm, said)
}

struct Desk {
    root: Root,
    ws: Workspace,
    talks: Vec<(String, i64)>,
    away: String,
    music: String,
    photo: String,
}

impl Desk {
    fn new(name: &str) -> Desk {
        let dir = std::env::temp_dir().join(format!("tomada-take-out-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = Root(dir.canonicalize().unwrap());
        let ffmpeg = |args: &[&str]| assert!(Command::new("ffmpeg").current_dir(&root.0).args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).status().expect("run ffmpeg").success());
        let mut words = Vec::new();
        for n in 0..TALKS {
            let (pcm, said) = speech(&mut Dice::new(77 + n as u64));
            std::fs::write(root.0.join("talk.wav"), audio::wav(&pcm, RATE as u32)).unwrap();
            ffmpeg(&["-f", "lavfi", "-i", "testsrc2=size=32x18:rate=25:duration=60", "-i", "talk.wav", "-c:v", "ffv1", "-c:a", "pcm_s16le", "-shortest", &format!("talk{n}.mkv")]);
            words.push((said, (pcm.len() / 2 * 1000 / RATE) as i64 - 80));
        }
        ffmpeg(&["-f", "lavfi", "-i", "testsrc2=size=32x18:rate=30:duration=40", "-f", "lavfi", "-i", "sine=frequency=500:sample_rate=16000:duration=40", "-c:v", "ffv1", "-c:a", "pcm_s16le", "away.mkv"]);
        ffmpeg(&["-f", "lavfi", "-i", "sine=frequency=330:sample_rate=16000:duration=90", "-c:a", "pcm_s16le", "music.wav"]);
        ffmpeg(&["-f", "lavfi", "-i", "color=red:s=32x18:d=1", "-frames:v", "1", "photo.png"]);
        let mut ws = Workspace::with_cache(&root.0, CacheConfig::default()).unwrap();
        let mut desk: Option<(Vec<(String, i64)>, [String; 3])> = None;
        for (i, (n, d)) in RATES.into_iter().enumerate() {
            let p = format!("blank{i}.toma");
            ws.project_create_timeline(&p, 64, 36, t(n, d), Some(RATE as u32)).unwrap();
            let talks = words.iter().enumerate().map(|(k, (said, ms))| {
                let hash = ws.media_import(&p, &format!("talk{k}.mkv")).unwrap().hash;
                let heard = ws.transcribe_with(&p, &SpeechOrder { media: Some(hash.clone()), ..Default::default() }, &mut Reads(said.clone())).unwrap();
                assert_eq!(heard.said[0].words.len(), said.len());
                (hash, *ms)
            });
            let talks = talks.collect();
            let others = ["away.mkv", "music.wav", "photo.png"].map(|f| ws.media_import(&p, f).unwrap().hash);
            desk = Some((talks, others));
        }
        let (talks, [away, music, photo]) = desk.unwrap();
        Desk { root, ws, talks, away, music, photo }
    }
}

/// A film as it is built. An edit the engine refuses is left out: what matters is what comes of the others.
struct Film<'a> {
    desk: &'a mut Desk,
    name: String,
    head: i64,
}

impl Film<'_> {
    fn edit(&mut self, op: Value) -> bool {
        let ops: Vec<_> = serde_json::from_value(json!([op])).unwrap_or_else(|e| panic!("{e}: {op}"));
        match self.desk.ws.edit_apply(&self.name, self.head, &ops, None, None) {
            Ok(c) => {
                self.head = c.revision;
                true
            }
            Err(_) => false,
        }
    }
    fn state(&mut self) -> State {
        self.desk.ws.project_status(&self.name, None).unwrap().state
    }
}

fn ease(d: &mut Dice) -> Value {
    d.of(&[json!("linear"), json!("linear"), json!("ease_in"), json!("ease_out"), json!("smooth"), json!("back"), json!("spring"), json!("hold"), json!({ "cubic_bezier": [0.3, 1.5, 0.6, -0.4] }), json!({ "cubic_bezier": [0.9, 0.0, 0.1, 1.0] })])
}

fn keys(d: &mut Dice, lasts: i64, value: impl Fn(&mut Dice) -> Value) -> Vec<Value> {
    let mut at: Vec<i64> = (0..d.int(1, 7)).map(|_| d.int(-300, lasts + 300)).collect();
    at.sort_unstable();
    at.dedup();
    at.into_iter().map(|at| json!({ "at": secs(at), "value": value(d), "ease": ease(d) })).collect()
}

fn lane(d: &mut Dice, lasts: i64) -> (&'static str, Vec<Value>) {
    match d.int(0, 4) {
        0 => ("opacity", keys(d, lasts, |d| json!(d.int(0, 11) as f64 / 10.0))),
        1 => ("rotation", keys(d, lasts, |d| json!(d.int(-90, 90)))),
        2 => ("scale", keys(d, lasts, |d| json!(d.int(2, 30) as f64 / 10.0))),
        _ => ("position", keys(d, lasts, |d| json!({ "x": d.int(-50, 50), "y": d.int(-50, 50) }))),
    }
}

/// Several tracks of everything a film can have.
fn build(film: &mut Film, d: &mut Dice) -> Vec<String> {
    let mut at = d.of(&[0, 0, 1000]);
    let mut talks: Vec<String> = Vec::new();
    for n in 0..d.int(1, 4) {
        let (media, len) = d.of(&film.desk.talks);
        let from = d.int(0, len / 2);
        let lasts = d.int(3000, 12_000).min(len - from);
        let id = format!("talk{n}");
        if film.edit(json!({ "op": "add_clip", "id": id, "media": media, "stream": "video", "track": 0, "start": secs(at), "source_in": secs(from), "duration": secs(lasts), "sound": 0 })) {
            talks.push(format!("{id}-sound"));
            // Another file of the same moments that nobody linked.
            if d.one_in(6) {
                film.edit(json!({ "op": "add_clip", "id": format!("same{n}"), "media": media, "stream": "video", "track": 4, "start": secs(at + 500), "source_in": secs(from + 500), "duration": secs(lasts - 900) }));
            }
            if d.one_in(5) {
                film.edit(json!({ "op": "trim_clip", "id": id, "edge": "start", "to": secs(at + d.int(100, 900)), "alone": true }));
            }
            if d.one_in(5) {
                film.edit(json!({ "op": "set_fade", "clip": format!("{id}-sound"), "fade_in": secs(d.int(1, 900)), "fade_out": secs(d.int(1, 900)) }));
            }
            if d.one_in(3) {
                let (property, keys) = lane(d, lasts);
                film.edit(json!({ "op": "set_keyframes", "clip": id, "property": property, "keys": keys }));
            }
            if n > 0 && d.one_in(2) {
                film.edit(json!({ "op": "add_transition", "transition": "dissolve", "from": format!("talk{}", n - 1), "to": id, "before": secs(d.int(1, 600)), "after": secs(d.int(0, 600)) }));
            }
        }
        at += lasts + if d.one_in(3) { d.int(100, 1500) } else { 0 };
    }
    let film_ms = at;
    if d.one_in(8) {
        film.edit(json!({ "op": "set_speed", "clip": "talk0", "speed": d.of(&["-1", "3/2", "2/3"]) }));
    }

    // Pictures over it, with their sound or without, that go on through the cuts.
    let mut start = d.int(0, 4000);
    for n in 0..d.int(0, 5) {
        let lasts = d.int(300, 6000);
        let id = format!("away{n}");
        let sound = if d.one_in(2) { json!(2) } else { json!(false) };
        film.edit(json!({ "op": "add_clip", "id": id, "media": film.desk.away.clone(), "stream": "video", "track": 2, "start": secs(start), "source_in": secs(d.int(0, 20_000)), "duration": secs(lasts), "sound": sound }));
        for _ in 0..d.int(0, 3) {
            let (property, keys) = lane(d, lasts);
            film.edit(json!({ "op": "set_keyframes", "clip": id, "property": property, "keys": keys }));
        }
        if d.one_in(3) {
            film.edit(json!({ "op": "add_effect", "clip": id, "effect": "blur", "radius": 4, "id": "soft" }));
            let keys = keys(d, lasts, |d| json!(d.int(0, 30)));
            film.edit(json!({ "op": "set_keyframes", "clip": id, "property": "effect", "effect": "soft", "param": "radius", "keys": keys }));
        }
        if d.one_in(3) {
            film.edit(json!({ "op": "set_mask", "clip": id, "mask": { "path": "M0 0H32V18H0Z" } }));
            let keys = keys(d, lasts, |d| json!(d.int(0, 90)));
            film.edit(json!({ "op": "set_keyframes", "clip": id, "property": "mask", "param": "rotation", "keys": keys }));
        }
        match d.int(0, 8) {
            0 => drop(film.edit(json!({ "op": "set_speed", "clip": id, "speed": -1 }))),
            1 => drop(film.edit(json!({ "op": "set_speed", "clip": id, "speed": 0, "at": secs(start + lasts / 2), "duration": secs(d.int(100, 2000)) }))),
            2 => drop(film.edit(json!({ "op": "trim_clip", "id": format!("{id}-sound"), "edge": "start", "to": secs(start + lasts / 3), "alone": true }))),
            _ => {}
        }
        for g in 0..d.int(0, 3) {
            film.edit(json!({ "op": "set_gain", "clip": format!("{id}-sound"), "id": format!("g{g}"), "offset": secs(d.int(0, lasts)), "duration": secs(d.int(50, 2000)), "gain_db": d.int(-20, 6), "ramp": secs(d.of(&[0, 0, 40, 300])) }));
        }
        start += lasts + d.of(&[0, 0, 700, 3000]);
    }
    if d.one_in(3) {
        film.edit(json!({ "op": "add_clip", "id": "photo", "media": film.desk.photo.clone(), "stream": "video", "track": 3, "start": secs(d.int(0, film_ms)), "duration": secs(d.int(300, 5000)) }));
        let (property, keys) = lane(d, 3000);
        film.edit(json!({ "op": "set_keyframes", "clip": "photo", "property": property, "keys": keys }));
    }
    if d.one_in(2) {
        let from = d.int(0, 3000);
        film.edit(json!({ "op": "add_clip", "id": "bed", "media": film.desk.music.clone(), "stream": "audio", "track": 5, "start": secs(from), "duration": secs((film_ms - from).max(500)) }));
        film.edit(json!({ "op": "set_fade", "clip": "bed", "fade_in": secs(d.int(0, 900)), "fade_out": secs(d.int(0, 900)) }));
        let keys = keys(d, film_ms, |d| json!(d.int(-30, 6)));
        film.edit(json!({ "op": "set_keyframes", "clip": "bed", "property": "gain", "keys": keys }));
    }
    for n in 0..d.int(0, 5) {
        let id = format!("title{n}");
        let (from, lasts) = (d.int(0, film_ms), d.int(200, 7000));
        let mut op = json!({ "op": "add_text", "id": id, "text": "Kat was here", "font": "DM Sans 700", "size_px": 9, "x": 5, "y": 20 });
        let track = json!({ "amount": 1, "start": secs(d.int(0, lasts)), "duration": secs(d.of(&[0, 100, 600])), "stagger": secs(d.of(&[0, 0, 30])), "ease": "linear" });
        match d.int(0, 5) {
            0 => op["motion"] = json!({ "start": secs(from), "opacity": { "base": 0, "tracks": [track] } }),
            1 => op["word_times"] = json!([0, secs(d.int(0, lasts)), secs(lasts)]),
            2 => {
                (op["start"], op["duration"]) = (json!(secs(from)), json!(secs(lasts)));
                op["motion"] = json!({ "opacity": { "base": 0, "tracks": [track] } });
            }
            3 => op["start"] = json!(secs(from)),
            _ => (op["start"], op["duration"]) = (json!(secs(from)), json!(secs(lasts))),
        }
        if d.one_in(2) {
            op["group"] = json!(d.of(&["page", "page/card", "end"]));
        }
        film.edit(op);
        for _ in 0..d.int(0, 3) {
            let (property, keys) = lane(d, lasts);
            film.edit(json!({ "op": "set_keyframes", "layer": id, "property": property, "keys": keys }));
        }
    }
    for group in ["page", "page/card", "end"] {
        if d.one_in(2) {
            let (property, keys) = lane(d, film_ms);
            film.edit(json!({ "op": "set_group", "group": group, "keyframes": [{ "property": property, "keys": keys }] }));
        }
        if d.one_in(6) {
            film.edit(json!({ "op": "set_group", "group": group, "hidden": true }));
        }
    }
    let mut from = d.int(0, 1500);
    while from < film_ms && !d.one_in(12) {
        let lasts = d.int(200, 2500);
        film.edit(json!({ "op": "add_cue", "start": secs(from), "end": secs(from + lasts), "text": d.of(&["Uh", "The house", "went home", "[Laughter]"]) }));
        from += lasts + d.of(&[0, 40, 900]);
    }
    if d.one_in(3) {
        film.edit(json!({ "op": "group_range", "group": "part", "start": secs(d.int(0, film_ms / 2)), "end": secs(d.of(&[film_ms, film_ms * 3 / 4])), "split": d.one_in(2) }));
    }
    // Also those that a group cut in two.
    talks = film.state().timeline.unwrap().clips.iter().filter(|c| c.stream == Stream::Audio && talks.iter().any(|t| c.id.starts_with(t.trim_end_matches("-sound")) && c.track == 0)).map(|c| c.id.clone()).collect();
    talks.retain(|t| film.state().timeline.unwrap().clips.iter().any(|c| c.id == *t));
    talks
}

fn end(c: &Clip) -> Time {
    c.start.plus(c.duration).unwrap()
}

fn now(at: Time, gone: &[[Time; 2]]) -> Time {
    gone.iter().filter(|s| s[0] < at).fold(at, |out, [a, b]| out.minus(at.min(*b).minus(*a).unwrap()).unwrap())
}

/// The time that is at `at` then. At a cut that is the end of what went.
fn was(at: Time, gone: &[[Time; 2]]) -> Time {
    gone.iter().fold(at, |out, [a, b]| if *a <= out { out.plus(b.minus(*a).unwrap()).unwrap() } else { out })
}

fn near(a: KeyValue, b: KeyValue, by: f64) -> bool {
    let close = |a: f64, b: f64| (a - b).abs() <= by * (1.0 + a.abs().max(b.abs()));
    match (a, b) {
        (KeyValue::Number(a), KeyValue::Number(b)) => close(a, b),
        (KeyValue::Point { x, y }, KeyValue::Point { x: v, y: w }) => close(x, v) && close(y, w),
        (KeyValue::Number(a), KeyValue::Point { x, y }) | (KeyValue::Point { x, y }, KeyValue::Number(a)) => close(a, x) && close(a, y),
        (a, b) => a == b,
    }
}

/// Both lanes have the same value, where one is read at `a` and the other at `b`. A value out of what may be shown counts as the nearest that may.
fn same_lanes(old: &[Keyframes], a: Time, new: &[Keyframes], b: Time, what: &str) {
    assert_eq!(old.len(), new.len(), "{what}: a lane is gone");
    for (o, n) in old.iter().zip(new) {
        assert_eq!((o.property, &o.effect, o.param), (n.property, &n.effect, n.param));
        let shown = |v: KeyValue| match (o.property, v) {
            (tomada::Animated::Opacity, KeyValue::Number(v)) => KeyValue::Number(v.clamp(0.0, 1.0)),
            (tomada::Animated::Scale, KeyValue::Number(v)) => KeyValue::Number(v.max(0.01)),
            (tomada::Animated::Effect | tomada::Animated::Mask, KeyValue::Number(v)) => KeyValue::Number(v.max(0.0)),
            (_, v) => v,
        };
        let (was, is) = (shown(value_at(&o.keys, a).unwrap()), shown(value_at(&n.keys, b).unwrap()));
        assert!(near(was, is, 1e-5), "{what}: {:?} is {is:?} at {b} and was {was:?} at {a}\n{:?}\n{:?}", o.property, o.keys, n.keys);
    }
}

/// The level changes of a clip `at` seconds into it, in decibels.
fn level(c: &Clip, at: Time) -> f64 {
    let within = c.gains.iter().find(|g| g.offset <= at && at < g.offset.plus(g.duration).unwrap());
    let at = at.as_f64();
    within.map_or(0.0, |g| {
        let (into, whole) = (g.cut_before.as_f64() + at - g.offset.as_f64(), (g.cut_before.as_f64() + g.duration.as_f64() + g.cut_after.as_f64()));
        let ramp = g.ramp.as_f64();
        g.gain_db * if ramp == 0.0 { 1.0 } else { (into / ramp).min((whole - into) / ramp).clamp(0.0, 1.0) }
    })
}

/// Everything about the film after a cut that follows from the film before it. `cut`: the clips that were cut, all others went on.
fn check(old: &State, new: &State, gone: &[[Time; 2]], cut: &dyn Fn(&str) -> bool, may_lose: &dyn Fn(&str) -> bool) {
    let (was_tl, tl) = (old.timeline.as_ref().unwrap(), new.timeline.as_ref().unwrap());
    let hair = t(1, 500);
    for c in &was_tl.clips {
        assert!(tl.clips.iter().any(|n| n.id == c.id), "clip {:?} is gone", c.id);
    }
    assert_eq!(old.layers.iter().map(Layer::id).collect::<Vec<_>>(), new.layers.iter().map(Layer::id).collect::<Vec<_>>());
    let cues = |s: &State| s.timeline.as_ref().unwrap().captions.as_ref().map_or(Vec::new(), |c| c.cues.clone());
    for q in cues(old) {
        assert!(may_lose(&q.text) || cues(new).iter().any(|n| n.id == q.id && n.text == q.text), "caption {:?} {:?} is gone", q.id, q.text);
    }

    let film = was_tl.clips.iter().map(end).max().unwrap();
    let frames = now(film, gone).times(tl.frame_rate).unwrap().ceil() + 3;
    // Every frame, and a time in it that is on no grid.
    for n in 0..frames {
        let at = Time::int(n).over(tl.frame_rate).unwrap();
        let then = was(at, gone);
        // The last moment before a cut is where a key makes the jump.
        if gone.iter().any(|[a, _]| now(*a, gone) > at && now(*a, gone).minus(at).unwrap() <= hair) {
            continue;
        }
        let there = |s: &State, at: Time| -> Vec<Clip> { s.timeline.as_ref().unwrap().clips.iter().filter(|c| c.start <= at && at < end(c)).cloned().collect() };
        let (before, after) = (there(old, then), there(new, at));
        assert_eq!(before.len(), after.len(), "at {at} s, {then} s before: {:?} and {:?}", before.iter().map(|c| &c.id).collect::<Vec<_>>(), after.iter().map(|c| &c.id).collect::<Vec<_>>());
        for (o, n) in before.iter().zip(&after) {
            let what = format!("clip {:?} at {then} s, now {:?} at {at} s", o.id, n.id);
            assert_eq!((o.stream, o.track, &o.media, o.speed, &o.group, o.still), (n.stream, n.track, &n.media, n.speed, &n.group, n.still), "{what}");
            let (a, b) = (then.minus(o.start).unwrap(), at.minus(n.start).unwrap());
            if cut(&o.id) {
                if !o.still {
                    assert_eq!(o.source_at(a).unwrap(), n.source_at(b).unwrap(), "{what}: another moment of the recording");
                }
            } else {
                assert_eq!((n.id.as_str(), n.source_in, n.start), (o.id.as_str(), o.source_in, now(o.start, gone)), "{what}");
            }
            same_lanes(&o.keyframes, a, &n.keyframes, b, &what);
            assert!((level(o, a) - level(n, b)).abs() < 1e-6, "{what}: {} dB and was {}\n{:?}\n{:?}", level(n, b), level(o, a), o.gains, n.gains);
            assert_eq!((&o.effects, o.mask.is_some(), &o.transform, o.gain_db), (&n.effects, n.mask.is_some(), &n.transform, n.gain_db), "{what}");
            // Two that were linked are, and as far apart in their files as they were.
            for (p, q) in before.iter().zip(&after).filter(|(p, _)| p.id != o.id && p.link.is_some() && p.link == o.link) {
                assert_eq!(n.link, q.link, "{what} and {:?}", q.id);
                if !o.still && !p.still {
                    let apart = |c: &Clip, d: &Clip, at: Time| c.source_at(at.minus(c.start).unwrap()).unwrap().minus(d.source_at(at.minus(d.start).unwrap()).unwrap()).unwrap();
                    // One that is held stands while the other goes on.
                    assert!(o.speed != p.speed || apart(o, p, then) == apart(n, q, at), "{what} is out of step with {:?}", q.id);
                }
            }
        }
        for (o, n) in old.layers.iter().zip(&new.layers) {
            let what = format!("layer {:?} at {then} s, now {at} s", o.id());
            let time = |l: &Layer| l.time().unwrap_or((Time::ZERO, None));
            let ((from, lasts), (start, long)) = (time(o), time(n));
            let on = |from: Time, lasts: Option<Time>, at: Time| from <= at && lasts.is_none_or(|d| at < from.plus(d).unwrap());
            assert_eq!(on(from, lasts, then), on(start, long, at), "{what}");
            if !on(from, lasts, then) {
                continue;
            }
            let (a, b) = (then.minus(from).unwrap(), at.minus(start).unwrap());
            if let (Some(o), Some(n)) = (o.staging(), n.staging()) {
                same_lanes(&o.keyframes, a, &n.keyframes, b, &what);
            }
            if let (Layer::Text(o), Layer::Text(n)) = (o, n) {
                let come = |times: &[Time], at: Time| times.iter().filter(|w| **w <= at).count();
                assert_eq!(come(&o.word_times, a), come(&n.word_times, b), "{what}: the words that are there");
            }
            if let (Some(o), Some(n)) = (o.motion(), n.motion()) {
                for (o, n) in o.opacity.iter().flat_map(|c| &c.tracks).zip(n.opacity.iter().flat_map(|c| &c.tracks)) {
                    for letter in [0, 11] {
                        let along = |m: &tomada::MotionTrack, at: Time| {
                            let into = at.minus(m.start).unwrap().minus(m.stagger.times(Time::int(letter)).unwrap()).unwrap().as_f64();
                            if m.duration.is_zero() { f64::from(into >= 0.0) } else { (into / m.duration.as_f64()).clamp(0.0, 1.0) }
                        };
                        assert!((along(o, a) - along(n, b)).abs() < 1e-9, "{what}: the motion of letter {letter}");
                    }
                }
            }
        }
        for (o, n) in old.layer_groups.iter().zip(&new.layer_groups) {
            assert_eq!((&o.group, o.hidden), (&n.group, n.hidden));
            same_lanes(&o.keyframes, then, &n.keyframes, at, &format!("group {:?}", o.group));
        }
        let shown = |s: &State, at: Time| cues(s).iter().find(|q| q.start <= at && at < q.end).map(|q| q.id.clone());
        assert_eq!(shown(old, then), shown(new, at), "the caption at {then} s, now {at} s");
    }
    assert_eq!(old.layer_groups.len(), new.layer_groups.len());
}

fn seeds(most: u64) -> std::ops::Range<u64> {
    let of = |name: &str, or: u64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let from = of("TAKE_OUT_FROM", 0);
    from..from + of("TAKE_OUT_SEEDS", most)
}

fn film<'a>(desk: &'a mut Desk, seed: u64, d: &mut Dice) -> Film<'a> {
    let name = format!("film{seed}.toma");
    std::fs::copy(desk.root.0.join(format!("blank{}.toma", d.int(0, RATES.len() as i64))), desk.root.0.join(&name)).unwrap();
    Film { desk, name, head: 0 }
}

/// Any stretches at all, with any of the clips named.
#[test]
fn a_film_away_from_the_cuts_is_what_it_was() {
    let mut desk = Desk::new("any");
    let (mut done, mut again, mut refused) = (0, 0, std::collections::BTreeMap::<String, usize>::new());
    for seed in seeds(25) {
        let d = &mut Dice::new(seed + 1);
        let mut film = film(&mut desk, seed, d);
        let talks = build(&mut film, d);
        if talks.is_empty() {
            continue;
        }
        let (mut old, mut talks) = (film.state(), talks);
        let mut tl = old.timeline.clone().unwrap();
        let until = (tl.clips.iter().map(end).max().unwrap().as_f64() * 1000.0) as i64;
        for _ in 0..6 {
            // Several short ones, and at times one of whole frames that begins on none.
            let mut at = d.int(0, 3000);
            let mut gone: Vec<[Time; 2]> = Vec::new();
            for _ in 0..d.int(1, 7) {
                let a = t(at, 1000);
                let b = if d.one_in(2) { a.plus(Time::int(d.int(1, 30)).over(tl.frame_rate).unwrap()).unwrap() } else { t(at + d.int(1, 1200), 1000) };
                if b.as_f64() * 1000.0 < until as f64 {
                    gone.push([a, b]);
                }
                at = (b.as_f64() * 1000.0).ceil() as i64 + d.int(1, 3000);
            }
            if gone.is_empty() {
                continue;
            }
            let op = json!([{ "op": "take_out", "stretches": gone.iter().map(|s| s.map(|t| t.to_string())).collect::<Vec<_>>(), "clips": talks }]);
            let head = film.head;
            let made = match film.desk.ws.edit_apply(&film.name, head, &serde_json::from_value::<Vec<_>>(op).unwrap(), None, None) {
                Ok(made) => made,
                Err(e) => {
                    let why = ["fades there", "only there", "out of step", "the motion of", "is locked"].into_iter().find(|w| e.message.contains(w)).unwrap_or_else(|| panic!("seed {seed}: {e}"));
                    *refused.entry(why.into()).or_default() += 1;
                    assert_eq!(film.state(), old);
                    continue;
                }
            };
            done += 1;
            film.head = made.revision;
            let new = film.state();
            let through = |id: &str| cut_with(&tl.clips, &talks).contains(&id.to_string());
            // A clip that was cut and lay only there is told of; the tool leaves such a cut out.
            let told: Vec<String> = tl.clips.iter().filter(|c| through(&c.id) && gone.iter().any(|[a, b]| *a <= c.start && end(c) <= *b)).map(|c| c.id.clone()).collect();
            let note = made.notes.iter().find(|n| n.starts_with("gone with it"));
            assert!(note.is_some() != told.is_empty() && told.iter().take(1).all(|id| told.len() > 12 || note.unwrap().contains(&format!("{id:?}"))), "seed {seed}: {told:?} and {note:?}");
            let mut before = old.clone();
            before.timeline.as_mut().unwrap().clips.retain(|c| !told.contains(&c.id));
            let whole = |text: &str| cues_in(&old, &gone).contains(&text.to_string());
            let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(&before, &new, &gone, &through, &whole)));
            assert!(checked.is_ok(), "seed {seed}, {gone:?} of {:?}: {:?}", film.name, made.notes);
            film.head = film.desk.ws.edit_undo(&film.name, film.head).unwrap().revision;
            assert_eq!(film.state(), old, "seed {seed}: undo");
            // Every other time the next cut is made on top of this one.
            if d.one_in(2) {
                film.head = film.desk.ws.edit_redo(&film.name, film.head).unwrap().revision;
                assert_eq!(film.state(), new, "seed {seed}: redo");
                again += 1;
                tl = new.timeline.clone().unwrap();
                talks = tl.clips.iter().filter(|c| c.stream == Stream::Audio && c.track == 0).map(|c| c.id.clone()).collect();
                old = new;
                if talks.is_empty() {
                    break;
                }
            }
        }
        film.desk.ws.project_replay(&film.name).unwrap();
        let _ = std::fs::remove_file(film.desk.root.0.join(&film.name));
    }
    println!("{again} of the cuts have the next one on top");
    println!("{done} cuts checked, refused: {refused:?}");
    assert!(done > 0);
}

fn cues_in(s: &State, gone: &[[Time; 2]]) -> Vec<String> {
    let cues = s.timeline.as_ref().unwrap().captions.iter().flat_map(|c| &c.cues);
    cues.filter(|q| gone.iter().any(|[a, b]| *a <= q.start && q.end <= *b)).map(|q| q.text.clone()).collect()
}

/// The clips a cut of `named` goes through: what is linked with them, or the same recording in step, and so on.
fn cut_with(clips: &[Clip], named: &[String]) -> Vec<String> {
    let mut out: Vec<&Clip> = clips.iter().filter(|c| named.contains(&c.id)).collect();
    loop {
        let zero = |c: &Clip| c.start.as_f64() - c.source_in.as_f64() / c.speed.filter(|s| !s.is_zero()).map_or(1.0, |s| s.as_f64());
        let same = |a: &Clip, b: &Clip| a.link.is_some() && a.link == b.link || a.media == b.media && a.speed == b.speed && !b.still && a.start < end(b) && b.start < end(a) && (zero(a) - zero(b)).abs() < 1e-7;
        let Some(more) = clips.iter().find(|c| !out.iter().any(|o| o.id == c.id) && out.iter().any(|o| same(o, c))) else { return out.iter().map(|c| c.id.clone()).collect() };
        out.push(more);
    }
}

/// The fillers and pauses of a talk: the words that stay are whole, and the list says what the cut does.
#[test]
fn a_talk_made_shorter_keeps_every_other_word() {
    let mut desk = Desk::new("talk");
    let (mut cuts, mut refused, mut empty) = (0, 0, 0);
    for seed in seeds(25) {
        let d = &mut Dice::new(seed + 1_000_001);
        let mut film = film(&mut desk, seed, d);
        let talks = build(&mut film, d);
        if talks.is_empty() {
            continue;
        }
        if d.one_in(8) {
            film.edit(json!({ "op": "set_track", "stream": d.of(&["video", "audio"]), "track": d.of(&[0, 2]), "locked": true }));
        }
        let old = film.state();
        let words = |film: &mut Film| -> Vec<(String, i64, i64)> {
            let said = serde_json::to_value(film.desk.ws.transcribe(&film.name, &SpeechOrder::default()).unwrap()).unwrap()["said"].clone();
            let mut all: Vec<(String, i64, i64)> = said.as_array().unwrap().iter().flat_map(|s| s["words"].as_array().unwrap().clone()).map(|w| (w[0].as_str().unwrap().to_string(), w[1].as_i64().unwrap(), w[2].as_i64().unwrap())).collect();
            all.sort_by_key(|w| (w.1, w.2));
            all
        };
        let said = words(&mut film);
        for _ in 0..3 {
            let named: Vec<String> = d.of(&[vec![], vec!["like"], vec!["you know"], vec!["you know", "like"]]).into_iter().map(String::from).collect();
            let (start, long) = (d.int(0, 9000), d.int(500, 12_000));
            let order = TightenOrder {
                clip: d.one_in(4).then(|| d.of(&talks)),
                start: d.one_in(3).then(|| t(start, 1000)),
                end: d.one_in(3).then(|| t(start + long, 1000)),
                pause: Some(d.of(&[0.2, 0.5, 0.5, 1.0])),
                words: named.clone(),
                keep: if d.one_in(4) { vec![d.int(0, 12_000) as f64 / 1000.0] } else { Vec::new() },
                ..Default::default()
            };
            let head = film.head;
            let list = match film.desk.ws.speech_tighten(&film.name, head, &TightenOrder { list: true, ..order.clone() }) {
                Ok(list) => list,
                Err(e) => {
                    assert!(["backwards", "not heard", "transcribed yet", "nobody says"].iter().any(|w| e.message.contains(w)), "seed {seed}: {e}");
                    continue;
                }
            };
            assert_eq!(film.state(), old, "seed {seed}: a list changes nothing");
            let made = match film.desk.ws.speech_tighten(&film.name, head, &order) {
                Ok(made) => made,
                Err(e) => {
                    refused += 1;
                    assert!(list.summary.starts_with("As things are, the cut would be refused") && e.message.contains("locked"), "seed {seed}: {e}\n{}", list.summary);
                    let named = list.notes[0].trim_start_matches("the cut would be refused: ").to_string();
                    assert!(e.message.contains(&named), "seed {seed}: {e}\n{named}");
                    continue;
                }
            };
            assert_eq!((&list.out, &list.notes, list.left.len()), (&made.out, &made.notes, made.left.len()), "seed {seed}");
            if made.out.is_empty() {
                empty += 1;
                assert_eq!(made.revision, head);
                continue;
            }
            cuts += made.out.len();
            film.head = made.revision;
            let new = film.state();
            // Everything is there.
            let ids = |s: &State| -> Vec<String> { s.timeline.as_ref().unwrap().clips.iter().map(|c| c.id.clone()).chain(s.layers.iter().map(|l| l.id().to_string())).collect() };
            assert!(ids(&old).iter().all(|id| ids(&new).contains(id)), "seed {seed}: something is gone");
            // A word is gone when a row of the reply has it, and no row goes through any other.
            let gone = |a: i64, b: i64| made.out.iter().any(|r| r.1 <= a + 1 && b <= r.2 + 1);
            for (text, a, b) in &said {
                assert!(gone(*a, *b) || !made.out.iter().any(|r| r.1 + 1 < *b && *a < r.2 - 1), "seed {seed}: {text:?} at {a} .. {b} is cut through by {:?}", made.out);
            }
            let stay: Vec<(String, i64, i64)> = said.iter().filter(|w| !gone(w.1, w.2)).cloned().collect();
            for w in said.iter().filter(|w| gone(w.1, w.2)) {
                let bare = w.0.trim_end_matches(',');
                assert!(["uh", "uhm"].contains(&bare) || named.iter().any(|n| n.split(' ').any(|p| p == bare)), "seed {seed}: {w:?} went and nobody asked for that");
            }
            let then = |at: i64| at - made.out.iter().map(|r| (at.min(r.2) - r.1).max(0)).sum::<i64>();
            let is = words(&mut film);
            let mut expected: Vec<(String, i64, i64)> = stay.iter().map(|w| (w.0.clone(), then(w.1), then(w.2))).collect();
            expected.sort_by_key(|w| (w.1, w.2));
            let slack = made.out.len() as i64 + 2;
            assert_eq!(is.iter().map(|w| &w.0).collect::<Vec<_>>(), expected.iter().map(|w| &w.0).collect::<Vec<_>>(), "seed {seed}: the words that are said");
            for (n, e) in is.iter().zip(&expected) {
                assert!((n.1 - e.1).abs() <= slack && (n.2 - n.1 - (e.2 - e.1)).abs() <= slack, "seed {seed}: {n:?} and {e:?}");
            }
            // What is said to be still in is there, in that clip.
            for l in made.left.iter().filter(|l| l.0 != "sound" && l.0 != "pause") {
                let first = l.0.split(' ').next().unwrap();
                assert!(is.iter().any(|w| w.0 == first && w.1 + slack >= l.1 && w.2 <= l.2 + slack), "seed {seed}: {l:?} is not there");
                let clip = new.timeline.as_ref().unwrap().clips.iter().find(|c| c.id == l.4).unwrap_or_else(|| panic!("seed {seed}: {l:?} names no clip"));
                assert!(clip.start.as_f64() * 1000.0 <= l.2 as f64 && l.1 as f64 <= end(clip).as_f64() * 1000.0);
            }
            film.head = film.desk.ws.edit_undo(&film.name, film.head).unwrap().revision;
            assert_eq!(film.state(), old, "seed {seed}: undo");
        }
        film.desk.ws.project_replay(&film.name).unwrap();
        let _ = std::fs::remove_file(film.desk.root.0.join(&film.name));
    }
    println!("{cuts} cuts in talks, {refused} refused for a lock, {empty} with nothing to take out");
    assert!(cuts > 0);
}

/// How long an hour takes: `cargo test --release --test take_out_random -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, of some minutes"]
fn an_hour_of_talk() {
    let mut desk = Desk::new("hour");
    let len = desk.talks[0].1 + 80;
    let times = 3_600_000 / len;
    let done = Command::new("ffmpeg").current_dir(&desk.root.0).args(["-v", "error", "-y", "-stream_loop", &(times - 1).to_string(), "-i", "talk0.mkv", "-c", "copy", "hour.mkv"]).status().unwrap();
    assert!(done.success());
    let said = speech(&mut Dice::new(77)).1;
    let p = "hour.toma";
    desk.ws.project_create_timeline(p, 64, 36, Time::int(25), Some(RATE as u32)).unwrap();
    let media = desk.ws.media_import(p, "hour.mkv").unwrap().hash;
    desk.ws.transcribe_with(p, &SpeechOrder { media: Some(media.clone()), ..Default::default() }, &mut Reads(said)).unwrap();
    let film = times * len / 1000 - 1;
    let mut ops = vec![json!({ "op": "add_clip", "id": "talk", "media": media, "stream": "video", "track": 0, "start": 0, "duration": film, "sound": true })];
    ops.extend((0..500).map(|n| json!({ "op": "add_cue", "start": secs(n * film * 2), "end": secs(n * film * 2 + 1500), "text": "went home" })));
    for n in 0..100 {
        ops.push(json!({ "op": "add_text", "id": format!("t{n}"), "text": "Kat", "font": "DM Sans 700", "size_px": 9, "x": 5, "y": 20, "start": n * film / 100, "duration": 20 }));
        ops.push(json!({ "op": "set_keyframes", "layer": format!("t{n}"), "property": "opacity", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": 1 }, { "at": 19, "value": 1 }, { "at": 20, "value": 0 }] }));
    }
    let head = desk.ws.edit_apply(p, 0, &serde_json::from_value::<Vec<_>>(json!(ops)).unwrap(), None, None).unwrap().revision;
    for list in [true, true, false] {
        let begun = std::time::Instant::now();
        let made = desk.ws.speech_tighten(p, head, &TightenOrder { list, pause: Some(0.1), words: vec!["the".into(), "like".into()], ..Default::default() }).unwrap();
        println!("list {list}: {:.1} s, {}", begun.elapsed().as_secs_f64(), made.summary);
    }
}
