//! Frames that go to the card as their decoder has them, which makes RGB8 of
//! them there, are to the last bit those that FFmpeg makes RGB8 of. Needs
//! ffmpeg and a graphics adapter. On its own: it changes the environment of
//! its process.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use tomada::yuv::{Kind, Shape};
use tomada::{contract::*, Workspace};

const P: &str = "planes.toma";
const FFMPEG: &str = "TOMADA_FFMPEG";
/// Frames shown of each file.
const LONG: i64 = 12;

fn ffmpeg() -> Command {
    let mut c = Command::new(std::env::var_os(FFMPEG).unwrap_or("ffmpeg".into()));
    c.args(["-v", "error", "-y"]);
    c
}

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("tomada-planes-{name}-{}", std::process::id()));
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

/// The whole-number conversion is FFmpeg's own, for every kind of samples at
/// even and odd sizes, and wherever the file says its colour lies.
#[test]
fn the_numbers_are_those_of_the_scaler() {
    let places = ["unspecified", "left", "center", "topleft"];
    let mut nth = 0;
    for (i, kind) in Kind::all().enumerate() {
        let far: &[(u32, u32)] = if i % 7 == 0 { &[(3840, 22), (22, 2160), (1919, 1080)] } else { &[] };
        for (w, h) in [(64, 48), (162, 91), (323, 182), (2, 2), (1, 5)].into_iter().chain(far.iter().copied()) {
            let shape = Shape::new(kind, w, h);
            let frame = shape.trial();
            nth += 1;
            let range = if kind.full() { "pc" } else { "tv" };
            let mut c = ffmpeg();
            c.args(["-color_range", range, "-chroma_sample_location", places[nth % 4], "-f", "rawvideo", "-pix_fmt", kind.pix_fmt(), "-s", &format!("{w}x{h}"), "-i", "-"]);
            c.args(["-vf", &format!("scale=in_color_matrix={}:flags=accurate_rnd+full_chroma_int+bitexact,format=rgb24", kind.matrix()), "-f", "rawvideo", "-"]);
            let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
            child.stdin.take().unwrap().write_all(&frame).unwrap();
            let want = child.wait_with_output().unwrap().stdout;
            assert!(want == shape.rgb(&frame), "{kind:?} at {w}x{h}, colour {}", places[nth % 4]);
        }
    }
}

/// Twenty-one frames of a test picture with noise in it. What an FFmpeg cannot make is left out, and said.
fn film(file: &Path, size: &str, args: &[&str]) -> bool {
    let mut c = ffmpeg();
    c.args(["-f", "lavfi", "-i", &format!("testsrc2=s={size}:r=30:d=0.7"), "-vf", "noise=alls=12:allf=t"]).args(args).arg(file);
    let made = c.stderr(Stdio::null()).status().unwrap().success();
    if !made {
        println!("not made here: {}", file.display());
        let _ = std::fs::remove_file(file);
    }
    made
}

const PQ: [&str; 8] = ["-c:v", "libx265", "-pix_fmt", "yuv420p10le", "-x265-params", "log-level=0:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc:range=limited", "-preset", "ultrafast"];
const HLG: [&str; 8] = ["-c:v", "libx265", "-pix_fmt", "yuv420p10le", "-x265-params", "log-level=0:colorprim=bt2020:transfer=arib-std-b67:colormatrix=bt2020nc:chromaloc=2", "-preset", "ultrafast"];

/// The files, whether the card is to make their colours, and how each is made.
#[allow(clippy::type_complexity)]
fn files() -> Vec<(&'static str, bool, &'static str, Vec<&'static str>)> {
    vec![
        ("plain.mp4", true, "640x360", vec!["-c:v", "libx264", "-pix_fmt", "yuv420p", "-preset", "ultrafast"]),
        ("said.mp4", true, "640x360", vec!["-c:v", "libx264", "-pix_fmt", "yuv420p", "-preset", "ultrafast", "-x264-params", "colorprim=bt709:transfer=bt709:colormatrix=bt709:chromaloc=0"]),
        ("full.mp4", true, "640x360", vec!["-c:v", "libx264", "-pix_fmt", "yuvj420p", "-preset", "ultrafast", "-color_range", "pc"]),
        ("fields.mp4", true, "640x360", vec!["-c:v", "libx264", "-pix_fmt", "yuv420p", "-preset", "ultrafast", "-flags", "+ildct+ilme", "-x264-params", "tff=1"]),
        ("large.mp4", true, "1280x720", vec!["-c:v", "libx264", "-pix_fmt", "yuv420p", "-preset", "ultrafast"]),
        ("pq.mp4", true, "640x360", PQ.to_vec()),
        ("hlg.mp4", true, "640x360", HLG.to_vec()),
        ("editor.mov", true, "640x360", vec!["-c:v", "prores_ks", "-pix_fmt", "yuv422p10le"]),
        ("web.webm", true, "640x360", vec!["-c:v", "libvpx-vp9", "-pix_fmt", "yuv420p", "-deadline", "realtime", "-cpu-used", "8"]),
        ("camera.mov", true, "640x360", vec!["-c:v", "mjpeg", "-pix_fmt", "yuvj422p", "-q:v", "3"]),
        ("odd.mkv", true, "321x181", vec!["-c:v", "ffv1", "-pix_fmt", "yuv420p"]),
        ("all.mkv", true, "640x360", vec!["-c:v", "ffv1", "-pix_fmt", "yuv444p"]),
        ("twelve.mkv", true, "640x360", vec!["-c:v", "ffv1", "-pix_fmt", "yuv420p12le"]),
        // These go the way they went.
        ("rgb.mkv", false, "640x360", vec!["-c:v", "ffv1", "-pix_fmt", "bgr0"]),
        ("rare.mkv", false, "640x360", vec!["-c:v", "ffv1", "-pix_fmt", "yuv410p"]),
    ]
}

/// Each file for twelve frames: as the whole picture, and over that once more, small and turned.
fn project(ws: &mut Workspace, names: &[&str]) {
    ws.project_create_timeline(P, 640, 360, Time::int(30), Some(48000)).unwrap();
    let mut ops = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let media = ws.media_import(P, name).unwrap().hash;
        for track in [0, 1] {
            let id = format!("c{i}-{track}");
            ops.push(Op::AddClip { id: Some(id.clone()), media: media.clone(), stream: Stream::Video, track: Some(track), start: Time::new(i as i64 * LONG, 30).unwrap(), source_in: Time::ZERO, duration: Time::new(LONG, 30).unwrap(), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None });
            if track == 1 {
                ops.push(Op::SetTransform { clip: id, x: Some(70.0), y: Some(-30.0), scale: Some(0.4), rotation: Some(8.0), opacity: Some(0.9), framing: None, zoom: None });
            }
        }
    }
    ws.edit_apply(P, 0, &ops, None, None).unwrap();
}

/// One way of making the colours, then the other: the same frames, and with
/// the frame cache the one finds what the other left there.
#[test]
fn a_film_is_the_same_whoever_makes_its_colours() {
    let dir = Dir::new("film");
    let files: Vec<_> = files().into_iter().filter(|(name, _, size, args)| film(&dir.0.join(name), size, args)).collect();
    assert!(files.len() >= 10, "too few files could be made");
    let mut names: Vec<&str> = files.iter().map(|f| f.0).collect();
    // Cut without encoding again, as phones do it: its first packets are not shown.
    let long = ["-c:v", "libx264", "-pix_fmt", "yuv420p", "-preset", "ultrafast", "-g", "60", "-bf", "2"];
    assert!(film(&dir.0.join("whole.mp4"), "640x360", &long));
    assert!(ffmpeg().args(["-ss", "0.2", "-i"]).arg(dir.0.join("whole.mp4")).args(["-c", "copy"]).arg(dir.0.join("cut.mp4")).status().unwrap().success());
    names.push("cut.mp4");
    project(&mut Workspace::without_cache(&dir.0).unwrap(), &names);
    let export = |ws: &mut Workspace, planes: &str, out: &str| {
        std::env::set_var("TOMADA_PLANES", planes);
        ws.render_range(P, out, None, None, None, true, true).unwrap()
    };
    let mut clean = Workspace::without_cache(&dir.0).unwrap();
    let before = export(&mut clean, "0", "before.mkv");
    assert_eq!(clean.planes_decoders_started(), 0);
    let after = export(&mut clean, "1", "after.mkv");
    let frames = |r: &RangeRender| r.frame_hashes.clone().unwrap();
    for (i, name) in names.iter().enumerate() {
        let own = i * LONG as usize..(i + 1) * LONG as usize;
        assert_eq!(frames(&before)[own.clone()], frames(&after)[own], "{name}");
    }
    assert_eq!((&before.frames_sha256, &before.file_sha256), (&after.frames_sha256, &after.file_sha256));
    let by_card = files.iter().filter(|f| f.1).count() as u64 + 1;
    assert_eq!(clean.planes_decoders_started(), 2 * by_card, "two clips of each file the card can do");

    for (first, then) in [("1", "0"), ("0", "1")] {
        let _ = std::fs::remove_dir_all(dir.0.join(".tomada-cache"));
        let one = export(&mut Workspace::new(&dir.0).unwrap(), first, "one.mkv");
        // Matroska counts milliseconds, so of those files some frames show twice.
        assert!(one.reuse.rendered > one.reuse.reused);
        assert_eq!(one.frames_sha256, before.frames_sha256);
        let mut ws = Workspace::new(&dir.0).unwrap();
        let other = export(&mut ws, then, "other.mkv");
        assert_eq!((other.reuse.rendered, &other.frames_sha256, &other.file_sha256), (0, &before.frames_sha256, &before.file_sha256));
        assert_eq!(ws.frame_decoders_started(), 0, "all of it was kept");
        // Every other frame is drawn anew and the rest come from the cache.
        for (i, entry) in std::fs::read_dir(dir.0.join(".tomada-cache")).unwrap().flat_map(|d| walk(&d.unwrap().path())).filter(|f| f.extension().is_some_and(|e| e == "frame")).enumerate() {
            if i % 2 == 0 {
                std::fs::remove_file(entry).unwrap();
            }
        }
        let mixed = export(&mut Workspace::new(&dir.0).unwrap(), then, "mixed.mkv");
        assert!(mixed.reuse.reused > 0 && mixed.reuse.rendered > 0);
        assert_eq!(mixed.frames_sha256, before.frames_sha256);
    }

    // A stretch in which one frame goes out as it is, is read the old way.
    let mut ws = Workspace::without_cache(&dir.0).unwrap();
    let head = ws.project_status(P, None).unwrap().revision;
    ws.edit_apply(P, head, &[Op::RemoveClip { id: "c0-1".into(), alone: false }], None, None).unwrap();
    std::env::set_var("TOMADA_PLANES", "1");
    ws.render_range(P, "direct.mkv", None, None, Some(Time::new(LONG, 30).unwrap()), true, false).unwrap();
    assert_eq!((ws.frame_decoders_started(), ws.planes_decoders_started()), (1, 0));
    std::env::remove_var("TOMADA_PLANES");
}

fn walk(at: &Path) -> Vec<PathBuf> {
    match std::fs::read_dir(at) {
        Ok(inside) => inside.flat_map(|e| walk(&e.unwrap().path())).collect(),
        Err(_) => vec![at.to_path_buf()],
    }
}
