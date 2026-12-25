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
        ops.push(Op::AddClip { id: Some(format!("c{i}")), media: media[i % 5].clone(), stream: Stream::Video, track: Some(i as u32), start: Time::ZERO, source_in: Time::new(i as i64 % 4, 2).unwrap(), duration: Time::int(1), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None });
        ops.push(Op::SetTransform { clip: format!("c{i}"), x: Some(i as f64 * 20.0 - 120.0), y: Some((i % 3) as f64 * 40.0 - 40.0), scale: Some(0.3), rotation: Some(i as f64 * 7.0), opacity: Some(0.9), framing: None, zoom: None });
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
    ws.edit_apply(P, 1, &[Op::SetTransform { clip: "c3".into(), x: Some(0.0), y: Some(0.0), scale: None, rotation: None, opacity: None, framing: None, zoom: None }], None, None).unwrap();
    let (_, moved) = ws.render_frame_pixels(P, None, 17).unwrap();
    assert_eq!(ws.source_frames_held(), held);
    let again = ws.render_range_clean(P, "again.mkv", None, None, None, false, true).unwrap().frame_hashes.unwrap();
    assert!(hash(&moved) == again[17] && again[17] != whole[17]);
}

fn dir(name: &str) -> Dir {
    let dir = Dir(std::env::temp_dir().join(format!("tomada-busy-{name}-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    std::fs::create_dir_all(&dir.0).unwrap();
    dir
}

fn shot(file: &std::path::Path, source: &str) {
    let made = Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", source, "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"]).arg(file).status().unwrap();
    assert!(made.success(), "{source}");
}

/// `n` small pictures of one shot side by side, on tracks from 0.
fn inset(media: &str, n: u32) -> Vec<Op> {
    let place = |i: u32| {
        let clip = format!("c{i}");
        [
            Op::AddClip { id: Some(clip.clone()), media: media.into(), stream: Stream::Video, track: Some(i), start: Time::ZERO, source_in: Time::new(i as i64, 10).unwrap(), duration: Time::int(1), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None },
            Op::SetTransform { clip, x: Some(i as f64 * 30.0 - 90.0), y: Some(0.0), scale: Some(0.4), rotation: None, opacity: None, framing: None, zoom: None },
        ]
    };
    (0..n).flat_map(place).collect()
}

/// A clean frame, and a verification of one frame, know nothing of the source
/// frames held in memory: were those wrong, both would tell.
#[test]
fn a_clean_frame_and_a_verification_do_not_trust_the_memory() {
    let dir = dir("clean");
    shot(&dir.0.join("a.mp4"), "testsrc2=size=160x90:rate=30:duration=3");
    let one = |ws: &mut Workspace| ws.render_verify(P, None, Some(Time::new(7, 30).unwrap()), Some(Time::new(8, 30).unwrap())).unwrap();
    // Few clips and many: read one by one, and all at once.
    for clips in [2, 7] {
        let mut ws = Workspace::without_cache(&dir.0).unwrap();
        let _ = std::fs::remove_file(dir.0.join(P));
        ws.project_create_timeline(P, 320, 180, Time::int(30), Some(48000)).unwrap();
        let media = ws.media_import(P, "a.mp4").unwrap().hash;
        ws.edit_apply(P, 0, &inset(&media, clips), None, None).unwrap();
        let (_, good) = ws.render_frame_pixels_clean(P, None, 7).unwrap();
        assert_eq!(ws.source_frames_held(), (0, 0), "a clean frame leaves nothing in memory");
        assert!(ws.render_frame_pixels(P, None, 7).unwrap().1 == good);
        assert_eq!(ws.source_frames_held().1, clips as usize);

        ws.spoil_source_frames();
        assert!(ws.render_frame_pixels(P, None, 7).unwrap().1 != good, "a preview draws what is held");
        assert!(ws.render_frame_pixels_clean(P, None, 7).unwrap().1 == good);
        let found = one(&mut ws);
        assert!(!found.identical && found.mismatched_frames == vec![[7, 8]], "{found:?}");
        assert_eq!(ws.source_frames_held(), (0, 0), "nothing is trusted after a mismatch");
        assert!(one(&mut ws).identical);

        ws.spoil_source_frames();
        ws.cache_clear();
        assert_eq!(ws.source_frames_held(), (0, 0));
        assert!(ws.render_frame_pixels(P, None, 7).unwrap().1 == good);

        // A file found changed takes the frames with it.
        let was = std::fs::read(dir.0.join("a.mp4")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1500)); // its last decoder lets go of it
        std::fs::write(dir.0.join("a.mp4"), [&was[..], b"!"].concat()).unwrap();
        ws.media_verify(P, None).unwrap();
        assert_eq!(ws.source_frames_held(), (0, 0));
        std::fs::write(dir.0.join("a.mp4"), was).unwrap();
    }
}

/// A cache entry that was there when a render was planned and cannot be read
/// is drawn again as it was, also in a project that does not hold what its
/// files say of their colours.
#[test]
fn a_damaged_entry_is_drawn_again_in_its_own_colours() {
    let dir = dir("damaged");
    shot(&dir.0.join("hd.mp4"), "smptebars=size=1280x720:rate=30:duration=3");
    let mut ws = Workspace::new(&dir.0).unwrap();
    ws.project_create_timeline(P, 320, 180, Time::int(30), Some(48000)).unwrap();
    let media = ws.media_import(P, "hd.mp4").unwrap().hash;
    let forget = || rusqlite::Connection::open(dir.0.join(P)).unwrap().execute("UPDATE media SET video_index = json_remove(video_index, '$.matrix')", []).unwrap();
    for (revision, clips) in [(0, 2), (1, 7)] {
        let ops: Vec<Op> = (revision > 0).then(|| [Op::RemoveClip { id: "c0".into(), alone: false }, Op::RemoveClip { id: "c1".into(), alone: false }]).into_iter().flatten().chain(inset(&media, clips)).collect();
        ws.edit_apply(P, revision, &ops, None, None).unwrap();
        let (_, good) = ws.render_frame_pixels(P, None, 7).unwrap();
        // The entry's pixels no longer match its hash.
        let mut damaged = 0;
        for shard in std::fs::read_dir(dir.0.join(".tomada-cache")).unwrap().flatten().filter(|s| s.path().is_dir()) {
            for entry in std::fs::read_dir(shard.path()).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "frame")) {
                let mut bytes = std::fs::read(entry.path()).unwrap();
                bytes[50] ^= 1;
                std::fs::write(entry.path(), bytes).unwrap();
                damaged += 1;
            }
        }
        assert!(damaged > 0);
        assert_eq!(forget(), 1);
        // A new process, which has asked nobody either.
        let mut fresh = Workspace::new(&dir.0).unwrap();
        for time in ["drawn again", "from the cache"] {
            assert!(fresh.render_frame_pixels(P, None, 7).unwrap().1 == good, "{clips} clips, {time}");
        }
    }
}

/// Another file at the path of one whose decoder still waits. Windows does
/// not let an open file be replaced.
#[test]
#[cfg(unix)]
fn a_waiting_decoder_never_reads_for_the_file_that_took_its_place() {
    let dir = dir("replaced");
    shot(&dir.0.join("a.mp4"), "testsrc2=size=160x90:rate=30:duration=3");
    shot(&dir.0.join("next.mp4"), "smptebars=size=160x90:rate=30:duration=3");
    let mut ws = Workspace::without_cache(&dir.0).unwrap();
    ws.project_create_timeline(P, 320, 180, Time::int(30), Some(48000)).unwrap();
    let first = ws.media_import(P, "a.mp4").unwrap().hash;
    std::fs::copy(dir.0.join("next.mp4"), dir.0.join("spare.mp4")).unwrap();
    // The other media is known beforehand, so that all of this fits into the second a decoder waits.
    let second = ws.media_import(P, "next.mp4").unwrap().hash;
    ws.edit_apply(P, 0, &inset(&first, 1), None, None).unwrap();
    ws.edit_apply(P, 1, &[Op::RemoveClip { id: "c0".into(), alone: false }], None, None).unwrap();
    ws.edit_apply(P, 2, &inset(&second, 1), None, None).unwrap();
    let (_, good) = Workspace::without_cache(&dir.0).unwrap().render_frame_pixels(P, None, 9).unwrap();
    let mut waited = false;
    for _ in 0..5 {
        ws.cache_clear();
        ws.render_frame_pixels(P, Some(1), 8).unwrap();
        waited |= ws.kept_decoders() > 0;
        std::fs::rename(dir.0.join("a.mp4"), dir.0.join("was.mp4")).unwrap();
        std::fs::rename(dir.0.join("next.mp4"), dir.0.join("a.mp4")).unwrap();
        ws.media_import(P, "a.mp4").unwrap();
        assert!(ws.render_frame_pixels(P, None, 9).unwrap().1 == good);
        std::fs::rename(dir.0.join("a.mp4"), dir.0.join("next.mp4")).unwrap();
        std::fs::rename(dir.0.join("was.mp4"), dir.0.join("a.mp4")).unwrap();
        ws.media_import(P, "next.mp4").unwrap();
        ws.media_import(P, "a.mp4").unwrap();
    }
    assert!(waited);
}
