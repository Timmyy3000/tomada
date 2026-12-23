//! Sound ahead of a player: audio_prewarm decodes a range into the cache, a
//! window reads on from the decoder the last one left, and the sources of
//! one mix are decoded side by side. Every sample is still exactly what a
//! decode from the start of the file gives. Needs ffmpeg for the media.

use std::path::{Path, PathBuf};
use std::process::Command;

use tomada::media::{decode_audio, SoundReader};
use tomada::{audio, Code, Job, MixOptions, Op, Stream, Time, Workspace};

const P: &str = "warm.toma";
const R: i64 = 48000;

struct Root(PathBuf);

fn ffmpeg(args: &[&str], out: &Path) {
    let status = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).arg(out).status().expect("run ffmpeg");
    assert!(status.success());
}

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-prewarm-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Compressed, with noise, so the encoder uses every tool it has.
        ffmpeg(&["-f", "lavfi", "-i", "anoisesrc=d=12:c=pink:r=48000:a=0.2:seed=7", "-f", "lavfi", "-i", "sine=f=330:r=48000:d=12", "-filter_complex", "amix=inputs=2", "-c:a", "aac", "-ac", "2"], &dir.join("talk.m4a"));
        // Mono at another rate: resampled, and copied to both sides.
        ffmpeg(&["-f", "lavfi", "-i", "anoisesrc=d=12:c=brown:r=44100:a=0.3:seed=3", "-c:a", "aac", "-ac", "1"], &dir.join("music.m4a"));
        Root(dir.canonicalize().unwrap())
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn clip(id: &str, media: &str, track: u32, start: Time, source_in: Time, duration: Time) -> Op {
    Op::AddClip { id: Some(id.into()), media: media.into(), stream: Stream::Audio, track: Some(track), start, source_in, duration, gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None }
}

/// Twelve seconds: the talk on track 0, the music on track 1 from 1/3 s in.
fn build(ws: &mut Workspace) -> i64 {
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(R as u32)).unwrap();
    let talk = ws.media_import(P, "talk.m4a").unwrap().hash;
    let music = ws.media_import(P, "music.m4a").unwrap().hash;
    let ops = [clip("talk", &talk, 0, Time::ZERO, Time::ZERO, Time::int(12)), clip("music", &music, 1, Time::new(1, 3).unwrap(), Time::new(1, 7).unwrap(), Time::int(11))];
    ws.edit_apply(P, 0, &ops, None, None).unwrap().revision
}

/// The whole mix, every source decoded from the start for it.
fn reference(ws: &mut Workspace) -> Vec<u8> {
    let made = ws.render_audio(P, "clean.wav", &MixOptions { clean: true, overwrite: true, ..MixOptions::default() }).unwrap();
    std::fs::read(&made.path).unwrap()[audio::WAV_HEADER..].to_vec()
}

fn window(ws: &mut Workspace, revision: i64, first: i64, n: i64) -> (Vec<u8>, i64) {
    let w = ws.render_pcm_window(P, revision, first, n, None, None, false).unwrap();
    (base64_decode(&w.pcm), w.sources.decoded)
}

fn base64_decode(text: &str) -> Vec<u8> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => panic!("not base64: {c}"),
    };
    let mut out = Vec::new();
    for chunk in text.as_bytes().chunks(4) {
        let pad = chunk.iter().filter(|c| **c == b'=').count();
        let n = chunk.iter().take(4 - pad).enumerate().fold(0u32, |n, (i, c)| n | (value(*c) as u32) << (18 - 6 * i));
        out.extend(&n.to_be_bytes()[1..4 - pad]);
    }
    out
}

#[test]
fn reading_on_gives_the_samples_of_a_decode_from_the_start() {
    for cached in [true, false] {
        let root = Root::new(if cached { "on-cached" } else { "on-bare" });
        let mut ws = if cached { Workspace::new(&root.0).unwrap() } else { Workspace::without_cache(&root.0).unwrap() };
        if cached {
            ws.cache_clear();
        }
        let revision = build(&mut ws);
        let whole = reference(&mut ws);
        assert_eq!(whole.len() as i64, 12 * R * 8);
        // Forward, as a player goes: the first decodes, each later one reads on.
        // Then back, which starts again, and a jump forward past what was read.
        let starts = [24_000i64, 48_000, 65_530, 131_072, 200_001, 400_000, 30_000, 500_000];
        for (i, first) in starts.iter().copied().enumerate() {
            let before = ws.sound_decoders_started();
            let (got, decoded) = window(&mut ws, revision, first, 24_000);
            assert_eq!(got, whole[first as usize * 8..(first + 24_000) as usize * 8], "cache {cached}, window {i} at {first}");
            let started = ws.sound_decoders_started() - before;
            match (i, first) {
                (0, _) => assert_eq!((decoded, started), (2, 2), "the first window starts a decoder for each source"),
                // Going back to a range not kept starts again.
                (_, 30_000) => assert!(cached || started == 2, "back without the cache starts again: {started}"),
                // Every window ahead reads on from the decoders already going.
                _ => assert_eq!(started, 0, "cache {cached}, window {i} at {first} read on"),
            }
        }
        assert!(ws.kept_sound_decoders() >= 2, "decoders wait where the windows ended: {}", ws.kept_sound_decoders());
        // A whole render reads on too, and is the same.
        let again = ws.render_audio(P, "again.wav", &MixOptions { overwrite: true, ..MixOptions::default() }).unwrap();
        assert_eq!(std::fs::read(&again.path).unwrap()[audio::WAV_HEADER..], whole[..], "cache {cached}");
    }
}

#[test]
fn audio_prewarm_decodes_ahead_so_windows_are_read() {
    let root = Root::new("warm");
    let mut ws = Workspace::new(&root.0).unwrap();
    ws.cache_clear();
    let revision = build(&mut ws);
    let whole = reference(&mut ws);

    let warmed = ws.audio_prewarm(P, revision, 4 * R, 3 * R, None).unwrap();
    assert_eq!((warmed.first_sample, warmed.end_sample, warmed.cached, warmed.sources.decoded, warmed.sources.reused), (4 * R, 7 * R, true, 2, 0));
    for first in (4 * R..7 * R).step_by(24_000) {
        let (got, decoded) = window(&mut ws, revision, first, 24_000);
        assert_eq!(decoded, 0, "a window inside the warmed range is read, at {first}");
        assert_eq!(got, whole[first as usize * 8..(first + 24_000) as usize * 8]);
    }
    // Warming again finds it all, and the next range reads on.
    assert_eq!(ws.audio_prewarm(P, revision, 4 * R, 3 * R, None).unwrap().sources.reused, 2);
    let next = ws.audio_prewarm(P, revision, 7 * R, 3 * R, Some(&[1])).unwrap();
    assert_eq!((next.sources.decoded, next.sources.reused), (1, 0), "only the music, as asked");
    // Cut at the end of the timeline.
    assert_eq!(ws.audio_prewarm(P, revision, 11 * R, 30 * R, None).unwrap().end_sample, 12 * R);

    for (first, n) in [(0, 0), (0, 30 * R + 1), (-1, 10), (12 * R, 10)] {
        assert_eq!(ws.audio_prewarm(P, revision, first, n, None).unwrap_err().code, Code::InvalidRequest, "{first} {n}");
    }
    assert!(ws.audio_prewarm(P, revision + 5, 0, 10, None).is_err());

    // It stops when cancelled, like a render.
    let job = Job::new();
    job.cancel();
    ws.set_job(job);
    assert_eq!(ws.audio_prewarm(P, revision, 0, 3 * R, None).unwrap_err().code, Code::Cancelled);
    ws.set_job(Job::new());

    // Without a cache it says so; the decoders it leaves still serve the next window.
    let mut bare = Workspace::without_cache(&root.0).unwrap();
    let w = bare.audio_prewarm(P, revision, 8 * R, R, None).unwrap();
    assert!(!w.cached);
    let (got, _) = window(&mut bare, revision, 9 * R, 24_000);
    assert_eq!(got, whole[9 * R as usize * 8..(9 * R + 24_000) as usize * 8]);
}

#[test]
fn a_sound_reader_reads_on_with_the_samples_of_a_fresh_decode() {
    let root = Root::new("reader");
    for (file, channels) in [("talk.m4a", 2u32), ("music.m4a", 1)] {
        let path = root.0.join(file);
        // How many samples the decoder gives in all: AAC may give a little more than the 12 s encoded.
        let all = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-i"]).arg(&path).args(["-map", "0:a:0", "-f", "f32le", "-"]).output().unwrap();
        let samples = all.stdout.len() as i64 / (4 * channels as i64);
        assert!(samples >= 12 * 44_100, "{file}: {samples}");
        let mut reader = SoundReader::open(&path, channels, 1_000).unwrap();
        // On from the start, on again, back into the tail, a skip forward, and past the end.
        for (first, end) in [(1_000, 30_000), (30_000, 70_000), (60_000, 80_000), (200_000, 200_100), (samples - 50, samples + 70)] {
            assert!(reader.serves(first), "{file}: {first}");
            let (got, more) = reader.read(first, end).unwrap();
            assert_eq!(got, decode_audio(&path, channels, first, end).unwrap(), "{file}: {first}..{end}");
            assert_eq!(more, end <= samples, "{file}: more after {end}");
        }
        assert!(!reader.serves(0), "far behind, it does not serve");
    }
}
