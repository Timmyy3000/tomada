//! Generate the synthetic M1 fixtures with FFmpeg. Nothing is downloaded and
//! no media is checked in; the same commands give the same pictures and sound.
//! `cargo run --example make_media -- <directory>`
//!
//! - `founder.mp4`: a talking-head stand-in. 320x180 at 24000/1001 fps for
//!   four seconds (H.264 with B-frames), and a "dialogue" track of two voices
//!   that never repeat (AAC, 48 kHz stereo).
//! - `screen.mp4`: a screen-recording stand-in. 320x180 at 60 fps for three
//!   seconds, with a loud 1 kHz tone that a muted insert must never let through.
//! - `small.mp4`: 160x90 at 25 fps for one second, to exercise scaling.
//!
//! Every frame of each file is different, so a wrong source frame is a wrong picture.

use std::path::Path;
use std::process::Command;

fn ffmpeg(args: &[&str], output: &Path) {
    let program = std::env::var("TOMADA_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
    let status = Command::new(&program)
        .args(["-hide_banner", "-nostdin", "-v", "error", "-y"])
        .args(args)
        .args(["-map_metadata", "-1", "-fflags", "+bitexact", "-flags:v", "+bitexact", "-flags:a", "+bitexact"])
        .arg(output)
        .status()
        .unwrap_or_else(|e| panic!("cannot run {program}: {e}"));
    assert!(status.success(), "ffmpeg failed writing {}", output.display());
}

pub fn generate(dir: &Path) {
    let h264 = ["-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-threads", "1"];
    let voice = "aevalsrc=0.35*sin(2*PI*(170+35*sin(2*PI*0.9*t))*t)*(0.6+0.4*sin(2*PI*3.1*t))|0.3*sin(2*PI*(220+50*sin(2*PI*1.3*t))*t)*(0.6+0.4*sin(2*PI*2.3*t)):s=48000:d=4";
    let mut args = vec![
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=320x180:rate=24000/1001:duration=4",
        "-f",
        "lavfi",
        "-i",
        voice,
    ];
    args.extend(h264);
    args.extend(["-bf", "2", "-g", "24", "-c:a", "aac", "-b:a", "128k"]);
    ffmpeg(&args, &dir.join("founder.mp4"));

    let mut args = vec![
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=320x180:rate=60:duration=3,hue=h=120",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=1000:sample_rate=48000:duration=3",
    ];
    args.extend(h264);
    args.extend(["-g", "60", "-c:a", "aac", "-b:a", "96k", "-ac", "2"]);
    ffmpeg(&args, &dir.join("screen.mp4"));

    let mut args = vec!["-f", "lavfi", "-i", "testsrc2=size=160x90:rate=25:duration=1,hue=h=240"];
    args.extend(h264);
    ffmpeg(&args, &dir.join("small.mp4"));
}

/// `plate.mp4`: a moving background for motion tests, `seconds` long at 30
/// fps, with a quiet 220 Hz tone (AAC, 48 kHz stereo). Every frame differs.
#[allow(dead_code)]
pub fn plate(dir: &Path, width: u32, height: u32, seconds: u32) {
    let picture = format!("testsrc2=size={width}x{height}:rate=30:duration={seconds},eq=brightness=-0.25:saturation=0.6");
    let tone = format!("sine=frequency=220:sample_rate=48000:duration={seconds},volume=0.25");
    ffmpeg(
        &[
            "-f", "lavfi", "-i", &picture, "-f", "lavfi", "-i", &tone, "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-threads", "1", "-g",
            "30", "-c:a", "aac", "-b:a", "96k", "-ac", "2",
        ],
        &dir.join("plate.mp4"),
    );
}

#[allow(dead_code)]
fn main() {
    let mut args = std::env::args().skip(1);
    let usage = || -> ! {
        eprintln!("usage: make_media <directory>\n       make_media <directory> plate <width> <height> <seconds>");
        std::process::exit(2);
    };
    let dir = args.next().unwrap_or_else(|| usage());
    std::fs::create_dir_all(&dir).expect("create the directory");
    match args.next().as_deref() {
        None => {
            generate(Path::new(&dir));
            println!("wrote founder.mp4, screen.mp4 and small.mp4 to {dir}");
        }
        Some("plate") => {
            let mut number = || args.next().and_then(|v| v.parse::<u32>().ok()).unwrap_or_else(|| usage());
            let (width, height, seconds) = (number(), number(), number());
            plate(Path::new(&dir), width, height, seconds);
            println!("wrote plate.mp4 to {dir}");
        }
        Some(_) => usage(),
    }
}
