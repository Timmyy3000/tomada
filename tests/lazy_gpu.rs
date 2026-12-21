//! A preview that is a source frame as it is starts no GPU and names no
//! adapter, now or from the frame cache in a new process; a new process finds
//! cached frames without asking the decoder who it is; the same frame asked
//! for again is written from the last PNG. Needs ffmpeg.

use std::path::PathBuf;
use std::process::Command;

use tomada::{Op, Stream, Time, Workspace};

const P: &str = "lazy.toma";

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-lazy-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=d=2:s=64x36:r=30", "-pix_fmt", "yuv420p", "-c:v", "libx264"])
            .arg(dir.join("pic.mp4"))
            .status()
            .unwrap();
        assert!(status.success());
        Root(dir.canonicalize().unwrap())
    }

    fn cached(&self) -> Workspace {
        Workspace::with_cache(&self.0, tomada::CacheConfig { dir: Some(self.0.join("cache")), ..Default::default() }).unwrap()
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_source_frame_preview_starts_no_gpu_and_a_repeat_is_written_from_memory() {
    let root = Root::new("direct");
    let mut ws = root.cached();
    ws.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    let pic = ws.media_import(P, "pic.mp4").unwrap().hash;
    let clip = Op::AddClip { id: Some("v".into()), media: pic, stream: Stream::Video, track: 0, start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(2), gains: vec![], resampler: None, framing: None };
    let made = ws.edit_apply(P, 0, &[clip], None, None).unwrap();

    let first = ws.render_frame_png(P, "a.png", None, 10, true).unwrap();
    assert_eq!((first.reuse.as_ref().unwrap().direct, first.adapter.is_none()), (1, true), "the source frame as it is, drawn by no adapter");
    assert!(!ws.gpu_started(), "a source frame needs no GPU, also to be kept in the cache");

    // Again: the same bytes, written from the last PNG, and the file is written again.
    std::fs::remove_file(&first.path).unwrap();
    let again = ws.render_frame_png(P, "a.png", None, 10, true).unwrap();
    assert_eq!((&again.pixels_sha256, &again.file_sha256), (&first.pixels_sha256, &first.file_sha256));
    assert_eq!(ws.output_counters().0, 1, "written from the memo");
    assert!(again.path.ends_with("a.png") && std::path::Path::new(&again.path).exists());
    assert!(!ws.gpu_started());
    // A clean render is drawn from the project alone, past the memo and the cache.
    ws.render_frame_png_clean(P, "a.png", None, 10, true).unwrap();
    assert_eq!(ws.output_counters().0, 1, "clean skips the memo");

    // A new process finds it in the cache without the GPU or asking the decoder who it is.
    drop(ws);
    let mut fresh = root.cached();
    let hit = fresh.render_frame_png(P, "b.png", None, 10, true).unwrap();
    assert_eq!((hit.reuse.as_ref().unwrap().reused, hit.adapter.is_none(), &hit.pixels_sha256), (1, true, &first.pixels_sha256));
    assert!(!fresh.gpu_started());
    assert_eq!(fresh.output_counters().1, 0, "the decoder noted by the last process names the keys");

    // A picture the compositor draws names its adapter, and keeps doing so from the cache.
    let moved = fresh.edit_apply(P, made.revision, &[Op::SetTransform { clip: "v".into(), x: Some(8.0), y: None, scale: Some(0.5), rotation: None, opacity: None, framing: None }], None, None).unwrap();
    let drawn = fresh.render_frame_png(P, "c.png", Some(moved.revision), 10, true).unwrap();
    assert!(drawn.adapter.is_some() && fresh.gpu_started());
    drop(fresh);
    let mut third = root.cached();
    let cached = third.render_frame_png(P, "d.png", Some(moved.revision), 10, true).unwrap();
    assert_eq!((cached.reuse.as_ref().unwrap().reused, &cached.adapter, &cached.pixels_sha256), (1, &drawn.adapter, &drawn.pixels_sha256));
    assert!(!third.gpu_started(), "a cached composited frame is found by the adapter noted beside the cache, without starting a GPU");

    // Cleared: the frame is drawn again and kept again, not answered from memory.
    third.cache_clear();
    let redrawn = third.render_frame_png(P, "e.png", Some(moved.revision), 10, true).unwrap();
    assert_eq!((redrawn.reuse.as_ref().unwrap().reused, &redrawn.pixels_sha256), (0, &drawn.pixels_sha256));
    assert_eq!(third.cache_status().entries, 1);
}

/// A note that names another adapter than the one that draws: frames found
/// under it are the noted adapter's; the first frame to draw starts the GPU,
/// finds the note wrong, makes the keys again with the real adapter and
/// corrects the note.
#[test]
fn a_wrong_adapter_note_is_corrected_before_anything_is_drawn_under_it() {
    let root = Root::new("note");
    let mut ws = root.cached();
    ws.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    let pic = ws.media_import(P, "pic.mp4").unwrap().hash;
    let clip = Op::AddClip { id: Some("v".into()), media: pic, stream: Stream::Video, track: 0, start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(2), gains: vec![], resampler: None, framing: None };
    let made = ws.edit_apply(P, 0, &[clip], None, None).unwrap();
    let moved = ws.edit_apply(P, made.revision, &[Op::SetTransform { clip: "v".into(), x: Some(8.0), y: None, scale: Some(0.5), rotation: None, opacity: None, framing: None }], None, None).unwrap();
    let drawn = ws.render_frame_png(P, "a.png", Some(moved.revision), 10, true).unwrap();
    let real = drawn.adapter.clone().unwrap();
    drop(ws);

    let note = root.0.join("cache").join("adapter.id");
    let written = std::fs::read_to_string(&note).unwrap();
    assert!(written.contains(&real.name), "the adapter that drew is noted: {written}");
    std::fs::write(&note, written.replace(&real.name, "Some Other GPU")).unwrap();

    // Under the wrong note the cached frame is not found, so it must be drawn: the GPU starts,
    // the note is found wrong, and the keys made again find the frame the real adapter drew.
    let mut fresh = root.cached();
    let again = fresh.render_frame_png(P, "b.png", Some(moved.revision), 10, true).unwrap();
    assert_eq!((again.reuse.as_ref().unwrap().reused, &again.pixels_sha256, again.adapter.as_ref()), (1, &drawn.pixels_sha256, Some(&real)));
    assert!(fresh.gpu_started());
    assert!(std::fs::read_to_string(&note).unwrap().contains(&real.name), "the note is corrected");
}
