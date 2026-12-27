//! Seeking: a run of frames reached from a keyframe part-way into a file is
//! the same bytes as the run reached by decoding from the start, for every
//! kind of file tried here, and a kept decoder reads on to the same frames.

use std::path::{Path, PathBuf};
use std::process::Command;

use tomada::media::{self, FrameReader};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("tomada-seek-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir.canonicalize().unwrap())
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Six seconds of moving test picture, 160 x 90, so that no two frames are alike.
fn make(file: &Path, rate: &str, input: &[&str], codec: &[&str]) {
    let status = Command::new("ffmpeg")
        .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", &format!("testsrc2=size=160x90:rate={rate}:duration=6")])
        .args(input)
        .args(codec)
        .arg(file)
        .status()
        .expect("run ffmpeg");
    assert!(status.success(), "ffmpeg failed writing {}", file.display());
}

fn run(file: &Path, first: i64, last: i64, seek: Option<&media::Seek>) -> Vec<Vec<u8>> {
    let mut reader = FrameReader::open(file, 160, 90, first, last, seek, None, None).unwrap();
    (first..=last).map(|f| reader.frame(f).unwrap().to_vec()).collect()
}

/// Every kind of file: (name, frame rate, input options, codec options).
const FILES: [(&str, &str, &[&str], &[&str]); 8] = [
    // B-frames and a keyframe every second.
    ("closed.mp4", "30", &[], &["-c:v", "libx264", "-g", "30", "-bf", "3", "-pix_fmt", "yuv420p"]),
    // Open groups: frames shown before a keyframe that are decoded after it.
    ("open.mkv", "30", &[], &["-c:v", "libx264", "-g", "30", "-bf", "3", "-x264-params", "open-gop=1", "-pix_fmt", "yuv420p"]),
    // One keyframe for the whole file: every seek goes back to the start.
    ("one-key.mp4", "30", &[], &["-c:v", "libx264", "-g", "600", "-keyint_min", "600", "-sc_threshold", "0", "-pix_fmt", "yuv420p"]),
    ("hevc.mp4", "30", &[], &["-c:v", "libx265", "-x265-params", "keyint=30:log-level=error", "-pix_fmt", "yuv420p"]),
    ("vp9.webm", "30", &[], &["-c:v", "libvpx-vp9", "-g", "30", "-b:v", "200k", "-deadline", "realtime", "-cpu-used", "8"]),
    // Timestamps that do not start at zero.
    ("late.mkv", "30000/1001", &[], &["-c:v", "libx264", "-g", "24", "-bf", "2", "-pix_fmt", "yuv420p", "-output_ts_offset", "37.5"]),
    // Every frame a keyframe.
    ("intra.mov", "25", &[], &["-c:v", "mjpeg", "-q:v", "3"]),
    // A variable frame rate: frames dropped by a pattern, timestamps kept.
    ("vfr.mkv", "30", &[], &["-vf", "select='not(eq(mod(n\\,7)\\,3))'", "-fps_mode", "vfr", "-c:v", "libx264", "-g", "20", "-bf", "2", "-pix_fmt", "yuv420p"]),
];

#[test]
fn a_sought_run_is_the_run_decoded_from_the_start() {
    let dir = Dir::new("same");
    for (name, rate, input, codec) in FILES {
        let file = dir.0.join(name);
        make(&file, rate, input, codec);
        let (info, index) = media::probe(&file, "hash", name, name, 0).unwrap();
        let frames = info.video.unwrap().frames as i64;
        assert!(frames > 100, "{name} has {frames} frames");
        // The whole file, counted from the start: what every frame must be.
        let whole = run(&file, 0, frames - 1, None);
        assert!(whole.windows(2).all(|w| w[0] != w[1]), "{name}: no two frames in a row are alike, so a frame out of place shows");
        let runs = [(1, 1), (7, 9), (29, 31), (30, 30), (59, 64), (frames / 2, frames / 2 + 12), (frames - 3, frames - 1), (frames - 1, frames - 1)];
        for (first, last) in runs {
            let seek = index.seek(first, last);
            assert!(seek.is_some(), "{name}: frames {first}..={last} are reached by a seek");
            let got = run(&file, first, last, seek.as_ref());
            for (i, frame) in got.iter().enumerate() {
                assert!(*frame == whole[first as usize + i], "{name}: frame {} reached by a seek to {first} is not the frame decoded from the start", first as usize + i);
            }
        }
        assert!(index.seek(0, 5).is_none(), "a run from the first frame is counted, not sought");
    }
}

#[test]
fn a_seek_that_does_not_arrive_starts_from_the_beginning() {
    let dir = Dir::new("missed");
    let file = dir.0.join("closed.mp4");
    make(&file, "30", &[], &["-c:v", "libx264", "-g", "30", "-bf", "3", "-pix_fmt", "yuv420p"]);
    let (_, mut index) = media::probe(&file, "hash", "closed.mp4", "closed.mp4", 0).unwrap();
    let want = run(&file, 40, 44, None);
    // An index whose timestamps are not the file's: no frame ever has the one asked for.
    for pts in &mut index.pts {
        *pts += 1;
    }
    let seek = index.seek(40, 44).unwrap();
    assert!(run(&file, 40, 44, Some(&seek)) == want, "the reader falls back to counting frames from the start");
}

/// A live preview's decoder gives the same frames, also when its seek missed. It never
/// reads a file from its start instead, which can take long.
#[test]
fn a_live_decoder_gives_the_same_frames() {
    let dir = Dir::new("live");
    let file = dir.0.join("closed.mp4");
    make(&file, "30", &[], &["-c:v", "libx264", "-g", "30", "-bf", "3", "-pix_fmt", "yuv420p"]);
    let (_, mut index) = media::probe(&file, "hash", "closed.mp4", "closed.mp4", 0).unwrap();
    let whole = run(&file, 0, 60, None);
    let open = |index: &media::Index, first: i64| FrameReader::open_live(&file, 160, 90, first, 170, index.seek(first, 170), None, "hash", 8, None, None).unwrap();
    for first in [0, 1, 40] {
        let mut reader = open(&index, first);
        assert!(reader.reaches(first) && reader.unfinished());
        for frame in [first, first + 1, first + 9] {
            assert!(reader.frame(frame).unwrap() == whole[frame as usize], "frame {frame} from {first}");
        }
    }
    // Let go of before it was started.
    drop(open(&index, 40));
    for pts in &mut index.pts {
        *pts += 1;
    }
    assert!(open(&index, 40).frame(40).is_err(), "no frame has this time");
}

#[test]
fn a_kept_decoder_reads_on() {
    let dir = Dir::new("warm");
    let file = dir.0.join("closed.mp4");
    make(&file, "30", &[], &["-c:v", "libx264", "-g", "30", "-bf", "3", "-pix_fmt", "yuv420p"]);
    let (_, index) = media::probe(&file, "hash", "closed.mp4", "closed.mp4", 0).unwrap();
    let whole = run(&file, 0, 179, None);
    let mut reader = FrameReader::open(&file, 160, 90, 50, 170, index.seek(50, 170).as_ref(), None, None).unwrap();
    assert!(reader.frame(50).unwrap() == whole[50]);
    assert!(reader.serves(51, 51) && reader.serves(50, 50) && reader.serves(50 + media::WARM_REACH, 170));
    assert!(!reader.serves(49, 49), "it cannot go back");
    assert!(!reader.serves(50 + media::WARM_REACH + 1, 170), "far ahead, a new seek is quicker");
    assert!(!reader.serves(60, 171), "it was not opened for frames past its last");
    // Skipping ahead reads the frames between and lands on the right one.
    assert!(reader.frame(57).unwrap() == whole[57]);
    assert!(reader.frame(58).unwrap() == whole[58]);
    assert!(reader.unfinished());
    assert!(reader.frame(170).unwrap() == whole[170]);
    assert!(!reader.unfinished());
}

#[test]
fn previews_in_any_order_are_the_frames_a_new_engine_draws() {
    use tomada::{Op, Stream, Time, Workspace};
    let dir = Dir::new("previews");
    make(&dir.0.join("shot.mp4"), "30", &[], &["-c:v", "libx264", "-g", "30", "-bf", "3", "-pix_fmt", "yuv420p"]);
    const P: &str = "seek.toma";
    let mut ws = Workspace::without_cache(&dir.0).unwrap();
    // A canvas of another size, so every frame is drawn and none is passed through.
    ws.project_create_timeline(P, 96, 54, Time::int(30), None).unwrap();
    let hash = ws.media_import(P, "shot.mp4").unwrap().hash;
    ws.edit_apply(P, 0, &[Op::AddClip { id: None, media: hash, stream: Stream::Video, track: Some(0), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(6), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None }], None, None).unwrap();
    // Forward by one, a skip ahead, back, far ahead, the same again: one engine keeps its decoders throughout.
    let order = [100i64, 101, 102, 110, 60, 61, 170, 170, 0, 1, 179];
    let kept: Vec<String> = order.iter().map(|f| ws.render_frame_png(P, "kept.png", None, *f, true).unwrap().pixels_sha256).collect();
    for (frame, got) in order.iter().zip(&kept) {
        let mut fresh = Workspace::without_cache(&dir.0).unwrap();
        assert_eq!(*got, fresh.render_frame_png(P, "fresh.png", None, *frame, true).unwrap().pixels_sha256, "frame {frame}");
    }
    assert_ne!(kept[0], kept[1]);

    // A decoder waits for the frame after a preview, and is let go when none is asked for,
    // so the engine does not sit on an open source file. How long the previews above took
    // decides which of their decoders still wait, so start from none.
    let let_go = |ws: &Workspace, within: u64| {
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(within);
        while ws.kept_decoders() > 0 {
            assert!(std::time::Instant::now() < limit, "an idle decoder is still kept after {within} s");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    };
    let_go(&ws, 20);
    // A machine that stalls for a second right after a preview finds its decoder gone already: try again.
    // Each time a frame not drawn before: one that was comes from memory and needs no decoder.
    let waits = (120..125).any(|frame| {
        ws.render_frame_png(P, "kept.png", None, frame, true).unwrap();
        let kept = ws.kept_decoders();
        assert!(kept <= 1, "one preview keeps one decoder, not {kept}");
        kept == 1
    });
    assert!(waits, "a decoder waits after a preview");
    // It goes after about a second; the rest is room for a slow machine.
    let_go(&ws, 5);
    assert_eq!(ws.render_frame_png(P, "kept.png", None, 100, true).unwrap().pixels_sha256, kept[0]);
    assert_eq!(ws.render_frame_png(P, "kept.png", None, 101, true).unwrap().pixels_sha256, kept[1]);
}

#[test]
fn a_preview_of_a_source_frame_shown_as_it_is_comes_back_from_the_cache() {
    use tomada::{CacheConfig, Op, Stream, Time, Workspace};
    let dir = Dir::new("kept");
    // 29.97 frames a second on a 30 fps timeline, on a canvas of the file's own size:
    // nothing is drawn, the frame is the source frame.
    make(&dir.0.join("ntsc.mp4"), "30000/1001", &[], &["-c:v", "libx264", "-g", "30", "-bf", "3", "-pix_fmt", "yuv420p"]);
    const P: &str = "kept.toma";
    let cache = CacheConfig { dir: Some(dir.0.join("cache")), ..CacheConfig::default() };
    let mut ws = Workspace::with_cache(&dir.0, cache.clone()).unwrap();
    ws.project_create_timeline(P, 160, 90, Time::int(30), None).unwrap();
    let hash = ws.media_import(P, "ntsc.mp4").unwrap().hash;
    ws.edit_apply(P, 0, &[Op::AddClip { id: None, media: hash, stream: Stream::Video, track: Some(0), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(5), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None }], None, None).unwrap();
    let mut bare = Workspace::without_cache(&dir.0).unwrap();
    for frame in [0i64, 77, 149] {
        let first = ws.render_frame_png(P, "a.png", None, frame, true).unwrap();
        let reuse = first.reuse.clone().unwrap();
        assert_eq!((reuse.reused, reuse.rendered, reuse.direct), (0, 0, 1), "frame {frame} is the source frame, passed through");
        let again = ws.render_frame_png(P, "a.png", None, frame, true).unwrap();
        assert_eq!(again.reuse.unwrap().reused, 1, "frame {frame} again comes from the cache");
        assert_eq!(again.pixels_sha256, first.pixels_sha256);
        // A new engine with the same cache finds it; one without a cache draws the same pixels.
        let other = Workspace::with_cache(&dir.0, cache.clone()).unwrap().render_frame_png(P, "b.png", None, frame, true).unwrap();
        assert_eq!((other.reuse.unwrap().reused, other.pixels_sha256), (1, first.pixels_sha256.clone()));
        assert_eq!(bare.render_frame_png(P, "c.png", None, frame, true).unwrap().pixels_sha256, first.pixels_sha256);
    }
    // In a range, source frames are passed through and not kept.
    let range = ws.render_range(P, "r.mp4", None, Some(Time::ZERO), Some(Time::int(1)), true, false);
    assert!(range.is_ok(), "{:?}", range.err().map(|e| e.message));
}
