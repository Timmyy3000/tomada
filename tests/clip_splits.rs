//! Cutting a clip in two: the two clips play exactly what the one played, each
//! keeps what lies on its side, and a join puts them back.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::{json, Value};
use tomada::{audio, Clip, Code, Gain, MixOptions, Op, Role, Stream, Time, Workspace};

const P: &str = "splits.toma";
const RATE: i64 = 48000;

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-splits-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ffmpeg = |args: &[&str], file: &str| {
            let status = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).arg(dir.join(file)).status().expect("run ffmpeg");
            assert!(status.success());
        };
        for (file, tone) in [("a.wav", 220), ("b.wav", 331)] {
            let source = format!("aevalsrc=0.2*sin(2*PI*({tone}+20*sin(2*PI*0.3*t))*t):s=48000:d=4");
            ffmpeg(&["-f", "lavfi", "-i", &source, "-c:a", "pcm_f32le", "-ac", "2"], file);
        }
        ffmpeg(&["-f", "lavfi", "-i", "testsrc2=size=64x36:rate=30:duration=2", "-c:v", "ffv1"], "picture.mkv");
        Root(dir.canonicalize().unwrap())
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn samples(file: &str) -> Vec<f32> {
    std::fs::read(file).unwrap()[audio::WAV_HEADER..].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

/// One audio track of the head, from time 0 to `seconds`, silence where it has nothing.
fn track(ws: &mut Workspace, track: u32, seconds: i64) -> Vec<f32> {
    let made = ws.render_audio(P, "out.wav", &MixOptions { overwrite: true, tracks: Some(vec![track]), ..MixOptions::default() }).unwrap();
    let mut pcm = samples(&made.path);
    assert!(pcm.len() <= (seconds * RATE * 2) as usize);
    pcm.resize((seconds * RATE * 2) as usize, 0.0);
    pcm
}

fn t(n: i64, d: i64) -> Time {
    Time::new(n, d).unwrap()
}

fn clip(ws: &mut Workspace, id: &str) -> Clip {
    ws.project_status(P, None).unwrap().state.timeline.unwrap().clips.into_iter().find(|c| c.id == id).unwrap()
}

fn add(id: &str, media: &str, stream: Stream, track: u32, start: Time, source_in: Time, duration: Time) -> Op {
    Op::AddClip { id: Some(id.into()), media: media.into(), stream, track: Some(track), start, source_in, duration, gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None }
}


fn split(id: &str, at: Time, new_id: &str) -> Op {
    Op::SplitClip { id: id.into(), at: Some(at), frame: None, new_id: Some(new_id.into()), source_in: None, alone: false, links: None }
}

/// The whole mix of the head from time 0 to `seconds`.
fn mix(ws: &mut Workspace, seconds: i64) -> Vec<f32> {
    let made = ws.render_audio(P, "mix.wav", &MixOptions { overwrite: true, ..MixOptions::default() }).unwrap();
    let mut pcm = samples(&made.path);
    pcm.resize((seconds * RATE * 2) as usize, 0.0);
    pcm
}

fn same(what: &str, heard: &[f32], want: &[f32]) {
    assert_eq!(heard.len(), want.len(), "{what}");
    let wrong = heard.iter().zip(want).position(|(x, y)| x.to_bits() != y.to_bits());
    assert_eq!(wrong, None, "{what}: first different value at sample {:?}", wrong.map(|i| i / 2));
}

fn state(ws: &mut Workspace) -> (i64, String) {
    let status = ws.project_status(P, None).unwrap();
    (status.revision, status.state_hash)
}

#[test]
fn a_split_changes_nothing_that_is_heard() {
    let root = Root::new("sdk");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(48000)).unwrap();
    let a = ws.media_import(P, "a.wav").unwrap().hash;
    let b = ws.media_import(P, "b.wav").unwrap().hash;

    // A voice clip over 1/2 .. 7/2 s with a fade at each end, one level change
    // without a ramp ("word", 3/2 .. 5/2 s) and one with ("swell", 27/10 .. 16/5 s),
    // over music that ducks under it.
    let gain = |id: &str, start: Time, end: Time, ramp: Time| Op::SetGain { clip: "a".into(), id: Some(id.into()), start: Some(start), end: Some(end), offset: None, duration: None, gain_db: -6.0, ramp };
    let made = ws
        .edit_apply(
            P,
            0,
            &[
                add("a", &a, Stream::Audio, 0, t(1, 2), t(1, 4), Time::int(3)),
                add("music", &b, Stream::Audio, 1, Time::ZERO, Time::ZERO, Time::int(4)),
                gain("word", t(3, 2), t(5, 2), Time::ZERO),
                gain("swell", t(27, 10), t(16, 5), t(1, 10)),
                Op::SetFade { clip: "a".into(), fade_in: Some(t(1, 10)), fade_out: Some(t(1, 5)) },
                Op::SetTrack { stream: None, hidden: None, locked: None, track: 0, role: Some(Role::Voiceover), muted: None, gain_db: None, solo: None },
                Op::SetTrack { stream: None, hidden: None, locked: None, track: 1, role: Some(Role::Music), muted: None, gain_db: None, solo: None },
                Op::SetDuck { track: 1, by: vec![Role::Voiceover], depth_db: -12.0, attack: t(1, 5), recovery: t(1, 2) },
            ],
            None,
            None,
        )
        .unwrap();
    let whole = clip(&mut ws, "a");
    let (voice, music, all) = (track(&mut ws, 0, 4), track(&mut ws, 1, 4), mix(&mut ws, 4));
    assert!(music.iter().zip(&track(&mut ws, 1, 4)).all(|(x, y)| x.to_bits() == y.to_bits()));
    let unchanged = |ws: &mut Workspace, what: &str| {
        same(&format!("{what}: the voice"), &track(ws, 0, 4), &voice);
        same(&format!("{what}: the music under it"), &track(ws, 1, 4), &music);
        same(&format!("{what}: the mix"), &mix(ws, 4), &all);
    };

    // A cut between samples, inside the level change without a ramp.
    let at = t(200_001, 100_000);
    let cut = ws.edit_apply(P, made.revision, &[split("a", at, "a2")], None, None).unwrap();
    assert_eq!(cut.ops[0], split("a", at, "a2"));
    let (first, second) = (clip(&mut ws, "a"), clip(&mut ws, "a2"));
    let by = at.minus(t(1, 2)).unwrap();
    let word = |offset: Time, duration: Time| Gain { id: "word".into(), offset, duration, gain_db: -6.0, ramp: Time::ZERO, cut_before: Time::ZERO, cut_after: Time::ZERO };
    assert_eq!(first, Clip { duration: by, fade_out: Time::ZERO, gains: vec![word(Time::int(1), by.minus(Time::int(1)).unwrap())], ..whole.clone() }, "the first keeps the id, the fade in and its part of the level change");
    assert_eq!(
        second,
        Clip {
            id: "a2".into(),
            start: at,
            source_in: t(1, 4).plus(by).unwrap(),
            duration: Time::int(3).minus(by).unwrap(),
            fade_in: Time::ZERO,
            gains: vec![word(Time::ZERO, Time::int(2).minus(by).unwrap()), Gain { offset: t(11, 5).minus(by).unwrap(), ..whole.gains[1].clone() }],
            ..whole.clone()
        },
        "the second goes on in the source where the first stops, with the fade out and the rest"
    );
    unchanged(&mut ws, "after a cut between samples");

    // Undo is the join, and gives back the one clip exactly.
    let history = ws.history_list(P).unwrap();
    let undone = ws.edit_undo(P, cut.revision).unwrap();
    assert_eq!((undone.state_hash.as_str(), clip(&mut ws, "a")), (made.state_hash.as_str(), whole.clone()));
    assert_eq!(history.last().unwrap().ops, [split("a", at, "a2")]);
    assert_eq!(ws.history_list(P).unwrap().last().unwrap().ops, [Op::JoinClips { id: "a".into(), next: "a2".into(), alone: false, link: None }]);
    // The same cut again is the same state again.
    let again = ws.edit_apply(P, undone.revision, &[split("a", at, "a2")], None, None).unwrap();
    assert_eq!(again.state_hash, cut.state_hash);
    // And join_clips asked for directly does what undo did.
    let joined = ws.edit_apply(P, again.revision, &[Op::JoinClips { id: "a".into(), next: "a2".into(), alone: false, link: None }], None, None).unwrap();
    assert_eq!(joined.state_hash, made.state_hash);
    unchanged(&mut ws, "after a join");

    // More cuts: by frame, with a generated id, and exactly at the edges of level changes and fades.
    let by_frame = ws.edit_apply(P, joined.revision, &[Op::SplitClip { id: "a".into(), at: None, frame: Some(45), new_id: None, source_in: None, alone: false, links: None }], None, None).unwrap();
    let generated = format!("clip-{}-0", by_frame.revision);
    assert_eq!(by_frame.ops[0], split("a", t(3, 2), &generated), "the stored cut has the time and the id");
    assert_eq!((clip(&mut ws, "a").gains.len(), clip(&mut ws, &generated).gains.iter().map(|g| (g.id.as_str(), g.offset)).collect::<Vec<_>>()), (0, vec![("word", Time::ZERO), ("swell", t(6, 5))]), "a level change that starts at the cut goes to the second clip whole");
    unchanged(&mut ws, "after a cut where a level change starts");
    let more = ws
        .edit_apply(
            P,
            by_frame.revision,
            &[split("a", t(3, 5), "after-fade-in"), split(&generated, t(5, 2), "after-word"), split("after-word", t(16, 5), "after-swell"), split("after-swell", t(33, 10), "fade-out")],
            None,
            None,
        )
        .unwrap();
    assert_eq!((clip(&mut ws, "a").fade_in, clip(&mut ws, "a").duration, clip(&mut ws, "fade-out").fade_out, clip(&mut ws, "fade-out").duration), (t(1, 10), t(1, 10), t(1, 5), t(1, 5)), "a clip may be all fade");
    assert_eq!(clip(&mut ws, "after-word").gains, vec![Gain { offset: t(1, 5), ..whole.gains[1].clone() }]);
    unchanged(&mut ws, "after cutting it in six");
    // One undo takes back the four cuts of the batch; the same batch makes them again.
    let fewer = ws.edit_undo(P, more.revision).unwrap();
    assert_eq!(fewer.state_hash, by_frame.state_hash);
    let head = ws
        .edit_apply(P, fewer.revision, &[split("a", t(3, 5), "after-fade-in"), split(&generated, t(5, 2), "after-word"), split("after-word", t(16, 5), "after-swell"), split("after-swell", t(33, 10), "fade-out")], None, None)
        .unwrap();
    assert_eq!(head.state_hash, more.state_hash);

    // Refusals change nothing.
    let refused = |ws: &mut Workspace, ops: &[Op], what: &str| {
        let e = ws.edit_apply(P, head.revision, ops, None, None).unwrap_err();
        assert!(e.code == Code::InvalidOp && e.message.contains(what), "{what}: {}", e.message);
        assert_eq!(state(ws), (head.revision, more.state_hash.clone()));
    };
    refused(&mut ws, &[split("a", t(1, 2), "x")], "is not inside it");
    refused(&mut ws, &[split("a", t(3, 5), "x")], "is not inside it");
    refused(&mut ws, &[split("music", Time::int(9), "x")], "is not inside it");
    refused(&mut ws, &[split("a", t(11, 20), "x")], "inside the fade in");
    refused(&mut ws, &[split("fade-out", t(17, 5), "x")], "inside the fade out");
    refused(&mut ws, &[split("music", Time::int(2), "a")], "already exists");
    refused(&mut ws, &[split("music", Time::int(2), "not an id")], "new_id must be");
    refused(&mut ws, &[split("nobody", Time::int(2), "x")], "no clip");
    refused(&mut ws, &[Op::SplitClip { id: "music".into(), at: None, frame: None, new_id: None, source_in: None, alone: false, links: None }], "exactly one of at and frame");
    refused(&mut ws, &[Op::SplitClip { id: "music".into(), at: Some(Time::int(2)), frame: Some(60), new_id: None, source_in: None, alone: false, links: None }], "exactly one of at and frame");
    // A good cut before a bad one in a batch is not kept.
    let e = ws.edit_apply(P, head.revision, &[split("music", Time::int(2), "music2"), split("a", t(11, 20), "x")], None, None).unwrap_err();
    assert!(e.message.starts_with("ops[1]") && e.message.contains("Nothing was committed"), "{}", e.message);
    assert_eq!(state(&mut ws), (head.revision, more.state_hash.clone()));

    // What cannot be joined: clips that do not meet, or do not go on in the source, or have a fade between them.
    let join = |id: &str, next: &str| Op::JoinClips { id: id.into(), next: next.into(), alone: false, link: None };
    refused(&mut ws, &[join("a", "a")], "the same clip");
    refused(&mut ws, &[join("a", "music")], "not on the same track");
    refused(&mut ws, &[join("a", "after-word")], "must start where the first ends");
    refused(&mut ws, &[join("after-fade-in", "a")], "must start where the first ends");
    refused(&mut ws, &[Op::SetFade { clip: "after-fade-in".into(), fade_in: None, fade_out: Some(t(1, 100)) }, join("a", "after-fade-in"), join("a", &generated)], "a fade at the cut");
    refused(&mut ws, &[Op::TrimClip { id: "after-swell".into(), edge: tomada::Edge::Start, to: Some(t(13, 4)), delta_frames: None, restore: None, shortens: false, source_in: None, alone: false }, Op::MoveClip { id: "after-swell".into(), start: Some(t(16, 5)), delta_frames: None, track: None, alone: false }, join("after-word", "after-swell")], "does not go on from there");
    // The two parts of a divided level change join again only while they are still one level.
    refused(&mut ws, &[split(&generated, Time::int(2), "half"), Op::SetGain { clip: "half".into(), id: Some("word".into()), start: None, end: None, offset: Some(Time::ZERO), duration: Some(t(1, 2)), gain_db: -3.0, ramp: Time::ZERO }, join(&generated, "half")], "both have a level change with id \"word\"");

    // Every cut healed, in one batch: the one clip again, and the state it had.
    let healed = ws.edit_apply(P, head.revision, &[join("a", "after-fade-in"), join("a", &generated), join("a", "after-word"), join("a", "after-swell"), join("a", "fade-out")], None, None).unwrap();
    assert_eq!((healed.state_hash.as_str(), clip(&mut ws, "a")), (made.state_hash.as_str(), whole.clone()));
    unchanged(&mut ws, "after healing every cut");

    // A new process replays every cut and join.
    drop(ws);
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    assert_eq!(ws.project_replay(P).unwrap().head_revision, healed.revision);
    assert_eq!(ws.project_status(P, Some(more.revision)).unwrap().state_hash, more.state_hash);

    // Cuts across the ramped "swell" (27/10 .. 16/5 s, ramps of 1/10 s): inside
    // its ramp in, between samples, in its middle and inside its ramp out. Each
    // part keeps the whole shape, so every sample keeps its level.
    let swell = whole.gains.iter().find(|g| g.id == "swell").unwrap().clone();
    let cuts = [split("a", t(2_750_001, 1_000_000), "s1"), split("s1", Time::int(3), "s2"), split("s2", t(63, 20), "s3")];
    let parts = ws.edit_apply(P, healed.revision, &cuts, None, None).unwrap();
    let part = |ws: &mut Workspace, id: &str| clip(ws, id).gains.into_iter().find(|g| g.id == "swell").unwrap();
    let (first, last) = (part(&mut ws, "a"), part(&mut ws, "s3"));
    assert_eq!((first.offset, first.duration, first.cut_before, first.cut_after), (swell.offset, t(50_001, 1_000_000), Time::ZERO, t(449_999, 1_000_000)));
    assert_eq!((last.offset, last.duration, last.cut_before, last.cut_after), (Time::ZERO, t(1, 20), t(9, 20), Time::ZERO));
    let middle = part(&mut ws, "s2");
    assert_eq!((middle.cut_before, middle.duration, middle.cut_after), (t(3, 10), t(3, 20), t(1, 20)));
    unchanged(&mut ws, "after cutting across a ramp three times");
    // Whole timings say where the whole change lies; a whole change leaves them out.
    let inspect = serde_json::to_value(ws.timeline_inspect(P, Some(parts.revision), None, None).unwrap()).unwrap();
    let swells: Vec<&Value> = inspect["gains"].as_array().unwrap().iter().filter(|g| g["id"] == "swell").collect();
    assert_eq!(swells.len(), 4);
    assert!(swells.iter().all(|g| g["whole_first_sample"] == json!(129_600) && g["whole_end_sample"] == json!(153_600)), "{swells:?}");
    assert!(inspect["gains"].as_array().unwrap().iter().filter(|g| g["id"] == "word").all(|g| g.get("whole_first_sample").is_none()));

    // set_gain on a part makes it a whole change there; undo puts the part back.
    let set = ws.edit_apply(P, parts.revision, &[Op::SetGain { clip: "s2".into(), id: Some("swell".into()), start: None, end: None, offset: Some(Time::ZERO), duration: Some(t(3, 20)), gain_db: -6.0, ramp: Time::ZERO }], None, None).unwrap();
    assert_eq!(part(&mut ws, "s2").cut_before, Time::ZERO);
    let undone = ws.edit_undo(P, set.revision).unwrap();
    assert_eq!(part(&mut ws, "s2"), middle);
    let removed = ws.edit_apply(P, undone.revision, &[Op::RemoveGain { clip: "s2".into(), id: "swell".into() }], None, None).unwrap();
    let undone = ws.edit_undo(P, removed.revision).unwrap();
    assert_eq!(part(&mut ws, "s2"), middle);
    assert!(matches!(ws.history_list(P).unwrap().iter().rev().nth(1).unwrap().ops[..], [Op::RemoveGain { .. }]));
    let e = ws.edit_apply(P, undone.revision, &[Op::RestoreGain { clip: "s2".into(), gain: middle.clone() }], None, None).unwrap_err();
    assert!(e.code == Code::InvalidOp && e.message.contains("restore_gain"), "{}", e.message);
    let e = ws.edit_apply(P, undone.revision, &[Op::RemoveGain { clip: "s2".into(), id: "swell".into() }, Op::SetGain { clip: "s2".into(), id: Some("swell".into()), start: None, end: None, offset: Some(Time::ZERO), duration: Some(t(3, 20)), gain_db: -6.0, ramp: t(1, 10) }], None, None).unwrap_err();
    assert!(e.message.contains("must fit inside"), "{}", e.message);

    // A trim into a part shortens it to a whole change over what is left, with a note.
    let shortened = ws.edit_apply(P, undone.revision, &[Op::TrimClip { id: "s3".into(), edge: tomada::Edge::Start, to: Some(t(127, 40)), delta_frames: None, restore: None, shortens: false, source_in: None, alone: false }], None, None).unwrap();
    let now = part(&mut ws, "s3");
    assert_eq!((now.offset, now.duration, now.ramp, now.cut_before, now.cut_after), (Time::ZERO, t(1, 40), t(1, 80), Time::ZERO, Time::ZERO));
    assert_eq!(shortened.notes.len(), 1, "{:?}", shortened.notes);
    let back = ws.edit_undo(P, shortened.revision).unwrap();
    assert_eq!(part(&mut ws, "s3"), last);

    // A trim of a part's far edge leaves the samples at its near edge, by the cut, as they were.
    let far = ws.edit_apply(P, back.revision, &[Op::TrimClip { id: "s2".into(), edge: tomada::Edge::End, to: Some(t(157, 50)), delta_frames: None, restore: None, shortens: false, source_in: None, alone: false }], None, None).unwrap();
    let now = part(&mut ws, "s2");
    assert_eq!((now.cut_before, now.duration, now.cut_after, now.ramp), (t(3, 10), t(7, 50), Time::ZERO, t(1, 10)));
    // Its ramp out now starts 1/10 s before the new end, at 3.04 s.
    let near = 2 * 144_000..2 * 145_920;
    same("the samples by the cut after a trim of the far edge", &track(&mut ws, 0, 4)[near.clone()], &voice[near]);
    let back = ws.edit_undo(P, far.revision).unwrap();
    // A trim of its near edge keeps cut_after; here what is left (13/100 + 1/20 s)
    // no longer holds two ramps of 1/10 s, so they are shortened to half of it.
    let near = ws.edit_apply(P, back.revision, &[Op::TrimClip { id: "s2".into(), edge: tomada::Edge::Start, to: Some(t(151, 50)), delta_frames: None, restore: None, shortens: false, source_in: None, alone: false }], None, None).unwrap();
    let now = part(&mut ws, "s2");
    assert_eq!((now.offset, now.cut_before, now.duration, now.cut_after, now.ramp), (Time::ZERO, Time::ZERO, t(13, 100), t(1, 20), t(9, 100)));
    assert_eq!(near.notes.len(), 1, "{:?}", near.notes);
    let back = ws.edit_undo(P, near.revision).unwrap();

    // Joined in order, the parts are the one change again, and so is the state.
    let joined = ws.edit_apply(P, back.revision, &[join("a", "s1"), join("a", "s2"), join("a", "s3")], None, None).unwrap();
    assert_eq!(joined.state_hash, healed.state_hash);
}

#[test]
fn a_picture_and_its_sound_are_cut_together() {
    let root = Root::new("linked");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(48000)).unwrap();
    let sound = ws.media_import(P, "a.wav").unwrap().hash;
    let picture = ws.media_import(P, "picture.mkv").unwrap().hash;
    let made = ws
        .edit_apply(
            P,
            0,
            &[
                add("v", &picture, Stream::Video, 0, t(1, 5), t(1, 2), Time::int(1)),
                add("s", &sound, Stream::Audio, 0, t(1, 5), t(1, 2), Time::int(1)),
                Op::SetFade { clip: "s".into(), fade_in: None, fade_out: Some(t(1, 10)) },
            ],
            None,
            None,
        )
        .unwrap();
    let frames = ws.render_range(P, "before.mkv", None, None, None, false, true).unwrap().frame_hashes.unwrap();
    let heard = track(&mut ws, 0, 2);
    let both = |at: Time| vec![split("v", at, "v2"), split("s", at, "s2")];

    // Refused whole: the cut is inside the sound's fade, though the picture could be cut there.
    let e = ws.edit_apply(P, made.revision, &both(t(23, 20)), None, None).unwrap_err();
    assert!(e.message.starts_with("ops[1]") && e.message.contains("inside the fade out") && e.message.contains("Nothing was committed"), "{}", e.message);
    assert_eq!(state(&mut ws), (made.revision, made.state_hash.clone()));

    // Both cut at 7/10 s, between frames of neither, as one revision.
    let cut = ws.edit_apply(P, made.revision, &both(t(7, 10)), None, None).unwrap();
    assert_eq!(cut.revision, made.revision + 1);
    let (v, v2, s, s2) = (clip(&mut ws, "v"), clip(&mut ws, "v2"), clip(&mut ws, "s"), clip(&mut ws, "s2"));
    assert_eq!((v.start, v.source_in, v.duration, v2.start, v2.source_in, v2.duration), (t(1, 5), t(1, 2), t(1, 2), t(7, 10), Time::int(1), t(1, 2)));
    assert_eq!((s.duration, s.fade_out, s2.start, s2.source_in, s2.duration, s2.fade_out), (t(1, 2), Time::ZERO, t(7, 10), Time::int(1), t(1, 2), t(1, 10)));
    let seen = ws.timeline_inspect(P, None, None, None).unwrap();
    assert_eq!(seen.video.iter().map(|x| (x.first_frame, x.end_frame, x.clip.as_deref(), x.source_first_frame)).collect::<Vec<_>>(), [(0, 6, None, None), (6, 21, Some("v"), Some(15)), (21, 36, Some("v2"), Some(30))]);
    assert_eq!(ws.render_range(P, "after.mkv", None, None, None, false, true).unwrap().frame_hashes.unwrap(), frames, "every frame is the frame it was");
    same("the sound", &track(&mut ws, 0, 2), &heard);

    // The second half can now go its own way, and the first is untouched by that.
    let moved = ws.edit_apply(P, cut.revision, &[Op::MoveClip { id: "v2".into(), start: None, delta_frames: Some(15), track: None, alone: false }, Op::MoveClip { id: "s2".into(), start: None, delta_frames: Some(15), track: None, alone: false }], None, None).unwrap();
    let apart = ws.render_range(P, "apart.mkv", None, None, None, false, true).unwrap().frame_hashes.unwrap();
    assert_eq!((&apart[..21], &apart[36..51]), (&frames[..21], &frames[21..36]));
    let later = track(&mut ws, 0, 2);
    same("the first half of the sound", &later[..33_600 * 2], &heard[..33_600 * 2]);
    same("the second half, half a second later", &later[57_600 * 2..81_600 * 2], &heard[33_600 * 2..57_600 * 2]);
    assert!(later[33_600 * 2..57_600 * 2].iter().all(|x| *x == 0.0));
    // Halves that have moved apart do not join.
    let e = ws.edit_apply(P, moved.revision, &[Op::JoinClips { id: "v".into(), next: "v2".into(), alone: false, link: None }], None, None).unwrap_err();
    assert!(e.message.contains("must start where the first ends"), "{}", e.message);

    // Two undos, in a new process: the move, then both cuts at once.
    drop(ws);
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    assert_eq!(ws.project_replay(P).unwrap().head_revision, moved.revision);
    assert_eq!(ws.edit_undo(P, moved.revision).unwrap().state_hash, cut.state_hash);
    assert_eq!(ws.edit_undo(P, moved.revision + 1).unwrap().state_hash, made.state_hash);
    assert_eq!(ws.project_status(P, None).unwrap().state.timeline.unwrap().clips.len(), 2);
}

/// In a batch, a cut that is refused takes back the cuts before it too, and what went on the transitions with them.
#[test]
fn a_refused_split_in_a_batch_leaves_nothing_behind() {
    let root = Root::new("batch");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(48000)).unwrap();
    let film = ws.media_import(P, "picture.mkv").unwrap().hash;
    let op = |v: Value| serde_json::from_value::<Op>(v).unwrap();
    let v = |id: &str, track: u32, start: Time| add(id, &film, Stream::Video, track, start, t(1, 4), Time::int(1));
    let made = ws
        .edit_apply(
            P,
            0,
            &[
                v("a", 0, Time::ZERO),
                v("b", 0, Time::int(1)),
                v("c", 0, Time::int(2)),
                v("shut", 1, Time::ZERO),
                op(json!({ "op": "add_transition", "id": "in", "transition": "dissolve", "from": "a", "to": "b", "before": "1/5", "after": "1/5" })),
                op(json!({ "op": "add_transition", "id": "out", "transition": "dissolve", "from": "b", "to": "c", "before": "1/5", "after": "1/5" })),
                op(json!({ "op": "set_track", "stream": "video", "track": 1, "locked": true })),
            ],
            None,
            None,
        )
        .unwrap();
    let before = ws.project_status(P, None).unwrap();
    let good = split("b", t(3, 2), "b2");
    for (bad, says) in [
        (split("b", t(7, 4), "x"), "is not inside it"),
        (split("b2", t(7, 4), "c"), "already exists"),
        // Refused only once the clip is cut.
        (split("shut", t(1, 2), "x"), "locked"),
    ] {
        for ops in [vec![good.clone(), bad.clone()], vec![good.clone(), split("a", t(1, 2), "a2"), bad.clone(), split("c", t(5, 2), "c2")]] {
            let e = ws.edit_apply(P, made.revision, &ops, None, None).unwrap_err();
            assert!(e.code == Code::InvalidOp && e.message.contains(says), "{e}");
            assert_eq!(ws.project_status(P, None).unwrap(), before);
        }
    }
    // One that is only left out, as it changes nothing, does not undo the cut before it.
    let done = ws.edit_apply(P, made.revision, &[good, op(json!({ "op": "set_transform", "clip": "c", "x": 0 })), split("b2", t(7, 4), "b3")], None, None).unwrap();
    let ends = |ws: &mut Workspace| ws.project_status(P, None).unwrap().state.timeline.unwrap().transitions.iter().map(|t| (t.from.clone(), t.to.clone())).collect::<Vec<_>>();
    assert_eq!(ends(&mut ws), [("a".into(), "b".into()), ("b3".into(), "c".into())]);
    ws.project_replay(P).unwrap();
    ws.edit_undo(P, done.revision).unwrap();
    assert_eq!(ws.project_status(P, None).unwrap().state_hash, before.state_hash);
}

#[test]
fn a_linked_split_through_the_mcp_server() {
    let root = Root::new("mcp");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(48000)).unwrap();
    let sound = ws.media_import(P, "a.wav").unwrap().hash;
    let picture = ws.media_import(P, "picture.mkv").unwrap().hash;
    let made = ws
        .edit_apply(P, 0, &[add("v", &picture, Stream::Video, 0, Time::ZERO, Time::ZERO, Time::int(1)), add("s", &sound, Stream::Audio, 0, Time::ZERO, Time::ZERO, Time::int(1)), Op::SetFade { clip: "s".into(), fade_in: None, fade_out: Some(t(1, 10)) }], None, None)
        .unwrap();
    drop(ws);

    type Server = (std::process::Child, std::process::ChildStdin, BufReader<std::process::ChildStdout>, i64);
    let start = || -> Server {
        let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp")).arg("--root").arg(&root.0).arg("--no-cache").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("start tomada-mcp");
        let (stdin, stdout) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        let mut server = (child, stdin, stdout, 0);
        request(&mut server, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "splits", "version": "0" } }));
        writeln!(server.1, "{}", json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).unwrap();
        server
    };
    fn request(server: &mut Server, method: &str, params: Value) -> Value {
        server.3 += 1;
        writeln!(server.1, "{}", json!({ "jsonrpc": "2.0", "id": server.3, "method": method, "params": params })).unwrap();
        server.1.flush().unwrap();
        let mut line = String::new();
        server.2.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
    fn call(server: &mut Server, tool: &str, args: Value) -> (Value, bool) {
        let reply = request(server, "tools/call", json!({ "name": tool, "arguments": args }));
        (reply["result"]["structuredContent"].clone(), reply["result"]["isError"].as_bool().unwrap())
    }
    let clips = |server: &mut Server| -> Value { call(server, "project_status", json!({ "project": P, "detail": "full" })).0["state"]["timeline"]["clips"].clone() };

    let mut server = start();
    let listed = serde_json::to_string(&request(&mut server, "tools/list", json!({}))).unwrap();
    assert!(listed.contains("split_clip") && listed.contains("join_clips"));
    let before = clips(&mut server);
    // Refused whole: frame 28 is inside the sound's fade.
    let (refused, failed) = call(&mut server, "edit_apply", json!({ "project": P, "expected_revision": made.revision, "ops": [{ "op": "split_clip", "id": "v", "frame": 28 }, { "op": "split_clip", "id": "s", "frame": 28 }] }));
    assert!(failed && refused["error"]["code"] == "invalid_op" && refused["error"]["message"].as_str().unwrap().contains("inside the fade out"), "{refused}");
    assert_eq!(clips(&mut server), before);
    let (cut, failed) = call(&mut server, "edit_apply", json!({ "project": P, "expected_revision": made.revision, "ops": [{ "op": "split_clip", "id": "v", "frame": 12 }, { "op": "split_clip", "id": "s", "at": "2/5", "new_id": "s-tail" }] }));
    assert!(!failed, "{cut}");
    let tail = format!("clip-{}-0", made.revision + 1);
    assert_eq!(cut["ops"], json!([{ "op": "split_clip", "id": "v", "at": "2/5", "new_id": tail }, { "op": "split_clip", "id": "s", "at": "2/5", "new_id": "s-tail" }]));
    let after = clips(&mut server);
    let find = |id: &str| after.as_array().unwrap().iter().find(|c| c["id"] == id).unwrap().clone();
    assert_eq!(after.as_array().unwrap().len(), 4);
    assert_eq!((&find("s")["duration"], find("s").get("fade_out"), &find("s-tail")["source_in"], &find("s-tail")["fade_out"]), (&json!("2/5"), None, &json!("2/5"), &json!("1/10")));
    assert_eq!((&find(&tail)["start"], &find(&tail)["source_in"], &find(&tail)["duration"]), (&json!("2/5"), &json!("2/5"), &json!("3/5")));
    for bad in [json!({ "op": "split_clip", "id": "s" , "at": 0.5 }), json!({ "op": "split_clip", "id": "s", "frame": "12" }), json!({ "op": "split_clip", "at": 1 }), json!({ "op": "join_clips", "id": "s" })] {
        let (refused, failed) = call(&mut server, "edit_apply", json!({ "project": P, "expected_revision": cut["revision"], "ops": [bad] }));
        assert!(failed && refused["error"]["code"] == "invalid_request", "{refused}");
    }

    // A new server process sees it, heals one cut by hand, undoes that and then both cuts, and the history replays.
    drop(server.1);
    assert!(server.0.wait().unwrap().success());
    let mut server = start();
    assert_eq!(clips(&mut server), after);
    let (healed, failed) = call(&mut server, "edit_apply", json!({ "project": P, "expected_revision": cut["revision"], "ops": [{ "op": "join_clips", "id": "s", "next": "s-tail" }] }));
    assert!(!failed && clips(&mut server).as_array().unwrap().len() == 3, "{healed}");
    let (back, failed) = call(&mut server, "edit_undo", json!({ "project": P, "expected_revision": healed["revision"] }));
    assert!(!failed && back["state_hash"] == cut["state_hash"], "{back}");
    let (undone, failed) = call(&mut server, "edit_undo", json!({ "project": P, "expected_revision": back["revision"] }));
    assert!(!failed && undone["state_hash"] == json!(made.state_hash), "{undone}");
    assert_eq!(clips(&mut server), before);
    let (replayed, failed) = call(&mut server, "project_replay", json!({ "project": P }));
    assert!(!failed && replayed["revisions_verified"] == json!(made.revision + 5), "{replayed}");
    let _ = server.0.kill();
}
