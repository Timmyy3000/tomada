//! Fillers and long pauses taken out as one edit: no word is cut, and picture,
//! sound, captions and what lies over them stay together. A stand-in hears the
//! sounds made here. Needs ffmpeg.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::speech::{parakeet::Said, Ear};
use tomada::{audio, Clip, Code, SpeechOrder, State, Stream, TightenOrder, Tightened, Time, Workspace};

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
    let dir = std::env::temp_dir().join(format!("tomada-tighten-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let root = Root(dir.canonicalize().unwrap());
    let (pcm, said) = speech(line);
    std::fs::write(root.0.join("talk.wav"), audio::wav(&pcm, RATE as u32)).unwrap();
    let ffmpeg = |args: &[&str]| assert!(Command::new("ffmpeg").current_dir(&root.0).args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).status().expect("run ffmpeg").success());
    ffmpeg(&["-f", "lavfi", "-i", "testsrc2=size=64x36:rate=25:duration=30", "-i", "talk.wav", "-c:v", "ffv1", "-c:a", "pcm_s16le", "-shortest", "talk.mkv"]);
    ffmpeg(&["-f", "lavfi", "-i", "sine=frequency=330:sample_rate=16000:duration=30", "-c:a", "pcm_s16le", "music.wav"]);
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(25), Some(RATE as u32)).unwrap();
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
    let keys = title["keyframes"][0]["keys"].as_array().unwrap();
    for (key, at) in keys.iter().zip([1.0, 2.0, 5.5, 6.0]) {
        near(time(&title["start"]).plus(time(&key["at"])).unwrap(), at);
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
