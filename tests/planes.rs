//! Frames that go to the card as their decoder has them, which makes RGB8 of
//! them there, are to the last bit those that FFmpeg makes RGB8 of. Needs
//! ffmpeg and a graphics adapter. On its own: it changes the environment of
//! its process.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::json;
use tomada::yuv::{Kind, Shape};
use tomada::{contract::*, CacheConfig, MixOptions, Workspace};

const P: &str = "planes.toma";
const FFMPEG: &str = "TOMADA_FFMPEG";
/// Frames shown of each file.
const LONG: i64 = 12;

fn ffmpeg() -> Command {
    let mut c = Command::new(std::env::var_os(FFMPEG).unwrap_or("ffmpeg".into()));
    c.args(["-v", "error", "-y"]);
    c
}

/// The way is chosen by a variable of the whole process: one test at a time.
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn by(way: &str) {
    std::env::set_var("TOMADA_PLANES", way);
}

/// `card` or not, all of the project as a file, with the hash of each frame.
fn export(ws: &mut Workspace, card: bool, out: &str) -> RangeRender {
    by(if card { "1" } else { "0" });
    ws.render_range(P, out, None, None, None, true, true).unwrap()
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
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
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
    let mut clean = Workspace::without_cache(&dir.0).unwrap();
    let before = export(&mut clean, false, "before.mkv");
    assert_eq!(clean.planes_decoders_started(), 0);
    let after = export(&mut clean, true, "after.mkv");
    let frames = |r: &RangeRender| r.frame_hashes.clone().unwrap();
    for (i, name) in names.iter().enumerate() {
        let own = i * LONG as usize..(i + 1) * LONG as usize;
        assert_eq!(frames(&before)[own.clone()], frames(&after)[own], "{name}");
    }
    assert_eq!((&before.frames_sha256, &before.file_sha256), (&after.frames_sha256, &after.file_sha256));
    let by_card = files.iter().filter(|f| f.1).count() as u64 + 1;
    assert_eq!(clean.planes_decoders_started(), 2 * by_card, "two clips of each file the card can do");
    assert_eq!(clean.planes_decoders_refused(), 0, "and to their ends");

    for (first, then) in [(true, false), (false, true)] {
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

    by("0");
}

/// An op as an agent sends it.
fn op(value: serde_json::Value) -> Op {
    serde_json::from_value(value).unwrap()
}

/// Clip `a` goes over to `speed` within a third of a second.
fn ramp_op(at: &str, speed: &str) -> Op {
    op(json!({ "op": "set_speed", "clip": "a", "at": at, "speed": speed, "duration": "1/3" }))
}

/// Films of one file, in every way a clip is read: from the middle of the
/// file, faster, twice at once, with frames that go out as they are, and
/// again after the card had too little memory.
#[test]
fn it_is_the_same_wherever_a_clip_begins() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new("ways");
    let mut c = ffmpeg();
    c.args(["-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=4", "-vf", "noise=alls=12:allf=t", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-preset", "ultrafast", "-g", "25", "-bf", "2"]);
    assert!(c.arg(dir.0.join("long.mp4")).status().unwrap().success());
    let small = |id: &str| op(json!({ "op": "set_transform", "clip": id, "scale": 0.5, "x": 40 }));
    let clip = |id: &str, media: &str, track: u32, start: i64, from: i64, frames: i64| {
        op(json!({ "op": "add_clip", "id": id, "media": media, "stream": "video", "track": track, "start": format!("{start}/30"), "source_in": format!("{from}/30"), "duration": format!("{frames}/30") }))
    };
    // What is made of the file, and how many decoders it takes: all, and those that give planes.
    type Film = fn(&str, &dyn Fn(&str) -> Op, &dyn Fn(&str, &str, u32, i64, i64, i64) -> Op) -> Vec<Op>;
    let films: [(&str, Film, (u64, u64)); 6] = [
        ("slower on the way, and faster again", |m, small, clip| vec![clip("a", m, 0, 0, 20, 40), small("a"), ramp_op("1/5", "1/3"), ramp_op("4/5", "2")], (1, 1)),
        ("very fast on the way", |m, small, clip| vec![clip("a", m, 0, 0, 0, 90), small("a"), ramp_op("1/5", "5")], (1, 1)),
        ("from the middle", |m, small, clip| vec![clip("a", m, 0, 0, 61, 12), small("a"), clip("b", m, 0, 12, 7, 12), small("b")], (2, 2)),
        ("three times as fast", |m, small, clip| vec![clip("a", m, 0, 0, 10, 36), small("a"), op(json!({ "op": "set_speed", "clip": "a", "speed": 3 }))], (1, 1)),
        ("two shots of it at once", |m, small, clip| vec![clip("a", m, 0, 0, 0, 12), clip("b", m, 1, 0, 70, 12), small("b")], (2, 2)),
        // Under the small one it is drawn, and after that it goes out as it is.
        ("partly as it is", |m, small, clip| vec![clip("a", m, 0, 0, 5, 14), clip("b", m, 1, 0, 70, 6), small("b")], (2, 1)),
    ];
    for (name, ops, decoders) in films {
        let _ = std::fs::remove_file(dir.0.join(P));
        let mut ws = Workspace::without_cache(&dir.0).unwrap();
        ws.project_create_timeline(P, 640, 360, Time::int(30), Some(48000)).unwrap();
        let media = ws.media_import(P, "long.mp4").unwrap().hash;
        ws.edit_apply(P, 0, &ops(&media, &small, &clip), None, None).unwrap();
        let before = export(&mut ws, false, "before.mkv");
        let started = ws.frame_decoders_started();
        let after = export(&mut ws, true, "after.mkv");
        assert_eq!(before.frame_hashes, after.frame_hashes, "{name}");
        assert_eq!((ws.frame_decoders_started() - started, ws.planes_decoders_started(), ws.planes_decoders_refused()), (decoders.0, decoders.1, 0), "{name}");
        ws.fail_gpu(5, tomada::render::GpuFault::Memory);
        let again = export(&mut ws, true, "again.mkv");
        assert_eq!(before.frame_hashes, again.frame_hashes, "{name}, after the card had too little memory");
    }
    by("0");
}

/// Of a film that is larger than the cache the first part is kept, export after export, and
/// none of its frames is another.
#[test]
fn a_film_larger_than_the_cache_keeps_its_beginning() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new("larger");
    assert!(film(&dir.0.join("shot.mp4"), "640x360", &["-c:v", "libx264", "-pix_fmt", "yuv420p", "-preset", "ultrafast"]));
    let mut clean = Workspace::without_cache(&dir.0).unwrap();
    clean.project_create_timeline(P, 640, 360, Time::int(30), Some(48000)).unwrap();
    let media = clean.media_import(P, "shot.mp4").unwrap().hash;
    let ops: Vec<Op> = (0..3)
        .flat_map(|n| {
            let id = format!("c{n}");
            [
                op(json!({ "op": "add_clip", "id": id, "media": media, "stream": "video", "track": 0, "start": format!("{}/30", n * 20), "source_in": 0, "duration": "20/30" })),
                op(json!({ "op": "set_transform", "clip": id, "scale": 0.9, "x": n * 7 })),
            ]
        })
        .collect();
    clean.edit_apply(P, 0, &ops, None, None).unwrap();
    let before = export(&mut clean, false, "before.mkv");
    // How large they are, and then a cache for some of them.
    let whole = |ws: &mut Workspace| (ws.cache_status().bytes, ws.cache_status().entries);
    let mut roomy = Workspace::new(&dir.0).unwrap();
    export(&mut roomy, true, "roomy.mkv");
    let (bytes, entries) = whole(&mut roomy);
    assert_eq!(entries, 60, "a film that fits is kept whole");
    let small = || Workspace::with_cache(&dir.0, CacheConfig { dir: Some(dir.0.join("small")), max_bytes: bytes * 2 / 5 }).unwrap();
    let mut ws = small();
    let first = export(&mut ws, true, "first.mkv");
    assert!(ws.planes_decoders_started() > 0);
    assert_eq!((first.reuse.reused, &first.frame_hashes), (0, &before.frame_hashes));
    let mut last = 0;
    for turn in 0..3 {
        let mut ws = small();
        let again = export(&mut ws, turn % 2 == 0, "again.mkv");
        assert_eq!(again.frame_hashes, before.frame_hashes);
        assert!(again.reuse.reused >= 20, "{:?}", again.reuse);
        assert_eq!(again.reuse.reused_frames[0][0], 0, "from the beginning: {:?}", again.reuse);
        assert!(turn == 0 || again.reuse.reused >= last, "no fewer than the time before");
        assert!(whole(&mut ws).0 <= bytes * 2 / 5);
        last = again.reuse.reused;
    }
    by("0");
}

/// Files whose frames change their form on the way: from there on FFmpeg makes
/// the colours, as it does without the card, and no other bytes get into the cache.
#[test]
fn a_file_that_changes_on_its_way_is_noticed() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new("changes");
    let part = |name: &str, args: &[&str]| assert!(ffmpeg().args(["-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=0.5", "-vf", "noise=alls=12:allf=t"]).args(args).arg(dir.0.join(name)).status().unwrap().success());
    let both = |a: &str, b: &str, out: &str| {
        let joined = [std::fs::read(dir.0.join(a)).unwrap(), std::fs::read(dir.0.join(b)).unwrap()].concat();
        let raw = dir.0.join(format!("both-{a}"));
        std::fs::write(&raw, joined).unwrap();
        assert!(ffmpeg().args(["-r", "30", "-i"]).arg(raw).args(["-c", "copy"]).arg(dir.0.join(out)).status().unwrap().success());
    };
    let x264 = ["-c:v", "libx264", "-preset", "ultrafast", "-g", "10"];
    part("tv.h264", &[&x264[..], &["-pix_fmt", "yuv420p", "-color_range", "tv"]].concat());
    part("pc.h264", &[&x264[..], &["-pix_fmt", "yuvj420p", "-color_range", "pc"]].concat());
    part("small.mjpeg", &["-c:v", "mjpeg", "-q:v", "3", "-pix_fmt", "yuvj420p"]);
    part("full.mjpeg", &["-c:v", "mjpeg", "-q:v", "3", "-pix_fmt", "yuvj444p"]);
    both("tv.h264", "pc.h264", "range.mkv");
    both("small.mjpeg", "full.mjpeg", "form.mkv");
    for file in ["range.mkv", "form.mkv"] {
        let _ = std::fs::remove_file(dir.0.join(P));
        let _ = std::fs::remove_dir_all(dir.0.join(".tomada-cache"));
        let mut clean = Workspace::without_cache(&dir.0).unwrap();
        clean.project_create_timeline(P, 640, 360, Time::int(30), Some(48000)).unwrap();
        let info = clean.media_import(P, file).unwrap();
        assert_eq!(info.video.as_ref().unwrap().frames, 30, "{file}");
        let ops = [
            op(json!({ "op": "add_clip", "id": "a", "media": info.hash, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": "9/10" })),
            op(json!({ "op": "set_transform", "clip": "a", "scale": 0.8, "rotation": 5 })),
        ];
        clean.edit_apply(P, 0, &ops, None, None).unwrap();
        let before = export(&mut clean, false, "before.mkv");
        let mut ws = Workspace::new(&dir.0).unwrap();
        let after = export(&mut ws, true, "after.mkv");
        assert_eq!(before.frame_hashes, after.frame_hashes, "{file}");
        assert_eq!((ws.planes_decoders_started(), ws.planes_decoders_refused()), (1, 1), "{file}");
        // What the export left in the cache is what a preview draws. Each with a decoder of its own:
        // one that goes across the change stops there.
        for frame in [2, 20] {
            let preview = |mut ws: Workspace| ws.render_frame_pixels(P, None, frame).unwrap().1;
            assert!(preview(Workspace::new(&dir.0).unwrap()) == preview(Workspace::without_cache(&dir.0).unwrap()), "{file}, frame {frame}");
        }
        // It is known now, and read the old way from the start.
        std::fs::remove_dir_all(dir.0.join(".tomada-cache")).unwrap();
        assert_eq!(export(&mut ws, true, "later.mkv").frame_hashes, before.frame_hashes);
        assert_eq!(ws.planes_decoders_started(), 1, "{file}");
    }
    by("0");
}

fn walk(at: &Path) -> Vec<PathBuf> {
    match std::fs::read_dir(at) {
        Ok(inside) => inside.flat_map(|e| walk(&e.unwrap().path())).collect(),
        Err(_) => vec![at.to_path_buf()],
    }
}

/// What has come to films since: a 3D scene, a video on a surface in one, layers that are blended, a cutout, a look over
/// all of it, and all that as a smaller draft. The clips below them are the card's to colour, and no pixel is another.
#[test]
fn scenes_blends_cutouts_and_drafts_are_the_same_too() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new("scenes");
    let h264 = ["-c:v", "libx264", "-pix_fmt", "yuv420p", "-preset", "ultrafast"];
    assert!(film(&dir.0.join("shot.mp4"), "1280x720", &h264));
    assert!(film(&dir.0.join("screen.mp4"), "640x360", &h264));
    let matte = ["-f", "lavfi", "-i", "gradients=s=640x360:r=30:d=0.7:c0=black:c1=white:x0=100:y0=0:x1=540:y1=0:speed=0.01"];
    assert!(ffmpeg().args(matte).args(["-c:v", "ffv1", "-pix_fmt", "gray"]).arg(dir.0.join("matte.mkv")).status().unwrap().success());
    let mut ws = Workspace::without_cache(&dir.0).unwrap();
    ws.project_create_timeline(P, 640, 360, Time::int(30), Some(48000)).unwrap();
    let [shot, screen, matte] = ["shot.mp4", "screen.mp4", "matte.mkv"].map(|f| ws.media_import(P, f).unwrap().hash);
    let clip = |id: &str, media: &str, track: u32| json!({ "op": "add_clip", "id": id, "media": media, "stream": "video", "track": track, "start": 0, "duration": "12/30" });
    let base = json!([clip("under", &shot, 0), clip("over", &screen, 1), { "op": "set_transform", "clip": "over", "scale": 0.5, "x": 90, "rotation": 7 }]);
    let scene = json!({ "op": "set_scene", "layer": "phone", "scene": { "camera": { "eye": [0, 0.5, 3], "at": [0, 0.5, 0] }, "parts": {
        "ball": { "shape": "ball", "size": [0.4, 0.4, 0.4], "at": [-0.8, 0.6, 0], "color": "#c03030" },
        "screen": { "shape": "box", "size": [1.2, 0.7, 0.05], "at": [0.4, 0.5, 0], "glow": 1, "video": { "media": screen, "from": "1/10" } } } } });
    let turning = json!({ "op": "set_keyframes", "layer": "phone", "property": "scene", "param": "ball.at", "keys": [{ "at": 0, "value": [-0.8, 0.6, 0] }, { "at": "2/5", "value": [-0.2, 0.9, 0] }] });
    let bar = json!({ "op": "add_vector", "id": "bar", "path": "M0 0H400V90H0Z", "fill": "#4080c0", "x": 60, "y": 150 });
    let films = [
        ("a scene with a video on a surface", json!([scene, turning])),
        ("layers that are blended", json!([bar, { "op": "set_layer", "layer": "bar", "blend": "screen" }, { "op": "set_keyframes", "layer": "bar", "property": "position", "keys": [{ "at": 0, "value": { "x": 60, "y": 150 } }, { "at": "2/5", "value": { "x": 200, "y": 90 } }] }])),
        ("a cutout with a soft background", json!([{ "op": "set_mask", "clip": "over", "mask": { "matte": matte, "grow": 2 } }, { "op": "set_mask", "clip": "under", "mask": { "matte": matte, "background_blur": 6 } }])),
        ("a look over a scene, blurred", json!([scene, { "op": "add_effect", "clip": "under", "id": "g", "effect": "grade" }, { "op": "add_effect", "clip": "over", "id": "b", "effect": "blur", "radius": 4 }])),
    ];
    for (name, more) in films {
        let _ = std::fs::remove_file(dir.0.join(P));
        ws = Workspace::without_cache(&dir.0).unwrap();
        ws.project_create_timeline(P, 640, 360, Time::int(30), Some(48000)).unwrap();
        ["shot.mp4", "screen.mp4", "matte.mkv"].iter().for_each(|f| drop(ws.media_import(P, f).unwrap()));
        let ops: Vec<Op> = [&base, &more].into_iter().flat_map(|o| o.as_array().unwrap().iter().cloned().map(op)).collect();
        ws.edit_apply(P, 0, &ops, None, None).unwrap_or_else(|e| panic!("{name}: {e}"));
        for scale in [None, Some(0.5)] {
            let mut made = |card: bool| {
                by(if card { "1" } else { "0" });
                let out = if scale.is_some() { "draft.mp4" } else { "whole.mkv" };
                let before = ws.planes_decoders_started();
                let done = ws.render_range_as(P, out, true, &MixOptions { overwrite: true, scale, ..Default::default() }).unwrap_or_else(|e| panic!("{name}: {e}"));
                assert_eq!(ws.planes_decoders_started() - before, if card { 2 } else { 0 }, "{name}, {scale:?}: the two clips");
                (done.frame_hashes.unwrap(), done.file_sha256)
            };
            let (before, after) = (made(false), made(true));
            assert_eq!(before.0.len(), 12);
            assert!(before.0.iter().collect::<std::collections::HashSet<_>>().len() > 6, "{name}: it moves");
            assert_eq!(before, after, "{name}, {scale:?}");
        }
    }
    by("0");
}

/// How long an export takes is guessed from a few of its frames, read as the export reads them: otherwise one that the
/// card makes quicker would be taken for as slow as before.
#[test]
fn an_estimate_reads_clips_as_the_export_does() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new("estimate");
    let mut ws = Workspace::without_cache(&dir.0).unwrap();
    ws.project_create_timeline(P, 320, 180, Time::int(30), Some(48000)).unwrap();
    // With a graphics card few frames are drawn without an estimate, so the film is longer there, and its clip smaller.
    ws.project_create("card.toma", 64, 36).unwrap();
    ws.edit_apply("card.toma", 0, &[op(json!({ "op": "add_vector", "id": "v", "path": "M0 0H30V30Z", "fill": "#ffffff" }))], None, None).unwrap();
    let software = ws.render_png("card.toma", "one.png", None, false).unwrap().adapter.expect("something was drawn").software;
    let (source, duration) = if software { ("testsrc2=s=4096x2304:r=30:d=1.2", "35/30") } else { ("testsrc2=s=960x540:r=30:d=31", "31") };
    let mut c = ffmpeg();
    c.args(["-f", "lavfi", "-i", source, "-c:v", "libx264", "-pix_fmt", "yuv420p", "-preset", "ultrafast"]);
    assert!(c.arg(dir.0.join("large.mp4")).status().unwrap().success());
    let media = ws.media_import(P, "large.mp4").unwrap().hash;
    let ops = [op(json!({ "op": "add_clip", "id": "a", "media": media, "stream": "video", "track": 0, "start": 0, "duration": duration })), op(json!({ "op": "set_transform", "clip": "a", "scale": 0.9 }))];
    ws.edit_apply(P, 0, &ops, None, None).unwrap();
    by("2");
    let mut decoders = |minutes: Option<u32>, end: Option<Time>, scale: Option<f64>| {
        let before = (ws.frame_decoders_started(), ws.planes_decoders_started());
        ws.render_range_as(P, "out.mp4", false, &MixOptions { overwrite: true, minutes, end, scale, ..Default::default() }).unwrap();
        (ws.frame_decoders_started() - before.0, ws.planes_decoders_started() - before.1)
    };
    assert_eq!(decoders(None, None, None), (1, 1), "without an estimate");
    let (all, planes) = decoders(Some(10), None, None);
    assert!(all > 1 && planes == all, "the estimate and the export: {planes} of {all}");
    let (all, planes) = decoders(Some(10), None, Some(0.5));
    assert!(all > 1 && planes == all, "of a draft: {planes} of {all}");
    // For a second of it that is not worth it, in neither.
    assert_eq!(decoders(Some(10), Some(Time::new(1, 3).unwrap()), None).1, 0);
    by("0");
}
