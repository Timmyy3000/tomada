//! Known colours through every route: into the engine from files that say what
//! they are and files that do not, onto a frame, and out to a video that says.

use std::path::{Path, PathBuf};
use std::process::Command;

use tomada::{contract::*, Workspace};

const P: &str = "colours.toma";
/// White, the six strongest colours, a skin tone, grey and black.
const BARS: [[u8; 3]; 10] = [[255, 255, 255], [255, 255, 0], [0, 255, 255], [0, 255, 0], [255, 0, 255], [255, 0, 0], [0, 0, 255], [224, 172, 140], [128, 128, 128], [0, 0, 0]];

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("tomada-colours-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Ten bars, made into YUV with `matrix` and `range`; the file says `labels`
/// (matrix, primaries, transfer) or nothing.
fn bars(file: &Path, (w, h): (u32, u32), matrix: &str, range: &str, labels: Option<[&str; 3]>) {
    let boxes: String = BARS.iter().enumerate().map(|(i, [r, g, b])| format!("drawbox=x={}:y=0:w={}:h={h}:color=0x{r:02x}{g:02x}{b:02x}:t=fill,", i as u32 * w / 10, w / 10 + 2)).collect();
    let said = labels.unwrap_or(["unknown"; 3]);
    let filter = format!("{boxes}scale=out_color_matrix={matrix}:out_range={range}:flags=accurate_rnd+full_chroma_int,format=yuv420p,setparams=colorspace={}:color_primaries={}:color_trc={}:range={range}", said[0], said[1], said[2]);
    let mut c = Command::new("ffmpeg");
    c.args(["-v", "error", "-y", "-f", "lavfi", "-i", &format!("color=black:s={w}x{h}:r=30:d=1,format=gbrp,{filter}")]);
    match file.extension().is_some_and(|e| e == "webm") {
        true => c.args(["-c:v", "libvpx", "-crf", "4", "-b:v", "20M", "-deadline", "realtime", "-cpu-used", "8"]),
        false => c.args(["-c:v", "libx264", "-qp", "1", "-preset", "ultrafast"]),
    };
    if let Some([matrix, primaries, transfer]) = labels {
        c.args(["-colorspace", matrix, "-color_primaries", primaries, "-color_trc", transfer]);
    }
    if range == "pc" {
        c.args(["-color_range", "pc"]);
    }
    assert!(c.arg(file).status().unwrap().success(), "{}", file.display());
}

/// The middle of each bar of a packed RGB8 picture.
fn read(rgb: &[u8], (w, h): (u32, u32)) -> Vec<[u8; 3]> {
    (0..10).map(|i| { let at = ((h / 2 * w + (2 * i + 1) * w / 20) * 3) as usize; [rgb[at], rgb[at + 1], rgb[at + 2]] }).collect()
}

fn furthest(a: &[[u8; 3]], b: &[[u8; 3]]) -> u8 {
    a.iter().zip(b).flat_map(|(a, b)| (0..3).map(|c| a[c].abs_diff(b[c]))).max().unwrap()
}

/// What the first video stream says of itself.
fn says(file: &Path) -> Vec<String> {
    let out = Command::new("ffprobe").args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=color_range,color_space,color_transfer,color_primaries", "-of", "csv=p=0"]).arg(file).output().unwrap();
    String::from_utf8(out.stdout).unwrap().trim().split(',').map(str::to_string).collect()
}

/// A video's first frame as a player shows it that takes the matrix to be `matrix`.
fn shown(file: &Path, matrix: &str) -> Vec<u8> {
    let out = Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(file).args(["-frames:v", "1", "-vf", &format!("scale=in_color_matrix={matrix}:in_range=tv:flags=accurate_rnd+full_chroma_int,format=rgb24"), "-f", "rawvideo", "-"]).output().unwrap();
    assert!(out.status.success());
    out.stdout
}

/// Import `files`, one clip of half a second after another, on a canvas of `size`.
fn project(ws: &mut Workspace, files: &[String], (w, h): (u32, u32)) {
    ws.project_create_timeline(P, w, h, Time::int(30), Some(48000)).unwrap();
    let ops: Vec<Op> = files
        .iter()
        .enumerate()
        .map(|(i, file)| Op::AddClip { id: Some(format!("c{i}")), media: ws.media_import(P, file).unwrap().hash, stream: Stream::Video, track: Some(0), start: Time::new(i as i64, 2).unwrap(), source_in: Time::ZERO, duration: Time::new(1, 2).unwrap(), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None })
        .collect();
    ws.edit_apply(P, 0, &ops, None, None).unwrap();
}

const BT709: [&str; 3] = ["bt709"; 3];
const BT601: [&str; 3] = ["smpte170m"; 3];

/// Files that say what they are are taken at their word at any size; files
/// that do not are BT.709 from 720 lines up and BT.601 below, as browsers
/// take them. Frame, preview and export then agree, and the export says what
/// it is, so that a player that asks and one that goes by size both show it.
#[test]
fn known_colours_come_through_every_route() {
    let dir = Dir::new("routes");
    let hd = [("hd", "bt709", "tv", None), ("hd-709", "bt709", "tv", Some(BT709)), ("hd-601", "bt601", "tv", Some(BT601)), ("hd-full", "bt709", "pc", Some(BT709)), ("hd-full-unsaid", "bt709", "pc", None)];
    let sd = [("sd", "bt601", "tv", None), ("sd-709", "bt709", "tv", Some(BT709)), ("sd-601", "bt601", "tv", Some(BT601)), ("sd-full", "bt601", "pc", None)];
    for (size, files, matrix) in [((1280u32, 720u32), &hd[..], "bt709"), ((720, 404), &sd[..], "smpte170m")] {
        let mut ws = Workspace::without_cache(&dir.0).unwrap();
        let _ = std::fs::remove_file(dir.0.join(P));
        for (name, made, range, labels) in files {
            bars(&dir.0.join(format!("{name}.mp4")), size, made, range, *labels);
        }
        project(&mut ws, &files.iter().map(|f| format!("{}.mp4", f.0)).collect::<Vec<_>>(), size);
        for (i, (name, ..)) in files.iter().enumerate() {
            let frame = i as i64 * 15 + 3;
            let (_, rgb) = ws.render_frame_pixels(P, None, frame).unwrap();
            let got = read(&rgb, size);
            assert!(furthest(&got, &BARS) <= 3, "{name} at {size:?}: {got:?}");
            let out = format!("{name}-out.mp4");
            let start = Time::new(i as i64, 2).unwrap();
            ws.render_range(P, &out, None, Some(start), Some(start.plus(Time::new(1, 2).unwrap()).unwrap()), true, false).unwrap();
            assert_eq!(says(&dir.0.join(&out)), ["tv", matrix, "bt709", "bt709"], "{name}");
            // By its label, which is also what its size makes a player guess.
            let film = read(&shown(&dir.0.join(&out), matrix), size);
            assert!(furthest(&film, &got) <= 4, "{name} at {size:?}: the frame {got:?}, the export {film:?}");
        }
        // An export imported again is itself.
        let first = format!("{}-out.mp4", files[0].0);
        std::fs::rename(dir.0.join(P), dir.0.join("first.toma")).unwrap();
        project(&mut ws, &[first], size);
        let (_, rgb) = ws.render_frame_pixels(P, None, 2).unwrap();
        assert!(furthest(&read(&rgb, size), &BARS) <= 5, "{:?}", read(&rgb, size));
        std::fs::remove_file(dir.0.join("first.toma")).unwrap();
    }
}

/// FFmpeg's VP8 decoder says BT.601 of every frame, whatever the file says.
#[test]
fn vp8_goes_by_its_file_too() {
    let dir = Dir::new("vp8");
    for (size, files) in [((1280, 720), [("hd-709.webm", "bt709", Some(BT709)), ("hd.webm", "bt709", None), ("hd-601.webm", "bt601", Some(BT601))]), ((720, 404), [("sd-709.webm", "bt709", Some(BT709)), ("sd.webm", "bt601", None), ("sd-601.webm", "bt601", Some(BT601))])] {
        let _ = std::fs::remove_file(dir.0.join(P));
        for (name, made, labels) in files {
            bars(&dir.0.join(name), size, made, "tv", labels);
        }
        let mut ws = Workspace::without_cache(&dir.0).unwrap();
        project(&mut ws, &files.map(|f| f.0.to_string()), size);
        for (i, (name, ..)) in files.iter().enumerate() {
            let (_, rgb) = ws.render_frame_pixels(P, None, i as i64 * 15 + 3).unwrap();
            assert!(furthest(&read(&rgb, size), &BARS) <= 3, "{name}: {:?}", read(&rgb, size));
        }
    }
}

/// A project from before the label was kept asks each file once and keeps the answer.
#[test]
fn an_older_project_reads_its_files_right_too() {
    let dir = Dir::new("older");
    bars(&dir.0.join("hd.mp4"), (1280, 720), "bt709", "tv", None);
    let mut ws = Workspace::without_cache(&dir.0).unwrap();
    project(&mut ws, &["hd.mp4".into()], (1280, 720));
    let matrix = || -> Option<String> { rusqlite::Connection::open(dir.0.join(P)).unwrap().query_row("SELECT json_extract(video_index, '$.matrix') FROM media", [], |r| r.get(0)).unwrap() };
    assert_eq!(matrix().as_deref(), Some("unknown"), "an import keeps what the file says");
    let was: String = rusqlite::Connection::open(dir.0.join(P)).unwrap().query_row("SELECT video_index FROM media", [], |r| r.get(0)).unwrap();
    rusqlite::Connection::open(dir.0.join(P)).unwrap().execute("UPDATE media SET video_index = json_remove(video_index, '$.matrix')", []).unwrap();
    assert_eq!(matrix(), None);
    drop(ws);
    let mut ws = Workspace::without_cache(&dir.0).unwrap();
    let (_, rgb) = ws.render_frame_pixels(P, None, 3).unwrap();
    assert!(furthest(&read(&rgb, (1280, 720)), &BARS) <= 3, "{:?}", read(&rgb, (1280, 720)));
    let now: String = rusqlite::Connection::open(dir.0.join(P)).unwrap().query_row("SELECT video_index FROM media", [], |r| r.get(0)).unwrap();
    assert_eq!(now, was, "kept, with the frame times as they were");
}
