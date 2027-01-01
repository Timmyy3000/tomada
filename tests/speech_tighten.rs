//! Fillers and long pauses taken out as one edit: no word is cut, and picture,
//! sound, captions and what lies over them stay together. A stand-in hears the
//! sounds made here. Needs ffmpeg.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::speech::{parakeet::Said, Ear};
use tomada::{audio, CaptionOrder, Clip, Code, SpeechOrder, State, Stream, TightenOrder, Tightened, Time, Workspace};

const P: &str = "talk.toma";
const RATE: usize = 16000;

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Says the text, a word in each 80 ms frame that has a loud start: how loud says which word.
struct Reads(Vec<(&'static str, f32)>);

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
                None => out.push(Said { text: self.0[n].0.into(), first: i, end: i + 1, sure: self.0[n].1 }),
            }
            last = n;
        }
        Ok(out)
    }
}

/// What is said, and the quiet after it in milliseconds, all from 1 s on.
type Line = [(&'static str, usize)];

/// Every word 320 ms. "~" is a sound that no word is heard for.
fn speech(line: &Line) -> (Vec<f32>, Vec<&'static str>) {
    let (mut pcm, mut said) = (vec![0.0f32; RATE * 2], Vec::new());
    for (word, quiet) in line {
        let high = if *word == "~" { 0.1 } else { 0.2 + 0.02 * said.len() as f32 };
        pcm.extend((0..5120).flat_map(|n| [if n % 2 == 0 { high } else { -high }; 2]));
        pcm.extend(vec![0.0; quiet * RATE / 1000 * 2]);
        if *word != "~" {
            said.push(*word);
        }
    }
    (pcm, said)
}

struct Talk {
    _root: Root,
    ws: Workspace,
    head: i64,
    media: String,
}

/// A film of the talk, picture and sound linked, from 0 s on at 25 frames a second.
fn talk(name: &str, line: &Line, unsure: &[&str]) -> Talk {
    talk_at(name, line, unsure, Time::int(25))
}

fn talk_at(name: &str, line: &Line, unsure: &[&str], rate: Time) -> Talk {
    let dir = std::env::temp_dir().join(format!("tomada-tighten-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let root = Root(dir.canonicalize().unwrap());
    let (pcm, said) = speech(line);
    std::fs::write(root.0.join("talk.wav"), audio::wav(&pcm, RATE as u32)).unwrap();
    let ffmpeg = |args: &[&str]| assert!(Command::new("ffmpeg").current_dir(&root.0).args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).status().expect("run ffmpeg").success());
    ffmpeg(&["-f", "lavfi", "-i", "testsrc2=size=64x36:rate=25:duration=30", "-i", "talk.wav", "-c:v", "ffv1", "-c:a", "pcm_s16le", "-shortest", "talk.mkv"]);
    ffmpeg(&["-f", "lavfi", "-i", "sine=frequency=330:sample_rate=16000:duration=30", "-c:a", "pcm_s16le", "music.wav"]);
    ffmpeg(&["-f", "lavfi", "-i", "testsrc=size=64x36:rate=25:duration=20", "-f", "lavfi", "-i", "sine=frequency=500:sample_rate=16000:duration=20", "-c:v", "ffv1", "-c:a", "pcm_s16le", "away.mkv"]);
    ffmpeg(&["-f", "lavfi", "-i", "color=red:s=64x36:d=1", "-frames:v", "1", "photo.png"]);
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, rate, Some(RATE as u32)).unwrap();
    let media = ws.media_import(P, "talk.mkv").unwrap().hash;
    let mut ear = Reads(said.iter().map(|w| (*w, if unsure.contains(w) { 0.4 } else { 0.95 })).collect());
    let heard = ws.transcribe_with(P, &SpeechOrder { media: Some(media.clone()), ..Default::default() }, &mut ear).unwrap();
    assert_eq!(heard.said[0].words.len(), said.len(), "{:?}", heard.said[0].words);
    let frames = pcm.len() / 2 * 25 / RATE;
    let mut talk = Talk { _root: root, ws, head: 0, media };
    talk.edit(json!([{ "op": "add_clip", "id": "talk", "media": talk.media, "stream": "video", "track": 0, "start": 0, "duration": format!("{frames}/25"), "sound": true }]));
    talk
}

impl Talk {
    fn edit(&mut self, ops: Value) {
        self.head = self.ws.edit_apply(P, self.head, &serde_json::from_value::<Vec<_>>(ops).unwrap(), None, None).unwrap().revision;
    }

    fn import(&mut self, file: &str) -> String {
        self.ws.media_import(P, file).unwrap().hash
    }

    fn clip(&mut self, id: &str) -> Clip {
        self.state().timeline.unwrap().clips.into_iter().find(|c| c.id == id).unwrap_or_else(|| panic!("no clip {id:?}"))
    }

    fn state(&mut self) -> State {
        self.ws.project_status(P, None).unwrap().state
    }

    fn clips(&mut self, stream: Stream) -> Vec<Clip> {
        self.state().timeline.unwrap().clips.into_iter().filter(|c| c.stream == stream).collect()
    }

    fn tighten(&mut self, order: &TightenOrder) -> Tightened {
        let made = self.ws.speech_tighten(P, self.head, order).unwrap();
        self.head = made.revision;
        made
    }

    /// Captions made anew, as one text.
    fn captions(&mut self) -> String {
        let made = self.ws.captions_make(P, self.head, &CaptionOrder { replace: true, ..Default::default() }).unwrap();
        self.head = made.revision;
        made.cues.iter().map(|c| c.3.replace('\n', " ")).collect::<Vec<_>>().join(" ")
    }

    /// The words the timeline plays now, and the longest quiet between two.
    fn says(&mut self) -> (Vec<String>, i64) {
        let heard = serde_json::to_value(self.ws.transcribe(P, &SpeechOrder::default()).unwrap()).unwrap();
        let mut words: Vec<Value> = heard["said"].as_array().unwrap().iter().flat_map(|s| s["words"].as_array().unwrap().clone()).collect();
        words.sort_by_key(|w| w[1].as_i64());
        assert!(!words.iter().any(|w| w[4] == "cut"), "a word was cut through: {words:?}");
        let longest = words.windows(2).map(|w| w[1][1].as_i64().unwrap() - w[0][2].as_i64().unwrap()).max().unwrap_or(0);
        (words.iter().map(|w| w[0].as_str().unwrap().to_string()).collect(), longest)
    }
}

fn whats(made: &Tightened) -> Vec<&str> {
    made.out.iter().map(|r| r.0.as_str()).collect()
}

const LINE: &Line = &[("So", 160), ("uh,", 160), ("this", 160), ("is", 1600), ("my", 160), ("uhm", 640), ("place.", 160), ("Like", 160), ("it?", 800)];

#[test]
fn fillers_and_long_pauses_go_in_one_edit_and_no_word_does() {
    let mut t = talk("one", LINE, &[]);
    let first = t.head;
    let before = t.state();

    // First only what it would be.
    let list = t.tighten(&TightenOrder { list: true, ..Default::default() });
    assert!(!list.summary.contains("take_out"), "nothing is left in: {}", list.summary);
    assert_eq!((list.revision, &list.state_hash, whats(&list)), (first, &None, vec!["uh,", "pause", "uhm"]));
    assert!(list.summary.starts_with("Nothing was changed") && t.state() == before, "{}", list.summary);

    let made = t.tighten(&TightenOrder::default());
    assert_eq!((made.revision, &made.out), (first + 1, &list.out));
    let (says, longest) = t.says();
    assert_eq!(says, ["So", "this", "is", "my", "place.", "Like", "it?"]);
    assert!((480..=560).contains(&longest), "{longest}");
    // Picture and sound are cut at the same places, and each part is linked with its own.
    let (picture, sound) = (t.clips(Stream::Video), t.clips(Stream::Audio));
    assert_eq!((picture.len(), sound.len()), (4, 4));
    for (p, s) in picture.iter().zip(&sound) {
        assert_eq!((p.start, p.source_in, p.duration, &p.link), (s.start, s.source_in, s.duration, &s.link));
        assert_eq!(picture.iter().chain(&sound).filter(|c| c.link == p.link).count(), 2, "{:?}", p.link);
    }
    assert!(picture.windows(2).all(|w| w[0].start.plus(w[0].duration).unwrap() == w[1].start), "no hole");
    // Where a cut is said to be now, there is one.
    for (row, clip) in made.out.iter().zip(&picture[1..]) {
        assert!((row.3 - (clip.start.as_f64() * 1000.0).round() as i64).abs() <= 1, "{row:?} {clip:?}");
    }

    // One undo, and it is as it was. Once more finds nothing.
    let again = t.tighten(&TightenOrder::default());
    assert!(again.out.is_empty() && again.state_hash.is_none() && again.revision == made.revision, "{again:?}");
    t.ws.edit_undo(P, t.head).unwrap();
    assert_eq!(t.state(), before);
    t.ws.project_replay(P).unwrap();
}

/// In a scene it is the scene's talk that is cut, and the list says what that cut would do.
#[test]
fn a_talk_in_a_scene_is_cut_there() {
    let mut t = talk("scene", LINE, &[]);
    let film = t.tighten(&TightenOrder { list: true, ..Default::default() });
    let long = t.clip("talk").duration;
    t.edit(json!([{ "op": "remove_clip", "id": "talk" }, { "op": "set_sequence", "id": "a" }]));
    let add = json!([{ "op": "add_clip", "id": "talk", "media": t.media, "stream": "video", "track": 0, "start": 0, "duration": long, "sound": true }]);
    t.ws.set_sequence(Some("a"));
    t.edit(add);
    let list = t.tighten(&TightenOrder { list: true, ..Default::default() });
    assert_eq!((&list.out, &list.notes, &list.summary), (&film.out, &film.notes, &film.summary));
    let made = t.tighten(&TightenOrder::default());
    assert_eq!(made.out, film.out);
    t.ws.set_sequence(None);
    let state = t.state();
    assert!(state.timeline.unwrap().clips.is_empty() && state.sequences[0].clips.len() == 8);
    t.ws.project_replay(P).unwrap();
}

/// Taking a filler out changes no caption but in its time.
#[test]
fn captions_read_the_same_before_and_after() {
    for (i, filler) in ["Uhm,", "uhm,"].into_iter().enumerate() {
        let mut t = talk(&format!("captions-{i}"), &[("That's", 160), ("the", 160), ("lighthouse.", 160), (filler, 160), ("it", 160), ("shows", 160), ("us", 160), ("home.", 800)], &[]);
        assert_eq!(t.captions(), "That's the lighthouse. It shows us home.");
        assert_eq!(whats(&t.tighten(&TightenOrder::default())), [filler]);
        assert_eq!(t.captions(), "That's the lighthouse. It shows us home.");
    }
}

#[test]
fn the_person_chooses_how_long_a_pause_and_which_words() {
    let mut t = talk("chosen", LINE, &[]);
    let list = |t: &mut Talk, order: TightenOrder| t.tighten(&TightenOrder { list: true, ..order });
    // Only pauses, and longer ones.
    let only = list(&mut t, TightenOrder { fillers: Some(false), pause: Some(1.0), ..Default::default() });
    assert_eq!(whats(&only), ["pause"]);
    // A word they name goes too, also two in a row; one by its place stays.
    let named = list(&mut t, TightenOrder { words: vec!["like".into()], pause: Some(5.0), ..Default::default() });
    assert_eq!(whats(&named), ["uh,", "uhm", "Like"]);
    let two = list(&mut t, TightenOrder { words: vec!["this is".into()], fillers: Some(false), pause: Some(5.0), ..Default::default() });
    assert_eq!(whats(&two), ["this is"]);
    let at = named.out[1].1 as f64 / 1000.0 + 0.1;
    let kept = list(&mut t, TightenOrder { keep: vec![at], ..Default::default() });
    assert!(!whats(&kept).contains(&"uhm"), "{kept:?}");
    // Only a stretch.
    let part = list(&mut t, TightenOrder { end: Some(Time::int(3)), ..Default::default() });
    assert_eq!(whats(&part), ["uh,"]);
    for wrong in [TightenOrder { pause: Some(0.0), ..Default::default() }, TightenOrder { words: vec![" ".into()], ..Default::default() }] {
        assert_eq!(t.ws.speech_tighten(P, t.head, &wrong).unwrap_err().code, Code::InvalidRequest);
    }
}

#[test]
fn what_is_not_certain_stays_and_is_named() {
    let mut t = talk("unsure", &[("So", 0), ("uh", 200), ("I", 200), ("uhm", 200), ("went", 900), ("~", 900), ("home.", 500)], &["uhm"]);
    let made = t.tighten(&TightenOrder::default());
    let why = |what: &str| made.left.iter().find(|l| l.0 == what).map(|l| l.3.as_str()).unwrap_or_else(|| panic!("{:?}", made.left));
    assert!(why("uh").contains("runs into") && why("uhm").contains("not sure") && why("sound").contains("no word"));
    assert_eq!(whats(&made), ["pause", "pause"]);
    assert_eq!(t.says().0, ["So", "uh", "I", "uhm", "went", "home."]);

    // The summary has the edit that takes one of them out, by its place now, and it can be sent as it is.
    assert!(made.summary.contains("2 ums are still in") && made.summary.contains("listen"), "{}", made.summary);
    let first: Value = serde_json::from_str(&made.summary[made.summary.find("{\"").unwrap()..]).unwrap();
    assert_eq!(first["op"], "take_out");
    let last = made.left.iter().find(|l| l.0 == "uhm").unwrap();
    t.edit(json!([{ "op": "take_out", "stretches": [[format!("{}/1000", last.1), format!("{}/1000", last.2)]], "clips": [last.4] }]));
    t.edit(json!([first]));
    let state = t.state();
    let words = t.ws.transcribe(P, &SpeechOrder::default()).unwrap();
    let words = serde_json::to_string(&words.said).unwrap();
    assert!(!words.contains("\"uh") && words.contains("\"went\"") && words.contains("\"home.\""), "{words}");
    let step = |c: &Clip| c.start.minus(c.source_in).unwrap();
    let clips = state.timeline.unwrap().clips;
    assert!(clips.iter().all(|c| clips.iter().filter(|o| o.link == c.link && step(o) == step(c)).count() == 2));
}

/// Captions, a title with keys, a picture over it, music and what comes after.
#[test]
fn everything_over_the_talk_keeps_its_place() {
    let mut t = talk("over", LINE, &[]);
    let music = t.ws.media_import(P, "music.wav").unwrap().hash;
    let end = t.clips(Stream::Video)[0].duration;
    let after = end.plus(Time::int(1)).unwrap();
    let media = t.media.clone();
    t.edit(json!([
        { "op": "add_clip", "id": "bed", "media": music, "stream": "audio", "track": 1, "start": 0, "duration": end },
        { "op": "set_fade", "clip": "bed", "fade_out": 1 },
        { "op": "add_clip", "id": "over", "media": media, "stream": "video", "track": 1, "start": 4, "source_in": 3, "duration": 1 },
        { "op": "add_clip", "id": "next", "media": media, "stream": "video", "track": 0, "start": after, "duration": 1 },
        { "op": "add_text", "id": "title", "text": "Kat was here", "word_times": [0, 1, "9/2"], "font": "DM Sans 700", "size_px": 10, "x": 5, "y": 20, "start": 1, "duration": 5 },
        { "op": "set_keyframes", "layer": "title", "property": "opacity", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": 1 }, { "at": "9/2", "value": 1 }, { "at": 5, "value": 0 }] },
        { "op": "add_cue", "id": "a", "start": 1, "end": 3, "text": "So this is" },
        { "op": "add_cue", "id": "b", "start": 5, "end": 7, "text": "my place. Like it?" },
        { "op": "group_range", "group": "outro", "clips": ["next"] }
    ]));
    let before = t.state();
    let made = t.tighten(&TightenOrder::default());
    let gone: Vec<(f64, f64)> = made.out.iter().map(|r| (r.1 as f64 / 1000.0, r.2 as f64 / 1000.0)).collect();
    let then = |at: f64| at - gone.iter().map(|(a, b)| (at.min(*b) - a).max(0.0)).sum::<f64>();
    let near = |a: Time, b: f64| assert!((a.as_f64() - then(b)).abs() < 0.003, "{a} for {b}, which is now {}", then(b));

    let state = t.state();
    let tl = state.timeline.as_ref().unwrap();
    let clip = |id: &str| tl.clips.iter().find(|c| c.id == id).unwrap();
    // The music plays on without a cut, and its end and fade come with the end of the talk.
    assert_eq!((clip("bed").source_in, clip("bed").fade_out), (Time::ZERO, Time::int(1)));
    near(clip("bed").start.plus(clip("bed").duration).unwrap(), end.as_f64());
    near(clip("over").start, 4.0);
    near(clip("over").start.plus(clip("over").duration).unwrap(), 5.0);
    near(clip("next").start, after.as_f64());
    assert_eq!((clip("next").duration, clip("next").group.as_deref()), (Time::int(1), Some("outro")));
    let cues = &tl.captions.as_ref().unwrap().cues;
    for (cue, (a, b)) in cues.iter().zip([(1.0, 3.0), (5.0, 7.0)]) {
        near(cue.start, a);
        near(cue.end, b);
    }
    let title = serde_json::to_value(&state.layers[0]).unwrap();
    let time = |v: &Value| serde_json::from_value::<Time>(v.clone()).unwrap();
    near(time(&title["start"]), 1.0);
    // It fades in through a cut, and is as far as it was on both sides of it.
    for ms in (1000..6000).step_by(40).filter(|ms| !gone.iter().any(|(a, b)| (*a - 0.002..*b + 0.001).contains(&(*ms as f64 / 1000.0)))) {
        let old = Time::new(ms, 1000).unwrap();
        let new = Time::new((then(ms as f64 / 1000.0) * 1000.0).round() as i64, 1000).unwrap();
        let (was, is) = (value(&before, 0, old), value(&state, 0, new));
        assert!((was - is).abs() < 0.003, "{is} at {new} s, and was {was} at {old} s");
    }
    for (word, at) in title["word_times"].as_array().unwrap().iter().zip([1.0, 2.0, 5.5]) {
        near(time(&title["start"]).plus(time(word)).unwrap(), at);
    }
    assert!(made.notes.iter().any(|n| n.contains("\"bed\"") && n.contains("ends sooner")), "{:?}", made.notes);

    t.ws.edit_undo(P, t.head).unwrap();
    assert_eq!(t.state(), before);
    t.ws.project_replay(P).unwrap();
}

/// Nothing is cut that something else needs: the cut is left out and named.
#[test]
fn a_cut_that_would_lose_something_is_left_out() {
    let mut t = talk("lost", LINE, &[]);
    let pause = t.tighten(&TightenOrder { list: true, fillers: Some(false), ..Default::default() }).out[0].clone();
    let (a, b) = (pause.1 + 100, pause.1 + 500);
    t.edit(json!([{ "op": "add_cue", "id": "laugh", "start": format!("{a}/1000"), "end": format!("{b}/1000"), "text": "[Laughter]" }]));
    let made = t.tighten(&TightenOrder::default());
    assert_eq!(whats(&made), ["uh,", "uhm"]);
    assert!(made.left.iter().any(|l| l.0 == "pause" && l.3.contains("laugh")), "{:?}", made.left);

    // A locked track is said by its name, and nothing is changed.
    let mut t = talk("locked", LINE, &[]);
    t.edit(json!([{ "op": "set_track", "stream": "video", "track": 0, "locked": true }]));
    let e = t.ws.speech_tighten(P, t.head, &TightenOrder::default()).unwrap_err();
    assert!(e.message.contains("video track 0 is locked"), "{e}");
}

/// The sound begins before its picture. Both are cut, and stay in step.
#[test]
fn a_j_cut_stays_in_step() {
    let mut t = talk("j", LINE, &[]);
    let sound = t.clips(Stream::Audio)[0].id.clone();
    t.edit(json!([{ "op": "trim_clip", "id": "talk", "edge": "start", "to": 2, "alone": true }]));
    let step = |c: &Clip| c.start.minus(c.source_in).unwrap();
    t.tighten(&TightenOrder { clip: Some(sound), ..Default::default() });
    let (picture, sound) = (t.clips(Stream::Video), t.clips(Stream::Audio));
    assert_eq!((picture.len(), sound.len()), (3, 4));
    for p in &picture {
        let with = sound.iter().find(|s| s.link == p.link && s.link.is_some()).unwrap();
        assert_eq!(step(p), step(with));
        assert!(p.start >= with.start && p.start < with.start.plus(with.duration).unwrap());
    }
    assert_eq!(t.says().0, ["So", "this", "is", "my", "place.", "Like", "it?"]);
}

/// Without words there is nothing to go by, and it says what to do.
#[test]
fn it_asks_for_the_words_first() {
    let mut t = talk("first", LINE, &[]);
    let music = t.ws.media_import(P, "music.wav").unwrap().hash;
    t.edit(json!([{ "op": "add_clip", "id": "other", "media": music, "stream": "audio", "track": 3, "start": 0, "duration": 5 }]));
    let e = t.ws.speech_tighten(P, t.head, &TightenOrder { clip: Some("other".into()), ..Default::default() }).unwrap_err();
    assert!(e.message.contains("call transcribe with this clip"), "{e}");
    let old = t.head - 1;
    assert_eq!(t.ws.speech_tighten(P, old, &TightenOrder::default()).unwrap_err().code, Code::StaleRevision);
}

/// Only the one long pause of [`LINE`].
fn pauses() -> TightenOrder {
    TightenOrder { fillers: Some(false), pause: Some(0.55), ..Default::default() }
}

fn at(c: &Clip) -> (f64, f64) {
    (c.start.as_f64(), c.start.plus(c.duration).unwrap().as_f64())
}

/// Shown for a while in a pause, with its sound: it is not thrown away with the pause, nor a part of it.
#[test]
fn a_cutaway_with_its_sound_goes_on_or_keeps_the_pause() {
    for sound in [json!(false), json!(true)] {
        let mut t = talk(&format!("away-{sound}"), LINE, &[]);
        let away = t.import("away.mkv");
        let first = t.head;
        let pause = t.tighten(&TightenOrder { list: true, ..pauses() }).out[0].clone();
        let place = |from: i64, until: i64| json!([{ "op": "add_clip", "id": "away", "media": away, "stream": "video", "track": 1, "start": format!("{from}/1000"), "source_in": 2, "duration": format!("{}/1000", until - from), "sound": sound }]);
        // Wholly in the pause.
        t.edit(place(pause.1 + 180, pause.1 + 780));
        let before = t.state();
        let made = t.tighten(&TightenOrder::default());
        assert_eq!(whats(&made), ["uh,", "uhm"]);
        let kept = made.left.iter().find(|l| l.0 == "pause").expect("the pause is in left");
        assert!(kept.3.contains("\"away") && kept.3.contains("only there"), "{kept:?}");
        let (was, is) = (before.timeline.unwrap().clips.into_iter().find(|c| c.id == "away").unwrap(), t.clip("away"));
        assert_eq!((was.source_in, was.duration), (is.source_in, is.duration));

        // From the pause into what is said after it.
        t.head = t.ws.edit_undo(P, t.head).unwrap().revision;
        t.edit(json!([{ "op": "remove_clip", "id": "away" }]));
        t.edit(place(pause.1 + 580, pause.2 + 500));
        let made = t.tighten(&pauses());
        assert_eq!(whats(&made), ["pause"]);
        let is = t.clip("away");
        assert_eq!(is.source_in, Time::int(2), "it begins with what it began with");
        assert!((at(&is).0 - pause.1 as f64 / 1000.0).abs() < 0.002 && (is.duration.as_f64() - 0.5).abs() < 0.002, "{is:?}");
        assert!(made.notes.iter().any(|n| n.contains("ends sooner") && n.contains("\"away\"")), "{:?}", made.notes);
        if sound == json!(true) {
            let s = t.clip("away-sound");
            assert_eq!((is.start, is.source_in, is.duration, &is.link), (s.start, s.source_in, s.duration, &s.link));
        }
        assert!(t.head > first);
    }
}

/// Its sound begins sooner than its picture: gone on, they would be apart.
#[test]
fn a_pair_that_would_come_apart_keeps_the_pause() {
    let mut t = talk("apart", LINE, &[]);
    let away = t.import("away.mkv");
    let pause = t.tighten(&TightenOrder { list: true, ..pauses() }).out[0].clone();
    t.edit(json!([{ "op": "add_clip", "id": "away", "media": away, "stream": "video", "track": 1, "start": format!("{}/1000", pause.1 - 400), "source_in": 2, "duration": 4, "sound": true }]));
    t.edit(json!([{ "op": "trim_clip", "id": "away", "edge": "start", "to": format!("{}/1000", pause.1 + 300), "alone": true }]));
    let made = t.tighten(&TightenOrder::default());
    assert_eq!(whats(&made), ["uh,", "uhm"]);
    assert!(made.left.iter().any(|l| l.0 == "pause" && l.3.contains("out of step")), "{:?}", made.left);
}

fn value(state: &State, layer: usize, at: Time) -> f64 {
    let s = state.layers[layer].staging().unwrap();
    match tomada::timeline::value_at(&s.keyframes[0].keys, at.minus(s.start).unwrap()).unwrap() {
        tomada::KeyValue::Number(v) => v,
        v => panic!("{v:?}"),
    }
}

/// A title that goes out in the pause is seen up to there, and is gone after it.
#[test]
fn keys_in_a_cut_leave_what_is_beside_it_as_it_was() {
    let mut t = talk("keys", LINE, &[]);
    let pause = t.tighten(&TightenOrder { list: true, ..pauses() }).out[0].clone();
    let ms = |n: i64| format!("{n}/1000");
    let title = |id: &str, keys: Value| json!([
        { "op": "add_text", "id": id, "text": "Kat", "font": "DM Sans 700", "size_px": 10, "x": 5, "y": 20, "start": 0, "duration": 6 },
        { "op": "set_keyframes", "layer": id, "property": "opacity", "keys": keys }
    ]);
    let (out, gone) = (ms(pause.1 + 200), ms(pause.1 + 500));
    t.edit(title("alone", json!([{ "at": out, "value": 1 }, { "at": gone, "value": 0 }])));
    t.edit(title("faded", json!([{ "at": 0, "value": 0 }, { "at": "1/2", "value": 1 }, { "at": out, "value": 1 }, { "at": gone, "value": 0 }])));
    // Half way at the cut, and again after it.
    t.edit(title("under", json!([{ "at": ms(pause.1 - 500), "value": 0 }, { "at": ms(pause.2 + 500), "value": 1, "ease": "smooth" }])));
    let old = t.state();
    t.tighten(&pauses());
    let new = t.state();
    let cut = Time::new(pause.1, 1000).unwrap();
    let went = Time::new(pause.2 - pause.1, 1000).unwrap();
    for n in 0..120 {
        let at = Time::new(n, 25).unwrap();
        for layer in 0..3 {
            let then = if at < cut { at } else { at.plus(went).unwrap() };
            let (is, was) = (value(&new, layer, at), value(&old, layer, then));
            assert!((is - was).abs() < 1e-6, "layer {layer} at {at} s: {is}, and was {was}");
        }
    }
    assert_eq!((value(&new, 0, Time::new(pause.1 - 40, 1000).unwrap()), value(&new, 0, cut)), (1.0, 0.0));
}

/// Another file of the same moments, on its own: the list names it as the cut does.
#[test]
fn a_second_camera_nobody_linked_is_named_before_the_cut() {
    let mut t = talk("camera", LINE, &[]);
    let away = t.import("away.mkv");
    t.edit(json!([{ "op": "add_clip", "id": "camera-2", "media": away, "stream": "video", "track": 1, "start": 0, "duration": 6 }]));
    let list = t.tighten(&TightenOrder { list: true, ..Default::default() });
    let made = t.tighten(&TightenOrder::default());
    assert_eq!(list.notes, made.notes);
    assert!(list.notes.iter().any(|n| n.contains("\"camera-2\"") && n.contains("link it with the talk")), "{:?}", list.notes);
    assert_eq!(t.clips(Stream::Video).iter().filter(|c| c.track == 1).count(), 1);
}

/// What is asked for begins or ends in a word: that is no end of the sound.
#[test]
fn the_edge_of_a_stretch_cuts_nothing() {
    let mut t = talk("edge", &[("So", 0), ("uh", 400), ("we", 0), ("went", 1600), ("home.", 500)], &[]);
    let said = t.says().0;
    for (start, end) in [(1282, 9000), (1200, 1660), (1320, 2000), (0, 1500)] {
        let order = TightenOrder { start: Time::new(start, 1000), end: Time::new(end, 1000), ..Default::default() };
        let made = t.tighten(&order);
        assert!(!whats(&made).contains(&"uh"), "{start}: {made:?}");
        assert_eq!(t.says().0, said);
        if !made.out.is_empty() {
            t.head = t.ws.edit_undo(P, t.head).unwrap().revision;
        }
    }
}

/// A phrase goes whole or not at all.
#[test]
fn half_a_phrase_is_not_taken_out() {
    let named = || TightenOrder { words: vec!["you know".into()], ..Default::default() };
    // The second word runs into the next one.
    let mut t = talk("half", &[("Was", 200), ("you", 200), ("know", 0), ("fine", 500), ("you", 80), ("know", 200), ("there", 500)], &[]);
    let made = t.tighten(&named());
    assert_eq!(t.says().0, ["Was", "you", "know", "fine", "there"]);
    assert!(made.left.iter().any(|l| l.0 == "you know" && l.3.contains("runs into")), "{:?}", made.left);
    let mut t = talk("sure", &[("Was", 200), ("you", 200), ("know", 200), ("fine", 500)], &["know"]);
    let made = t.tighten(&named());
    assert_eq!(t.says().0, ["Was", "you", "know", "fine"]);
    assert!(made.out.is_empty() && made.left[0].3.contains("not sure"), "{made:?}");
}

/// Its time is in its motion alone, and it stays where it was.
#[test]
fn a_layer_timed_by_its_motion_stays() {
    let mut t = talk("motion", LINE, &[]);
    let pause = t.tighten(&TightenOrder { list: true, ..pauses() }).out[0].clone();
    let late = pause.2 + 1000 - 1000;
    t.edit(json!([{ "op": "add_text", "id": "m", "text": "Kat", "font": "DM Sans 700", "size_px": 10, "x": 5, "y": 20,
        "motion": { "start": 1, "opacity": { "base": 1, "tracks": [{ "amount": -1, "start": format!("{late}/1000"), "duration": "1/5", "ease": "linear" }] } } }]));
    t.tighten(&pauses());
    let state = t.state();
    let m = state.layers[0].motion().unwrap();
    assert_eq!((m.start, m.duration, state.layers[0].time()), (Time::int(1), None, Some((Time::int(1), None))));
    let went = pause.2 - pause.1;
    assert_eq!(m.opacity.as_ref().unwrap().tracks[0].start, Time::new(late - went, 1000).unwrap());

    // One that runs in the pause cannot jump: then the pause stays.
    let mut t = talk("running", LINE, &[]);
    t.edit(json!([{ "op": "add_text", "id": "m", "text": "Kat", "font": "DM Sans 700", "size_px": 10, "x": 5, "y": 20,
        "motion": { "opacity": { "base": 0, "tracks": [{ "amount": 1, "start": format!("{}/1000", pause.1 - 100), "duration": "1/5", "ease": "linear" }] } } }]));
    let made = t.tighten(&pauses());
    assert!(made.out.is_empty() && made.left.iter().any(|l| l.3.contains("the motion of layer \"m\"")), "{made:?}");
}

#[test]
fn the_list_names_a_lock() {
    let mut t = talk("listlock", LINE, &[]);
    t.edit(json!([{ "op": "set_track", "stream": "audio", "track": 0, "locked": true }]));
    let list = t.tighten(&TightenOrder { list: true, ..Default::default() });
    assert!(list.summary.contains("would be refused") && list.summary.contains("audio track 0 is locked"), "{}", list.summary);
    assert_eq!(whats(&list), ["uh,", "pause", "uhm"]);
    assert!(list.notes[0].contains("audio track 0 is locked"));
}

/// What else can lie over a talk: a clip that goes backwards, a held frame, a photo, a matte and a hidden
/// group, at a rate no second is whole in.
#[test]
fn everything_that_can_lie_over_a_talk() {
    let mut t = talk_at("kinds", LINE, &[], Time::new(30000, 1001).unwrap());
    let (away, photo) = (t.import("away.mkv"), t.import("photo.png"));
    t.edit(json!([
        { "op": "add_clip", "id": "back", "media": away, "stream": "video", "track": 1, "start": 0, "source_in": 3, "duration": 6, "sound": true },
        { "op": "set_speed", "clip": "back", "speed": -1 },
        { "op": "add_clip", "id": "held", "media": away, "stream": "video", "track": 2, "start": 0, "duration": 1 },
        { "op": "set_speed", "clip": "held", "speed": 0, "at": 1, "duration": 5 },
        { "op": "add_clip", "id": "photo", "media": photo, "stream": "video", "track": 3, "start": 1, "duration": 6 },
        { "op": "set_mask", "clip": "photo", "mask": { "matte": away } },
        { "op": "group_range", "group": "over", "clips": ["photo"] },
        { "op": "set_group", "group": "over", "hidden": true, "keyframes": [{ "property": "opacity", "keys": [{ "at": 0, "value": 0 }, { "at": 6, "value": 1 }] }] }
    ]));
    let before = t.state();
    let made = t.tighten(&TightenOrder::default());
    assert_eq!(whats(&made).len(), 3, "{made:?}");
    let went: f64 = made.out.iter().map(|r| (r.2 - r.1) as f64 / 1000.0).sum();
    let old = before.timeline.as_ref().unwrap();
    let state = t.state();
    for id in ["back", "back-sound", "photo"] {
        let (was, is) = (old.clips.iter().find(|c| c.id == id).unwrap(), t.clip(id));
        assert_eq!((was.source_in, was.speed, was.start, was.mask.is_some(), &was.link), (is.source_in, is.speed, is.start, is.mask.is_some(), &is.link));
        assert!((was.duration.as_f64() - is.duration.as_f64() - went).abs() < 0.004, "{id}: {} and {}", was.duration, is.duration);
    }
    let holds = |s: &State| s.timeline.as_ref().unwrap().clips.iter().filter(|c| c.track == 2 && c.holds()).map(|c| (c.source_in, c.duration.as_f64())).collect::<Vec<_>>();
    assert!(holds(&before).len() == 1 && holds(&state).len() == 1 && holds(&state)[0].0 == holds(&before)[0].0, "{:?}", holds(&state));
    assert!(state.layer_groups.iter().any(|g| g.group == "over" && g.hidden));
    t.head = t.ws.edit_undo(P, t.head).unwrap().revision;
    assert_eq!(t.state(), before);
    t.ws.project_replay(P).unwrap();

    // The talk itself backwards has no words to go by.
    t.edit(json!([{ "op": "set_speed", "clip": "talk", "speed": -1 }]));
    let e = t.ws.speech_tighten(P, t.head, &TightenOrder { clip: Some("talk".into()), ..Default::default() }).unwrap_err();
    assert!(e.message.contains("backwards"), "{e}");
}

/// The talk fades out where it could be cut, or in: that place stays, and is named.
#[test]
fn a_fade_is_not_cut_into() {
    let mut t = talk("fade", LINE, &[]);
    let sound = t.clips(Stream::Audio)[0].clone();
    t.edit(json!([{ "op": "set_fade", "clip": sound.id, "fade_in": 2 }]));
    let made = t.tighten(&TightenOrder::default());
    assert_eq!(whats(&made), ["pause", "uhm"]);
    assert!(made.left.iter().any(|l| l.0 == "uh," && l.3.contains("fades there")), "{:?}", made.left);
    assert_eq!(t.clip(&sound.id).fade_in, Time::int(2));
}

/// Five cuts in one edit of a film with captions: the reply counts what moved, and says each thing once.
#[test]
fn the_reply_to_many_cuts_stays_short() {
    let mut t = talk("reply", LINE, &[]);
    let music = t.import("music.wav");
    let end = t.clips(Stream::Video)[0].duration;
    let mut ops = vec![
        json!({ "op": "add_clip", "id": "bed", "media": music, "stream": "audio", "track": 1, "start": 0, "duration": end }),
        json!({ "op": "set_track", "stream": "audio", "track": 1, "role": "music" }),
    ];
    ops.extend((0..70).map(|n| json!({ "op": "add_cue", "id": format!("q{n}"), "start": format!("{}/1000", n * 110), "end": format!("{}/1000", n * 110 + 100), "text": "What is said here, in a line of some length" })));
    t.edit(json!(ops));
    let cut = |n: i64| json!({ "op": "take_out", "stretches": [[format!("{}/1000", n * 1000 + 5), format!("{}/1000", n * 1000 + 105)]], "clips": ["talk-sound"] });
    let ask = json!({ "tool": "edit_apply", "args": { "project": P, "expected_revision": t.head, "batch_id": "five", "ops": [cut(6), cut(5), cut(4), cut(3), cut(2), { "op": "set_project_name", "name": "Kat" }] } });
    let call = |t: &mut Talk| t.ws.execute(serde_json::from_value(ask.clone()).unwrap()).unwrap();
    let reply = call(&mut t);
    let size = reply.to_string().len();
    assert!(size < 4000, "{size} bytes: {reply}");
    let done = reply["ops"].as_array().unwrap();
    assert_eq!(done.iter().map(|o| o["op"].as_str().unwrap()).collect::<Vec<_>>(), ["take_out", "take_out", "take_out", "take_out", "take_out", "set_project_name"]);
    // As many as there are after each, and the ids to go on with.
    let changed: Vec<u64> = done[..5].iter().map(|o| o["changed"]["captions"].as_u64().unwrap()).collect();
    assert!(changed.windows(2).all(|w| w[0] < w[1]) && changed[0] >= 14 && changed[4] <= 70, "{changed:?}");
    assert_eq!(done[0]["new_clips"].as_array().unwrap().len(), 2, "{}", done[0]);
    let notes: Vec<&str> = reply["notes"].as_array().unwrap().iter().filter_map(Value::as_str).filter(|n| n.contains("\"bed\"")).collect();
    assert_eq!(notes, ["not broken at the cuts, only trimmed at the end so it still ends with the film: \"bed\""]);
    // What is stored has all of it, and a retry is no longer.
    let again = call(&mut t);
    assert!(again["retried"] == json!(true) && again.to_string().len() < 4000, "{again}");
    assert_eq!((again["revision"].clone(), t.state().name.as_deref()), (reply["revision"].clone(), Some("Kat")));
    t.ws.project_replay(P).unwrap();
}

/// What the note says of captions and titles is so, and it says nothing where there are none.
#[test]
fn the_note_says_what_moved() {
    let title = |id: &str, start: &str, duration: Value| json!({ "op": "add_text", "id": id, "text": "Kat", "font": "DM Sans 700", "size_px": 10, "x": 5, "y": 20, "start": start, "duration": duration });
    let cue = |start: i64| json!({ "op": "add_cue", "start": start, "end": start + 1, "text": "is" });
    let note = |t: &mut Talk| {
        let list = t.tighten(&TightenOrder { list: true, ..Default::default() }).note;
        let made = t.tighten(&TightenOrder::default());
        t.head = t.ws.edit_undo(P, t.head).unwrap().revision;
        assert_eq!(list.contains("will move"), made.note.contains("moved"), "{list}\n{}", made.note);
        assert!(made.left.is_empty() || made.summary.contains("without having been heard"));
        made.note
    };
    let mut t = talk("note", LINE, &[]);
    assert!(note(&mut t).starts_with("Only what the model"));
    // Over before anything is cut: it did not move, and nothing is said of it.
    t.edit(json!([cue(0)]));
    assert!(note(&mut t).starts_with("Only what the model"));
    t.edit(json!([cue(5)]));
    assert!(note(&mut t).starts_with("Captions moved with their words. Only"));
    t.edit(json!([title("name", "2", json!(3))]));
    assert!(note(&mut t).starts_with("Captions and titles moved with their words. Only"));
    // A mark for the whole film stays, and a title behind the talk is over no words.
    t.edit(json!([title("mark", "0", Value::Null), title("end", "15/2", json!(1))]));
    let said = note(&mut t);
    assert!(said.starts_with("Captions and titles moved with their words. 1 with nothing said under them moved with the picture. 1 titles or graphics stayed where they were. Only"), "{said}");
}

/// A cut in a ramp would be a jump in speed: such a clip is left whole, and the refusal says what to do. Beside
/// a talk one may lie, and what is said in it is where the ramp has it.
#[test]
fn a_talk_with_speed_ramps_is_refused_and_one_beside_it_is_not() {
    let mut t = talk("ramped", LINE, &[]);
    let words = |t: &mut Talk| t.ws.transcribe(P, &SpeechOrder { clip: Some("talk".into()), ..Default::default() }).unwrap().said[0].words.iter().map(|w| { let w = serde_json::to_value(w).unwrap(); (w[0].as_str().unwrap().to_string(), w[1].as_f64().unwrap()) }).collect::<Vec<_>>();
    let before = words(&mut t);
    t.edit(json!([{ "op": "set_speed", "clip": "talk", "speed": "1/2", "at": 0, "duration": 1 }]));
    // 3/4 s are covered in the first, and the rest at half the speed.
    for ((word, was), (same, now)) in before.iter().zip(words(&mut t)) {
        let want = 1000.0 + (*was - 750.0) * 2.0;
        assert!(*word == same && (now - want).abs() <= 2.0, "{word} at {was}: {now}, not {want}");
    }
    for clip in [None, Some("talk".to_string())] {
        let e = t.ws.speech_tighten(P, t.head, &TightenOrder { clip, ..Default::default() }).unwrap_err();
        assert!(e.message.contains("has speed ramps") && e.message.contains("Tighten first"), "{e}");
    }
    t.head = t.ws.edit_undo(P, t.head).unwrap().revision;
    // One that is said later on is in the way only of a stretch that reaches it.
    let media = t.media.clone();
    t.edit(json!([{ "op": "add_clip", "id": "later", "media": media, "stream": "video", "track": 0, "start": 60, "duration": 5, "sound": true }, { "op": "set_speed", "clip": "later", "speed": 2, "at": 61 }]));
    let list = |end: Option<Time>| TightenOrder { list: true, end, ..Default::default() };
    let e = t.ws.speech_tighten(P, t.head, &list(None)).unwrap_err();
    assert!(e.message.contains("\"later") && e.message.contains("start and end"), "{e}");
    assert_eq!(whats(&t.tighten(&list(Some(Time::int(59))))), ["uh,", "pause", "uhm"]);
    t.head = t.ws.edit_undo(P, t.head).unwrap().revision;
    let away = t.import("away.mkv");
    t.edit(json!([{ "op": "add_clip", "id": "over", "media": away, "stream": "video", "track": 1, "start": 0, "duration": 6, "sound": true }, { "op": "set_speed", "clip": "over", "speed": 2, "at": 1 }]));
    assert_eq!(whats(&t.tighten(&TightenOrder { list: true, ..Default::default() })), ["uh,", "pause", "uhm"]);
}
