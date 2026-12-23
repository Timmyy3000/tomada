//! Trimming an edge of a clip: the clip gets shorter or longer at that end,
//! what it still plays stays where it was, and nothing it holds is lost to
//! make a trim fit.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::{json, Value};
use tomada::{audio, Clip, Code, Edge, MixOptions, Op, Stream, Time, Workspace};

const P: &str = "trims.toma";
const RATE: i64 = 48000;

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-trims-{}-{name}", std::process::id()));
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

fn trim(id: &str, edge: Edge, to: Time) -> Op {
    Op::TrimClip { id: id.into(), edge, to: Some(to), delta_frames: None, restore: None, shortens: false, source_in: None, alone: false }
}

fn add(id: &str, media: &str, stream: Stream, track: u32, start: Time, source_in: Time, duration: Time) -> Op {
    Op::AddClip { id: Some(id.into()), media: media.into(), stream, track: Some(track), start, source_in, duration, gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None }
}

/// The first output sample at or after an instant.
fn at(time: Time) -> i64 {
    let n = time.num() as i128 * RATE as i128;
    (n.div_euclid(time.den() as i128) + i128::from(n.rem_euclid(time.den() as i128) != 0)) as i64
}

#[test]
fn a_trim_moves_one_edge_and_nothing_else() {
    let root = Root::new("sdk");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(48000)).unwrap();
    let a = ws.media_import(P, "a.wav").unwrap().hash;
    let b = ws.media_import(P, "b.wav").unwrap().hash;

    // The reference: the whole source on the timeline, placed so that source
    // time s plays at s + 1/2. Every trimmed form of the clip must play these
    // samples where it plays at all, each multiplied once by its fades and by
    // the level change from 3/2 s to 2 s.
    let word = Op::SetGain { clip: "a".into(), id: Some("word".into()), start: Some(t(3, 2)), end: Some(Time::int(2)), offset: None, duration: None, gain_db: -6.0, ramp: t(1, 100) };
    let whole = ws.edit_apply(P, 0, &[add("a", &a, Stream::Audio, 0, t(1, 2), Time::ZERO, Time::int(4))], None, None).unwrap();
    let bare = track(&mut ws, 0, 5);
    let empty = ws.edit_undo(P, whole.revision).unwrap();

    // The clip under test: 1 s .. 3 s of the timeline, the same alignment, the same level change, and a fade at each end.
    let fades = Op::SetFade { clip: "a".into(), fade_in: Some(t(1, 10)), fade_out: Some(t(1, 5)) };
    let made = ws.edit_apply(P, empty.revision, &[add("a", &a, Stream::Audio, 0, Time::int(1), t(1, 2), Time::int(2)), word, fades], None, None).unwrap();
    let before = clip(&mut ws, "a");
    // What a clip covering `start .. end` must sound like.
    let expected = |start: Time, end: Time| -> Vec<f32> {
        let fade = audio::Fades { first: at(start), end: at(end), fade_in: 4800, fade_out: 9600 };
        let level = audio::Shape { first: 72000, end: 96000, factor: audio::amplitude(-6.0), ramp: 480, whole: None };
        bare.chunks_exact(2)
            .enumerate()
            .flat_map(|(n, frame)| {
                let n = n as i64;
                if n < fade.first || n >= fade.end {
                    return [0.0, 0.0];
                }
                let f = fade.at(n) * level.at(n);
                [frame[0], frame[1]].map(|v| if f == 1.0 { v } else { (v as f64 * f) as f32 })
            })
            .collect()
    };
    let same = |ws: &mut Workspace, start: Time, end: Time, what: &str| {
        let (heard, want) = (track(ws, 0, 5), expected(start, end));
        let wrong = heard.iter().zip(&want).position(|(x, y)| x.to_bits() != y.to_bits());
        assert_eq!(wrong, None, "{what}: first wrong value at sample {:?}", wrong.map(|i| i / 2));
    };
    same(&mut ws, Time::int(1), Time::int(3), "before any trim");

    // Each edge, in and out, on and off the sample grid, by a time and by frames.
    let mut head = made.revision;
    let (mut start, mut end) = (Time::int(1), Time::int(3));
    let steps: Vec<(Op, Time, Time, &str)> = vec![
        (trim("a", Edge::Start, t(5, 4)), t(5, 4), Time::int(3), "the start a quarter second later"),
        (trim("a", Edge::Start, t(3, 4)), t(3, 4), Time::int(3), "the start out past where it began, into more of the source"),
        (trim("a", Edge::End, t(5, 2)), t(3, 4), t(5, 2), "the end half a second earlier"),
        (trim("a", Edge::End, t(7, 2)), t(3, 4), t(7, 2), "the end out into more of the source"),
        (Op::TrimClip { id: "a".into(), edge: Edge::Start, to: None, delta_frames: Some(6), restore: None, shortens: false, source_in: None, alone: false }, t(19, 20), t(7, 2), "the start six frames later"),
        (Op::TrimClip { id: "a".into(), edge: Edge::End, to: None, delta_frames: Some(-45), restore: None, shortens: false, source_in: None, alone: false }, t(19, 20), Time::int(2), "the end 45 frames earlier, to where the level change ends"),
        (trim("a", Edge::Start, t(150_001, 100_000)), t(150_001, 100_000), Time::int(2), "the start between samples, just inside the level change's start"),
    ];
    let mut history = vec![(head, ws.project_status(P, None).unwrap().state_hash)];
    for (i, (op, new_start, new_end, what)) in steps.iter().enumerate() {
        if i == 6 {
            // That last one cuts into the level change by a hair: it is shortened to the clip, said so, and undone exactly.
            let cut = ws.edit_apply(P, head, std::slice::from_ref(op), None, None).unwrap();
            assert_eq!(cut.notes, ["level change \"word\" of clip \"a\" now covers 150001/100000 .. 2 s (was 3/2 .. 2 s)"]);
            let g = &clip(&mut ws, "a").gains[0];
            assert_eq!((g.offset, g.duration, g.ramp), (Time::ZERO, t(49_999, 100_000), t(1, 100)));
            let back = ws.edit_undo(P, cut.revision).unwrap();
            assert_eq!(back.state_hash, ws.project_status(P, Some(head)).unwrap().state_hash, "the undo restores the level change exactly");
            // Up to its start leaves it whole.
            let done = ws.edit_apply(P, back.revision, &[trim("a", Edge::Start, t(3, 2))], None, None).unwrap();
            assert!(done.notes.is_empty());
            head = done.revision;
            (start, end) = (t(3, 2), *new_end);
            assert_eq!(clip(&mut ws, "a").gains[0].offset, Time::ZERO, "the level change now starts with the clip");
        } else {
            let done = ws.edit_apply(P, head, std::slice::from_ref(op), None, None).unwrap();
            assert_eq!(done.ops[0], trim("a", if *new_start != start { Edge::Start } else { Edge::End }, if *new_start != start { *new_start } else { *new_end }), "the stored form has the time");
            head = done.revision;
            (start, end) = (*new_start, *new_end);
        }
        let now = clip(&mut ws, "a");
        // Identity and alignment: the same source instant is at the same timeline instant.
        assert_eq!((now.id.as_str(), now.track, now.start, now.start.plus(now.duration).unwrap()), ("a", 0, start, end), "{what}");
        assert_eq!(now.start.minus(now.source_in).unwrap(), t(1, 2), "{what}: source time 0 still falls at 1/2 s");
        assert_eq!((now.fade_in, now.fade_out, now.gains.len(), now.gains[0].id.as_str()), (before.fade_in, before.fade_out, 1, "word"), "{what}");
        assert_eq!(now.start.plus(now.gains[0].offset).unwrap(), t(3, 2), "{what}: the level change is still at 3/2 s on the timeline");
        assert_eq!((now.gains[0].duration, now.gains[0].gain_db, now.gains[0].ramp), (before.gains[0].duration, -6.0, t(1, 100)));
        same(&mut ws, start, end, what);
        history.push((head, ws.project_status(P, None).unwrap().state_hash));
    }
    // The clip is now exactly the level change, with both fades inside it: 3/2 s .. 2 s.
    assert_eq!((start, end), (t(3, 2), Time::int(2)));

    // What is refused: a trim that would leave no clip, leave the source or the timeline, or overlap. Nothing is committed.
    let other = ws
        .edit_apply(
            P,
            head,
            &[
                add("b", &b, Stream::Audio, 0, Time::int(3), Time::ZERO, Time::int(1)),
                add("c", &b, Stream::Audio, 1, t(1, 10), t(1, 20), t(3, 1)),
                add("d", &b, Stream::Audio, 2, t(1, 2), Time::int(1), t(1, 2)),
                Op::SetGain { clip: "c".into(), id: Some("g1".into()), start: Some(Time::int(1)), end: Some(t(3, 2)), offset: None, duration: None, gain_db: -3.0, ramp: Time::ZERO },
                Op::SetGain { clip: "c".into(), id: Some("g2".into()), start: Some(Time::int(2)), end: Some(t(5, 2)), offset: None, duration: None, gain_db: 3.0, ramp: Time::ZERO },
                Op::SetFade { clip: "b".into(), fade_in: Some(t(1, 5)), fade_out: Some(t(1, 5)) },
            ],
            None,
            None,
        )
        .unwrap();
    head = other.revision;
    let rest = ws.project_status(P, None).unwrap().state_hash;
    for (op, says, why) in [
        (trim("a", Edge::Start, Time::int(2)), "nothing of the clip would be left", "the start at the end"),
        (trim("a", Edge::Start, Time::int(5)), "nothing of the clip would be left", "the start past the end"),
        (trim("a", Edge::End, t(3, 2)), "nothing of the clip would be left", "the end at the start"),
        (trim("a", Edge::End, Time::int(1)), "nothing of the clip would be left", "the end before the start"),
        (trim("a", Edge::Start, t(2, 5)), "before the source begins", "more source than there is, at the start"),
        (trim("a", Edge::End, t(19, 4)), "ends at 4 s", "more source than there is, at the end"),
        (trim("a", Edge::End, t(7, 2)), "overlap", "into the next clip on the track"),
        (trim("c", Edge::Start, t(-1, 10)), "before the start of the timeline", "before time 0, though the source has more"),
        (trim("c", Edge::Start, t(1, 100)), "before the source begins", "before the source begins, though the timeline has room"),
        (trim("d", Edge::End, Time::int(4)), "ends at 4 s", "past the end of the source"),
        (trim("d", Edge::Start, t(-1, 10)), "before the start of the timeline", "before time 0, with source to spare"),
        (trim("a", Edge::End, Time::int(2)), "changes nothing", "where it is"),
        (Op::TrimClip { id: "a".into(), edge: Edge::End, to: None, delta_frames: None, restore: None, shortens: false, source_in: None, alone: false }, "exactly one", "nothing given"),
        (Op::TrimClip { id: "a".into(), edge: Edge::End, to: Some(Time::int(3)), delta_frames: Some(1), restore: None, shortens: false, source_in: None, alone: false }, "exactly one", "a time and frames"),
        (Op::TrimClip { id: "a".into(), edge: Edge::End, to: None, delta_frames: Some(0), restore: None, shortens: false, source_in: None, alone: false }, "changes nothing", "no frames"),
    ] {
        let e = ws.edit_apply(P, head, std::slice::from_ref(&op), None, None).expect_err(why);
        assert!(e.code == Code::InvalidOp && e.message.contains(says), "{why}: {}", e.message);
        // In a batch after a trim that would have been fine: neither happens, unless this one
        // asks for what is so already, which stops no batch (tests/masks.rs).
        if says == "changes nothing" {
            continue;
        }
        let e = ws.edit_apply(P, head, &[trim("c", Edge::End, Time::int(3)), op], None, None).expect_err(why);
        assert!(e.message.starts_with("ops[1]") && e.message.contains("Nothing was committed"), "{why}, in a batch: {}", e.message);
    }
    assert_eq!(ws.edit_apply(P, head, &[trim("nobody", Edge::End, Time::int(2))], None, None).unwrap_err().code, Code::InvalidOp);
    let status = ws.project_status(P, None).unwrap();
    assert_eq!((status.revision, status.state_hash), (head, rest.clone()), "nothing was committed");
    // What is just allowed: touching the next clip, exactly room for the fades, all of the source, time 0.
    let edge_cases = [trim("a", Edge::End, Time::int(3)), trim("b", Edge::End, t(17, 5)), trim("c", Edge::Start, t(1, 20)), trim("c", Edge::End, t(4, 1)), trim("d", Edge::Start, Time::ZERO)];
    let allowed = ws.edit_apply(P, head, &edge_cases, None, None).unwrap();
    let d = clip(&mut ws, "d");
    assert_eq!((d.start, d.source_in, d.duration), (Time::ZERO, t(1, 2), Time::int(1)), "a start may land exactly on time 0");
    let c = clip(&mut ws, "c");
    assert_eq!((c.start, c.source_in, c.duration), (t(1, 20), Time::ZERO, t(79, 20)), "all 4 s of the source but the 1/20 s that would fall before time 0");
    let undone = ws.edit_undo(P, allowed.revision).unwrap();
    assert_eq!(undone.state_hash, rest, "a batch of trims undoes as one");
    head = undone.revision;

    // What a trim cuts into is shortened, never refused; the notes say what, and an undo restores it.
    for (op, notes) in [
        (trim("a", Edge::Start, t(7, 4)), vec!["level change \"word\" of clip \"a\" now covers 7/4 .. 2 s (was 3/2 .. 2 s)", "the fade in of clip \"a\" is now 1/20 s (was 1/10 s)"]),
        (trim("c", Edge::End, t(9, 4)), vec!["level change \"g2\" of clip \"c\" now covers 2 .. 9/4 s (was 2 .. 5/2 s)"]),
        (trim("c", Edge::End, t(5, 4)), vec!["level change \"g1\" of clip \"c\" now covers 1 .. 5/4 s (was 1 .. 3/2 s)", "level change \"g2\" of clip \"c\" was removed: nothing of it is left in the clip"]),
        (trim("c", Edge::Start, t(9, 4)), vec!["level change \"g1\" of clip \"c\" was removed: nothing of it is left in the clip", "level change \"g2\" of clip \"c\" now covers 9/4 .. 5/2 s (was 2 .. 5/2 s)"]),
        (trim("b", Edge::End, t(33, 10)), vec!["the fade out of clip \"b\" is now 1/10 s (was 1/5 s)"]),
        (trim("b", Edge::Start, t(37, 10)), vec!["the fade in of clip \"b\" is now 1/10 s (was 1/5 s)"]),
    ] {
        let done = ws.edit_apply(P, head, std::slice::from_ref(&op), None, None).unwrap();
        assert_eq!(done.notes, notes, "{op:?}");
        let undone = ws.edit_undo(P, done.revision).unwrap();
        assert_eq!(undone.state_hash, rest, "{op:?}: undone exactly");
        let redone = ws.edit_redo(P, undone.revision).unwrap();
        assert_eq!(redone.state_hash, done.state_hash, "{op:?}: redone the same");
        head = ws.edit_undo(P, redone.revision).unwrap().revision;
    }

    // A trim that shortens is stored with a marker older engines cannot read, so they say the
    // project is newer, not damaged; one that does not is stored as trims always were.
    let cutting = ws.edit_apply(P, head, &[trim("c", Edge::End, t(9, 4))], Some("cut-g2"), None).unwrap();
    let stored = serde_json::to_string(&cutting.ops).unwrap();
    assert!(stored.contains("\"shortens\":true"), "{stored}");
    let plain = serde_json::to_string(&[trim("c", Edge::End, t(9, 4))]).unwrap();
    assert!(!plain.contains("shortens") && !plain.contains("restore"), "{plain}");
    // A retried batch gives the notes of its first commit again.
    let again = ws.edit_apply(P, head, &[trim("c", Edge::End, t(9, 4))], Some("cut-g2"), None).unwrap();
    assert!(again.retried);
    assert_eq!((again.revision, &again.notes), (cutting.revision, &cutting.notes));
    assert!(!again.notes.is_empty());
    // An inverse this engine cannot read, in a file a newer engine wrote: undo says newer, not damaged.
    {
        let conn = rusqlite::Connection::open(root.0.join(P)).unwrap();
        let inverse: String = conn.query_row("SELECT inverse FROM revisions WHERE id = ?1", [cutting.revision], |r| r.get(0)).unwrap();
        let (meta_by,): (String,) = conn.query_row("SELECT value FROM meta WHERE key = 'written_by'", [], |r| Ok((r.get(0)?,))).unwrap();
        conn.execute("UPDATE revisions SET inverse = ?1 WHERE id = ?2", rusqlite::params![inverse.replacen("\"restore\"", "\"from_the_future\":1,\"restore\"", 1), cutting.revision]).unwrap();
        conn.execute("UPDATE meta SET value = '99.0.0' WHERE key = 'written_by'", []).unwrap();
        let e = ws.edit_undo(P, cutting.revision).unwrap_err();
        assert_eq!(e.code, Code::NewerFormat, "{}", e.message);
        conn.execute("UPDATE revisions SET inverse = ?1 WHERE id = ?2", rusqlite::params![inverse, cutting.revision]).unwrap();
        conn.execute("UPDATE meta SET value = ?1 WHERE key = 'written_by'", [meta_by]).unwrap();
    }
    head = ws.edit_undo(P, cutting.revision).unwrap().revision;

    // Undo walks back through every trim to the same states, and a new process replays them all.
    let head_now = ws.project_status(P, None).unwrap().revision;
    drop(ws);
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    assert_eq!(ws.project_replay(P).unwrap().head_revision, head_now);
    for (revision, hash) in &history {
        assert_eq!(&ws.project_status(P, Some(*revision)).unwrap().state_hash, hash);
    }
    let mut tip = ws.edit_undo(P, head_now).unwrap(); // the four other clips go
    for (_, hash) in history.iter().rev().skip(1) {
        tip = ws.edit_undo(P, tip.revision).unwrap();
        assert_eq!(&tip.state_hash, hash, "each undo is the state before that trim");
    }
    same(&mut ws, Time::int(1), Time::int(3), "after undoing every trim");
}

#[test]
fn picture_and_sound_trim_together_or_not_at_all() {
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
                add("v", &picture, Stream::Video, 0, Time::ZERO, t(1, 2), Time::int(1)),
                add("s", &sound, Stream::Audio, 0, Time::ZERO, t(1, 2), Time::int(1)),
                Op::SetGain { clip: "s".into(), id: Some("word".into()), start: Some(t(1, 2)), end: Some(t(3, 4)), offset: None, duration: None, gain_db: -3.0, ramp: Time::ZERO },
            ],
            None,
            None,
        )
        .unwrap();
    let before = ws.render_range(P, "before.mkv", None, None, None, false, true).unwrap();
    let (frames, sound_before) = (before.frame_hashes.clone().unwrap(), track(&mut ws, 0, 1));
    let both = |edge: Edge, frames: i64| -> Vec<Op> { ["v", "s"].iter().map(|id| Op::TrimClip { id: (*id).into(), edge, to: None, delta_frames: Some(frames), restore: None, shortens: false, source_in: None, alone: false }).collect() };

    // Six frames off the front of both, as one revision.
    let cut = ws.edit_apply(P, made.revision, &both(Edge::Start, 6), None, None).unwrap();
    assert_eq!(cut.revision, made.revision + 1);
    let (v, s) = (clip(&mut ws, "v"), clip(&mut ws, "s"));
    assert_eq!((v.start, v.source_in, v.duration), (t(1, 5), t(7, 10), t(4, 5)));
    assert_eq!((s.start, s.source_in, s.duration, s.gains[0].offset), (t(1, 5), t(7, 10), t(4, 5), t(3, 10)));
    let after = ws.render_range(P, "after.mkv", None, None, None, false, true).unwrap();
    let after_frames = after.frame_hashes.clone().unwrap();
    assert_eq!(after_frames[6..], frames[6..], "every frame that is still there is the frame it was");
    assert!(after_frames[..6].iter().all(|f| *f == after_frames[0]) && after_frames[0] != frames[0], "the first six are empty now");
    let sound_after = track(&mut ws, 0, 1);
    assert!(sound_after[..9600 * 2].iter().all(|x| *x == 0.0) && sound_after[9600 * 2..].iter().zip(&sound_before[9600 * 2..]).all(|(x, y)| x.to_bits() == y.to_bits()), "and every sample that is still there is the sample it was");
    // One undo puts both back.
    let undone = ws.edit_undo(P, cut.revision).unwrap();
    assert_eq!(undone.state_hash, made.state_hash);

    // Twenty frames off both cut into the sound's level change: it is shortened with the clip, and one undo restores both.
    let deeper = ws.edit_apply(P, undone.revision, &both(Edge::Start, 20), None, None).unwrap();
    assert_eq!(deeper.notes, ["level change \"word\" of clip \"s\" now covers 2/3 .. 3/4 s (was 1/2 .. 3/4 s)"]);
    let undone = ws.edit_undo(P, deeper.revision).unwrap();
    assert_eq!(undone.state_hash, made.state_hash);
    // Nor can the two grow past the picture's source, though the sound has more.
    let e = ws.edit_apply(P, undone.revision, &both(Edge::End, 30), None, None).unwrap_err();
    assert!(e.message.starts_with("ops[0]") && e.message.contains("ends at 2001/1000 s"), "{}", e.message);
    let status = ws.project_status(P, None).unwrap();
    assert_eq!((status.revision, status.state_hash.as_str()), (undone.revision, made.state_hash.as_str()));
    // Both ends out as far as the picture has source: half a second later at the end, 15 frames.
    let grown = ws.edit_apply(P, undone.revision, &both(Edge::End, 15), None, None).unwrap();
    assert_eq!((clip(&mut ws, "v").duration, clip(&mut ws, "s").duration), (t(3, 2), t(3, 2)));
    let longer = ws.render_range(P, "longer.mkv", None, None, None, false, true).unwrap().frame_hashes.unwrap();
    assert_eq!((longer.len(), &longer[..30]), (45, &frames[..]));

    // A new process, and one undo there.
    drop(ws);
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    assert_eq!(ws.project_replay(P).unwrap().head_revision, grown.revision);
    assert_eq!(ws.edit_undo(P, grown.revision).unwrap().state_hash, made.state_hash);
}

#[test]
fn a_linked_trim_through_the_mcp_server() {
    let root = Root::new("mcp");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(48000)).unwrap();
    let sound = ws.media_import(P, "a.wav").unwrap().hash;
    let picture = ws.media_import(P, "picture.mkv").unwrap().hash;
    let made = ws
        .edit_apply(
            P,
            0,
            &[add("v", &picture, Stream::Video, 0, Time::ZERO, Time::ZERO, Time::int(1)), add("s", &sound, Stream::Audio, 0, Time::ZERO, Time::ZERO, Time::int(1)), Op::SetFade { clip: "s".into(), fade_in: None, fade_out: Some(t(1, 10)) }],
            None,
            None,
        )
        .unwrap();
    drop(ws);

    type Server = (std::process::Child, std::process::ChildStdin, BufReader<std::process::ChildStdout>, i64);
    let start = || -> Server {
        let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp")).arg("--root").arg(&root.0).arg("--no-cache").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("start tomada-mcp");
        let (stdin, stdout) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        let mut server = (child, stdin, stdout, 0);
        request(&mut server, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "trims", "version": "0" } }));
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
    assert!(serde_json::to_string(&request(&mut server, "tools/list", json!({}))).unwrap().contains("trim_clip"));
    let before = clips(&mut server);
    let linked = |edge: &str, frames: i64| json!([{ "op": "trim_clip", "id": "v", "edge": edge, "delta_frames": frames }, { "op": "trim_clip", "id": "s", "edge": edge, "delta_frames": frames }]);
    // Refused whole: the picture's source ends at 2 s, the sound's goes on.
    let (refused, failed) = call(&mut server, "edit_apply", json!({ "project": P, "expected_revision": made.revision, "ops": linked("end", 45) }));
    assert!(failed && refused["error"]["code"] == "invalid_op" && refused["error"]["message"].as_str().unwrap().contains("ends at 2001/1000 s"), "{refused}");
    assert_eq!(clips(&mut server), before);
    let (trimmed, failed) = call(&mut server, "edit_apply", json!({ "project": P, "expected_revision": made.revision, "ops": linked("end", -9) }));
    assert!(!failed, "{trimmed}");
    assert_eq!(trimmed["ops"], json!([{ "op": "trim_clip", "id": "v", "edge": "end", "to": "7/10" }, { "op": "trim_clip", "id": "s", "edge": "end", "to": "7/10" }]));
    let after = clips(&mut server);
    let sound_clip = after.as_array().unwrap().iter().find(|c| c["id"] == "s").unwrap();
    assert_eq!((&sound_clip["duration"], &sound_clip["fade_out"], &sound_clip["source_in"]), (&json!("7/10"), &json!("1/10"), &json!("0")), "the fade is at the new end");
    let (seen, _) = call(&mut server, "timeline_inspect", json!({ "project": P }));
    assert_eq!(seen["fades"][0]["end_sample"], 33600);
    for bad in [json!({ "op": "trim_clip", "id": "s", "edge": "middle", "to": 1 }), json!({ "op": "trim_clip", "id": "s", "to": 1 }), json!({ "op": "trim_clip", "id": "s", "edge": "end", "to": 0.5 })] {
        let (refused, failed) = call(&mut server, "edit_apply", json!({ "project": P, "expected_revision": trimmed["revision"], "ops": [bad] }));
        assert!(failed && refused["error"]["code"] == "invalid_request", "{refused}");
    }

    // A new server process sees it, undoes both with one undo, and the history replays.
    drop(server.1);
    assert!(server.0.wait().unwrap().success());
    let mut server = start();
    assert_eq!(clips(&mut server), after);
    let (undone, failed) = call(&mut server, "edit_undo", json!({ "project": P, "expected_revision": trimmed["revision"] }));
    assert!(!failed && undone["state_hash"] == json!(made.state_hash), "{undone}");
    assert_eq!(clips(&mut server), before);
    let (replayed, failed) = call(&mut server, "project_replay", json!({ "project": P }));
    assert!(!failed && replayed["revisions_verified"] == json!(made.revision + 3), "{replayed}");
    let _ = server.0.kill();
}
