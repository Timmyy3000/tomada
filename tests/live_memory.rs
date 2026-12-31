//! What a live preview holds in memory while it plays, counted: its decoders,
//! which are programs of their own, and the frames kept beside them. Prints the
//! numbers its limit is reckoned with. Needs ffmpeg and a graphics adapter.
#![cfg(any(windows, target_os = "linux"))]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tomada::live::budget;
use tomada::media::{self, FrameReader};
use tomada::{Framing, Op, Stream, Time, Workspace};

const P: &str = "film.toma";

/// They count what this program has started: beside another, each would count the other's too.
static ALONE: Mutex<()> = Mutex::new(());

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-memory-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Root(dir.canonicalize().unwrap())
    }

    /// Footage as a camera or an editor writes it: four pictures to refer to, and B-frames.
    fn footage(&self, size: &str, seconds: u32) -> PathBuf {
        let file = self.0.join(format!("{size}.mp4"));
        let made = Command::new("ffmpeg")
            .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", &format!("testsrc2=size={size}:rate=30:duration={seconds}")])
            .args(["-c:v", "libx264", "-preset", "veryfast", "-refs", "4", "-bf", "3", "-g", "60", "-pix_fmt", "yuv420p"])
            .arg(&file)
            .status()
            .expect("run ffmpeg");
        assert!(made.success());
        file
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Bytes the decoders this program started hold, and how many they are.
#[cfg(windows)]
fn programs() -> (u64, usize) {
    let ask = format!("Get-CimInstance Win32_Process -Filter \"Name='ffmpeg.exe' AND ParentProcessId={}\" | ForEach-Object {{ $_.PrivatePageCount }}", std::process::id());
    let said = Command::new("powershell").args(["-NoProfile", "-Command", &ask]).output().unwrap().stdout;
    let each: Vec<u64> = String::from_utf8_lossy(&said).lines().filter_map(|line| line.trim().parse().ok()).collect();
    (each.iter().sum(), each.len())
}

/// Bytes the programs this one started hold, each page they share counted once, and how many they are.
#[cfg(target_os = "linux")]
fn programs() -> (u64, usize) {
    let me = format!("PPid:\t{}", std::process::id());
    let (mut bytes, mut count) = (0, 0);
    for of in std::fs::read_dir("/proc").unwrap().flatten().map(|e| e.path()) {
        if !std::fs::read_to_string(of.join("status")).is_ok_and(|s| s.lines().any(|line| line == me)) {
            continue;
        }
        let Ok(said) = std::fs::read_to_string(of.join("smaps_rollup")) else { continue };
        if let Some(kb) = said.lines().find_map(|line| line.strip_prefix("Pss:")) {
            bytes += kb.trim().trim_end_matches("kB").trim().parse::<u64>().unwrap_or(0) << 10;
            count += 1;
        }
    }
    (bytes, count)
}

fn mb(bytes: u64) -> u64 {
    bytes >> 20
}

/// What one decoder takes is what it is reckoned to take, or less.
#[test]
fn a_decoder_takes_no_more_than_is_reckoned() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let root = Root::new("one");
    let mut wrong = Vec::new();
    for (size, width, height) in [("640x360", 640, 360), ("1920x1080", 1920, 1080), ("3840x2160", 3840, 2160)] {
        let file = root.footage(size, 3);
        let (_, index) = media::probe(&file, "hash", "a.mp4", "a.mp4", 0).unwrap();
        for threads in budget::THREADS {
            let mut reader = FrameReader::open_live(&file, width, height, 10, 89, index.seek(10, 89), None, "hash", threads, None, None).unwrap();
            reader.frame(40).unwrap();
            // Until it has filled all it fills.
            std::thread::sleep(Duration::from_millis(1500));
            let own = u64::from(width) * u64::from(height) * 3;
            let (takes, reckoned) = (programs().0 + own, budget::decoder(u64::from(width) * u64::from(height), threads));
            eprintln!("memory of one decoder, {size}, {threads} threads: {} MB, reckoned {} MB", mb(takes), mb(reckoned));
            if takes > reckoned {
                wrong.push((size, threads, mb(takes), mb(reckoned)));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// The same with transparency, of which there is more to hold.
#[test]
fn a_decoder_with_transparency_takes_no_more_than_is_reckoned() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let root = Root::new("clear");
    let (width, height) = (1920, 1080);
    let file = root.0.join("clear.mov");
    let made = Command::new("ffmpeg")
        .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=1920x1080:rate=30:duration=2,format=yuva444p10le"])
        .args(["-c:v", "prores_ks", "-profile:v", "4444"])
        .arg(&file)
        .status()
        .expect("run ffmpeg");
    assert!(made.success());
    let (info, index) = media::probe(&file, "hash", "a.mov", "a.mov", 0).unwrap();
    assert_eq!(info.video.unwrap().clear, Some(true));
    let mut wrong = Vec::new();
    for threads in budget::THREADS {
        let mut reader = FrameReader::open_live(&file, width, height, 10, 59, index.seek(10, 59), None, "hash", threads, Some("prores"), None).unwrap();
        reader.frame(40).unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        let pixels = u64::from(width) * u64::from(height);
        let (takes, reckoned) = (programs().0 + pixels * 4, budget::decoder(budget::weight(pixels, true), threads));
        eprintln!("memory of one decoder with transparency, {threads} threads: {} MB, reckoned {} MB", mb(takes), mb(reckoned));
        if takes > reckoned {
            wrong.push((threads, mb(takes), mb(reckoned)));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// Plays a film of so many clips at once with one more after them, and counts all along.
/// The megabytes it takes beyond its limit.
fn plays(root: &Root, file: &Path, clips: u32, limit: u64) -> u64 {
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    let project = format!("{}-{clips}-{P}", file.file_stem().unwrap().to_str().unwrap());
    ws.project_create_timeline(&project, 320, 180, Time::int(30), Some(48000)).unwrap();
    let name = file.file_name().unwrap().to_str().unwrap();
    let media = ws.media_import(&project, name).unwrap().hash;
    let mut ops = Vec::new();
    for i in 0..clips {
        let id = format!("c{i}");
        ops.push(Op::AddClip { id: Some(id.clone()), media: media.clone(), stream: Stream::Video, track: Some(i), start: Time::ZERO, source_in: Time::new(i64::from(i), 4).unwrap(), duration: Time::int(2), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None });
        ops.push(Op::SetTransform { clip: id, x: Some(f64::from(i) * 20.0 - 80.0), y: None, scale: Some(0.4), rotation: None, opacity: None, framing: Some(Framing::Fit), zoom: None });
    }
    let head = ws.edit_apply(&project, 0, &ops, None, None).unwrap().revision;
    ws.watch_live();
    ws.live_limit(limit);
    let film = ws.live_film(&project, Some(head)).unwrap();
    let (most, count, done) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
    let counting = {
        let (most, count, done) = (most.clone(), count.clone(), done.clone());
        std::thread::spawn(move || {
            while !done.load(Ordering::SeqCst) {
                let (bytes, n) = programs();
                most.fetch_max(bytes, Ordering::SeqCst);
                count.fetch_max(n as u64, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(30));
            }
        })
    };
    ws.live_playing(true);
    let (mut reckoned, mut threads, mut frames, mut copies) = (0, 0, 0, 0);
    let first = ws.frame_decoders_started();
    for frame in 0..40 {
        ws.live_frame(&film, frame, (320, 180)).unwrap();
        if frame % 10 == 0 {
            ws.live_ahead(&film, frame, || false).unwrap();
        }
        let now = ws.live_memory();
        (reckoned, threads, frames, copies) = (now.0.max(reckoned), now.1, now.2.max(frames), now.3.max(copies));
    }
    std::thread::sleep(Duration::from_millis(1500));
    done.store(true, Ordering::SeqCst);
    counting.join().unwrap();
    let pixels = if name.starts_with("3840") { 3840 * 2160u64 } else { 1920 * 1080 };
    let kept = ws.kept_decoders() as u64;
    // Each decoder's buffer in this process, or the pictures of the frame being drawn if they are more than is kept of them.
    let beside = kept * pixels * 3 + (frames as u64).max(u64::from(clips) * pixels * 4) + copies as u64 + tomada::live::MOST_BYTES as u64;
    let all = most.load(Ordering::SeqCst) + beside;
    eprintln!(
        "memory of a live preview, {clips} clips of {name}, limit {} MB: {} MB in all, {} MB of it {} decoders with {threads} threads (reckoned {} MB), {} MB frames, ring and copies; {} decoders started",
        mb(limit), mb(all), mb(most.load(Ordering::SeqCst)), count.load(Ordering::SeqCst), mb(reckoned), mb(beside), ws.frame_decoders_started() - first
    );
    mb(all.saturating_sub(limit))
}

#[test]
fn a_live_preview_stays_within_its_memory() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let root = Root::new("all");
    let hd = root.footage("1920x1080", 5);
    let mut over: Vec<u64> = [1, 4, 8].map(|clips| plays(&root, &hd, clips, budget::MOST)).into();
    let uhd = root.footage("3840x2160", 3);
    over.push(plays(&root, &uhd, 1, budget::MOST));
    // Eight on a computer with 8 GB: not all of them have a decoder of their own.
    let small = root.0.join("small");
    std::fs::create_dir(&small).unwrap();
    std::fs::rename(&hd, small.join("1920x1080.mp4")).unwrap();
    let small = Root(small);
    over.push(plays(&small, &small.0.join("1920x1080.mp4"), 8, budget::limit(Some(8 << 30))));
    assert_eq!(over, [0; 5], "MB over the limit");
}
