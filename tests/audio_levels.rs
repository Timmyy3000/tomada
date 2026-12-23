//! Track levels and the project's master level: the faders of a mix. Each is
//! checked bit for bit against the arithmetic the docs give, worked out here
//! from each track rendered alone before any level was set.
//! Needs ffmpeg for the sound files.

use std::path::PathBuf;
use std::process::Command;

use tomada::{audio, Code, MixOptions, Op, Role, Stream, Time, Workspace};

const P: &str = "levels.toma";

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-levels-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (i, tone) in [220, 331].iter().enumerate() {
            let source = format!("aevalsrc=0.3*sin(2*PI*{tone}*t):s=48000:d=1");
            let status = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", &source, "-c:a", "pcm_f32le", "-ac", "2"]).arg(dir.join(format!("{i}.wav"))).status().expect("run ffmpeg");
            assert!(status.success());
        }
        Root(dir.canonicalize().unwrap())
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn mix(ws: &mut Workspace, options: MixOptions) -> (tomada::AudioRender, Vec<f32>) {
    let made = ws.render_audio(P, "out.wav", &MixOptions { overwrite: true, ..options }).unwrap();
    let pcm = std::fs::read(&made.path).unwrap()[audio::WAV_HEADER..].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    (made, pcm)
}

fn same(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

fn level(track: u32, gain_db: f64) -> Op {
    Op::SetTrack { stream: None, hidden: None, locked: None, track, role: None, muted: None, gain_db: Some(gain_db), solo: None }
}

/// Every sample scaled once by `factor`, as the engine scales, skipped at exactly 1.
fn scale(pcm: &[f32], factor: f64) -> Vec<f32> {
    if factor == 1.0 {
        return pcm.to_vec();
    }
    pcm.iter().map(|v| audio::scaled(*v, factor)).collect()
}

fn sum(a: &[f32], b: &[f32]) -> Vec<f32> {
    a.iter().zip(b).map(|(x, y)| x + y).collect()
}

#[test]
fn track_and_master_levels_scale_the_mix_as_documented() {
    let root = Root::new("sdk");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(48000)).unwrap();
    let mut ops = Vec::new();
    for track in 0..2u32 {
        let hash = ws.media_import(P, &format!("{track}.wav")).unwrap().hash;
        ops.push(Op::AddClip { id: Some(format!("tone-{track}")), media: hash, stream: Stream::Audio, track: Some(track), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None });
    }
    let placed = ws.edit_apply(P, 0, &ops, None, None).unwrap();
    let raw: Vec<Vec<f32>> = (0..2).map(|t| mix(&mut ws, MixOptions { tracks: Some(vec![t]), ..MixOptions::default() }).1).collect();
    let plain = mix(&mut ws, MixOptions::default());
    assert!(same(&plain.1, &sum(&raw[0], &raw[1])));

    // A track level on track 1, and a clip level on its clip: one factor, clip x track, one rounding.
    let leveled = ws.edit_apply(P, placed.revision, &[level(1, -6.0), Op::SetClipGain { clip: "tone-1".into(), gain_db: -3.0 }], None, None).unwrap();
    let one = scale(&raw[1], audio::amplitude(-3.0) * audio::amplitude(-6.0));
    let (made, pcm) = mix(&mut ws, MixOptions::default());
    assert!(same(&pcm, &sum(&raw[0], &one)), "clip level x track level, once");
    assert!(made.silent_tracks.is_empty());
    // The stored form carries the level because the track now has one.
    assert_eq!(leveled.ops[0], Op::SetTrack { stream: None, hidden: None, locked: None, track: 1, role: Some(Role::Audio), muted: Some(false), gain_db: Some(-6.0), solo: Some(false) });
    let seen = ws.timeline_inspect(P, None, None, None).unwrap();
    assert_eq!(seen.tracks[1].gain_db, -6.0);
    assert_eq!(seen.tracks[0].gain_db, 0.0);
    // A track named alone keeps its level.
    assert!(same(&mix(&mut ws, MixOptions { tracks: Some(vec![1]), ..MixOptions::default() }).1, &one));

    // The master level scales the sum once; render_audio's own level once more on top.
    let master = ws.edit_apply(P, leveled.revision, &[Op::SetMasterGain { gain_db: -4.5 }], None, None).unwrap();
    let summed = sum(&raw[0], &one);
    let mastered = scale(&summed, audio::amplitude(-4.5));
    let (made, pcm) = mix(&mut ws, MixOptions::default());
    assert!(same(&pcm, &mastered), "the master scales the sum once");
    assert_eq!(made.master_gain_db, 0.0, "the render's own level is still 0");
    let trimmed = mix(&mut ws, MixOptions { master_gain_db: Some(2.0), ..MixOptions::default() }).1;
    assert!(same(&trimmed, &scale(&mastered, audio::amplitude(2.0))), "the render's level applies after the project's");
    // A narrowed mix is mastered too.
    assert!(same(&mix(&mut ws, MixOptions { tracks: Some(vec![0]), ..MixOptions::default() }).1, &scale(&raw[0], audio::amplitude(-4.5))));
    let status = ws.project_status(P, None).unwrap();
    assert_eq!(status.state.timeline.as_ref().unwrap().master_gain_db, -4.5);
    // A live view is told to read the timeline again; a track level comes as the track's settings.
    let diff = ws.timeline_diff(P, leveled.revision, master.revision).unwrap();
    assert_eq!((diff.sections.clone(), diff.state_hash.clone()), (vec!["timeline".to_string()], master.state_hash.clone()));
    let diff = ws.timeline_diff(P, placed.revision, leveled.revision).unwrap();
    assert!(diff.sections.is_empty() && diff.audio_tracks.changed.iter().any(|t| t.track == 1 && t.gain_db == -6.0), "{diff:?}");
    assert!(serde_json::to_string(&status.state).unwrap().contains("\"master_gain_db\":-4.5"));

    // Export and measurement hear the same mix.
    let range = ws.render_range(P, "export.mkv", None, None, None, false, false).unwrap();
    assert_eq!(range.audio_sha256, made.audio_sha256);
    let measured = ws.audio_measure(P, &MixOptions::default()).unwrap();
    let peak = mastered.iter().fold(0f64, |m, v| m.max((*v as f64).abs()));
    assert_eq!(measured.levels.sample_peak_dbfs, audio::decibels(peak));
    let compare = ws.render_compare(P, placed.revision, master.revision, None, None).unwrap();
    assert!(!compare.audio_identical);
    // A loudness target measures the mastered mix and sets its own level on top.
    let normal = ws.render_audio(P, "loud.wav", &MixOptions { loudness_target: Some(-20.0), overwrite: true, ..MixOptions::default() }).unwrap();
    let n = normal.normalization.unwrap();
    assert_eq!(n.measured, audio::levels(&mastered, 48000));
    assert_eq!(normal.master_gain_db, n.gain_db);

    // Undo puts every bit back, and 0 is never stored.
    let undone = ws.edit_undo(P, master.revision).unwrap();
    assert_eq!(undone.state_hash, leveled.state_hash);
    assert!(same(&mix(&mut ws, MixOptions::default()).1, &summed));
    let undone = ws.edit_undo(P, undone.revision).unwrap();
    assert_eq!(undone.state_hash, placed.state_hash);
    assert!(same(&mix(&mut ws, MixOptions::default()).1, &plain.1));
    let redone = ws.edit_redo(P, undone.revision).unwrap();
    let zero = ws.edit_apply(P, redone.revision, &[level(1, 0.0), Op::SetClipGain { clip: "tone-1".into(), gain_db: 0.0 }], None, None).unwrap();
    assert_eq!(zero.state_hash, placed.state_hash, "a track back at 0 has nothing stored");
    // Its stored form still says 0, so that undoing it sets the level again.
    assert_eq!(zero.ops[0], Op::SetTrack { stream: None, hidden: None, locked: None, track: 1, role: Some(Role::Audio), muted: Some(false), gain_db: Some(0.0), solo: Some(false) });
    let back = ws.edit_undo(P, zero.revision).unwrap();
    assert_eq!(back.state_hash, leveled.state_hash);

    // A role on a track that never had a level stores no level at all.
    let role = ws.edit_apply(P, back.revision, &[Op::SetTrack { stream: None, hidden: None, locked: None, track: 0, role: Some(Role::Music), muted: None, gain_db: None, solo: None }], None, None).unwrap();
    assert_eq!(role.ops[0], Op::SetTrack { stream: None, hidden: None, locked: None, track: 0, role: Some(Role::Music), muted: Some(false), gain_db: None, solo: Some(false) });
    assert!(!serde_json::to_string(&role.ops).unwrap().contains("gain_db"));

    // Refused with nothing changed.
    let head = role.revision;
    for (ops, why) in [
        (vec![level(1, 24.5)], "above 24"),
        (vec![level(1, -121.0)], "below -120"),
        (vec![level(1, -6.0)], "the level it already has"),
        (vec![level(64, -6.0)], "no such track"),
        (vec![Op::SetMasterGain { gain_db: 0.0 }], "the master is already 0"),
        (vec![Op::SetMasterGain { gain_db: 30.0 }], "master above 24"),
        (vec![Op::SetMasterGain { gain_db: f64::NAN }], "not a number"),
    ] {
        let e = ws.edit_apply(P, head, &ops, None, None).expect_err(why);
        assert_eq!(e.code, Code::InvalidOp, "{why}: {e:?}");
    }
    assert_eq!(ws.project_status(P, None).unwrap().head_revision, head);

    // The cuts-only export names both levels as dropped.
    let mastered = ws.edit_apply(P, head, &[Op::SetMasterGain { gain_db: -1.0 }], None, None).unwrap();
    let export = ws.timeline_export(P, "cut.otio", None, false, false).unwrap();
    let dropped: Vec<String> = export.report.dropped.iter().map(|n| format!("{}: {}", n.item, n.note)).collect();
    assert!(dropped.iter().any(|d| d.starts_with("master level: the master level of the mix (-1 dB)")), "{dropped:?}");
    assert!(dropped.iter().any(|d| d.starts_with("audio track 1") && d.contains("its level (-6 dB)")), "{dropped:?}");

    // Replay from the stored history lands on the same state.
    let replay = ws.project_replay(P).unwrap();
    assert_eq!((replay.head_revision, replay.state_hash), (mastered.revision, mastered.state_hash));
}
