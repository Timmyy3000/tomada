//! move_track reorders the tracks of one kind as a list: clips and audio
//! track settings go with their track, video stacking follows, and one undo
//! puts everything back. Needs ffmpeg.

use std::path::PathBuf;
use std::process::Command;

use tomada::{Code, Op, Role, Stream, Time, Workspace};

const P: &str = "tracks.toma";

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-tracks-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ffmpeg = |args: &[&str], out: &str| assert!(Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).arg(dir.join(out)).status().unwrap().success());
        ffmpeg(&["-f", "lavfi", "-i", "color=c=red:d=2:s=64x36:r=30", "-pix_fmt", "yuv420p", "-c:v", "libx264"], "red.mp4");
        ffmpeg(&["-f", "lavfi", "-i", "color=c=blue:d=2:s=64x36:r=30", "-pix_fmt", "yuv420p", "-c:v", "libx264"], "blue.mp4");
        ffmpeg(&["-f", "lavfi", "-i", "sine=f=440:r=48000:d=2", "-ac", "2", "-c:a", "pcm_s16le"], "tone.wav");
        Root(dir.canonicalize().unwrap())
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn add(id: &str, media: &str, stream: Stream, track: u32) -> Op {
    Op::AddClip { id: Some(id.into()), media: media.into(), stream, track: Some(track), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None }
}

fn tracks(ws: &mut Workspace, stream: Stream) -> Vec<(String, u32)> {
    let tl = ws.project_status(P, None).unwrap().state.timeline.unwrap();
    tl.clips.iter().filter(|c| c.stream == stream).map(|c| (c.id.clone(), c.track)).collect()
}

#[test]
fn moving_a_video_track_changes_what_is_on_top_and_undoes_exactly() {
    let root = Root::new("video");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    let (red, blue) = (ws.media_import(P, "red.mp4").unwrap().hash, ws.media_import(P, "blue.mp4").unwrap().hash);
    let made = ws.edit_apply(P, 0, &[add("r", &red, Stream::Video, 0), add("b", &blue, Stream::Video, 1)], None, None).unwrap();
    let blue_on_top = ws.render_frame_pixels(P, None, 5).unwrap().1;
    assert!(blue_on_top[2] > 150 && blue_on_top[0] < 100, "track 1 is drawn over track 0");

    let moved = ws.edit_apply(P, made.revision, &[Op::MoveTrack { stream: Stream::Video, from: 1, to: 0 }], None, None).unwrap();
    assert_eq!(tracks(&mut ws, Stream::Video), [("b".to_string(), 0), ("r".to_string(), 1)]);
    let red_on_top = ws.render_frame_pixels(P, None, 5).unwrap().1;
    assert!(red_on_top[0] > 150 && red_on_top[2] < 100, "now red is on top");
    let diff = ws.timeline_diff(P, made.revision, moved.revision).unwrap();
    assert_eq!(diff.clips.changed.len(), 2, "both clips changed track");

    let undone = ws.edit_undo(P, moved.revision).unwrap();
    assert_eq!(undone.state_hash, made.state_hash);
    assert_eq!(ws.edit_redo(P, undone.revision).unwrap().state_hash, moved.state_hash);
    assert_eq!(ws.project_replay(P).unwrap().state_hash, moved.state_hash);
}

#[test]
fn an_audio_track_takes_its_clips_and_settings_and_the_others_make_room() {
    let root = Root::new("audio");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    let tone = ws.media_import(P, "tone.wav").unwrap().hash;
    let made = ws
        .edit_apply(
            P,
            0,
            &[
                add("a0", &tone, Stream::Audio, 0),
                add("a1", &tone, Stream::Audio, 1),
                add("a3", &tone, Stream::Audio, 3),
                Op::SetTrack { stream: None, hidden: None, locked: None, track: 3, role: Some(Role::Music), muted: Some(true), gain_db: Some(-6.0), solo: None },
                Op::SetTrack { stream: None, hidden: None, locked: None, track: 1, role: Some(Role::Voiceover), muted: None, gain_db: None, solo: None },
            ],
            None,
            None,
        )
        .unwrap();
    let moved = ws.edit_apply(P, made.revision, &[Op::MoveTrack { stream: Stream::Audio, from: 3, to: 0 }], None, None).unwrap();
    assert_eq!(tracks(&mut ws, Stream::Audio), [("a3".to_string(), 0), ("a0".to_string(), 1), ("a1".to_string(), 2)]);
    let settings = ws.project_status(P, None).unwrap().state.timeline.unwrap().audio_tracks;
    assert_eq!(settings.iter().map(|t| (t.track, t.role, t.muted, t.gain_db)).collect::<Vec<_>>(), [(0, Role::Music, true, -6.0), (2, Role::Voiceover, false, 0.0)]);
    let diff = ws.timeline_diff(P, made.revision, moved.revision).unwrap();
    assert_eq!((diff.clips.changed.len(), diff.audio_tracks.changed.len(), diff.audio_tracks.removed.clone()), (3, 2, vec![1, 3]));

    // Down again, past an empty track: the list order, not the numbers between, decides.
    let back = ws.edit_apply(P, moved.revision, &[Op::MoveTrack { stream: Stream::Audio, from: 0, to: 3 }], None, None).unwrap();
    assert_eq!(tracks(&mut ws, Stream::Audio), [("a0".to_string(), 0), ("a1".to_string(), 1), ("a3".to_string(), 3)]);
    assert_eq!(back.state_hash, made.state_hash, "and the same state as before both moves");
    assert_eq!(ws.edit_undo(P, back.revision).unwrap().state_hash, moved.state_hash);

    let head = ws.project_status(P, None).unwrap().head_revision;
    for (op, why) in [
        (Op::MoveTrack { stream: Stream::Audio, from: 1, to: 1 }, "changes nothing"),
        (Op::MoveTrack { stream: Stream::Audio, from: 9, to: 0 }, "has no clips"),
        (Op::MoveTrack { stream: Stream::Video, from: 0, to: 1 }, "has no clips"),
        (Op::MoveTrack { stream: Stream::Audio, from: 0, to: 64 }, "0 to 63"),
    ] {
        let e = ws.edit_apply(P, head, &[op], None, None).unwrap_err();
        assert!(e.code == Code::InvalidOp && e.message.contains(why), "{why}: {}", e.message);
    }
}
