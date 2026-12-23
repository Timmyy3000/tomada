//! Track roles and mute: a track is heard when it is not muted, a role
//! changes nothing that is rendered, and each is an edit like any other.
//! Solo is for listening in the app and is not stored: a new one is refused,
//! and one an older engine stored changes nothing and is reported.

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
    Op::SetTrack { stream: None, hidden: None, locked: None, track, role, muted, gain_db: None, solo }
}

#[test]
fn mute_leaves_a_track_out_and_a_role_changes_nothing() {
    let root = Root::new("sdk");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(48000)).unwrap();
    let mut ops = Vec::new();
    for track in 0..3u32 {
        let hash = ws.media_import(P, &format!("{track}.wav")).unwrap().hash;
        ops.push(Op::AddClip { id: Some(format!("tone-{track}")), media: hash, stream: Stream::Audio, track: Some(track), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None });
    }
    let picture = ws.media_import(P, "picture.mkv").unwrap().hash;
    ops.push(Op::AddClip { id: Some("picture".into()), media: picture, stream: Stream::Video, track: Some(0), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None });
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

    // Every combination of mute on three tracks.
    let mut state = [false; 3];
    for combination in 1..8u32 {
        let want: Vec<bool> = (0..3).map(|t| combination >> t & 1 == 1).collect();
        let ops: Vec<Op> = (0..3).filter(|t| state[*t] != want[*t]).map(|t| set(t as u32, None, Some(want[t]), None)).collect();
        head = ws.edit_apply(P, head, &ops, None, None).unwrap().revision;
        state.copy_from_slice(&want);
        let heard: Vec<bool> = state.iter().map(|muted| !muted).collect();
        let (made, pcm) = mix(&mut ws, MixOptions::default());
        assert!(same(&pcm, &sum(&heard)), "mute {state:?}");
        assert_eq!(made.silent_tracks, (0..3u32).filter(|t| !heard[*t as usize]).collect::<Vec<_>>(), "{state:?}");
        let listed = ws.timeline_inspect(P, None, None, None).unwrap().tracks;
        let expected: Vec<TrackState> = (0..3).map(|t| TrackState { track: t as u32, role: roles[t], muted: state[t], solo: false, heard: heard[t], gain_db: 0.0, duck: None, locked: false }).collect();
        assert_eq!(listed, expected);
    }
    // Ends with every track muted, so nothing is heard.
    assert!(mix(&mut ws, MixOptions::default()).1.iter().all(|v| *v == 0.0));

    // Naming a track narrows the mix and never un-mutes it; a render with picture is muted too.
    head = ws.edit_apply(P, head, &[set(0, None, Some(false), None), set(2, None, Some(false), None)], None, None).unwrap().revision;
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

    // Solo is for listening in the app: a new one is refused, and naming tracks does its work.
    let refused = ws.edit_apply(P, head, &[set(0, None, None, Some(true))], None, None).unwrap_err();
    assert!(refused.code == Code::InvalidOp && refused.message.contains("pass tracks to render_audio"), "{refused:?}");
    assert!(same(&mix(&mut ws, MixOptions { tracks: Some(vec![0]), ..MixOptions::default() }).1, &alone[0]));
    // A setting outlives the track's clips: a muted track with no clips is stored, and undone.
    let lone = ws.edit_apply(P, head, &[set(9, None, Some(true), None)], None, None).unwrap();
    let listed = ws.timeline_inspect(P, None, None, None).unwrap().tracks;
    assert_eq!(listed.last(), Some(&TrackState { track: 9, role: Role::Audio, muted: true, solo: false, heard: false, gain_db: 0.0, duck: None, locked: false }));
    // Undo restores what was there, role and all; setting a track back to nothing removes its entry.
    let undone = ws.edit_undo(P, lone.revision).unwrap();
    assert!(same(&mix(&mut ws, MixOptions::default()).1, &sum(&[true, false, true])));
    let cleared = ws.edit_apply(P, undone.revision, &(0..3).map(|t| set(t, Some(Role::Audio), Some(false), Some(false))).collect::<Vec<_>>(), None, None).unwrap();
    assert_eq!(cleared.state_hash, plain.state_hash, "a track with nothing set is not stored");
    assert_eq!(mix(&mut ws, MixOptions::default()).0.audio_sha256, everything.audio_sha256);
    let back = ws.edit_undo(P, cleared.revision).unwrap();
    assert_eq!(ws.timeline_inspect(P, None, None, None).unwrap().tracks[1], TrackState { track: 1, role: Role::Music, muted: true, solo: false, heard: false, gain_db: 0.0, duck: None, locked: false });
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

    // A muted track far up, with its one clip after everything else, and a role on a track with no clip.
    let tone = ws.media_import(P, "0.wav").unwrap().hash;
    let late = Op::AddClip { id: Some("late".into()), media: tone, stream: Stream::Audio, track: Some(7), start: Time::int(1), source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None };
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

/// The app's solo, as UX wrote the case: Interview soloed in the app, Effects
/// muted in the project. The preview names Interview with `tracks` and hears
/// it alone; the export hears Interview and Music, and Effects is silent.
/// Nothing in the project changes on the way, so the app's solo is still
/// where it was afterwards.
#[test]
fn a_solo_in_the_app_previews_alone_and_exports_every_unmuted_track() {
    let root = Root::new("app-solo");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(48000)).unwrap();
    let (interview, music, effects) = (0u32, 1u32, 2u32);
    let mut ops = Vec::new();
    for track in [interview, music, effects] {
        let hash = ws.media_import(P, &format!("{track}.wav")).unwrap().hash;
        ops.push(Op::AddClip { id: Some(format!("tone-{track}")), media: hash, stream: Stream::Audio, track: Some(track), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None });
    }
    let placed = ws.edit_apply(P, 0, &ops, None, None).unwrap();
    let alone = mix(&mut ws, MixOptions { tracks: Some(vec![interview]), ..MixOptions::default() }).1;
    let pair = mix(&mut ws, MixOptions { tracks: Some(vec![interview, music]), ..MixOptions::default() }).0;
    let roles = [set(interview, Some(Role::Dialogue), None, None), set(music, Some(Role::Music), None, None), set(effects, Some(Role::Effects), Some(true), None)];
    let setup = ws.edit_apply(P, placed.revision, &roles, None, None).unwrap();

    // Preview: the app passes tracks, Interview alone.
    let (preview, heard) = mix(&mut ws, MixOptions { tracks: Some(vec![interview]), ..MixOptions::default() });
    assert!(same(&heard, &alone) && preview.silent_tracks.is_empty());
    // Export: Interview and Music, Effects silent.
    let export = ws.render_range(P, "export.mkv", None, None, None, false, false).unwrap();
    assert_eq!(export.audio_sha256, pair.audio_sha256, "the export is Interview + Music");
    assert_eq!(export.silent_tracks, vec![effects]);
    // Neither call touched the project: no revision, the same state.
    let status = ws.project_status(P, None).unwrap();
    assert_eq!((status.head_revision, status.state_hash), (setup.revision, setup.state_hash));
}

/// Write a solo into revision `revision` of a project the way an engine
/// older than contract 0.17.0 stored one: the stored operation and the
/// state hash say track `track` is soloed.
fn store_old_solo(root: &Path, ws: &mut Workspace, revision: i64, track: u32) {
    let mut state = ws.project_status(P, Some(revision)).unwrap().state;
    let tl = state.timeline.as_mut().unwrap();
    let entry = tl.audio_tracks.iter_mut().find(|t| t.track == track).expect("the revision sets the track");
    (entry.muted, entry.solo) = (false, true);
    let ops = serde_json::to_string(&[set(track, Some(entry.role), Some(false), Some(true))]).unwrap();
    let db = rusqlite::Connection::open(root.join(P)).unwrap();
    db.execute("UPDATE revisions SET ops = ?1, state_hash = ?2 WHERE id = ?3", rusqlite::params![ops, tomada::state::state_hash(&state), revision]).unwrap();
    let _ = db.execute("DELETE FROM snapshots", []);
}

/// A project an older engine saved with a solo: the solo changes no mix,
/// render or export, every report names it, and it can be cleared.
#[test]
fn a_solo_an_older_engine_stored_changes_nothing() {
    let root = Root::new("old-solo");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(48000)).unwrap();
    let mut ops = Vec::new();
    for track in 0..2u32 {
        let hash = ws.media_import(P, &format!("{track}.wav")).unwrap().hash;
        ops.push(Op::AddClip { id: Some(format!("tone-{track}")), media: hash, stream: Stream::Audio, track: Some(track), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None });
    }
    let placed = ws.edit_apply(P, 0, &ops, None, None).unwrap();
    let (both, all) = mix(&mut ws, MixOptions::default());
    let marked = ws.edit_apply(P, placed.revision, &[set(1, None, Some(true), None)], None, None).unwrap();
    store_old_solo(&root.0, &mut ws, marked.revision, 1);

    // It replays, it is in the state, and both tracks are heard as if it were not there.
    assert_eq!(ws.project_replay(P).unwrap().head_revision, marked.revision);
    let seen = ws.timeline_inspect(P, None, None, None).unwrap();
    assert_eq!(seen.tracks[1], TrackState { track: 1, role: Role::Audio, muted: false, solo: true, heard: true, gain_db: 0.0, duck: None, locked: false });
    assert!(seen.warnings.iter().any(|w| w.contains("audio track 1 holds a solo")), "{:?}", seen.warnings);
    let (made, pcm) = mix(&mut ws, MixOptions::default());
    assert!(same(&pcm, &all) && made.silent_tracks.is_empty() && made.audio_sha256 == both.audio_sha256);
    let rendered = ws.render_range(P, "old.mkv", None, None, None, false, false).unwrap();
    assert!(rendered.silent_tracks.is_empty());
    let export = ws.timeline_export(P, "old.otio", None, false, false).unwrap();
    assert!(export.report.dropped.iter().any(|n| n.item.starts_with("audio track 1") && n.note.contains("a solo an older Tomada stored")), "{:?}", export.report.dropped);

    // Undo takes it away as it was stored; solo false clears it as a new edit.
    let undone = ws.edit_undo(P, marked.revision).unwrap();
    assert_eq!(undone.state_hash, placed.state_hash);
    let redone = ws.edit_redo(P, undone.revision).unwrap();
    assert!(ws.timeline_inspect(P, None, None, None).unwrap().tracks[1].solo, "redo makes the stored edit again");
    let cleared = ws.edit_apply(P, redone.revision, &[set(1, None, None, Some(false))], None, None).unwrap();
    assert_eq!(cleared.state_hash, placed.state_hash, "a cleared track has nothing set and is not stored");
    assert!(ws.timeline_inspect(P, None, None, None).unwrap().warnings.iter().all(|w| !w.contains("solo")));
    ws.project_replay(P).unwrap();
}

