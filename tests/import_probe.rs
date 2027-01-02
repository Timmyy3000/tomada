//! A probe that fails on the video stops the decode that counts the sound:
//! no FFmpeg process outlives a failed import. Alone in its own test binary,
//! so the only children of this process are the ones the import starts.
//! Needs ffmpeg.

use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

use tomada::{Code, Time, Workspace};

/// Child processes of this process whose program is ffmpeg or ffprobe.
#[cfg(target_os = "macos")]
fn children() -> Vec<String> {
    let me = std::process::id().to_string();
    let all = Command::new("ps").args(["-axo", "ppid=,comm="]).output().unwrap();
    let all = String::from_utf8_lossy(&all.stdout).into_owned();
    let of_mine = all.lines().filter_map(|l| l.trim().split_once(' ')).filter(|(parent, _)| *parent == me);
    of_mine.filter_map(|(_, program)| program.trim().rsplit('/').next()).filter(|name| name.starts_with("ff")).map(str::to_string).collect()
}

/// The same, where the system tells it in files.
#[cfg(not(target_os = "macos"))]
fn children() -> Vec<String> {
    let me = std::process::id().to_string();
    let mut found = Vec::new();
    for entry in std::fs::read_dir("/proc").unwrap().flatten() {
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else { continue };
        // pid (comm) state ppid ...
        let Some((head, rest)) = stat.rsplit_once(") ") else { continue };
        let comm = head.split_once(" (").map(|(_, c)| c).unwrap_or("");
        if rest.split_whitespace().nth(1) == Some(me.as_str()) && comm.starts_with("ff") {
            found.push(comm.to_string());
        }
    }
    found
}

#[test]
fn a_failed_video_leaves_no_decoder_running() {
    let dir = std::env::temp_dir().join(format!("tomada-probe-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let root = dir.canonicalize().unwrap();
    // A picture wider than 8192 pixels, which import refuses, over five minutes of AAC.
    let status = Command::new("ffmpeg")
        .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "color=c=gray:size=8200x16:rate=1:duration=300", "-f", "lavfi", "-i", "sine=frequency=300:sample_rate=48000:duration=300"])
        .args(["-c:v", "mjpeg", "-pix_fmt", "yuvj420p", "-c:a", "aac", "-shortest"])
        .arg(root.join("wide.mov"))
        .status()
        .expect("run ffmpeg");
    assert!(status.success());
    assert!(children().is_empty());
    // One that runs is seen.
    let mut one = Command::new("ffmpeg").args(["-hide_banner", "-v", "error", "-f", "lavfi", "-i", "anullsrc", "-f", "null", "-"]).stdin(std::process::Stdio::null()).spawn().unwrap();
    let begun = Instant::now();
    while children().is_empty() {
        assert!(begun.elapsed().as_secs() < 20, "it is not seen");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    one.kill().unwrap();
    one.wait().unwrap();
    assert!(children().is_empty());

    let mut ws = Workspace::without_cache(&root).unwrap();
    ws.project_create_timeline("p.toma", 320, 180, Time::int(30), None).unwrap();
    let started = Instant::now();
    let e = ws.media_import("p.toma", "wide.mov").unwrap_err();
    assert_eq!(e.code, Code::Media, "{e:?}");
    assert!(e.message.contains("8192"), "{e:?}");
    assert!(children().is_empty(), "left running: {:?}", children());
    eprintln!("refused in {:?}", started.elapsed());
    let _ = std::fs::remove_dir_all(PathBuf::from(&root));
}
