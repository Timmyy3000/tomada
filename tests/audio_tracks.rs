//! Track roles, mute and solo: a track is heard when it is not muted and no
//! other track is soloed over it, a role changes nothing that is rendered,
//! and each is an edit like any other.

use std::path::{Path, PathBuf};
use std::process::Command;

use tomada::{audio, Code, MixOptions, Op, Role, Stream, Time, TrackState, Workspace};

const P: &str = "tracks.toma";
const TONES: [u32; 3] = [220, 331, 467];

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-tracks-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ffmpeg = |args: &[&str], file: &str| {
            let status = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).arg(dir.join(file)).status().expect("run ffmpeg");
            assert!(status.success());
        };
        for (i, tone) in TONES.iter().enumerate() {
            let source = format!("aevalsrc=0.2*sin(2*PI*({tone}+20*sin(2*PI*0.{}*t))*t):s=48000:d=1", i + 3);
            ffmpeg(&["-f", "lavfi", "-i", &source, "-c:a", "pcm_f32le", "-ac", "2"], &format!("{i}.wav"));
        }
        ffmpeg(&["-f", "lavfi", "-i", "testsrc2=size=64x36:rate=30:duration=1", "-c:v", "ffv1"], "picture.mkv");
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

fn mix(ws: &mut Workspace, options: MixOptions) -> (tomada::AudioRender, Vec<f32>) {
    let made = ws.render_audio(P, "out.wav", &MixOptions { overwrite: true, ..options }).unwrap();
    let pcm = samples(&made.path);
    (made, pcm)
}

fn same(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

fn decoded(file: &Path) -> Vec<u8> {
    let out = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-i"]).arg(file).args(["-map", "0:a:0", "-f", "f32le", "-"]).output().expect("run ffmpeg");
    assert!(out.status.success());
    out.stdout
}

fn set(track: u32, role: Option<Role>, muted: Option<bool>, solo: Option<bool>) -> Op {
    Op::SetTrack { track, role, muted, solo }
}

#[test]
fn mute_wins_over_solo_and_a_role_changes_nothing() {
    let root = Root::new("sdk");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(48000)).unwrap();
    let mut ops = Vec::new();
    for track in 0..3u32 {
        let hash = ws.media_import(P, &format!("{track}.wav")).unwrap().hash;
        ops.push(Op::AddClip { id: Some(format!("tone-{track}")), media: hash, stream: Stream::Audio, track, start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing: None });
    }
    let picture = ws.media_import(P, "picture.mkv").unwrap().hash;
    ops.push(Op::AddClip { id: Some("picture".into()), media: picture, stream: Stream::Video, track: 0, start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing: None });
    let mut head = ws.edit_apply(P, 0, &ops, None, None).unwrap().revision;
    // A project that sets nothing on its tracks stores nothing about them.
    let plain = ws.project_status(P, None).unwrap();
    assert!(plain.state.timeline.as_ref().unwrap().audio_tracks.is_empty() && !serde_json::to_string(&plain.state).unwrap().contains("audio_tracks"));

    let alone: Vec<Vec<f32>> = (0..3).map(|track| mix(&mut ws, MixOptions { tracks: Some(vec![track]), ..MixOptions::default() }).1).collect();
    // What is heard, summed in track order as the mix sums it.
    let sum = |heard: &[bool]| -> Vec<f32> {
        let mut out = vec![0f32; alone[0].len()];
        let mut first = true;
        for track in (0..3).filter(|t| heard[*t]) {
            for (o, v) in out.iter_mut().zip(&alone[track]) {
                *o = if first { *v } else { *o + *v };
            }
            first = false;
        }
        out
    };
    let (everything, all) = mix(&mut ws, MixOptions::default());
    assert!(same(&all, &sum(&[true; 3])) && everything.silent_tracks.is_empty());
    let frames = ws.render_range(P, "plain.mkv", None, None, None, false, true).unwrap();

    // Roles first: the state changes, nothing rendered does.
    let roles = [Role::Dialogue, Role::Music, Role::Effects];
    let labelled = ws.edit_apply(P, head, &(0..3).map(|t| set(t, Some(roles[t as usize]), None, None)).collect::<Vec<_>>(), None, None).unwrap();
    assert_ne!(labelled.state_hash, plain.state_hash);
    assert_eq!(labelled.ops[0], set(0, Some(Role::Dialogue), Some(false), Some(false)), "the stored form has all three");
    assert_eq!(mix(&mut ws, MixOptions::default()).0.audio_sha256, everything.audio_sha256);
    let after = ws.render_range(P, "labelled.mkv", None, None, None, false, true).unwrap();
    assert_eq!((&after.frames_sha256, &after.audio_sha256), (&frames.frames_sha256, &frames.audio_sha256));
    head = labelled.revision;

    // Every combination of mute and solo on three tracks.
    let mut state = [(false, false); 3];
    for combination in 1..64u32 {
        let want: Vec<(bool, bool)> = (0..3).map(|t| (combination >> (2 * t) & 1 == 1, combination >> (2 * t + 1) & 1 == 1)).collect();
        let ops: Vec<Op> = (0..3).filter(|t| state[*t] != want[*t]).map(|t| set(t as u32, None, Some(want[t].0), Some(want[t].1))).collect();
        if !ops.is_empty() {
            head = ws.edit_apply(P, head, &ops, None, None).unwrap().revision;
            state.copy_from_slice(&want);
        }
        let any_solo = state.iter().any(|s| s.1);
        let heard: Vec<bool> = state.iter().map(|(muted, solo)| !muted && (!any_solo || *solo)).collect();
        let (made, pcm) = mix(&mut ws, MixOptions::default());
        assert!(same(&pcm, &sum(&heard)), "mute/solo {state:?}");
        assert_eq!(made.silent_tracks, (0..3u32).filter(|t| !heard[*t as usize]).collect::<Vec<_>>(), "{state:?}");
        let listed = ws.timeline_inspect(P, None, None, None).unwrap().tracks;
        let expected: Vec<TrackState> = (0..3).map(|t| TrackState { track: t as u32, role: roles[t], muted: state[t].0, solo: state[t].1, heard: heard[t], duck: None }).collect();
        assert_eq!(listed, expected);
    }
    // Ends with every track muted and soloed: mute wins, so nothing is heard.
    assert!(mix(&mut ws, MixOptions::default()).1.iter().all(|v| *v == 0.0));

    // Naming a track narrows the mix and never un-mutes it; a render with picture is muted too.
    head = ws.edit_apply(P, head, &[set(0, None, Some(false), Some(false)), set(1, None, Some(true), Some(false)), set(2, None, Some(false), Some(false))], None, None).unwrap().revision;
    let (named, silence) = mix(&mut ws, MixOptions { tracks: Some(vec![1]), ..MixOptions::default() });
    assert!(silence.iter().all(|v| *v == 0.0) && named.silent_tracks == [1] && named.audio.is_empty());
    let (two, pcm) = mix(&mut ws, MixOptions { tracks: Some(vec![1, 2]), ..MixOptions::default() });
    assert!(same(&pcm, &alone[2]) && two.silent_tracks == [1]);
    let measured = ws.audio_measure(P, &MixOptions::default()).unwrap();
    assert_eq!((measured.silent_tracks.as_slice(), measured.levels.clone()), (&[1u32][..], audio::levels(&sum(&[true, false, true]), 48000)));
    let muted = ws.render_range(P, "muted.mkv", None, None, None, false, true).unwrap();
    assert_eq!(muted.frames_sha256, frames.frames_sha256, "the picture does not change");
    assert_eq!((muted.silent_tracks.as_slice(), frames.silent_tracks.is_empty()), (&[1u32][..], true), "a render with picture says which tracks it left out");
    let heard: Vec<u8> = sum(&[true, false, true]).iter().flat_map(|v| v.to_le_bytes()).collect();
    assert!(decoded(Path::new(&muted.path)) == heard, "the file holds the mix without the muted track");
    let compared = ws.render_compare(P, labelled.revision, head, None, None).unwrap();
    assert!(!compared.audio_identical && compared.differing_frames.is_empty());

    // Solo on a track with no clips is still a solo; a setting outlives the track's clips.
    let solo = ws.edit_apply(P, head, &[set(9, None, None, Some(true))], None, None).unwrap();
    assert!(mix(&mut ws, MixOptions::default()).1.iter().all(|v| *v == 0.0));
    let listed = ws.timeline_inspect(P, None, None, None).unwrap().tracks;
    assert_eq!(listed.last(), Some(&TrackState { track: 9, role: Role::Audio, muted: false, solo: true, heard: true, duck: None }));
    // Undo restores what was there, role and all; setting a track back to nothing removes its entry.
    let undone = ws.edit_undo(P, solo.revision).unwrap();
    assert!(same(&mix(&mut ws, MixOptions::default()).1, &sum(&[true, false, true])));
    let cleared = ws.edit_apply(P, undone.revision, &(0..3).map(|t| set(t, Some(Role::Audio), Some(false), Some(false))).collect::<Vec<_>>(), None, None).unwrap();
    assert_eq!(cleared.state_hash, plain.state_hash, "a track with nothing set is not stored");
    assert_eq!(mix(&mut ws, MixOptions::default()).0.audio_sha256, everything.audio_sha256);
    let back = ws.edit_undo(P, cleared.revision).unwrap();
    assert_eq!(ws.timeline_inspect(P, None, None, None).unwrap().tracks[1], TrackState { track: 1, role: Role::Music, muted: true, solo: false, heard: false, duck: None });
    assert_eq!(ws.project_replay(P).unwrap().head_revision, back.revision);

    // What is refused, and what the export leaves out.
    for (op, why) in [
        (set(64, None, Some(true), None), "no such track"),
        (set(0, None, None, None), "nothing given"),
        (set(0, Some(Role::Dialogue), None, None), "changes nothing"),
        (set(40, Some(Role::Audio), Some(false), None), "the defaults on a track with nothing set"),
    ] {
        assert_eq!(ws.edit_apply(P, back.revision, &[op], None, None).expect_err(why).code, Code::InvalidOp, "{why}");
    }
    assert!(serde_json::from_value::<Op>(serde_json::json!({ "op": "set_track", "track": 0, "role": "drums" })).is_err(), "an unknown role is refused");
    let export = ws.timeline_export(P, "cut.otio", None, false, false).unwrap();
    let dropped: Vec<(&str, &str)> = export.report.dropped.iter().filter(|n| n.item.starts_with("audio track")).map(|n| (n.item.as_str(), n.note.as_str())).collect();
    assert_eq!(dropped.iter().map(|d| d.0).collect::<Vec<_>>(), ["audio track 0 (A1)", "audio track 1 (A2)", "audio track 2 (A3)"]);
    assert!(dropped[1].1.starts_with("its role and mute are not part"), "{dropped:?}");

    // A muted track far up, with its one clip after everything else, and a soloed track with no clip.
    let tone = ws.media_import(P, "0.wav").unwrap().hash;
    let late = Op::AddClip { id: Some("late".into()), media: tone, stream: Stream::Audio, track: 7, start: Time::int(1), source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing: None };
    let sparse = ws.edit_apply(P, back.revision, &[late, set(7, None, Some(true), None), set(1, None, Some(false), None), set(2, None, Some(true), None), set(30, Some(Role::Effects), None, None)], None, None).unwrap();
    // silent_tracks is about the range asked for, with a loudness target or without.
    let half = |start: i64| (Some(Time::new(start * 2, 2).unwrap()), Some(Time::new(start * 2 + 1, 2).unwrap()));
    for (start, silent) in [(0, vec![2u32]), (1, vec![7u32])] {
        let (from, to) = half(start);
        let fixed = mix(&mut ws, MixOptions { start: from, end: to, ..MixOptions::default() }).0;
        let levelled = mix(&mut ws, MixOptions { start: from, end: to, loudness_target: Some(-20.0), ..MixOptions::default() }).0;
        assert_eq!((&fixed.silent_tracks, &levelled.silent_tracks), (&silent, &silent), "from {start} s");
        assert_eq!(levelled.audio.iter().map(|s| s.clip.as_str()).collect::<Vec<_>>(), fixed.audio.iter().map(|s| s.clip.as_str()).collect::<Vec<_>>());
    }
    let (from, to) = half(0);
    let named = mix(&mut ws, MixOptions { start: from, end: to, tracks: Some(vec![0, 1]), loudness_target: Some(-20.0), ..MixOptions::default() }).0;
    assert!(named.silent_tracks.is_empty(), "a muted track that was not named is not reported: {:?}", named.silent_tracks);
    let part = ws.render_range(P, "part.mkv", None, Some(Time::int(1)), None, false, true).unwrap();
    assert_eq!(part.silent_tracks, [7]);
    // The export names a track both ways; one with no clips is not in the file.
    let export = ws.timeline_export(P, "sparse.otio", None, false, false).unwrap();
    let items: Vec<&str> = export.report.dropped.iter().filter(|n| n.item.starts_with("audio track")).map(|n| n.item.as_str()).collect();
    assert_eq!(items, ["audio track 0 (A1)", "audio track 1 (A2)", "audio track 2 (A3)", "audio track 7 (A4)", "audio track 30"]);
    let written = std::fs::read_to_string(&export.path).unwrap();
    assert!(written.contains("\"A4\"") && !written.contains("\"A5\""));
    assert_eq!(ws.project_replay(P).unwrap().head_revision, sparse.revision);
}
