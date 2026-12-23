//! The pre-M3 sound check: change one word's level in a 90-second mix of
//! eight tracks, through the SDK and through MCP, and prove from the samples
//! that nothing else moved.
//!
//! The expected mix is computed here from the sources as FFmpeg decodes them,
//! with integer arithmetic for every boundary, and compared bit for bit with
//! what the engine writes. Nothing is checked in: the sources are generated.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Instant;

use serde_json::{json, Value};
use tomada::{audio, AudioRender, CacheConfig, Code, MixOptions, Op, Stream, Time, Workspace};

const RATE: i64 = 48000;
const SECONDS: i64 = 90;
const P: &str = "mix.toma";

/// The eight sources: name, FFmpeg source, and how it is stored. Mono and
/// stereo, float and 16-bit, WAV and FLAC. None repeats, so a mix that is one
/// sample out anywhere is a different mix.
const SOURCES: [(&str, &str, &[&str]); 8] = [
    ("voice.wav", "aevalsrc=0.30*sin(2*PI*(170+35*sin(2*PI*0.9*t))*t)*(0.55+0.45*sin(2*PI*3.1*t))|0.27*sin(2*PI*(176+31*sin(2*PI*0.7*t))*t)*(0.55+0.45*sin(2*PI*2.9*t)):s=48000:d=90", &["-c:a", "pcm_f32le"]),
    ("music.flac", "aevalsrc=0.10*sin(2*PI*220.3*t)+0.08*sin(2*PI*277.9*t+0.3*sin(2*PI*0.21*t))|0.10*sin(2*PI*329.1*t)+0.08*sin(2*PI*415.7*t+0.3*sin(2*PI*0.17*t)):s=48000:d=90", &["-c:a", "flac", "-sample_fmt", "s16"]),
    ("pad.wav", "aevalsrc=0.09*sin(2*PI*(110.7+3*sin(2*PI*0.13*t))*t):s=48000:d=90", &["-c:a", "pcm_f32le", "-ac", "1"]),
    ("air.wav", "anoisesrc=color=pink:seed=3:amplitude=0.08:sample_rate=48000:duration=90", &["-c:a", "pcm_f32le", "-ac", "2"]),
    ("bass.wav", "aevalsrc=0.12*sin(2*PI*(55.3+0.5*sin(2*PI*0.31*t))*t):s=48000:d=90", &["-c:a", "pcm_s16le", "-ac", "1"]),
    ("hat.wav", "anoisesrc=color=white:seed=5:amplitude=0.05:sample_rate=48000:duration=90,highpass=f=6000", &["-c:a", "pcm_f32le", "-ac", "2"]),
    ("keys.flac", "aevalsrc=0.07*sin(2*PI*523.3*t)*(0.5+0.5*sin(2*PI*1.7*t))|0.07*sin(2*PI*659.3*t)*(0.5+0.5*sin(2*PI*1.3*t)):s=48000:d=90", &["-c:a", "flac", "-sample_fmt", "s16"]),
    ("room.wav", "anoisesrc=color=brown:seed=7:amplitude=0.06:sample_rate=48000:duration=90", &["-c:a", "pcm_s24le", "-ac", "2"]),
];

fn t(n: i64, d: i64) -> Time {
    Time::new(n, d).unwrap()
}

/// The clips of the mix: id, source, track, start, source in-point, duration.
/// The voice is three clips, one starting between samples; the air starts
/// late from an in-point between samples.
fn clips() -> Vec<(&'static str, usize, u32, Time, Time, Time)> {
    vec![
        ("voice-1", 0, 0, Time::ZERO, Time::ZERO, Time::int(14)),
        ("voice-2", 0, 0, t(100, 7), t(5, 3), Time::int(40)),
        ("voice-3", 0, 0, Time::int(55), Time::int(50), Time::int(35)),
        ("music", 1, 1, Time::ZERO, Time::ZERO, Time::int(SECONDS)),
        ("pad", 2, 2, Time::ZERO, Time::ZERO, Time::int(SECONDS)),
        ("air", 3, 3, Time::int(2), t(1, 7), Time::int(88)),
        ("bass", 4, 4, Time::ZERO, Time::ZERO, Time::int(SECONDS)),
        ("hat", 5, 5, Time::ZERO, Time::ZERO, Time::int(SECONDS)),
        ("keys", 6, 6, Time::ZERO, Time::ZERO, Time::int(SECONDS)),
        ("room", 7, 7, Time::ZERO, Time::ZERO, Time::int(SECONDS)),
    ]
}

/// The word: about 400 ms of `voice-2`, with neither end on a sample.
const WORD: ((i64, i64), (i64, i64)) = ((288, 7), (457, 11));

fn ceil(n: i128, d: i128) -> i64 {
    (n.div_euclid(d) + (n.rem_euclid(d) != 0) as i128) as i64
}

/// First output sample at or after `time` seconds.
fn sample(time: Time) -> i64 {
    ceil(time.num() as i128 * RATE as i128, time.den() as i128)
}

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-audio-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let program = std::env::var("TOMADA_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
        for (file, source, codec) in SOURCES {
            let status = Command::new(&program)
                .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", source])
                .args(codec)
                .args(["-map_metadata", "-1", "-fflags", "+bitexact", "-flags:a", "+bitexact"])
                .arg(dir.join(file))
                .status()
                .expect("run ffmpeg");
            assert!(status.success(), "ffmpeg failed writing {file}");
        }
        Root(dir.canonicalize().unwrap())
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A source as FFmpeg decodes it, with nothing converted: interleaved stereo
/// floats, a mono source copied to both sides at full level.
fn decode(file: &Path, mono: bool) -> Vec<f32> {
    let out = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-i"]).arg(file).args(["-map", "0:a:0", "-f", "f32le", "-"]).output().expect("run ffmpeg");
    assert!(out.status.success());
    let flat = out.stdout.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if mono {
        flat.flat_map(|v| [v, v]).collect()
    } else {
        flat.collect()
    }
}

fn decode_all(root: &Path) -> Vec<Vec<f32>> {
    let all: Vec<Vec<f32>> = SOURCES.iter().map(|(file, _, codec)| decode(&root.join(file), codec.contains(&"1"))).collect();
    assert!(all.iter().all(|pcm| pcm.len() as i64 == SECONDS * RATE * 2));
    all
}

/// The samples of a `.wav` the engine wrote.
fn samples(file: &str) -> Vec<f32> {
    let bytes = std::fs::read(file).unwrap();
    assert_eq!((&bytes[..4], &bytes[8..12]), (&b"RIFF"[..], &b"WAVE"[..]));
    bytes[audio::WAV_HEADER..].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

fn bits(pcm: &[f32]) -> Vec<u32> {
    pcm.iter().map(|v| v.to_bits()).collect()
}

/// Where two runs of samples differ: the first and one past the last
/// differing sample, counted per channel pair.
fn difference(a: &[f32], b: &[f32]) -> Option<(i64, i64)> {
    assert_eq!(a.len(), b.len());
    let differs = |i: &usize| a[i * 2].to_bits() != b[i * 2].to_bits() || a[i * 2 + 1].to_bits() != b[i * 2 + 1].to_bits();
    let first = (0..a.len() / 2).find(differs)?;
    let last = (0..a.len() / 2).rev().find(differs)?;
    Some((first as i64, last as i64 + 1))
}

/// A level change as the test expects it on output samples.
#[derive(Clone, Copy)]
struct Change {
    clip: &'static str,
    first: i64,
    end: i64,
    db: f64,
    ramp: i64,
}

impl Change {
    fn factor(&self, n: i64) -> f64 {
        if n < self.first || n >= self.end {
            return 1.0;
        }
        let weight = ((n - self.first + 1).min(self.end - n) as f64 / (self.ramp + 1) as f64).min(1.0);
        1.0 + (10f64.powf(self.db / 20.0) - 1.0) * weight
    }
}

/// The mix the engine must write for output samples `0 .. total`, from the
/// decoded sources alone: each clip copied to its samples, scaled where a
/// change covers it, and summed in clip order. `tracks` keeps only some.
fn expected(sources: &[Vec<f32>], changes: &[Change], tracks: Option<&[u32]>) -> Vec<f32> {
    let total = (SECONDS * RATE) as usize;
    let (mut out, mut written) = (vec![0f32; total * 2], vec![false; total]);
    for (id, source, track, start, source_in, duration) in clips() {
        if tracks.is_some_and(|t| !t.contains(&track)) {
            continue;
        }
        let (first, end) = (sample(start), sample(start.plus(duration).unwrap()));
        // Output sample n plays source sample n + floor((source_in - start) * rate).
        let shift = source_in.minus(start).unwrap();
        let offset = (shift.num() as i128 * RATE as i128).div_euclid(shift.den() as i128) as i64;
        for n in first..end {
            let at = (n + offset) as usize * 2;
            let mut frame = [sources[source].get(at).copied().unwrap_or(0.0), sources[source].get(at + 1).copied().unwrap_or(0.0)];
            for change in changes.iter().filter(|c| c.clip == id) {
                let factor = change.factor(n);
                if factor != 1.0 {
                    frame = [(frame[0] as f64 * factor) as f32, (frame[1] as f64 * factor) as f32];
                }
            }
            let o = n as usize;
            if written[o] {
                out[o * 2] += frame[0];
                out[o * 2 + 1] += frame[1];
            } else {
                out[o * 2] = frame[0];
                out[o * 2 + 1] = frame[1];
                written[o] = true;
            }
        }
    }
    out
}

fn build(ws: &mut Workspace) -> i64 {
    ws.project_create_timeline(P, 320, 180, Time::int(30), Some(RATE as u32)).unwrap();
    let hashes: Vec<String> = SOURCES.iter().map(|(file, ..)| ws.media_import(P, file).unwrap().hash).collect();
    let ops: Vec<Op> = clips()
        .into_iter()
        .map(|(id, source, track, start, source_in, duration)| Op::AddClip { id: Some(id.into()), media: hashes[source].clone(), stream: Stream::Audio, track: Some(track), start, source_in, duration, gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None })
        .collect();
    ws.edit_apply(P, 0, &ops, None, Some("eight tracks")).unwrap().revision
}

fn word_op(db: f64, ramp: Time) -> Op {
    Op::SetGain { clip: "voice-2".into(), id: Some("word".into()), start: Some(t(WORD.0 .0, WORD.0 .1)), end: Some(t(WORD.1 .0, WORD.1 .1)), offset: None, duration: None, gain_db: db, ramp }
}

fn render(ws: &mut Workspace, name: &str, options: MixOptions) -> (AudioRender, Vec<f32>) {
    let made = ws.render_audio(P, name, &MixOptions { overwrite: true, ..options }).unwrap();
    let pcm = samples(&made.path);
    assert_eq!(pcm.len() as i64, (made.end_sample - made.first_sample) * 2);
    assert_eq!(made.audio_sha256, tomada::state::sha256_hex(&pcm.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>()));
    (made, pcm)
}

/// What FFmpeg's own EBU R128 meter reads from a file: integrated loudness and true peak.
fn ebur128(file: &str) -> (f64, f64) {
    let out = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-i", file, "-af", "ebur128=peak=true", "-f", "null", "-"]).output().expect("run ffmpeg");
    let log = String::from_utf8_lossy(&out.stderr);
    let summary = &log[log.rfind("Summary:").expect("ebur128 summary")..];
    let read = |label: &str| -> f64 { summary[summary.find(label).unwrap() + label.len()..].split_whitespace().next().unwrap().parse().unwrap() };
    (read("I:"), read("Peak:"))
}

#[test]
fn one_word_changes_level_and_nothing_else_moves() {
    let root = Root::new("sdk");
    let sources = decode_all(root.path());
    let cache = CacheConfig { dir: Some(root.path().join("cache")), ..CacheConfig::default() };
    let mut ws = Workspace::with_cache(root.path(), cache.clone()).unwrap();
    let base = build(&mut ws);
    let total = SECONDS * RATE;
    let every = || MixOptions::default();

    // The mix before the edit is the sum of the sources, bit for bit, whether
    // its sources are decoded now or read back from the cache.
    let started = Instant::now();
    let (cold, before) = render(&mut ws, "before.wav", every());
    let cold_time = started.elapsed();
    assert_eq!((cold.first_sample, cold.end_sample, cold.sources.reused, cold.sources.decoded), (0, total, 0, 10));
    let reference = expected(&sources, &[], None);
    assert!(bits(&before) == bits(&reference), "the mix is not the sum of its sources: {:?}", difference(&before, &reference));
    let started = Instant::now();
    let (warm, again) = render(&mut ws, "before-warm.wav", every());
    let warm_time = started.elapsed();
    assert_eq!((warm.sources.reused, warm.sources.decoded, &warm.audio_sha256), (10, 0, &cold.audio_sha256));
    assert!(bits(&again) == bits(&before));
    let (clean, _) = render(&mut ws, "before-clean.wav", MixOptions { clean: true, ..every() });
    assert_eq!((clean.sources.reused, clean.sources.decoded, &clean.audio_sha256), (0, 10, &cold.audio_sha256));
    let alone_before: Vec<String> = (0..8).map(|track| render(&mut ws, "track.wav", MixOptions { tracks: Some(vec![track]), ..every() }).0.audio_sha256).collect();

    // The edit: one word of the voice, 6 dB down. Then the affected range
    // alone, which is what an editor listens to. This is the timed part.
    let word = Change { clip: "voice-2", first: sample(t(WORD.0 .0, WORD.0 .1)), end: sample(t(WORD.1 .0, WORD.1 .1)), db: -6.0, ramp: 0 };
    assert_eq!((word.first, word.end), (1_974_858, 1_994_182), "neither end of the word is on a sample");
    let (from, to) = (t(WORD.0 .0, WORD.0 .1).minus(t(1, 10)).unwrap(), t(WORD.1 .0, WORD.1 .1).plus(t(1, 10)).unwrap());
    let started = Instant::now();
    let edit = ws.edit_apply(P, base, &[word_op(-6.0, Time::ZERO)], None, Some("quieter word")).unwrap();
    let edit_time = started.elapsed();
    let (preview, heard) = render(&mut ws, "preview.wav", MixOptions { start: Some(from), end: Some(to), ..every() });
    let preview_time = started.elapsed();
    assert_eq!((preview.first_sample, preview.end_sample), (sample(from), sample(to)));
    assert_eq!((preview.sources.reused, preview.sources.decoded), (8, 0), "a preview after an edit decodes nothing");
    let listed = &preview.gains[0];
    assert_eq!((preview.gains.len(), listed.clip.as_str(), listed.id.as_str(), listed.track, listed.first_sample, listed.end_sample, listed.ramp_samples), (1, "voice-2", "word", 0, word.first, word.end, 0));
    // The stored form is on the clip's own clock, so the change follows the clip.
    assert_eq!(edit.ops, vec![Op::SetGain { clip: "voice-2".into(), id: Some("word".into()), start: None, end: None, offset: Some(t(188, 7)), duration: Some(t(31, 77)), gain_db: -6.0, ramp: Time::ZERO }]);
    let inspection = ws.timeline_inspect(P, None, None, None).unwrap();
    assert_eq!(inspection.gains, preview.gains);

    // The whole mix after the edit differs from the one before in exactly the
    // word's samples, and is the expected mix bit for bit.
    let (after, edited) = render(&mut ws, "after.wav", every());
    assert_eq!((after.sources.reused, after.sources.decoded), (10, 0));
    let changed = difference(&before, &edited).expect("the edit changes the mix");
    assert!(word.first <= changed.0 && changed.1 <= word.end, "samples {changed:?} changed, outside the word {} .. {}", word.first, word.end);
    assert!(bits(&before[..word.first as usize * 2]) == bits(&edited[..word.first as usize * 2]) && bits(&before[word.end as usize * 2..]) == bits(&edited[word.end as usize * 2..]));
    let reference = expected(&sources, &[word], None);
    assert!(bits(&edited) == bits(&reference), "the edited mix is not the expected one: {:?}", difference(&edited, &reference));
    // The preview is the same samples of the whole, and a clean render agrees.
    assert!(bits(&heard) == bits(&edited[preview.first_sample as usize * 2..preview.end_sample as usize * 2]), "a range is not a part of the whole");
    let (clean, _) = render(&mut ws, "after-clean.wav", MixOptions { clean: true, ..every() });
    assert_eq!(clean.audio_sha256, after.audio_sha256);

    // Track by track: the voice alone is its source times the factor inside
    // the word and its source outside; the seven other tracks did not change at all.
    let (_, voice) = render(&mut ws, "voice-alone.wav", MixOptions { tracks: Some(vec![0]), ..every() });
    let factor = 10f64.powf(-6.0 / 20.0);
    let alone = expected(&sources, &[], Some(&[0]));
    for n in sample(t(100, 7))..sample(t(380, 7)) {
        for channel in 0..2 {
            let (got, source) = (voice[n as usize * 2 + channel], alone[n as usize * 2 + channel]);
            let want = if (word.first..word.end).contains(&n) { (source as f64 * factor) as f32 } else { source };
            assert_eq!(got.to_bits(), want.to_bits(), "voice sample {n}");
        }
    }
    for track in 1..8u32 {
        let (made, _) = render(&mut ws, "track.wav", MixOptions { tracks: Some(vec![track]), ..every() });
        assert_eq!(made.audio_sha256, alone_before[track as usize], "track {track} changed");
        assert!(made.gains.is_empty());
    }

    // A fixed master level is one more factor on every sample of the mix.
    let (quieter, lowered) = render(&mut ws, "master.wav", MixOptions { master_gain_db: Some(-3.0), start: Some(from), end: Some(to), ..every() });
    assert_eq!(quieter.master_gain_db, -3.0);
    let master = 10f64.powf(-3.0 / 20.0);
    assert!(lowered.iter().zip(&heard).all(|(low, full)| low.to_bits() == ((*full as f64 * master) as f32).to_bits()));

    // Undo restores every sample; history keeps both; replay and a new
    // process with an empty cache give the same samples again.
    let undone = ws.edit_undo(P, edit.revision).unwrap();
    let (restored, _) = render(&mut ws, "undone.wav", every());
    assert_eq!((&restored.audio_sha256, restored.gains.len()), (&cold.audio_sha256, 0));
    let (kept, _) = render(&mut ws, "kept.wav", MixOptions { revision: Some(edit.revision), ..every() });
    assert_eq!(kept.audio_sha256, after.audio_sha256);

    // A ramp: 10 ms in and out, inside the same interval.
    let ramped = ws.edit_apply(P, undone.revision, &[word_op(-12.0, t(1, 100))], None, None).unwrap();
    let (made, soft) = render(&mut ws, "ramped.wav", every());
    assert_eq!(made.gains[0].ramp_samples, 480);
    let reference = expected(&sources, &[Change { db: -12.0, ramp: 480, ..word }], None);
    assert!(bits(&soft) == bits(&reference), "the ramped mix is not the expected one: {:?}", difference(&soft, &reference));
    let changed = difference(&before, &soft).unwrap();
    assert!(word.first <= changed.0 && changed.1 <= word.end);
    // Replacing by id, moving the clip, and removing.
    let replaced = ws.edit_apply(P, ramped.revision, &[word_op(-6.0, Time::ZERO)], None, None).unwrap();
    assert_eq!(render(&mut ws, "replaced.wav", every()).0.audio_sha256, after.audio_sha256);
    let removed = ws.edit_apply(P, replaced.revision, &[Op::RemoveGain { clip: "voice-2".into(), id: "word".into() }], None, None).unwrap();
    assert_eq!(render(&mut ws, "removed.wav", every()).0.audio_sha256, cold.audio_sha256);
    let back = ws.edit_undo(P, removed.revision).unwrap();
    assert_eq!(render(&mut ws, "back.wav", every()).0.audio_sha256, after.audio_sha256);

    // What is refused, and that a refusal changes nothing.
    let gain = |clip: &str, id: &str, offset: Time, duration: Time, db: f64, ramp: Time| Op::SetGain { clip: clip.into(), id: Some(id.into()), start: None, end: None, offset: Some(offset), duration: Some(duration), gain_db: db, ramp };
    for (op, why) in [
        (gain("voice-2", "b", t(27, 1), Time::int(1), -3.0, Time::ZERO), "overlaps the word"),
        (gain("voice-2", "b", Time::int(39), Time::int(2), -3.0, Time::ZERO), "runs past the clip"),
        (gain("voice-2", "b", Time::int(1), Time::int(1), 30.0, Time::ZERO), "too loud"),
        (gain("voice-2", "b", Time::int(1), Time::int(1), f64::NAN, Time::ZERO), "not a number"),
        (gain("voice-2", "b", Time::int(1), Time::int(1), -3.0, t(3, 5)), "ramps longer than the change"),
        (gain("voice-2", "b", Time::int(1), Time::ZERO, -3.0, Time::ZERO), "empty"),
        (gain("nobody", "b", Time::int(1), Time::int(1), -3.0, Time::ZERO), "no such clip"),
        (Op::SetGain { clip: "voice-2".into(), id: None, start: Some(Time::int(20)), end: None, offset: None, duration: Some(Time::int(1)), gain_db: -3.0, ramp: Time::ZERO }, "a mix of the two forms"),
        (Op::SetGain { clip: "voice-2".into(), id: None, start: Some(Time::int(10)), end: Some(Time::int(11)), offset: None, duration: None, gain_db: -3.0, ramp: Time::ZERO }, "before the clip starts"),
        (word_op(-6.0, Time::ZERO), "changes nothing"),
        (Op::RemoveGain { clip: "voice-2".into(), id: "absent".into() }, "no such change"),
    ] {
        let refused = ws.edit_apply(P, back.revision, &[op], None, None).expect_err(why);
        assert!(matches!(refused.code, Code::InvalidOp | Code::NotFound), "{why}: {refused:?}");
    }
    assert_eq!(ws.project_status(P, None).unwrap().revision, back.revision);
    for (options, why) in [
        (MixOptions { master_gain_db: Some(0.0), loudness_target: Some(-16.0), ..every() }, "two levels"),
        (MixOptions { peak_ceiling: Some(-1.0), ..every() }, "a ceiling with no target"),
        (MixOptions { start: Some(Time::int(95)), ..every() }, "past the end"),
        (MixOptions { master_gain_db: Some(40.0), ..every() }, "too loud"),
    ] {
        assert_eq!(ws.render_audio(P, "refused.wav", &options).expect_err(why).code, Code::InvalidRequest, "{why}");
    }
    assert!(!root.path().join("refused.wav").exists());
    assert_eq!(ws.render_audio(P, "mix.mp3", &every()).unwrap_err().code, Code::InvalidRequest);
    assert_eq!(ws.render_audio(P, "after.wav", &every()).unwrap_err().code, Code::UnsafePath, "an existing file is not replaced unasked");

    // A second process: replay verifies every revision, the cache it finds is
    // enough to mix from, and one with no cache at all decodes the same samples.
    let status = ws.cache_status();
    assert!(status.audio_entries > 0 && status.audio_bytes > 0 && status.rejected == 0, "{status:?}");
    drop(ws);
    let mut ws = Workspace::with_cache(root.path(), cache).unwrap();
    assert_eq!(ws.project_replay(P).unwrap().head_revision, back.revision);
    let (reopened, _) = render(&mut ws, "reopened.wav", every());
    assert_eq!((&reopened.audio_sha256, reopened.sources.decoded), (&after.audio_sha256, 0));
    let mut bare = Workspace::without_cache(root.path()).unwrap();
    let (uncached, _) = render(&mut bare, "uncached.wav", every());
    assert_eq!((&uncached.audio_sha256, uncached.sources.reused), (&after.audio_sha256, 0));

    // A damaged cache entry is found out, dropped and decoded again.
    let entry = std::fs::read_dir(root.path().join("cache")).unwrap().flatten().filter(|d| d.path().is_dir()).flat_map(|d| std::fs::read_dir(d.path()).unwrap().flatten()).find(|f| f.path().extension().is_some_and(|e| e == "sound")).unwrap().path();
    let mut bytes = std::fs::read(&entry).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0x40;
    std::fs::write(&entry, bytes).unwrap();
    let (repaired, _) = render(&mut ws, "repaired.wav", every());
    // The entry damaged is whichever the directory lists first, and its name
    // changes with every build. A piece of voice.wav where voice-1 and
    // voice-2 read the same seconds is decoded for both.
    assert_eq!(repaired.audio_sha256, after.audio_sha256);
    assert!((1..=2).contains(&repaired.sources.decoded), "{:?}", repaired.sources);
    assert_eq!(ws.cache_status().rejected, 1);

    eprintln!(
        "[audio] 90 s, 8 tracks: cold mix {cold_time:?}, warm mix {warm_time:?}; one word: edit {edit_time:?}, edit to preview of {} samples {preview_time:?} (unoptimised test build)",
        preview.end_sample - preview.first_sample
    );
}

#[test]
fn the_whole_programme_is_brought_to_a_loudness_target() {
    let root = Root::new("loudness");
    let mut ws = Workspace::with_cache(root.path(), CacheConfig { dir: Some(root.path().join("cache")), ..CacheConfig::default() }).unwrap();
    build(&mut ws);
    let every = || MixOptions::default();

    // The engine's meter against FFmpeg's on the same file.
    let (plain, pcm) = render(&mut ws, "plain.wav", every());
    let measured = ws.audio_measure(P, &every()).unwrap();
    assert_eq!((measured.first_sample, measured.end_sample), (plain.first_sample, plain.end_sample));
    assert_eq!(measured.levels, audio::levels(&pcm, RATE as u32));
    let (loudness, peak) = (measured.levels.integrated_lufs.unwrap(), measured.levels.true_peak_dbtp.unwrap());
    let (their_loudness, their_peak) = ebur128(&plain.path);
    assert!((loudness - their_loudness).abs() < 0.1, "integrated loudness {loudness} LUFS, FFmpeg reads {their_loudness}");
    assert!((peak - their_peak).abs() < 0.2, "true peak {peak} dBTP, FFmpeg reads {their_peak}");
    assert!(measured.levels.sample_peak_dbfs.unwrap() <= peak + 1e-9);
    assert_eq!(plain.sample_peak_dbfs, measured.levels.sample_peak_dbfs);

    // A target the peak allows: one level for everything, within 0.5 LU.
    let target = loudness - 3.0;
    let (made, levelled) = render(&mut ws, "target.wav", MixOptions { loudness_target: Some(target), ..every() });
    let n = made.normalization.clone().unwrap();
    assert!(!n.limited_by_ceiling && (n.gain_db - -3.0).abs() < 1e-9 && n.gain_db == made.master_gain_db, "{n:?}");
    assert_eq!(n.measured, measured.levels);
    let factor = 10f64.powf(n.gain_db / 20.0);
    assert!(levelled.iter().zip(&pcm).all(|(out, plain)| out.to_bits() == ((*plain as f64 * factor) as f32).to_bits()), "one level for the whole programme");
    assert_eq!(n.result, audio::levels(&levelled, RATE as u32));
    assert!((n.result.integrated_lufs.unwrap() - target).abs() < 0.05);
    let (their_loudness, their_peak) = ebur128(&made.path);
    assert!((their_loudness - target).abs() < 0.5, "FFmpeg reads {their_loudness} LUFS for a target of {target}");
    assert!(their_peak <= n.peak_ceiling_dbtp + 0.2);

    // A target the peak does not allow: the ceiling sets the level and says so.
    let (target, ceiling) = (peak - 2.0 + (loudness - peak) + 6.0, -2.0);
    let (made, capped) = render(&mut ws, "capped.wav", MixOptions { loudness_target: Some(target.min(0.0)), peak_ceiling: Some(ceiling), ..every() });
    let n = made.normalization.clone().unwrap();
    assert!(n.limited_by_ceiling, "{n:?}");
    assert!((n.gain_db - (ceiling - peak)).abs() < 0.01 && n.gain_db <= ceiling - peak + 1e-12);
    let after = audio::levels(&capped, RATE as u32);
    assert!(after.true_peak_dbtp.unwrap() <= ceiling && after.true_peak_dbtp.unwrap() > ceiling - 0.01, "{after:?}");
    assert!(after.integrated_lufs.unwrap() < target.min(0.0) - 0.5, "quieter than the target, as reported");
    assert!(ebur128(&made.path).1 <= ceiling + 0.2);

    // A range rendered to a target takes the level of the whole programme.
    let (part, piece) = render(&mut ws, "part.wav", MixOptions { loudness_target: Some(loudness - 3.0), start: Some(Time::int(40)), end: Some(Time::int(42)), ..every() });
    assert_eq!((part.first_sample, part.end_sample, part.master_gain_db), (40 * RATE, 42 * RATE, -3.0));
    assert!(bits(&piece) == bits(&levelled[40 * RATE as usize * 2..42 * RATE as usize * 2]));

    // A word's level moves the programme loudness a little; a track alone has its own.
    let voice = ws.audio_measure(P, &MixOptions { tracks: Some(vec![0]), ..every() }).unwrap();
    assert!(voice.levels.integrated_lufs.unwrap() < loudness);
    let short = ws.audio_measure(P, &MixOptions { start: Some(Time::int(1)), end: Some(t(13, 10)), ..every() }).unwrap();
    assert!(short.levels.integrated_lufs.is_none() && short.levels.true_peak_dbtp.is_some(), "300 ms has peaks and no loudness");
    assert_eq!(ws.audio_measure(P, &MixOptions { loudness_target: Some(-14.0), ..every() }).unwrap_err().code, Code::InvalidRequest);
}

/// A minimal MCP client over a child process's stdio.
struct Mcp {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
}

impl Mcp {
    fn start(root: &Path) -> Mcp {
        let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp")).arg("--root").arg(root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("start tomada-mcp");
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut mcp = Mcp { child, stdin, stdout, next_id: 1 };
        let init = mcp.request("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "audio-mix", "version": "0" } }));
        assert_eq!(init["result"]["serverInfo"]["contract"], tomada::CONTRACT_VERSION);
        mcp
    }
    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).expect("one JSON reply per line");
        assert_eq!(reply["id"], id);
        reply
    }
    fn call_raw(&mut self, tool: &str, args: Value) -> (Value, bool) {
        let reply = self.request("tools/call", json!({ "name": tool, "arguments": args }));
        let result = &reply["result"];
        assert!(result.is_object(), "{tool}: {reply}");
        (result["structuredContent"].clone(), result["isError"].as_bool().unwrap())
    }
    fn call(&mut self, tool: &str, args: Value) -> Value {
        let (body, is_error) = self.call_raw(tool, args);
        assert!(!is_error, "{tool} failed: {body}");
        body
    }
    fn refused(&mut self, tool: &str, args: Value, code: &str) {
        let (body, is_error) = self.call_raw(tool, args);
        assert!(is_error, "{tool} should have been refused: {body}");
        assert_eq!(body["error"]["code"], code, "{body}");
    }
    fn stop(mut self) {
        drop(self.stdin.take());
        assert!(self.child.wait().unwrap().success());
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

/// The same edit by an agent: over MCP, with the server's default cache,
/// across a restart, with a retried batch and an undo.
#[test]
fn an_agent_changes_one_word_over_mcp() {
    let root = Root::new("mcp");
    let sources = decode_all(root.path());
    let mut mcp = Mcp::start(root.path());
    mcp.call("project_create", json!({ "project": P, "width": 320, "height": 180, "frame_rate": 30, "audio_rate": RATE }));
    let hashes: Vec<Value> = SOURCES.iter().map(|(file, ..)| mcp.call("media_import", json!({ "project": P, "path": file }))["hash"].clone()).collect();
    let ops: Vec<Value> = clips()
        .into_iter()
        .map(|(id, source, track, start, source_in, duration)| json!({ "op": "add_clip", "id": id, "media": hashes[source], "stream": "audio", "track": track, "start": start, "source_in": source_in, "duration": duration }))
        .collect();
    let base = mcp.call("edit_apply", json!({ "project": P, "expected_revision": 0, "ops": ops }))["revision"].as_i64().unwrap();
    let path = |name: &str| root.path().join(name).to_string_lossy().into_owned();

    let before = mcp.call("render_audio", json!({ "project": P, "output": "before.wav" }));
    assert_eq!((before["first_sample"].as_i64(), before["end_sample"].as_i64(), before["master_gain_db"].as_f64()), (Some(0), Some(SECONDS * RATE), Some(0.0)));
    assert!(bits(&samples(&path("before.wav"))) == bits(&expected(&sources, &[], None)));

    // The word by its timeline seconds, as fraction strings, with a ramp.
    let word = Change { clip: "voice-2", first: 1_974_858, end: 1_994_182, db: -9.5, ramp: 240 };
    let set = json!({ "op": "set_gain", "clip": "voice-2", "start": "288/7", "end": "457/11", "gain_db": -9.5, "ramp": "1/200" });
    let started = Instant::now();
    let edit = mcp.call("edit_apply", json!({ "project": P, "expected_revision": base, "ops": [set], "batch_id": "word-1" }));
    let preview = mcp.call("render_audio", json!({ "project": P, "output": "preview.wav", "start": "41", "end": "83/2" }));
    let took = started.elapsed();
    let id = edit["ops"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(edit["ops"][0], json!({ "op": "set_gain", "clip": "voice-2", "id": id, "offset": "188/7", "duration": "31/77", "gain_db": -9.5, "ramp": "1/200" }));
    assert_eq!(preview["gains"], json!([{ "clip": "voice-2", "id": id, "track": 0, "first_sample": word.first, "end_sample": word.end, "start": "288/7", "end": "457/11", "gain_db": -9.5, "ramp_samples": 240 }]));
    assert_eq!(preview["sources"], json!({ "mode": "incremental", "reused": 8, "decoded": 0 }));
    let reference = expected(&sources, &[word], None);
    assert!(bits(&samples(&path("preview.wav"))) == bits(&reference[41 * RATE as usize * 2..(83 * RATE / 2) as usize * 2]));
    // The same batch again edits nothing.
    let retried = mcp.call("edit_apply", json!({ "project": P, "expected_revision": base, "ops": [set], "batch_id": "word-1" }));
    assert_eq!((retried["retried"].as_bool(), &retried["revision"]), (Some(true), &edit["revision"]));
    let after = mcp.call("render_audio", json!({ "project": P, "output": "after.wav" }));
    assert!(bits(&samples(&path("after.wav"))) == bits(&reference));
    assert_eq!(mcp.call("timeline_inspect", json!({ "project": P }))["gains"], preview["gains"]);

    // Every other track alone is what it was, and the revisions compare as the word only.
    for track in 1..8 {
        let a = mcp.call("render_audio", json!({ "project": P, "output": "a.wav", "tracks": [track], "revision": base, "overwrite": true }));
        let b = mcp.call("render_audio", json!({ "project": P, "output": "b.wav", "tracks": [track], "overwrite": true }));
        assert_eq!(a["audio_sha256"], b["audio_sha256"], "track {track}");
    }
    let compared = mcp.call("render_compare", json!({ "project": P, "a": base, "b": edit["revision"] }));
    assert_eq!((compared["audio_identical"].as_bool(), compared["first_differing_sample"].as_i64()), (Some(false), Some(word.first)));
    assert!(compared["differing_samples"].as_i64().unwrap() <= word.end - word.first);

    // Loudness is its own step.
    let measured = mcp.call("audio_measure", json!({ "project": P }));
    let loudness = measured["levels"]["integrated_lufs"].as_f64().unwrap();
    let levelled = mcp.call("render_audio", json!({ "project": P, "output": "levelled.wav", "loudness_target": -23, "peak_ceiling": -1 }));
    let n = &levelled["normalization"];
    assert_eq!(n["limited_by_ceiling"], false);
    assert!((n["gain_db"].as_f64().unwrap() - (-23.0 - loudness)).abs() < 1e-9 && (n["result"]["integrated_lufs"].as_f64().unwrap() - -23.0).abs() < 0.05, "{n}");
    assert!((ebur128(&path("levelled.wav")).0 - -23.0).abs() < 0.5);

    mcp.refused("edit_apply", json!({ "project": P, "expected_revision": edit["revision"], "ops": [{ "op": "set_gain", "clip": "voice-2", "offset": 27, "duration": 1, "gain_db": -3 }] }), "invalid_op");
    mcp.refused("edit_apply", json!({ "project": P, "expected_revision": base, "ops": [{ "op": "remove_gain", "clip": "voice-2", "id": id }] }), "stale_revision");
    mcp.refused("render_audio", json!({ "project": P, "output": "../out.wav" }), "unsafe_path");
    mcp.refused("render_audio", json!({ "project": P, "output": "after.wav" }), "unsafe_path");

    // A new server: the same samples from the cache the first one left, then undo.
    mcp.stop();
    let mut mcp = Mcp::start(root.path());
    let again = mcp.call("render_audio", json!({ "project": P, "output": "again.wav" }));
    assert_eq!((&again["audio_sha256"], &again["sources"]["decoded"]), (&after["audio_sha256"], &json!(0)));
    assert!(mcp.call("cache_status", json!({}))["audio_entries"].as_u64().unwrap() > 0);
    let undone = mcp.call("edit_undo", json!({ "project": P, "expected_revision": edit["revision"] }));
    let restored = mcp.call("render_audio", json!({ "project": P, "output": "restored.wav", "revision": undone["revision"] }));
    assert_eq!((&restored["audio_sha256"], &restored["gains"]), (&before["audio_sha256"], &json!([])));
    assert_eq!(mcp.call("project_replay", json!({ "project": P }))["head_revision"], undone["revision"]);
    let cleared = mcp.call("cache_clear", json!({}));
    assert!(cleared["entries"].as_u64().unwrap() > 0);
    let clean = mcp.call("render_audio", json!({ "project": P, "output": "clean.wav", "revision": edit["revision"], "clean": true }));
    assert_eq!((&clean["audio_sha256"], &clean["sources"]), (&after["audio_sha256"], &json!({ "mode": "clean", "reused": 0, "decoded": 10 })));
    mcp.stop();
    eprintln!("[audio] over MCP: edit to preview of 24000 samples {took:?} (unoptimised test build)");
}

/// Of a long mix, which is made a part at a time, every clip that had to be
/// decoded says so, also one beside two clips of one file.
#[test]
fn a_long_mix_counts_what_it_decoded() {
    let root = Root::new("counted");
    let cache = CacheConfig { dir: Some(root.path().join("cache")), ..Default::default() };
    let mut ws = Workspace::with_cache(root.path(), cache).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(RATE as u32)).unwrap();
    let [voice, music] = ["voice.wav", "music.flac"].map(|file| ws.media_import(P, file).unwrap().hash);
    let clip = |id: &str, media: &str, track: u32, source_in: i64| json!({ "op": "add_clip", "id": id, "media": media, "stream": "audio", "track": track, "start": 0, "source_in": source_in, "duration": 50 });
    let ops: Vec<Op> = serde_json::from_value(json!([clip("one", &voice, 0, 0), clip("two", &voice, 1, 30), clip("music", &music, 2, 0)])).unwrap();
    ws.edit_apply(P, 0, &ops, None, None).unwrap();
    let cold = ws.render_audio(P, "cold.wav", &MixOptions::default()).unwrap();
    assert_eq!((cold.sources.decoded, cold.sources.reused), (3, 0));
    let warm = ws.render_audio(P, "warm.wav", &MixOptions::default()).unwrap();
    assert_eq!((warm.sources.decoded, warm.sources.reused, &warm.audio_sha256), (0, 3, &cold.audio_sha256));
}
