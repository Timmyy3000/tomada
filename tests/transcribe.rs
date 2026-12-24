//! What is said, word by word: from a file, and as the timeline plays it.
//! A stand-in hears the sounds made here; the test with the real models
//! runs only when asked:
//!
//!     TOMADA_MODELS=<folder with the models> TOMADA_SPEECH_CLIP=<a recording> TOMADA_SPEECH_TEXT="<its words>" \
//!       cargo test --test transcribe -- --ignored
//!
//! Needs ffmpeg.

use std::path::PathBuf;

use serde_json::{json, Value};
use tomada::speech::{parakeet::Said, Ear};
use tomada::{audio, Code, Heard, Mark, Op, SpeechOrder, Time, Transcript, Workspace};

const P: &str = "speech.toma";
const RATE: usize = 48000;

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-transcribe-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Root(dir.canonicalize().unwrap())
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Hears a word in every sound: `words` in turn, over again.
struct Stand {
    words: Vec<&'static str>,
    said: usize,
    /// Fails, as a cancel does, once this many were heard.
    stops: usize,
}

impl Stand {
    fn new(words: &[&'static str]) -> Stand {
        Stand { words: words.to_vec(), said: 0, stops: usize::MAX }
    }
}

impl Ear for Stand {
    fn voice(&mut self, audio: &[f32], _: &dyn Fn() -> bool) -> tomada::Result<Vec<f32>> {
        Ok(audio.chunks(512).map(|c| if c.iter().any(|v| v.abs() > 0.05) { 0.9 } else { 0.0 }).collect())
    }

    fn words(&mut self, audio: &[f32], _: &dyn Fn() -> bool) -> tomada::Result<Vec<Said>> {
        // Frames of 80 ms with sound in them, and the pauses between.
        let loud: Vec<bool> = audio.chunks(1280).map(|c| c.iter().any(|v| v.abs() > 0.05)).collect();
        let mut out: Vec<Said> = Vec::new();
        for (i, on) in loud.iter().enumerate().filter(|(_, on)| **on) {
            assert!(on);
            match out.last_mut().filter(|w| w.end == i) {
                Some(w) => w.end = i + 1,
                None => {
                    if self.said == self.stops {
                        return Err(tomada::Error::new(Code::Cancelled, "stopped"));
                    }
                    out.push(Said { text: self.words[self.said % self.words.len()].into(), first: i, end: i + 1, sure: 0.75 });
                    self.said += 1;
                }
            }
        }
        Ok(out)
    }
}

/// A sound of 400 ms at every one of `at` seconds, in `seconds` of silence.
fn beeps(seconds: usize, at: &[f64]) -> Vec<f32> {
    (0..seconds * RATE)
        .flat_map(|n| {
            let t = n as f64 / RATE as f64;
            let on = at.iter().any(|a| (0.0..0.4).contains(&(t - a)));
            [if on { 0.4 * (2.0 * std::f64::consts::PI * 300.0 * t).sin() as f32 } else { 0.0 }; 2]
        })
        .collect()
}

fn t(n: i64, d: i64) -> Time {
    Time::new(n, d).unwrap()
}

fn of(media: &str) -> SpeechOrder {
    SpeechOrder { media: Some(media.into()), ..Default::default() }
}

fn clip(id: &str) -> SpeechOrder {
    SpeechOrder { clip: Some(id.into()), ..Default::default() }
}

/// Text, start and end of every word.
fn words(t: &Transcript) -> Vec<(String, i64, i64)> {
    let one = |w: &Heard| match w {
        Heard::Plain(text, a, b, _) | Heard::Marked(text, a, b, _, _) => (text.clone(), *a, *b),
    };
    t.said.iter().flat_map(|s| s.words.iter().map(one)).collect()
}

/// The words are these, each time within 25 ms.
fn near(got: &Transcript, want: &[(&str, i64, i64)]) {
    let got = words(got);
    let fits = |g: &(String, i64, i64), w: &(&str, i64, i64)| g.0 == w.0 && (g.1 - w.1).abs() <= 25 && (g.2 - w.2).abs() <= 25;
    assert!(got.len() == want.len() && got.iter().zip(want).all(|(g, w)| fits(g, w)), "{got:?} is not {want:?}");
}

/// Four words, at 1, 2, 3 and 5 s, and the file on the timeline from 10 s.
fn project(name: &str) -> (Root, Workspace, String) {
    let root = Root::new(name);
    std::fs::write(root.0.join("talk.wav"), audio::wav(&beeps(6, &[1.0, 2.0, 3.0, 5.0]), RATE as u32)).unwrap();
    std::fs::write(root.0.join("other.wav"), audio::wav(&beeps(3, &[1.0]), RATE as u32)).unwrap();
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(RATE as u32)).unwrap();
    let media = ws.media_import(P, "talk.wav").unwrap().hash;
    let other = ws.media_import(P, "other.wav").unwrap().hash;
    ws.edit_apply(P, 0, &[place("talk", &media, 0, 10, 6), place("other", &other, 1, 30, 3)], None, None).unwrap();
    (root, ws, media)
}

fn place(id: &str, media: &str, track: u32, start: i64, duration: i64) -> Op {
    serde_json::from_value(json!({ "op": "add_clip", "id": id, "media": media, "stream": "audio", "track": track, "start": start, "duration": duration })).unwrap()
}

fn edit(ws: &mut Workspace, revision: i64, op: Value) {
    ws.edit_apply(P, revision, &[serde_json::from_value(op).unwrap()], None, None).unwrap();
}

#[test]
fn a_file_is_heard_once_and_kept_with_the_project() {
    let (root, mut ws, media) = project("once");
    let before = ws.project_status(P, None).unwrap();
    let mut ear = Stand::new(&["Uhm,", "go", "go", "now."]);
    let made = ws.transcribe_with(P, &of("talk.wav"), &mut ear).unwrap();
    near(&made, &[("Uhm,", 1000, 1400), ("go", 2000, 2400), ("go", 3000, 3400), ("now.", 5000, 5400)]);
    assert!(!made.reused && made.credit.contains("NVIDIA") && made.credit.contains("CC BY 4.0"));
    let marks: Vec<Option<Mark>> = made.said[0].words.iter().map(|w| if let Heard::Marked(.., m) = w { Some(*m) } else { None }).collect();
    assert_eq!(marks, [Some(Mark::Filler), Some(Mark::Repeat), None, None]);
    assert!(made.summary.starts_with("4 words from 1.0") && made.summary.contains("filler words: 1, repeats: 1"), "{}", made.summary);

    // A second time nobody listens, in another process, and in a copy of the project.
    let mut deaf = Stand { stops: 0, ..Stand::new(&["no"]) };
    let again = ws.transcribe_with(P, &of(&media), &mut deaf).unwrap();
    assert!(again.reused && again.said == made.said);
    let mut other = Workspace::without_cache(&root.0).unwrap();
    assert_eq!(other.transcribe_with(P, &of(&media), &mut deaf).unwrap().said, made.said);
    ws.project_export(P, "copy").unwrap();
    assert_eq!(other.transcribe_with("copy/copy.toma", &of(&media), &mut deaf).unwrap().said, made.said);

    // It is no edit, and the history is as sound as it was.
    let after = ws.project_status(P, None).unwrap();
    assert_eq!((before.revision, before.state_hash), (after.revision, after.state_hash));
    ws.project_replay(P).unwrap();

    // Part of it, by the times it gave.
    let part = ws.transcribe_with(P, &SpeechOrder { start: Some(t(3, 2)), end: Some(Time::int(4)), ..of(&media) }, &mut deaf).unwrap();
    assert_eq!(words(&part).len(), 2);
    let none = ws.transcribe_with(P, &SpeechOrder { start: Some(Time::int(3000)), ..of(&media) }, &mut deaf).unwrap();
    assert!(none.said[0].words.is_empty() && none.summary.starts_with("No words in this range"), "{}", none.summary);

    // What this engine may not read any more it says nothing of either: here the file is a link out of its folder.
    #[cfg(unix)]
    {
        std::fs::create_dir(root.0.join("inner")).unwrap();
        std::fs::copy(root.0.join(P), root.0.join("inner").join(P)).unwrap();
        std::os::unix::fs::symlink(root.0.join("talk.wav"), root.0.join("inner/talk.wav")).unwrap();
        let mut inner = Workspace::without_cache(root.0.join("inner")).unwrap();
        for order in [of(&media), SpeechOrder::default(), clip("talk")] {
            let e = inner.transcribe_with(P, &order, &mut deaf).unwrap_err();
            assert!(e.code == Code::NotFound && e.message.contains("may not read"), "{e}");
        }
    }
}

#[test]
fn words_follow_their_clip_through_cuts_and_speed() {
    let (_root, mut ws, _) = project("cuts");
    let mut ear = Stand::new(&["one", "two", "three", "four"]);
    // Asked of the clip, the file is heard as well.
    near(&ws.transcribe_with(P, &clip("talk"), &mut ear).unwrap(), &[("one", 11000, 11400), ("two", 12000, 12400), ("three", 13000, 13400), ("four", 15000, 15400)]);
    let mut deaf = Stand { stops: 0, ..Stand::new(&["no"]) };
    let all = |ws: &mut Workspace, deaf: &mut Stand| ws.transcribe_with(P, &SpeechOrder::default(), deaf).unwrap();
    let now = all(&mut ws, &mut deaf);
    assert_eq!(now.not_transcribed, ["other.wav"]);
    assert_eq!(now.said.iter().map(|s| (s.clip.as_deref(), s.track)).collect::<Vec<_>>(), [(Some("talk"), Some(0))]);

    // Cut in the third word, a quarter of the way in, so the second part has it. Then the part in front is taken out.
    edit(&mut ws, 1, json!({ "op": "split_clip", "id": "talk", "at": "131/10", "new_id": "rest" }));
    let cut = all(&mut ws, &mut deaf);
    near(&cut, &[("one", 11000, 11400), ("two", 12000, 12400), ("three", 13100, 13400), ("four", 15000, 15400)]);
    assert!(matches!(&cut.said[1].words[0], Heard::Marked(text, .., Mark::Cut) if text == "three"));
    edit(&mut ws, 2, json!({ "op": "remove_clip", "id": "talk" }));
    edit(&mut ws, 3, json!({ "op": "move_clip", "id": "rest", "start": 0 }));
    near(&all(&mut ws, &mut deaf), &[("three", 0, 300), ("four", 1900, 2300)]);

    // Twice as fast from 0 s, then backwards: the last word comes first.
    edit(&mut ws, 4, json!({ "op": "set_speed", "clip": "rest", "speed": 2, "pitch": "follow" }));
    near(&all(&mut ws, &mut deaf), &[("three", 0, 150), ("four", 950, 1150)]);
    edit(&mut ws, 5, json!({ "op": "set_speed", "clip": "rest", "speed": -1 }));
    near(&all(&mut ws, &mut deaf), &[("four", 600, 1000), ("three", 2600, 2900)]);

    // An earlier revision has its own times, and what is not heard says nothing.
    near(&ws.transcribe_with(P, &SpeechOrder { revision: Some(1), ..clip("talk") }, &mut deaf).unwrap(), &[("one", 11000, 11400), ("two", 12000, 12400), ("three", 13000, 13400), ("four", 15000, 15400)]);
    edit(&mut ws, 6, json!({ "op": "set_track", "track": 0, "muted": true }));
    assert!(words(&all(&mut ws, &mut deaf)).is_empty());
}

/// What was heard before a cancel is kept, and the next call goes on there.
#[test]
fn a_cancelled_call_is_gone_on_from() {
    let root = Root::new("cancel");
    let at: Vec<f64> = (0..45).map(|n| n as f64 * 8.0 + 1.0).collect();
    std::fs::write(root.0.join("long.wav"), audio::wav(&beeps(360, &at), RATE as u32)).unwrap();
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(RATE as u32)).unwrap();
    ws.media_import(P, "long.wav").unwrap();
    let mut ear = Stand { stops: 20, ..Stand::new(&["a", "b", "c"]) };
    assert_eq!(ws.transcribe_with(P, &of("long.wav"), &mut ear).unwrap_err().code, Code::Cancelled);
    let mut rest = Stand::new(&["x"]);
    let made = words(&ws.transcribe_with(P, &of("long.wav"), &mut rest).unwrap());
    assert!((20..=32).contains(&rest.said), "{} heard again", rest.said);
    assert_eq!(made.len(), 45);
    assert!(made.iter().zip(&at).all(|(w, at)| (w.1 - (at * 1000.0) as i64).abs() <= 25), "{made:?}");
    assert_eq!((made[0].0.as_str(), made[44].0.as_str()), ("a", "x"));
}

/// A long film comes in parts that meet.
#[test]
fn many_words_come_a_part_at_a_time() {
    let root = Root::new("many");
    // Six hundred words of 320 ms, 240 ms apart.
    let pcm: Vec<f32> = (0..600 * 8960).map(|n| if n % 8960 < 5120 { 0.3 * ((n as f32) * 0.2).sin() } else { 0.0 }).flat_map(|v| [v; 2]).collect();
    std::fs::write(root.0.join("fast.wav"), audio::wav(&pcm, 16000)).unwrap();
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    ws.media_import(P, "fast.wav").unwrap();
    let mut ear = Stand::new(&["la", "le", "lu"]);
    let first = ws.transcribe_with(P, &of("fast.wav"), &mut ear).unwrap();
    let rest = ws.transcribe_with(P, &SpeechOrder { start: first.next_start, ..of("fast.wav") }, &mut ear).unwrap();
    assert_eq!(words(&first).len(), 500);
    assert!(first.summary.contains("first 500") && rest.next_start.is_none());
    assert!(serde_json::to_string(&first).unwrap().len() < 16_000);
    let (a, b) = (words(&first), words(&rest));
    assert_eq!(a.len() + b.len(), ear.said);
    assert!(a.last().unwrap().2 <= b[0].1);
}

/// As agents send where to go on from: with quotes of its own, or as the field's name.
#[test]
fn where_to_go_on_from_is_understood_with_its_quotes_and_never_as_a_name() {
    let (_root, mut ws, _) = project("go-on");
    ws.transcribe_with(P, &of("talk.wav"), &mut Stand::new(&["la"])).unwrap();
    let mut call = |start: Value| {
        let reply = tomada::mcp::handle(&mut ws, &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "transcribe", "arguments": { "project": P, "media": "talk.wav", "start": start } } })).unwrap()["result"].clone();
        (reply["isError"] == json!(true), reply["structuredContent"].clone(), reply.to_string())
    };
    let words = |reply: &Value| reply["said"][0]["words"].as_array().unwrap().len();
    let whole = call(Value::Null);
    let part = call(json!("5/2"));
    assert!(!whole.0 && !part.0 && words(&whole.1) == 4 && words(&part.1) == 2, "{} {}", whole.2, part.2);
    for wrapped in ["\"5/2\"", "'5/2'", "\\\"5/2\\\"", " 5/2 "] {
        assert_eq!(call(json!(wrapped)).1, part.1, "{wrapped}");
    }
    assert_eq!(call(json!("\"0\"")).1, call(json!(0)).1);
    for name in ["next_start", "\"next_start\""] {
        let (failed, _, said) = call(json!(name));
        assert!(failed && said.contains("pass the number that stands there"), "{said}");
    }
    // What is no time is refused as before.
    let (failed, _, said) = call(json!("\"soon\""));
    assert!(failed && said.contains("is not a time"), "{said}");
}

#[test]
fn an_agent_is_told_the_size_before_anything_is_downloaded() {
    let (root, mut ws, _) = project("agent");
    // A folder without the models, for this process alone: no other test here reads it.
    std::env::set_var("TOMADA_MODELS", root.0.join("models"));
    let mut call = |args: Value| tomada::mcp::handle(&mut ws, &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "transcribe", "arguments": args } })).unwrap()["result"].clone();
    for download in [Value::Null, json!("670 MB")] {
        let mut args = json!({ "project": P, "media": "talk.wav" });
        if !download.is_null() {
            args["download"] = download;
        }
        let said = call(args)["content"][0]["text"].as_str().unwrap().to_string();
        assert!(said.contains(" MB download") && said.contains("call transcribe again with download"), "{said}");
    }
    assert!(!root.0.join("models").exists());
    let none = call(json!({ "project": P }));
    assert_eq!(none["structuredContent"]["not_transcribed"], json!(["talk.wav", "other.wav"]));
    let both = call(json!({ "project": P, "media": "talk.wav", "clip": "talk" }));
    assert_eq!(both["isError"], true);
}

#[test]
#[ignore = "needs the speech models, TOMADA_SPEECH_CLIP and TOMADA_SPEECH_TEXT"]
fn the_real_models_hear_a_recording() {
    let var = |name| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
    let root = Root::new("real");
    let name = PathBuf::from(var("TOMADA_SPEECH_CLIP"));
    let name = format!("clip.{}", name.extension().unwrap().to_string_lossy());
    std::fs::copy(var("TOMADA_SPEECH_CLIP"), root.0.join(&name)).unwrap();
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    ws.media_import(P, &name).unwrap();
    let made = words(&ws.transcribe(P, &of(&name)).unwrap());
    let bare = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let (got, want): (Vec<String>, Vec<String>) = (made.iter().map(|w| bare(&w.0)).collect(), var("TOMADA_SPEECH_TEXT").split_whitespace().map(bare).collect());
    let there = want.iter().filter(|w| got.contains(w)).count();
    assert!(there * 10 >= want.len() * 9, "{got:?}");
    assert!(made.windows(2).all(|w| w[0].1 < w[0].2 && w[0].2 <= w[1].1 + 1), "{made:?}");
}
