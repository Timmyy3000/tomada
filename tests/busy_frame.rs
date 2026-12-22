//! A frame made of many clips: drawn on its own, with its source frames
//! decoded many at once or taken from memory, it is the frame a whole render draws.

use std::path::PathBuf;
use std::process::Command;

use tomada::{contract::*, Workspace};

const P: &str = "busy.toma";

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_frame_of_many_clips_is_the_frame_a_render_draws() {
    let dir = Dir(std::env::temp_dir().join(format!("tomada-busy-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    std::fs::create_dir_all(&dir.0).unwrap();
    // Sizes that share a width and sizes that do not, codecs that seek and one with a single keyframe, and an HD one that does not name its matrix.
    let kinds: [(&str, &str, &[&str]); 5] = [
        ("a.mp4", "160x90", &["-c:v", "libx264", "-g", "15", "-bf", "3", "-pix_fmt", "yuv420p"]),
        ("b.mkv", "160x120", &["-c:v", "ffv1", "-pix_fmt", "bgr0"]),
        ("c.mp4", "160x64", &["-c:v", "libx264", "-g", "600", "-pix_fmt", "yuv420p"]),
        ("d.mov", "96x96", &["-c:v", "mjpeg", "-q:v", "3"]),
        ("e.mp4", "1280x720", &["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"]),
    ];
    for (name, size, codec) in kinds {
        let made = Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", &format!("testsrc2=size={size}:rate=30:duration=3")]).args(codec).arg(dir.0.join(name)).status().unwrap();
        assert!(made.success(), "{name}");
    }
    let mut ws = Workspace::without_cache(&dir.0).unwrap();
    ws.project_create_timeline(P, 320, 180, Time::int(30), Some(48000)).unwrap();
    let media: Vec<String> = kinds.iter().map(|k| ws.media_import(P, k.0).unwrap().hash).collect();
    let mut ops = Vec::new();
    for i in 0..13usize {
        ops.push(Op::AddClip { id: Some(format!("c{i}")), media: media[i % 5].clone(), stream: Stream::Video, track: i as u32, start: Time::ZERO, source_in: Time::new(i as i64 % 4, 2).unwrap(), duration: Time::int(1), gains: vec![], resampler: None, framing: None });
        ops.push(Op::SetTransform { clip: format!("c{i}"), x: Some(i as f64 * 20.0 - 120.0), y: Some((i % 3) as f64 * 40.0 - 40.0), scale: Some(0.3), rotation: Some(i as f64 * 7.0), opacity: Some(0.9), framing: None });
    }
    // One picture through the brightness of another, as a cutout is.
    ops.push(Op::SetMask { clip: "c5".into(), mask: Some(serde_json::from_value(serde_json::json!({ "matte": media[2] })).unwrap()), keyframes: vec![] });
    ws.edit_apply(P, 0, &ops, None, None).unwrap();

    let whole = ws.render_range_clean(P, "whole.mkv", None, None, None, false, true).unwrap().frame_hashes.unwrap();
    let hash = |rgb: &[u8]| { use sha2::Digest; sha2::Sha256::digest(rgb).iter().map(|b| format!("{b:02x}")).collect::<String>() };
    assert_eq!(ws.source_frames_held(), (0, 0), "a render of a range keeps nothing in memory");
    for frame in [17, 0, 29, 17] {
        let before = ws.source_frames_held().1;
        for time in ["decoded", "from memory"] {
            let (_, rgb) = ws.render_frame_pixels(P, None, frame).unwrap();
            assert_eq!(hash(&rgb), whole[frame as usize], "frame {frame}, {time}");
        }
        assert!(ws.source_frames_held().1 > before || frame == 17 && before > 0);
    }
    assert_eq!(ws.kept_decoders(), 0, "none was left running");

    // An edit draws the new picture from the same source frames.
    let held = ws.source_frames_held();
    ws.edit_apply(P, 1, &[Op::SetTransform { clip: "c3".into(), x: Some(0.0), y: Some(0.0), scale: None, rotation: None, opacity: None, framing: None }], None, None).unwrap();
    let (_, moved) = ws.render_frame_pixels(P, None, 17).unwrap();
    assert_eq!(ws.source_frames_held(), held);
    let again = ws.render_range_clean(P, "again.mkv", None, None, None, false, true).unwrap().frame_hashes.unwrap();
    assert!(hash(&moved) == again[17] && again[17] != whole[17]);
}
