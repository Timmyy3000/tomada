//! Transcribing a track with the local speech model. These tests need the
//! models installed and a speech recording, so they run only when asked:
//!
//! ```text
//! TOMADA_MODELS=<models folder> TOMADA_SPEECH_CLIP=<a .wav of English speech> \
//!   cargo test --test transcribe -- --ignored
//! ```
//!
//! The clip should say "Welcome back to the edit. Today we cut three
//! scenes, and we keep the best take. Thank you for watching."
//! Needs ffmpeg.

use std::path::PathBuf;
use std::process::Command;

use tomada::{CacheConfig, Code, Op, Stream, Time, Workspace};

const P: &str = "speech.toma";
/// Named, so the test runs whatever memory the machine has free.
const PARAKEET: &str = "parakeet-tdt-0.6b-v3";

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Option<Root> {
        let clip = std::env::var_os("TOMADA_SPEECH_CLIP")?;
        let dir = std::env::temp_dir().join(format!("tomada-transcribe-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // A second of silence on each side, at 48 kHz stereo.
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-i"])
            .arg(clip)
            .args(["-af", "adelay=1000|1000,apad=pad_dur=1", "-ar", "48000", "-ac", "2", "-c:a", "pcm_s16le"])
            .arg(dir.join("speech.wav"))
            .status()
            .expect("run ffmpeg");
        assert!(status.success());
        Some(Root(dir.canonicalize().unwrap()))
    }

    fn workspace(&self) -> Workspace {
        Workspace::with_cache(&self.0, CacheConfig { dir: Some(self.0.join("cache")), ..Default::default() }).unwrap()
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The clip on audio track 1, 2 s into the timeline.
fn made(ws: &mut Workspace) -> i64 {
    ws.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    let media = ws.media_import(P, "speech.wav").unwrap();
    let audio = media.audio.unwrap();
    let duration = audio.end.minus(audio.start).unwrap();
    let clip = Op::AddClip { id: Some("voice".into()), media: media.hash, stream: Stream::Audio, track: 1, start: Time::int(2), source_in: Time::ZERO, duration, gains: vec![], resampler: None, framing: None };
    ws.edit_apply(P, 0, &[clip], None, None).unwrap().revision
}

#[test]
#[ignore = "needs the speech models and TOMADA_SPEECH_CLIP"]
fn a_track_is_transcribed_on_timeline_seconds() {
    let Some(root) = Root::new("words") else { return };
    let mut ws = root.workspace();
    let head = made(&mut ws);
    let got = ws.transcribe_track(P, 1, Some(head), None, None, Some("en"), Some(PARAKEET)).unwrap();
    let text: Vec<String> = got.words.iter().map(|w| w.text.to_lowercase().trim_matches(|c: char| !c.is_alphanumeric()).to_string()).collect();
    eprintln!("{} words: {}", text.len(), text.join(" "));
    for w in &got.words {
        eprintln!("  {:>7.3} {:>7.3} {}", w.start.as_f64(), w.end.as_f64(), w.text);
    }
    for want in ["welcome", "edit", "three", "scenes", "best", "take", "watching"] {
        assert!(text.iter().any(|t| t == want), "{want:?} missing from {text:?}");
    }
    assert!(!got.no_speech);
    assert_eq!((got.model.as_str(), got.device.as_str(), got.source.track), ("parakeet-tdt-0.6b-v3", "cpu", 1));
    assert!(got.attribution.contains("CC BY 4.0"));
    // The speech starts 3 s into the timeline: 2 s of placement and 1 s of silence.
    let first = got.words[0].start.as_f64();
    assert!((2.9..3.3).contains(&first), "first word at {first} s");
    assert!(got.words.windows(2).all(|w| w[0].end <= w[1].start), "words overlap");
    assert!(got.words.iter().all(|w| w.start < w.end));
    let last = got.words.last().unwrap().end.as_f64();
    assert!(last <= 3.0 + 5.9, "last word ends at {last} s, after the speech");

    // A range: only the words in it.
    let part = ws.transcribe_track(P, 1, Some(head), Some(Time::int(5)), None, Some("en"), Some(PARAKEET)).unwrap();
    assert!(part.words.iter().all(|w| w.start.as_f64() >= 5.0 - 0.05), "{:?}", part.words);
    assert!(part.words.len() < got.words.len());

    // The stamp follows what the track plays.
    let moved = ws.edit_apply(P, head, &[Op::MoveClip { id: "voice".into(), start: Some(Time::int(3)), delta_frames: None, track: None }], None, None);
    if let Ok(moved) = moved {
        let again = ws.transcribe_track(P, 1, Some(moved.revision), None, None, Some("en"), Some(PARAKEET)).unwrap();
        assert_ne!(again.source.stamp, got.source.stamp);
    }
}

#[test]
#[ignore = "needs the speech models and TOMADA_SPEECH_CLIP"]
fn silence_has_no_speech_and_a_bad_track_or_language_is_refused() {
    let Some(root) = Root::new("silence") else { return };
    let mut ws = root.workspace();
    let head = made(&mut ws);
    // The first second of the clip is silence.
    let quiet = ws.transcribe_track(P, 1, Some(head), Some(Time::int(2)), Some(t(29, 10)), Some("en"), Some(PARAKEET)).unwrap();
    assert!(quiet.no_speech && quiet.words.is_empty(), "{:?}", quiet.words);
    assert_eq!(ws.transcribe_track(P, 0, Some(head), None, None, None, None).unwrap_err().code, Code::InvalidRequest);
    assert_eq!(ws.transcribe_track(P, 1, Some(head), None, None, Some("ja"), Some("parakeet-tdt-0.6b-v3")).unwrap_err().code, Code::InvalidRequest);
    assert_eq!(ws.transcribe_track(P, 1, Some(head), None, None, None, Some("no-such-model")).unwrap_err().code, Code::NotFound);
}

fn t(n: i64, d: i64) -> Time {
    Time::new(n, d).unwrap()
}
