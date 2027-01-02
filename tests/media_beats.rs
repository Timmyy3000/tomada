//! The beats of a piece of music, `media_beats`, and a film that hangs on them. The music is made by FFmpeg from an
//! expression, so the test knows where each beat is. Needs ffmpeg.

use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tomada::{CacheConfig, Code, Job, Request, Time, Workspace};

const P: &str = "beats.toma";

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-beats-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Root(dir.canonicalize().unwrap())
    }

    /// A drum at 0.25 s and every half second after it, and a tick half way; nothing from 30 to 50 s.
    fn music(&self, name: &str, long: u32) {
        let drum = "0.6*sin(2*PI*60*mod(t+0.25\\,0.5))*exp(-12*mod(t+0.25\\,0.5))+0.4*(random(0)-0.5)*exp(-60*mod(t+0.25\\,0.5))+0.06*(random(1)-0.5)*exp(-90*mod(t\\,0.5))";
        self.ffmpeg(&["-f", "lavfi", "-i", &format!("aevalsrc=exprs=({drum})*(lt(t\\,30)+gte(t\\,50)):s=44100:d={long}"), name]);
    }

    fn ffmpeg(&self, args: &[&str]) {
        let status = Command::new("ffmpeg").current_dir(&self.0).args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).status().expect("run ffmpeg");
        assert!(status.success(), "ffmpeg {args:?}");
    }

    fn cached(&self) -> Workspace {
        Workspace::with_cache(&self.0, CacheConfig { dir: Some(self.0.join("cache")), max_bytes: 50_000_000 }).unwrap()
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn edit(ws: &mut Workspace, at: i64, ops: Vec<Value>) -> tomada::Commit {
    let Request::EditApply { ops, .. } = serde_json::from_value(json!({ "tool": "edit_apply", "args": { "project": P, "expected_revision": at, "ops": ops } })).unwrap() else { unreachable!() };
    ws.edit_apply(P, at, &ops, None, None).unwrap()
}

fn t(n: i64) -> Option<Time> {
    Some(Time::int(n))
}

#[test]
fn steady_music_is_sure_and_a_break_is_not() {
    let root = Root::new("sure");
    root.music("music.wav", 80);
    let mut ws = root.cached();
    ws.project_create_timeline(P, 320, 180, Time::int(30), None).unwrap();
    ws.media_import(P, "music.wav").unwrap();

    let all = ws.media_beats(P, "music.wav", None, None).unwrap();
    let told: Vec<_> = all.stretches.iter().map(|s| (s.start, s.end, s.sure)).collect();
    assert_eq!(told, [(Time::ZERO, Time::int(30), true), (Time::int(30), Time::int(50), false), (Time::int(50), Time::int(80), true)]);
    assert!(all.stretches.iter().filter(|s| s.sure).all(|s| (s.bpm.unwrap() - 120.0).abs() < 1.0), "{:?}", all.stretches);
    assert!(all.has_audio && !all.cached && all.next_start.is_none() && all.stretches.iter().all(|s| s.beats.is_none()));
    for part in ["About 120 beats a minute", "half or double", "Sure: 0–30 s, 50–80 s", "Not sure: 30–50 s", "ask the person", "Give start and end"] {
        assert!(all.summary.contains(part), "{part}: {}", all.summary);
    }

    // With a range the beats in it, where the drum is, and those that aren't sure apart from the others.
    let some = ws.media_beats(P, "music.wav", t(25), t(35)).unwrap();
    assert!(some.cached && some.stretches.len() == 2);
    let (sure, not) = (&some.stretches[0], &some.stretches[1]);
    assert!(sure.sure && !not.sure && (sure.start, sure.end, not.end) == (Time::int(25), Time::int(30), Time::int(35)));
    let beats = sure.beats.as_ref().unwrap();
    assert!((9..=11).contains(&beats.len()), "{beats:?}");
    for b in beats {
        let off = (b.as_f64() - 0.25).rem_euclid(0.5);
        assert!(off.min(0.5 - off) <= 0.031, "{b}");
    }
    assert!(not.beats.is_some());

    // Two beats are as sure as the stretch they are in, and as fast.
    let two = ws.media_beats(P, "music.wav", t(10), t(11)).unwrap();
    assert!(two.stretches.len() == 1 && two.stretches[0].beats.as_ref().unwrap().len() == 2);
    assert!(two.summary.starts_with("About 120 beats a minute") && !two.summary.contains("No beat here"), "{}", two.summary);

    // No more than 64 at a time, and none twice or left out.
    let (mut from, mut got) = (Some(Time::ZERO), Vec::new());
    while let Some(start) = from {
        let part = ws.media_beats(P, "music.wav", Some(start), None).unwrap();
        let beats: Vec<Time> = part.stretches.iter().flat_map(|s| s.beats.clone().unwrap()).collect();
        assert!(beats.len() <= 64 && !beats.is_empty());
        assert!(part.stretches.iter().all(|s| s.start < s.end), "{:?}", part.stretches);
        got.extend(beats);
        from = part.next_start;
    }
    let whole = ws.media_beats(P, "music.wav", t(0), t(25)).unwrap();
    assert!(got.windows(2).all(|w| w[0] < w[1]) && got.len() > 120);
    assert_eq!(whole.stretches[0].beats.as_ref().unwrap()[..], got[..whole.stretches[0].beats.as_ref().unwrap().len()]);

    for (start, end) in [(t(-1), None), (t(5), t(5)), (t(80), None)] {
        assert_eq!(ws.media_beats(P, "music.wav", start, end).unwrap_err().code, Code::InvalidRequest, "{start:?} {end:?}");
    }
    assert_eq!(ws.media_beats(P, "nothing.wav", None, None).unwrap_err().code, Code::NotFound);

    // Another engine finds them kept and doesn't open the file.
    drop(ws);
    let mut again = root.cached();
    std::fs::rename(root.0.join("music.wav"), root.0.join("away.wav")).unwrap();
    let kept = again.media_beats(P, "music.wav", t(25), t(35)).unwrap();
    assert_eq!(kept, some);
}

#[test]
fn times_are_those_of_the_file_and_no_sound_is_said() {
    let root = Root::new("file");
    root.music("music.wav", 20);
    root.ffmpeg(&["-f", "lavfi", "-i", "testsrc2=size=160x90:rate=30:duration=1", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "mute.mp4"]);
    // The same sound, two seconds into its file.
    root.ffmpeg(&["-f", "lavfi", "-i", "testsrc2=size=160x90:rate=30:duration=22", "-itsoffset", "2", "-i", "music.wav", "-map", "0:v", "-map", "1:a", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "pcm_s16le", "late.mkv"]);
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 320, 180, Time::int(30), None).unwrap();
    for file in ["music.wav", "mute.mp4", "late.mkv"] {
        ws.media_import(P, file).unwrap();
    }
    let mute = ws.media_beats(P, "mute.mp4", None, None).unwrap();
    assert!(!mute.has_audio && mute.stretches.is_empty() && mute.summary.contains("no sound"), "{}", mute.summary);
    let beats = |ws: &mut Workspace, file: &str| ws.media_beats(P, file, t(0), None).unwrap().stretches.into_iter().flat_map(|s| s.beats.unwrap()).collect::<Vec<_>>();
    let (plain, late) = (beats(&mut ws, "music.wav"), beats(&mut ws, "late.mkv"));
    assert!(plain.len() > 30);
    assert_eq!(late, plain.iter().map(|b| b.plus(Time::int(2)).unwrap()).collect::<Vec<_>>());
    // Without a cache the last file's are kept in memory.
    assert!(ws.media_beats(P, "late.mkv", None, None).unwrap().cached);
    // Before its sound begins there is nothing, and that is what is said.
    let early = ws.media_beats(P, "late.mkv", t(0), t(1)).unwrap_err();
    assert!(early.code == Code::InvalidRequest && early.message.contains("from 2.00 to 22.00 s"), "{}", early.message);
}

#[test]
fn it_can_be_stopped_and_then_keeps_nothing() {
    let root = Root::new("stop");
    root.music("music.wav", 60);
    let mut ws = root.cached();
    ws.project_create_timeline(P, 320, 180, Time::int(30), None).unwrap();
    ws.media_import(P, "music.wav").unwrap();
    // While the sound is read, and while the beats are looked for in it.
    for at in [0.2, 0.7] {
        let job = Job::new();
        let handle = job.clone();
        let seen: Arc<Mutex<Vec<f64>>> = Arc::default();
        let into = seen.clone();
        ws.set_job(job.on_progress(move |f, doing| {
            assert_eq!(doing, "listening for beats");
            into.lock().unwrap().push(f);
            if f >= at {
                handle.cancel();
            }
        }));
        assert_eq!(ws.media_beats(P, "music.wav", None, None).unwrap_err().code, Code::Cancelled);
        let seen = seen.lock().unwrap();
        assert!(seen.windows(2).all(|w| w[0] <= w[1]) && *seen.last().unwrap() < at + 0.15, "{seen:?}");
    }
    ws.set_job(Job::new());
    assert!(!ws.media_beats(P, "music.wav", None, None).unwrap().cached);
}

/// A made sound that goes on without end is heard for a minute, and that is said.
#[test]
fn a_sound_without_end_is_heard_for_a_minute() {
    let root = Root::new("made");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 320, 180, Time::int(30), None).unwrap();
    edit(&mut ws, 0, vec![json!({ "op": "set_sound", "id": "heart", "sound": "heartbeat", "track": 0, "start": 0, "duration": 90 })]);
    let media = ws.project_status(P, None).unwrap().state.timeline.unwrap().clips[0].media.clone();
    let all = ws.media_beats(P, &media, None, None).unwrap();
    assert!(all.stretches.last().unwrap().end == Time::int(60) && all.summary.contains("Only the first 60 s"), "{}", all.summary);
    let past = ws.media_beats(P, &media, t(100), t(110)).unwrap_err();
    assert!(past.message.contains("0.00 to 60.00 s"), "{}", past.message);
}

/// Moments in two pictures that are both made again: each clip is named.
#[test]
fn places_in_two_clips_with_new_files_are_told_for_each() {
    let root = Root::new("two");
    for name in ["a.mkv", "b.mkv", "c.mkv", "d.mkv"] {
        root.ffmpeg(&["-f", "lavfi", "-i", &format!("testsrc2=s=64x36:r=10:d=12,hue=h={}", 20 * name.as_bytes()[0] as u32), "-c:v", "ffv1", name]);
    }
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 320, 180, Time::int(30), None).unwrap();
    let hash = ["a.mkv", "b.mkv", "c.mkv", "d.mkv"].map(|f| ws.media_import(P, f).unwrap().hash);
    let mut ops = Vec::new();
    for (k, id) in ["one", "two"].iter().enumerate() {
        ops.push(json!({ "op": "add_clip", "id": id, "media": hash[k], "stream": "video", "track": k, "start": 0, "duration": 12 }));
        ops.extend((0..[5, 2][k]).map(|i| json!({ "op": "set_moment", "id": format!("{id}{i}"), "clip": id, "source": i + 1 })));
    }
    edit(&mut ws, 0, ops);
    let again = |id: &str, k: usize| [json!({ "op": "remove_clip", "id": id }), json!({ "op": "add_clip", "id": id, "media": hash[k + 2], "stream": "video", "track": k, "start": 0, "duration": 12 })];
    let said = edit(&mut ws, 1, [again("one", 0), again("two", 1)].concat()).notes;
    let said: Vec<&String> = said.iter().filter(|n| n.contains("another file now")).collect();
    assert!(said.len() == 3 && said[0].starts_with("5 moments (\"one0\" and 4 more) stay") && said[1].starts_with("moment \"two0\"") && said[2].contains("clip \"two\""), "{said:?}");
}

/// A film on the beat follows its music, and an edit that moves it all says so in one line.
#[test]
fn what_hangs_on_many_beats_moves_and_is_told_in_one_line() {
    let root = Root::new("film");
    root.music("music.wav", 20);
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 320, 180, Time::int(30), None).unwrap();
    let music = ws.media_import(P, "music.wav").unwrap().hash;
    let beats: Vec<Time> = ws.media_beats(P, "music.wav", t(0), t(10)).unwrap().stretches.into_iter().flat_map(|s| s.beats.unwrap()).take(12).collect();
    let mut ops = vec![json!({ "op": "add_clip", "id": "music", "media": music, "stream": "audio", "track": 1, "start": 0, "duration": 12 })];
    for (i, b) in beats.iter().enumerate() {
        ops.push(json!({ "op": "set_moment", "id": format!("b{i}"), "clip": "music", "source": b }));
        ops.push(json!({ "op": "add_vector", "id": format!("v{i}"), "path": "M0 0H9V9H0Z", "fill": "#ffffff", "start": { "moment": format!("b{i}") }, "duration": "1/5" }));
    }
    edit(&mut ws, 0, ops);
    let moved = edit(&mut ws, 1, vec![json!({ "op": "move_clip", "id": "music", "start": 2 })]);
    let said: Vec<&String> = moved.notes.iter().filter(|n| n.contains("moment")).collect();
    assert_eq!(said, ["12 moments (\"b0\" and 11 more) moved by 2 s, and 12 times that hang on them; project_status with detail full has them all"]);
    let state = ws.project_status(P, None).unwrap().state;
    for (i, b) in beats.iter().enumerate() {
        assert_eq!(state.layers[i].time().unwrap().0, b.plus(Time::int(2)).unwrap());
    }
    // Its first six are cut away: those are lost, in one line too, and stay.
    let cut = edit(&mut ws, 2, vec![json!({ "op": "trim_clip", "id": "music", "edge": "start", "delta_frames": 90 })]);
    let said: Vec<&String> = cut.notes.iter().filter(|n| n.contains("moment")).collect();
    assert!(said.len() == 1 && said[0].contains("are lost: ") && said[0].contains("detail full"), "{said:?}");
    // Two are told one by one, as before.
    let few = edit(&mut ws, 3, vec![json!({ "op": "set_moment", "id": "b0", "at": 1 }), json!({ "op": "set_moment", "id": "b1", "at": 2 })]);
    assert_eq!(few.notes.iter().filter(|n| n.starts_with("moment \"b")).count(), 2, "{:?}", few.notes);
}
