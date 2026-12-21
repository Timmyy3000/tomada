//! An import reads a video's frame times from its packets when the codec
//! gives one frame per packet, instead of decoding every picture. This
//! checks that the two ways list the same frames, file by file, for every
//! codec the shortcut is used for, in the containers that carry them, with
//! B-frames, odd rates, variable frame times and an edit list that starts
//! mid-GOP; and that an import gives the same index either way. Needs ffmpeg.

use std::path::{Path, PathBuf};
use std::process::Command;

use tomada::media::{frame_times, packet_times};
use tomada::{Time, Workspace};

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-index-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Root(dir.canonicalize().unwrap())
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ffmpeg(args: &[&str], out: &Path) {
    let status = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).arg(out).status().expect("run ffmpeg");
    assert!(status.success(), "ffmpeg {args:?} {}", out.display());
}

fn source(rate: &str) -> String {
    format!("testsrc2=size=160x90:rate={rate}:duration=3")
}

#[test]
fn packets_list_the_frames_a_decode_lists() {
    let root = Root::new("codecs");
    let cases: &[(&str, &str, &[&str])] = &[
        ("h264-bframes.mp4", "30", &["-c:v", "libx264", "-preset", "medium", "-bf", "3", "-g", "24", "-pix_fmt", "yuv420p"]),
        ("h264-ntsc.mov", "30000/1001", &["-c:v", "libx264", "-preset", "ultrafast", "-bf", "2", "-pix_fmt", "yuv420p"]),
        ("h264.mkv", "25", &["-c:v", "libx264", "-preset", "fast", "-bf", "2", "-pix_fmt", "yuv420p"]),
        ("hevc.mp4", "24", &["-c:v", "libx265", "-preset", "ultrafast", "-x265-params", "log-level=none:bframes=4", "-pix_fmt", "yuv420p"]),
        ("hevc.mkv", "24000/1001", &["-c:v", "libx265", "-preset", "ultrafast", "-x265-params", "log-level=none", "-pix_fmt", "yuv420p"]),
        ("ffv1.mkv", "30", &["-c:v", "ffv1"]),
        ("prores.mov", "25", &["-c:v", "prores_ks", "-profile:v", "1"]),
        ("mjpeg.mov", "30", &["-c:v", "mjpeg", "-q:v", "5", "-pix_fmt", "yuvj420p"]),
        ("png.mov", "10", &["-c:v", "png"]),
        ("qtrle.mov", "10", &["-c:v", "qtrle"]),
        ("dnxhd.mov", "25", &["-vf", "scale=1280:720", "-c:v", "dnxhd", "-b:v", "90M", "-pix_fmt", "yuv422p"]),
    ];
    for (name, rate, args) in cases {
        let file = root.0.join(name);
        let mut all = vec!["-f", "lavfi", "-i"];
        let src = source(rate);
        all.push(&src);
        all.extend_from_slice(args);
        ffmpeg(&all, &file);
        let decoded = frame_times(&file).unwrap();
        assert!(decoded.len() >= 24, "{name}: {} frames", decoded.len());
        assert_eq!(packet_times(&file).unwrap().as_deref(), Some(&decoded[..]), "{name}");
    }

    // Variable frame times: every third frame held twice as long.
    let vfr = root.0.join("vfr.mp4");
    ffmpeg(&["-f", "lavfi", "-i", &source("30"), "-vf", "setpts='N/30/TB+floor(N/3)/30/TB'", "-fps_mode", "passthrough", "-c:v", "libx264", "-preset", "fast", "-bf", "2", "-pix_fmt", "yuv420p"], &vfr);
    // An edit list that starts between keyframes: the frames before it are in the file and not shown.
    let long = root.0.join("long.mp4");
    ffmpeg(&["-f", "lavfi", "-i", "testsrc2=size=160x90:rate=30:duration=6", "-c:v", "libx264", "-preset", "fast", "-bf", "3", "-g", "60", "-pix_fmt", "yuv420p"], &long);
    let cut = root.0.join("cut.mp4");
    let status = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-ss", "2.5", "-i"]).arg(&long).args(["-c", "copy", "-t", "2"]).arg(&cut).status().unwrap();
    assert!(status.success());
    for file in [&vfr, &cut] {
        let decoded = frame_times(file).unwrap();
        assert!(decoded.len() >= 24, "{}: {} frames", file.display(), decoded.len());
        assert_eq!(packet_times(file).unwrap().as_deref(), Some(&decoded[..]), "{}", file.display());
    }
}

/// The video stream's time base, as ffprobe gives it.
fn tb(file: &Path) -> Time {
    let out = Command::new("ffprobe").args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=time_base", "-of", "csv=p=0"]).arg(file).output().unwrap();
    Time::parse(String::from_utf8_lossy(&out.stdout).trim()).unwrap()
}

#[test]
fn an_import_gives_the_same_index_either_way() {
    let root = Root::new("import");
    ffmpeg(&["-f", "lavfi", "-i", &source("30000/1001"), "-f", "lavfi", "-i", "sine=frequency=300:sample_rate=44100:duration=3", "-c:v", "libx264", "-preset", "fast", "-bf", "3", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"], &root.0.join("clip.mp4"));
    // VP8 is not read from packets: its hidden frames are packets that show nothing.
    ffmpeg(&["-f", "lavfi", "-i", &source("30"), "-c:v", "libvpx", "-auto-alt-ref", "1", "-lag-in-frames", "16", "-b:v", "200k"], &root.0.join("vp8.webm"));
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline("a.toma", 320, 180, Time::int(30), None).unwrap();
    for name in ["clip.mp4", "vp8.webm"] {
        let info = ws.media_import("a.toma", name).unwrap();
        let decoded = frame_times(&root.0.join(name)).unwrap();
        let video = info.video.as_ref().unwrap();
        assert_eq!(video.frames, decoded.len() as u64, "{name}");
        assert_eq!(video.start, Time::int(decoded[0]).times(tb(&root.0.join(name))).unwrap(), "{name}");
    }
}
