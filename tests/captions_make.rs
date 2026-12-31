//! Captions from speech: one edit that undoes whole, over nothing that was
//! there, in the group of the clip that says it. A stand-in hears the sounds
//! made here. Needs ffmpeg.

use std::path::PathBuf;

use serde_json::{json, Value};
use tomada::speech::{parakeet::Said, Ear};
use tomada::{audio, CaptionOrder, Cue, SpeechOrder, Time, Workspace};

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
        Ok(audio.chunks(512).map(|c| if c.iter().any(|v| v.abs() > 0.01) { 0.9 } else { 0.0 }).collect())
    }

    fn words(&mut self, audio: &[f32], _: &dyn Fn() -> bool) -> tomada::Result<Vec<Said>> {
        // A word is 320 ms of one level: word `n` is at 0.05 + 0.01 n.
        let mut out: Vec<Said> = Vec::new();
        let mut last = usize::MAX;
        for (i, c) in audio.chunks(1280).enumerate() {
            let high = c.iter().fold(0f32, |m, v| m.max(v.abs()));
            if high < 0.045 {
                last = usize::MAX;
                continue;
            }
            let n = ((high - 0.05) / 0.01).round() as usize;
            match out.last_mut().filter(|_| n == last) {
                Some(w) => w.end = i + 1,
                None => out.push(Said { text: self.0[n].0.into(), first: i, end: i + 1, sure: self.0[n].1 }),
            }
            last = n;
        }
        Ok(out)
    }
}

/// Each word 320 ms and 160 ms of quiet, from 1 s on; `None` is a second of quiet.
fn speech(words: &[Option<&'static str>]) -> (Vec<f32>, Vec<&'static str>) {
    let (mut pcm, mut said) = (vec![0.0f32; RATE * 2], Vec::new());
    for w in words {
        let Some(w) = w else {
            pcm.extend(vec![0.0; RATE * 2]);
            continue;
        };
        let high = 0.05 + 0.01 * said.len() as f32;
        pcm.extend((0..5120).flat_map(|n| [if n % 2 == 0 { high } else { -high }; 2]));
        pcm.extend(vec![0.0; 2560 * 2]);
        said.push(*w);
    }
    pcm.extend(vec![0.0; RATE * 2]);
    (pcm, said)
}

fn build(name: &str, words: &[Option<&'static str>], unsure: &[&str], canvas: (u32, u32)) -> (Root, Workspace, i64) {
    let dir = std::env::temp_dir().join(format!("tomada-captions-make-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let root = Root(dir.canonicalize().unwrap());
    let (pcm, said) = speech(words);
    std::fs::write(root.0.join("talk.wav"), audio::wav(&pcm, RATE as u32)).unwrap();
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, canvas.0, canvas.1, Time::int(25), Some(RATE as u32)).unwrap();
    let media = ws.media_import(P, "talk.wav").unwrap().hash;
    let duration = format!("{}/{RATE}", pcm.len() / 2);
    let made = edit(&mut ws, 0, json!([{ "op": "add_clip", "id": "talk", "media": media, "stream": "audio", "track": 0, "start": 0, "duration": duration }]));
    let mut ear = Reads(said.iter().map(|w| (*w, if unsure.contains(w) { 0.4 } else { 0.95 })).collect());
    let heard = ws.transcribe_with(P, &SpeechOrder { media: Some(media), ..Default::default() }, &mut ear).unwrap();
    assert_eq!(heard.said[0].words.len(), said.len(), "{:?}", heard.said[0].words);
    (root, ws, made)
}

fn edit(ws: &mut Workspace, revision: i64, ops: Value) -> i64 {
    ws.edit_apply(P, revision, &serde_json::from_value::<Vec<_>>(ops).unwrap(), None, None).unwrap().revision
}

fn cues(ws: &mut Workspace) -> Vec<Cue> {
    let state = ws.project_status(P, None).unwrap().state;
    state.timeline.unwrap().captions.map_or(Vec::new(), |c| c.cues)
}

fn texts(cues: &[Cue]) -> Vec<&str> {
    cues.iter().map(|c| c.text.as_str()).collect()
}

const TALK: &[Option<&str>] = &[
    Some("Uh,"), Some("my"), Some("name"), Some("is"), Some("Kat."), None, Some("I"), Some("came"), Some("here"), Some("with"), Some("a"), Some("small"), Some("bag"), Some("and"), Some("two"), Some("old"), Some("cameras,"), Some("and"), Some("nobody"), Some("knew"), Some("me."),
];

#[test]
fn speech_becomes_captions_in_one_edit() {
    let (_root, mut ws, first) = build("one", TALK, &["Kat.", "knew"], (1920, 1080));
    let made = ws.captions_make(P, first, &CaptionOrder::default()).unwrap();
    let now = cues(&mut ws);
    assert_eq!(texts(&now), ["My name is Kat.", "I came here with a small bag", "and two old cameras,\nand nobody knew me."]);
    assert!(now.iter().all(|c| c.end.as_f64() - c.start.as_f64() >= 1.0 && c.heard.as_deref() == Some(c.text.as_str())));
    assert!((now[0].start.as_f64() - 1.48).abs() < 0.03, "{:?}", now[0]);
    assert_eq!(made.cues.iter().map(|c| c.3.as_str()).collect::<Vec<_>>(), texts(&now));
    assert_eq!(made.check.iter().map(|c| (c.0.as_str(), c.2, c.3.as_str())).collect::<Vec<_>>(), [("Kat.", 40, now[0].id.as_str()), ("knew", 40, now[2].id.as_str())]);
    assert!(made.summary.contains("3 captions") && made.summary.contains("1 fillers") && made.note.contains("same time"), "{}", made.summary);

    // One undo takes all of them back.
    ws.edit_undo(P, made.revision).unwrap();
    assert!(cues(&mut ws).is_empty());
    ws.project_replay(P).unwrap();
    // An old revision is no place to put them.
    assert_eq!(ws.captions_make(P, first, &CaptionOrder::default()).unwrap_err().code, tomada::Code::StaleRevision);
}

/// In a scene its own clips are captioned, by its own clock; for the film as a whole it is said where the words are.
#[test]
fn a_scene_has_its_own_captions() {
    let (_root, mut ws, first) = build("scene", TALK, &[], (1920, 1080));
    let state = ws.project_status(P, None).unwrap().state;
    let talk = &state.timeline.as_ref().unwrap().clips[0];
    let clip = json!({ "op": "add_clip", "id": "said", "media": talk.media, "stream": "audio", "track": 0, "start": 2, "duration": talk.duration });
    let head = edit(&mut ws, first, json!([{ "op": "set_sequence", "id": "a" }]));
    ws.set_sequence(Some("a"));
    let head = edit(&mut ws, head, json!([clip]));
    ws.set_sequence(None);
    let long = talk.duration.times(Time::int(25)).unwrap().floor() / 25;
    let head = edit(&mut ws, head, json!([{ "op": "add_clip", "id": "shown", "media": "sequence:a", "stream": "video", "track": 0, "start": 30, "duration": long, "sound": true }]));

    // The film's own, and where the others are.
    let all = ws.transcribe(P, &SpeechOrder::default()).unwrap();
    assert!(all.said.len() == 1 && all.said[0].clip.as_deref() == Some("talk") && all.summary.contains("with sequence, \"a\""), "{}", all.summary);
    let e = ws.captions_make(P, head, &CaptionOrder { clip: Some("shown".into()), ..Default::default() }).unwrap_err();
    assert!(e.message.contains("call this with sequence \"a\""), "{e}");

    ws.set_sequence(Some("a"));
    let made = ws.captions_make(P, head, &CaptionOrder::default()).unwrap();
    assert!(!made.summary.contains("with sequence"), "{}", made.summary);
    ws.set_sequence(None);
    let state = ws.project_status(P, None).unwrap().state;
    assert!(state.timeline.unwrap().captions.is_none(), "none in the film itself");
    let inside = &state.sequences[0].captions.as_ref().unwrap().cues;
    assert_eq!(texts(inside), ["My name is Kat.", "I came here with a small bag", "and two old cameras,\nand nobody knew me."]);
    assert!((inside[0].start.as_f64() - 3.48).abs() < 0.03, "{:?}", inside[0]);
}

#[test]
fn what_is_there_is_kept_unless_told_otherwise() {
    let (_root, mut ws, first) = build("kept", TALK, &[], (1920, 1080));
    let by_hand = edit(&mut ws, first, json!([{ "op": "add_cue", "id": "mine", "start": "1", "end": "7/2", "text": "Kat, photographer" }]));
    let made = ws.captions_make(P, by_hand, &CaptionOrder::default()).unwrap();
    assert_eq!(texts(&cues(&mut ws)), ["Kat, photographer", "I came here with a small bag", "and two old cameras,\nand nobody knew me."]);
    assert!(made.summary.contains("1 that were there were kept"), "{}", made.summary);
    // All is captioned now.
    let e = ws.captions_make(P, made.revision, &CaptionOrder::default()).unwrap_err();
    assert!(e.message.contains("replace: true"), "{e}");

    // Only the stretch asked for is made anew.
    let part = CaptionOrder { start: Some(Time::int(0)), end: Some(Time::int(4)), replace: true, ..Default::default() };
    let made = ws.captions_make(P, made.revision, &part).unwrap();
    assert_eq!(texts(&cues(&mut ws)), ["My name is Kat.", "I came here with a small bag", "and two old cameras,\nand nobody knew me."]);
    assert_eq!(made.lost, ["Kat, photographer"]);
    assert_eq!(made.cues.len(), 1);
}

/// What is played of the talk, by seconds of its file, in this order.
fn pieces(name: &str, words: &[Option<&'static str>], parts: &[(&str, &str)]) -> Vec<String> {
    let (_root, mut ws, first) = build(name, words, &[], (1920, 1080));
    let clip = ws.project_status(P, None).unwrap().state.timeline.unwrap().clips[0].clone();
    let mut ops = vec![json!({ "op": "remove_clip", "id": "talk" })];
    let mut at = Time::ZERO;
    for (i, (from, until)) in parts.iter().enumerate() {
        let (from, until): (Time, Time) = (serde_json::from_value(json!(from)).unwrap(), serde_json::from_value(json!(until)).unwrap());
        let long = until.minus(from).unwrap();
        ops.push(json!({ "op": "add_clip", "id": format!("p{i}"), "media": clip.media, "stream": "audio", "track": 0, "start": at, "duration": long, "source_in": from }));
        at = at.plus(long).unwrap();
    }
    let cut = edit(&mut ws, first, Value::Array(ops));
    ws.captions_make(P, cut, &CaptionOrder::default()).unwrap();
    texts(&cues(&mut ws)).join(" ").split_whitespace().map(String::from).collect()
}

/// Word n begins at 1 + 0.48 n seconds.
#[test]
fn a_sentence_begins_the_same_with_its_filler_or_without() {
    for (i, (words, says)) in [
        // The filler has the capital, or nothing has it.
        (["The", "lighthouse.", "Uhm,", "it", "shows", "us."], "The lighthouse. It shows us."),
        (["The", "lighthouse.", "uh,", "it", "shows", "us."], "The lighthouse. It shows us."),
        // The filler has the dot.
        (["The", "lighthouse", "uh.", "it", "shows", "us."], "The lighthouse. It shows us."),
        // It is in the middle of a sentence.
        (["The", "lighthouse", "uh,", "it", "shows", "us."], "The lighthouse it shows us."),
        (["At", "the", "uh...", "lighthouse", "of", "ours."], "At the lighthouse of ours."),
        // A dot that ends no sentence, and one that does.
        (["At", "p.m.", "uh,", "on", "the", "beach."], "At p.m. on the beach."),
        (["Shops,", "etc.", "uh,", "and", "so", "on."], "Shops, etc. and so on."),
        (["Am", "3.", "äh,", "oder", "am", "4."], "Am 3. oder am 4."),
        (["Oh", "no.", "Uhm,", "it's", "the", "way."], "Oh no. It's the way."),
        // It has its capital further in.
        (["The", "shop.", "uh,", "iPhone", "sales", "rose."], "The shop. iPhone sales rose."),
    ].into_iter().enumerate() {
        let words = words.map(Some);
        assert_eq!(pieces(&format!("with-{i}"), &words, &[("0", "39/10")]).join(" "), says, "{words:?}");
        assert_eq!(pieces(&format!("without-{i}"), &words, &[("0", "19/10"), ("12/5", "39/10")]).join(" "), says, "{words:?} without the filler");
    }
}

#[test]
fn a_sentence_cut_in_the_middle_gets_no_capital() {
    let words = ["We", "left.", "Then", "I-", "uh,", "we", "went", "home."].map(Some);
    // After "left." comes what followed in the middle of the next sentence: with the filler, without it, and further on.
    for (name, from) in [("broken-word", "12/5"), ("filler", "29/10"), ("no-filler", "17/5"), ("later", "77/20")] {
        let said = pieces(name, &words, &[("0", "19/10"), (from, "24/5")]).join(" ");
        assert!(said == "We left. we went home." || name == "later" && said == "We left. went home.", "{name}: {said}");
    }
    // A clip that ends in the filler.
    let words = ["The", "lighthouse", "uh.", "it", "shows", "us."].map(Some);
    assert_eq!(pieces("half", &words, &[("0", "219/100"), ("12/5", "39/10")]).join(" "), "The lighthouse. It shows us.");
    let words = ["We", "left.", "Uhm,", "so", "we", "went", "home."].map(Some);
    assert_eq!(pieces("word-gone", &words, &[("0", "47/20"), ("29/10", "43/10")]).join(" "), "We left. we went home.");
}

/// A filler of somebody else, in the middle of what one says.
#[test]
fn a_filler_on_another_track_ends_no_sentence() {
    let (_root, mut ws, first) = build("two", &["The", "lighthouse", "shows.", "Hmm."].map(Some), &[], (1920, 1080));
    let media = ws.project_status(P, None).unwrap().state.timeline.unwrap().clips[0].media.clone();
    let both = edit(&mut ws, first, json!([
        { "op": "trim_clip", "id": "talk", "edge": "end", "to": "12/5" },
        { "op": "add_clip", "id": "other", "media": media, "stream": "audio", "track": 1, "start": "27/20", "duration": "2/5", "source_in": "12/5" }
    ]));
    ws.captions_make(P, both, &CaptionOrder::default()).unwrap();
    assert_eq!(texts(&cues(&mut ws)).join(" "), "The lighthouse shows.");
}

/// After a cut they are made anew, and what somebody put right stays right.
#[test]
fn they_follow_a_cut_and_corrections_stay() {
    let (_root, mut ws, first) = build("again", TALK, &[], (1920, 1080));
    let made = ws.captions_make(P, first, &CaptionOrder::default()).unwrap();
    let ids: Vec<String> = cues(&mut ws).into_iter().map(|c| c.id).collect();
    let right = edit(&mut ws, made.revision, json!([
        { "op": "update_cue", "id": ids[0], "text": "My name is Cath." },
        { "op": "update_cue", "id": ids[2], "text": "Nobody there had heard of me." }
    ]));
    // Without the first second, and twice as fast.
    let cut = edit(&mut ws, right, json!([
        { "op": "trim_clip", "id": "talk", "edge": "start", "to": 1 },
        { "op": "move_clip", "id": "talk", "start": 0 },
        { "op": "set_speed", "clip": "talk", "speed": 2, "pitch": "follow" }
    ]));
    let again = ws.captions_make(P, cut, &CaptionOrder { replace: true, ..Default::default() }).unwrap();
    let now = cues(&mut ws);
    assert!(now[0].text.starts_with("My name is Cath."), "{now:?}");
    assert!((now[0].start.as_f64() - 0.24).abs() < 0.03, "{:?}", now[0]);
    assert_eq!(again.lost, ["Nobody there had heard of me."]);
    // Also the one that was past the end of the shorter film.
    let end = ws.timeline_inspect(P, None, None, None).unwrap().duration;
    assert!(now.iter().all(|c| c.end <= end), "{now:?}");
    assert!(!texts(&now).iter().any(|t| t.contains("had heard")));
    ws.edit_undo(P, again.revision).unwrap();
    assert_eq!(cues(&mut ws)[2].text, "Nobody there had heard of me.");
}

#[test]
fn a_few_words_at_a_time_fit_a_tall_canvas() {
    let (_root, mut ws, first) = build("tall", TALK, &[], (1080, 1920));
    // Two lines are as long as the canvas is wide, not longer.
    let made = ws.captions_make(P, first, &CaptionOrder::default()).unwrap();
    assert!(cues(&mut ws).iter().flat_map(|c| c.text.split('\n')).all(|l| l.chars().count() <= 30), "{:?}", cues(&mut ws));
    let few = ws.captions_make(P, made.revision, &CaptionOrder { words: Some(3), replace: true, ..Default::default() }).unwrap();
    let now = cues(&mut ws);
    assert!(now.len() >= 7 && now.iter().all(|c| c.text.split(' ').count() <= 3 && !c.text.contains('\n')), "{now:?}");
    assert!(now.windows(2).all(|w| w[0].end <= w[1].start));
    for (order, says) in [(CaptionOrder { words: Some(0), ..Default::default() }, "1 to 10"), (CaptionOrder { line: Some(3), ..Default::default() }, "8 to 100")] {
        assert!(ws.captions_make(P, few.revision, &order).unwrap_err().message.contains(says));
    }
}

#[test]
fn cues_go_with_the_group_of_their_clip() {
    let (_root, mut ws, first) = build("group", TALK, &[], (1920, 1080));
    // The part before the pause in a group of its own.
    let cut = edit(&mut ws, first, json!([{ "op": "split_clip", "id": "talk", "at": 4, "new_id": "rest" }]));
    let grouped = edit(&mut ws, cut, json!([{ "op": "group_range", "group": "hello", "clips": ["talk"] }]));
    let made = ws.captions_make(P, grouped, &CaptionOrder::default()).unwrap();
    let now = cues(&mut ws);
    assert_eq!(now.iter().map(|c| c.group.as_deref()).collect::<Vec<_>>(), [Some("hello"), None, None]);
    assert!(now[0].end <= Time::int(4));
    // It moves with the part.
    edit(&mut ws, made.revision, json!([{ "op": "move_group", "group": "hello", "by": 20 }]));
    let moved = cues(&mut ws).into_iter().find(|c| c.group.is_some()).unwrap();
    assert_eq!(moved.start, now[0].start.plus(Time::int(20)).unwrap());
    // Only one clip's words.
    let e = ws.captions_make(P, made.revision, &CaptionOrder { clip: Some("nobody".into()), ..Default::default() }).unwrap_err();
    assert_eq!(e.code, tomada::Code::NotFound);
}

#[test]
fn an_agent_is_told_what_to_do_first() {
    let (root, mut ws, first) = build("agent", TALK, &[], (1920, 1080));
    std::fs::write(root.0.join("new.wav"), audio::wav(&speech(&[Some("a")]).0, RATE as u32)).unwrap();
    let media = ws.media_import(P, "new.wav").unwrap().hash;
    let more = edit(&mut ws, first, json!([{ "op": "add_clip", "id": "new", "media": media, "stream": "audio", "track": 1, "start": 30, "duration": 1 }]));
    let mut call = |args: Value| tomada::mcp::handle(&mut ws, &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "captions_make", "arguments": args } })).unwrap()["result"].clone();
    let none = call(json!({ "project": P, "expected_revision": more, "clip": "new" }));
    assert!(none["content"][0]["text"].as_str().unwrap().contains("Call transcribe"), "{none}");
    let made = call(json!({ "project": P, "expected_revision": more, "start": "0", "end": "9" }))["structuredContent"].clone();
    assert_eq!(made["revision"], more + 1, "{made}");
    assert_eq!(made["not_transcribed"], json!(["new.wav"]));
}
