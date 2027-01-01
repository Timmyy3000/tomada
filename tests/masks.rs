//! Masks on video clips: shapes that move, grow and soften, and mattes locked
//! to the clip's source. Every edit goes in as the JSON an agent sends. Needs
//! ffmpeg and a graphics adapter.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::{AssetKind, CacheConfig, Code, Op, Time, Workspace};

const P: &str = "masks.toma";
const W: usize = 320;
const H: usize = 180;

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-masks-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Root(dir.canonicalize().unwrap())
    }

    /// Two seconds of a lavfi source.
    fn media(&self, file: &str, source: &str, filter: &str) {
        let codec: &[&str] = if file.ends_with("mp4") {
            &["-c:v", "libx264", "-qp", "0", "-pix_fmt", "yuv444p"]
        } else {
            &["-c:v", "ffv1"]
        };
        let filter = format!("{filter}{}format=rgb24", if filter.is_empty() { "" } else { "," });
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", source, "-vf", &filter])
            .args(codec)
            .arg(self.0.join(file))
            .status()
            .expect("run ffmpeg");
        assert!(status.success(), "{file}");
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Studio {
    ws: Workspace,
    head: i64,
}

impl Studio {
    /// White on track 1 over nothing.
    fn new(root: &Root) -> Studio {
        root.media("white.mkv", &format!("color=white:size={W}x{H}:rate=30:duration=2"), "");
        let mut ws = Workspace::with_cache(
            &root.0,
            CacheConfig {
                dir: Some(root.0.join("cache")),
                ..Default::default()
            },
        )
        .unwrap();
        ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
        let mut s = Studio { ws, head: 0 };
        let white = s.import("white.mkv");
        s.edit(json!([{ "op": "add_clip", "id": "w", "media": white, "stream": "video", "track": 1, "start": 0, "duration": 2 }]));
        s
    }

    fn import(&mut self, file: &str) -> String {
        self.ws.media_import(P, file).unwrap().hash
    }

    fn try_edit(&mut self, ops: Value) -> tomada::Result<tomada::Commit> {
        let ops: Vec<Op> = serde_json::from_value(ops).expect("ops an agent may send");
        self.ws.edit_apply(P, self.head, &ops, None, None)
    }

    fn edit(&mut self, ops: Value) -> tomada::Commit {
        let commit = self.try_edit(ops).unwrap();
        self.head = commit.revision;
        commit
    }

    fn mask(&mut self, mask: Value) {
        self.edit(json!([{ "op": "set_mask", "clip": "w", "mask": mask }]));
    }

    fn refused(&mut self, op: Value, needle: &str) {
        let e = self.try_edit(json!([op])).expect_err(&format!("{op} should be refused"));
        assert_eq!(e.code, Code::InvalidOp, "{op}: {e}");
        assert!(e.message.contains(needle), "{op}: {}", e.message);
    }

    fn frame(&mut self, k: i64) -> Vec<u8> {
        let (_, rgb) = self.ws.render_frame_pixels(P, Some(self.head), k).unwrap();
        let (_, clean) = self.ws.render_frame_pixels_clean(P, Some(self.head), k).unwrap();
        assert!(rgb == clean, "frame {k}: the cached frame is the frame drawn from the project alone");
        rgb
    }

    fn state_hash(&mut self) -> String {
        self.ws.project_status(P, Some(self.head)).unwrap().state_hash
    }
}

fn at(rgb: &[u8], x: usize, y: usize) -> f64 {
    rgb[(y * W + x) * 3] as f64 / 255.0
}

/// How much of row `y` and of column `x` is lit, in pixels.
fn row(rgb: &[u8], y: usize) -> f64 {
    (0..W).map(|x| at(rgb, x, y)).sum()
}
fn column(rgb: &[u8], x: usize) -> f64 {
    (0..H).map(|y| at(rgb, x, y)).sum()
}
/// The middle of what is lit in row `y`.
fn middle(rgb: &[u8], y: usize) -> f64 {
    (0..W).map(|x| at(rgb, x, y) * (x as f64 + 0.5)).sum::<f64>() / row(rgb, y)
}

fn near(got: f64, want: f64, by: f64, what: &str) {
    assert!((got - want).abs() <= by, "{what}: {got}, not {want}");
}

/// A box 100 x 40 with its corner at (110, 70): its middle is the canvas's.
const BOX: &str = "M110 70H210V110H110Z";

#[test]
fn a_shape_shows_its_part_of_the_picture_and_goes_with_the_clip() {
    let root = Root::new("shape");
    let mut s = Studio::new(&root);
    s.mask(json!({ "path": BOX }));
    let rgb = s.frame(5);
    for (x, y, lit) in [(110, 70, 1.0), (209, 109, 1.0), (109, 90, 0.0), (210, 90, 0.0), (150, 69, 0.0), (150, 110, 0.0)] {
        assert_eq!(at(&rgb, x, y), lit, "{x}, {y}: a box on the grid is exact");
    }
    // Half a pixel over, the edges cover half a pixel.
    s.mask(json!({ "path": BOX, "x": 0.5 }));
    let rgb = s.frame(5);
    near(at(&rgb, 110, 90), 0.5, 0.005, "left edge");
    near(at(&rgb, 210, 90), 0.5, 0.005, "right edge");

    // The transform takes the masked picture as it is: half as large, moved.
    s.mask(json!({ "path": BOX }));
    s.edit(json!([{ "op": "set_transform", "clip": "w", "scale": 0.5, "x": 40 }]));
    let rgb = s.frame(5);
    near(row(&rgb, 90), 50.0, 0.6, "half as wide");
    near(middle(&rgb, 90), 200.0, 0.1, "about its new middle");
    s.edit(json!([{ "op": "set_transform", "clip": "w", "scale": 1, "x": 0, "rotation": 90 }]));
    let rgb = s.frame(5);
    near(row(&rgb, 90), 40.0, 0.1, "turned with the clip");
    s.edit(json!([{ "op": "set_transform", "clip": "w", "rotation": 0 }]));

    // Inside out.
    s.mask(json!({ "path": BOX, "invert": true }));
    let rgb = s.frame(5);
    assert_eq!((at(&rgb, 150, 90), at(&rgb, 5, 90), at(&rgb, 109, 90)), (0.0, 1.0, 1.0));

    // An SVG by what it paints, by its opacity, at a place and size; colours do not matter.
    std::fs::write(root.0.join("m.svg"), r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 10"><path d="M0 0H10V10H0Z" fill="#000"/><path d="M10 0H20V10H10Z" fill="#f00" fill-opacity="0.5"/></svg>"##).unwrap();
    let svg = s.ws.asset_import(P, "m.svg", AssetKind::Svg).unwrap().hash;
    s.mask(json!({ "svg": svg, "x": 100, "y": 60, "scale": 4 }));
    let rgb = s.frame(5);
    assert_eq!(
        (at(&rgb, 99, 80), at(&rgb, 101, 80), at(&rgb, 139, 80), at(&rgb, 180, 80)),
        (0.0, 1.0, 1.0, 0.0)
    );
    near(at(&rgb, 160, 80), 0.5, 0.005, "half opaque");

    // Under it shows what is below: nothing here, so the frame is not taken for the plain source.
    s.mask(Value::Null);
    assert!(s.frame(5).iter().all(|v| *v == 255));
}

#[test]
fn an_edge_grows_shrinks_and_softens() {
    let root = Root::new("edge");
    let mut s = Studio::new(&root);
    for by in [0.4, 1.0, 7.5, 30.0, -0.4, -1.0, -6.5, -15.0] {
        s.mask(json!({ "path": BOX, "grow": by }));
        let rgb = s.frame(5);
        near(row(&rgb, 90), 100.0 + 2.0 * by, 0.05, &format!("width grown by {by}"));
        near(column(&rgb, 160), 40.0 + 2.0 * by, 0.05, &format!("height grown by {by}"));
        // Grown corners are round, shrunk ones stay corners.
        let area: f64 = (0..H).map(|y| row(&rgb, y)).sum();
        let want = if by > 0.0 {
            4000.0 + 280.0 * by + std::f64::consts::PI * by * by
        } else {
            (100.0 + 2.0 * by) * (40.0 + 2.0 * by)
        };
        near(area, want, 6.0 + by.abs(), &format!("area grown by {by}"));
    }
    // Off the grid too, and round shapes stay round.
    s.mask(json!({ "path": "M130 90A30 30 0 1 1 190 90A30 30 0 1 1 130 90Z", "grow": 12.25 }));
    let rgb = s.frame(5);
    let area: f64 = (0..H).map(|y| row(&rgb, y)).sum();
    near(area, std::f64::consts::PI * 42.25f64.powi(2), 30.0, "a grown circle");
    // Nothing is left of a box shrunk past its middle.
    s.mask(json!({ "path": BOX, "grow": -25 }));
    assert!(s.frame(5).iter().all(|v| *v == 0));

    // Feather 30 is σ 10: across the edge, the step of a Gaussian, half at the edge itself.
    s.mask(json!({ "path": "M-200 -200H160V400H-200Z", "feather": 30 }));
    let rgb = s.frame(5);
    let bell = |i: f64| (-i * i / 200.0).exp();
    let whole: f64 = (-30..=30).map(|i| bell(i as f64)).sum();
    for x in [120, 140, 150, 159, 160, 170, 185, 199] {
        let want: f64 = (-30..=30).filter(|i| x + i < 160).map(|i| bell(i as f64)).sum::<f64>() / whole;
        near(at(&rgb, x as usize, 90), want, 0.006, &format!("softened at {x}"));
        // The shape goes on outside the picture, so its edge there stays whole.
        near(at(&rgb, x as usize, 0), want, 0.006, &format!("and at the top at {x}"));
    }
    near(at(&rgb, 0, 90), 1.0, 0.001, "far inside");
}

#[test]
fn a_mask_moves_on_keys_that_stay_on_the_picture() {
    let root = Root::new("keys");
    let mut s = Studio::new(&root);
    s.mask(json!({ "path": BOX }));
    let keys = |param: &str, keys: Value| json!({ "op": "set_keyframes", "clip": "w", "property": "mask", "param": param, "keys": keys });
    // Keys take no ease: linear.
    s.edit(json!([
        keys(
            "position",
            json!([{ "at": 0, "value": { "x": -60, "y": 0 } }, { "at": 1, "value": { "x": 60, "y": 0 } }])
        ),
        keys("scale", json!([{ "at": 0, "value": 0.5 }, { "at": 1, "value": { "x": 1, "y": 0.5 } }]))
    ]));
    let look = |rgb: &[u8]| (middle(rgb, 90), row(rgb, 90), column(rgb, middle(rgb, 90) as usize));
    let check = |s: &mut Studio, k: i64, clip_time: f64| {
        let p = clip_time.clamp(0.0, 1.0);
        let (m, w, h) = look(&s.frame(k));
        near(m, 160.0 - 60.0 + 120.0 * p, 0.05, &format!("middle at {k}"));
        near(w, 50.0 + 50.0 * p, 0.05, &format!("width at {k}"));
        near(h, 20.0, 0.05, &format!("height at {k}"));
    };
    for k in [0, 7, 15, 29, 45] {
        check(&mut s, k, k as f64 / 30.0);
    }
    // Trimmed, moved and cut, the mask stays on its picture: frame k shows the source at (k - 6) / 30.
    s.edit(json!([{ "op": "trim_clip", "id": "w", "edge": "start", "to": "1/5" }, { "op": "move_clip", "id": "w", "delta_frames": 6 }, { "op": "split_clip", "id": "w", "frame": 20, "new_id": "w2" }]));
    for k in [12, 19, 20, 27, 40] {
        check(&mut s, k, (k - 6) as f64 / 30.0);
    }
    s.edit(json!([{ "op": "join_clips", "id": "w", "next": "w2" }]));
    check(&mut s, 25, 19.0 / 30.0);
    // Turned about its own middle, softness and size on keys too.
    s.edit(json!([{ "op": "clear_keyframes", "clip": "w", "property": "mask", "param": "position" }, { "op": "clear_keyframes", "clip": "w", "property": "mask", "param": "scale" },
        { "op": "set_keyframe", "clip": "w", "property": "mask", "param": "rotation", "at": 0, "value": 90 }, { "op": "set_keyframe", "clip": "w", "property": "mask", "param": "grow", "at": 0, "value": 10 }]));
    let rgb = s.frame(30);
    near(row(&rgb, 90), 60.0, 0.05, "turned and grown");
    near(column(&rgb, 160), 120.0, 0.05, "turned and grown");

    // Removing the mask takes its keys, and one undo brings all of it back.
    let whole = s.state_hash();
    s.mask(Value::Null);
    let lanes = |s: &mut Studio| s.ws.project_status(P, Some(s.head)).unwrap().state.timeline.unwrap().clips[0].keyframes.len();
    assert_eq!(lanes(&mut s), 0);
    s.head = s.ws.edit_undo(P, s.head).unwrap().revision;
    assert_eq!((s.state_hash(), lanes(&mut s)), (whole.clone(), 2));
    // So does removing the clip.
    s.edit(json!([{ "op": "remove_clip", "id": "w" }]));
    s.head = s.ws.edit_undo(P, s.head).unwrap().revision;
    assert_eq!(s.state_hash(), whole);
    // Another shape keeps the keys. All of it replays.
    s.mask(json!({ "path": "M150 80H170V100H150Z", "feather": 2 }));
    assert_eq!(lanes(&mut s), 2);
    s.ws.project_replay(P).unwrap();
}

/// A matte whose bar stands at x = 4n in its frame n. The source counts too,
/// so a frame that pairs the wrong two is caught.
#[test]
fn a_matte_stays_on_its_source_frames() {
    let root = Root::new("matte");
    let mut s = Studio::new(&root);
    let bar = "geq=r='255*between(X,4*N,4*N+19)':g='255*between(X,4*N,4*N+19)':b='255*between(X,4*N,4*N+19)'";
    // Exact times in one container, whole milliseconds in the other; and the same bar at half the size.
    root.media(
        "bar.mp4",
        &format!("color=black:size={W}x{H}:rate=30:duration=2"),
        &format!("format=rgb24,{bar}"),
    );
    root.media(
        "bar.mkv",
        &format!("color=black:size={W}x{H}:rate=30:duration=2"),
        &format!("format=rgb24,{bar}"),
    );
    root.media("exact.mp4", &format!("color=white:size={W}x{H}:rate=30:duration=2"), "");
    root.media(
        "late.mkv",
        &format!("color=black:size={W}x{H}:rate=30:duration=1"),
        &format!("format=rgb24,{}", bar.replace("4*N", "4*(N+15)")),
    );
    let left = |rgb: &[u8]| middle(rgb, 90) - 10.0;
    for (source, matte) in [
        ("white.mkv", "bar.mkv"),
        ("white.mkv", "bar.mp4"),
        ("exact.mp4", "bar.mkv"),
        ("exact.mp4", "bar.mp4"),
    ] {
        let (source, matte) = (s.import(source), s.import(matte));
        s.edit(json!([{ "op": "remove_clip", "id": "w" }, { "op": "add_clip", "id": "w", "media": source, "stream": "video", "track": 1, "start": 0, "duration": 2 }]));
        s.mask(json!({ "matte": matte }));
        // What the source shows at frame k decides, not the matte's own clock.
        for k in [0i64, 1, 2, 5, 13, 31, 44, 58] {
            let shown =
                s.ws.timeline_inspect(P, Some(s.head), Some(Time::new(k, 30).unwrap()), Some(Time::new(k + 1, 30).unwrap()))
                    .unwrap()
                    .video[0]
                    .source_first_frame
                    .unwrap();
            let rgb = s.frame(k);
            near(row(&rgb, 90), 20.0, 0.2, "the bar");
            near(left(&rgb), 4.0 * shown as f64, 0.1, &format!("frame {k} shows source frame {shown}"));
        }
    }
    // Trimmed, moved and cut (exact.mp4, bar.mp4).
    s.edit(json!([{ "op": "trim_clip", "id": "w", "edge": "start", "to": "1/3" }, { "op": "move_clip", "id": "w", "start": 0 }, { "op": "split_clip", "id": "w", "frame": 11, "new_id": "w2" }]));
    let mut order = vec![0, 10, 11, 12, 40, 3, 25, 11];
    for k in order.drain(..) {
        near(left(&s.frame(k)), 4.0 * (k + 10) as f64, 0.1, &format!("frame {k} after the edits"));
    }
    let played =
        s.ws.render_range_clean(P, "m.mkv", Some(s.head), None, None, false, true)
            .unwrap()
            .frame_hashes
            .unwrap();
    for k in [41i64, 2, 17, 10, 11] {
        assert_eq!(tomada::state::sha256_hex(&s.frame(k)), played[k as usize]);
    }
    assert!(s
        .ws
        .timeline_inspect(P, Some(s.head), None, None)
        .unwrap()
        .warnings
        .iter()
        .all(|w| !w.contains("matte")));

    // A matte of the source from 1/2 s on. Before it, its first frame is held, and an inspection says so.
    let late = s.import("late.mkv");
    s.edit(json!([{ "op": "join_clips", "id": "w", "next": "w2" }, { "op": "set_mask", "clip": "w", "mask": { "matte": late, "matte_start": "1/2" } }]));
    for (k, source) in [(0, 15), (4, 15), (5, 15), (6, 16), (20, 30)] {
        near(left(&s.frame(k)), 4.0 * source as f64, 0.1, &format!("frame {k} of a late matte"));
    }
    assert!(s
        .ws
        .timeline_inspect(P, Some(s.head), None, None)
        .unwrap()
        .warnings
        .iter()
        .any(|w| w.contains("the matte of clip w covers source times 1/2 ..")));

    // Its edge moves and softens as a shape's, up to the picture's own edge.
    s.edit(json!([{ "op": "set_mask", "clip": "w", "mask": { "matte": late, "matte_start": "1/2", "grow": 5, "invert": true } }]));
    let rgb = s.frame(20);
    near(row(&rgb, 90), W as f64 - 30.0, 0.2, "grown, then inside out");
    near(row(&rgb, 0), W as f64 - 30.0, 0.2, "at the picture's edge too");
    s.refused(
        json!({ "op": "set_keyframe", "clip": "w", "property": "mask", "param": "position", "at": 0, "value": { "x": 0, "y": 0 } }),
        "locked to its picture",
    );

    // The matte goes along in a copy of the project.
    let export = s.ws.project_export(P, "copy").unwrap();
    assert!(export.left_out.iter().all(|l| l.hash != late), "{:?}", export.left_out);
    let clean = s.frame(20);
    std::fs::remove_file(root.0.join("late.mkv")).unwrap();
    let mut copy = Workspace::without_cache(root.0.join("copy")).unwrap();
    let head = copy.project_status("copy.toma", None).unwrap().head_revision;
    assert!(copy.render_frame_pixels("copy.toma", Some(head), 20).unwrap().1 == clean);
    let e = s.ws.render_frame_pixels(P, Some(s.head), 20).unwrap_err();
    assert_eq!(e.code, Code::NotFound, "a matte that is gone is an error, cached frame or not: {e}");
}

/// A matte covers the source edge to edge whatever its own size and shape: a
/// box at x 4n .. 4n + 40, y 40 .. 120 of the canvas in its frame n.
#[test]
fn a_matte_of_another_size_fits_its_source() {
    let root = Root::new("sizes");
    let mut s = Studio::new(&root);
    // White from the start: made of another format first it is a little less on a Mac.
    root.media("square.mkv", "color=white:size=90x90:rate=30:duration=2,format=rgb24", "");
    let square = s.import("square.mkv");
    for (w, h) in [(W / 2, H / 2), (W * 2, H * 2), (W / 2, H), (W / 4, H * 2)] {
        let (sx, sy) = (w as f64 / W as f64, h as f64 / H as f64);
        let lit = format!("255*gte(X,4*N*{sx})*lt(X,(4*N+40)*{sx})*between(Y,40*{sy},120*{sy}-1)");
        let file = format!("matte-{w}x{h}.mkv");
        root.media(
            &file,
            &format!("color=black:size={w}x{h}:rate=30:duration=2"),
            &format!("format=rgb24,geq=r='{lit}':g='{lit}':b='{lit}'"),
        );
        let matte = s.import(&file);
        s.mask(json!({ "matte": matte }));
        for k in [1i64, 7, 23, 58, 12] {
            let range = (Some(Time::new(k, 30).unwrap()), Some(Time::new(k + 1, 30).unwrap()));
            let shown = s.ws.timeline_inspect(P, Some(s.head), range.0, range.1).unwrap().video[0]
                .source_first_frame
                .unwrap();
            // Cached and clean alike: see `frame`.
            let rgb = s.frame(k);
            let what = format!("{w} x {h}, frame {k}");
            let x = middle(&rgb, 80);
            near(x, 4.0 * shown as f64 + 20.0, 0.1, &what);
            near(row(&rgb, 80), 40.0, 0.1, &what);
            near(column(&rgb, x as usize), 80.0, 0.1, &what);
            let y = (0..H).map(|y| at(&rgb, x as usize, y) * (y as f64 + 0.5)).sum::<f64>() / column(&rgb, x as usize);
            near(y, 80.0, 0.1, &what);
        }
        // Grown by pixels of the canvas, not of the matte. A soft edge is found to within a pixel.
        s.mask(json!({ "matte": matte, "grow": 10 }));
        near(row(&s.frame(23), 80), 60.0, 1.5, &format!("{w} x {h} grown"));

        // On a square source framed `fit`, the box is as large a part of the picture as it is of the matte.
        s.edit(
            json!([{ "op": "add_clip", "id": "q", "media": square, "stream": "video", "track": 2, "start": 0, "duration": 2, "framing": "fit" },
            { "op": "set_mask", "clip": "q", "mask": { "matte": matte } }, { "op": "set_mask", "clip": "w", "mask": { "path": "M0 0H1V1Z" } }]),
        );
        let rgb = s.frame(31);
        near(row(&rgb, 80), 40.0 * 180.0 / 320.0, 0.2, &format!("{w} x {h} on a square"));
        near(column(&rgb, middle(&rgb, 80) as usize), 80.0, 0.2, &format!("{w} x {h} on a square"));
        s.edit(json!([{ "op": "remove_clip", "id": "q" }]));
    }
    // Lines one pixel wide, in a matte four times as large as the picture: a quarter of each pixel
    // is lit, wherever the lines fall, and none is missed.
    root.media(
        "lines.mkv",
        &format!("color=black:size={}x{}:rate=30:duration=2", W * 4, H * 4),
        "format=rgb24,geq=r='255*eq(mod(X,4),1)':g='255*eq(mod(X,4),1)':b='255*eq(mod(X,4),1)'",
    );
    let lines = s.import("lines.mkv");
    s.mask(json!({ "matte": lines }));
    let rgb = s.frame(3);
    for (x, y) in [(3, 3), (160, 90), (301, 177)] {
        near(at(&rgb, x, y), 0.25, 0.005, "a line in every pixel");
    }
}

/// The shot the masks are for: the same clip twice, soft below, one part sharp above, and a title between.
#[test]
fn one_part_stays_sharp_over_a_soft_picture_with_words_between() {
    let root = Root::new("shot");
    root.media("test.mkv", &format!("testsrc2=size={W}x{H}:rate=30:duration=2"), "");
    std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/fonts/Inter-Bold.otf"), root.0.join("font.otf")).unwrap();
    let mut s = Studio::new(&root);
    let media = s.import("test.mkv");
    let font = s.ws.asset_import(P, "font.otf", AssetKind::Font).unwrap().hash;
    let clip = |id: &str, track: u32| json!({ "op": "add_clip", "id": id, "media": media, "stream": "video", "track": track, "start": 0, "duration": 2 });
    s.edit(json!([{ "op": "remove_clip", "id": "w" }, clip("soft", 0)]));
    let sharp = s.frame(9);
    s.edit(json!([{ "op": "add_effect", "clip": "soft", "effect": "blur", "radius": 12 }]));
    let soft = s.frame(9);
    s.edit(json!([{ "op": "add_text", "id": "t", "text": "BEHIND", "font": font, "size_px": 80, "x": 160, "y": 118, "align": "center" }]));
    let titled = s.frame(9);
    s.edit(json!([clip("w", 1), { "op": "set_mask", "clip": "w", "mask": { "path": BOX } }, { "op": "set_layer", "layer": "t", "below_track": 1 }]));
    let shot = s.frame(9);
    let (mut inside, mut words) = (0, 0);
    for y in 0..H {
        for x in 0..W {
            let i = (y * W + x) * 3;
            let in_box = (110..210).contains(&x) && (70..110).contains(&y);
            let want = if in_box { &sharp } else { &titled };
            assert_eq!(shot[i..i + 3], want[i..i + 3], "{x}, {y}");
            inside += in_box as i32;
            words += (!in_box && titled[i..i + 3] != soft[i..i + 3]) as i32;
        }
    }
    assert!(inside == 4000 && words > 2000, "{inside} {words}");
    let order = serde_json::to_value(s.ws.timeline_inspect(P, Some(s.head), None, None).unwrap().order).unwrap();
    assert_eq!(order[0]["order"], json!([{ "clip": "soft" }, { "layer": "t" }, { "clip": "w" }]));
    // The mask is on the picture as framed, and after its blur: a blurred clip has a crisp mask.
    s.edit(json!([{ "op": "add_effect", "clip": "w", "effect": "blur", "radius": 12 }]));
    let rgb = s.frame(9);
    let i = (90 * W + 111) * 3;
    assert!(rgb[i..i + 3].iter().zip(&soft[i..i + 3]).all(|(a, b)| a.abs_diff(*b) <= 1));
    // A comparison counts the mask as a change.
    let before = s.head;
    s.mask(json!({ "path": BOX, "feather": 9 }));
    let c = s.ws.render_compare(P, before, s.head, None, Some(Time::new(1, 10).unwrap())).unwrap();
    assert_eq!((c.differing_frames, c.unexpected_frames.len()), (vec![[0, 3]], 0));
}

#[test]
fn what_a_mask_cannot_be_is_refused() {
    let root = Root::new("refuse");
    let mut s = Studio::new(&root);
    let mask = |mask: Value| json!({ "op": "set_mask", "clip": "w", "mask": mask });
    s.refused(mask(json!({})), "exactly one of svg");
    s.refused(mask(json!({ "path": BOX, "matte": "x" })), "exactly one of svg");
    s.refused(mask(json!({ "svg": "nope" })), "not an imported SVG");
    s.refused(mask(json!({ "matte": "nope" })), "media_import first");
    s.refused(mask(json!({ "path": "M0 0 X" })), "path data is not valid");
    s.refused(mask(json!({ "path": BOX, "feather": 101 })), "from 0 to 100");
    s.refused(mask(json!({ "path": BOX, "grow": -101 })), "from -100 to 100");
    s.refused(mask(json!({ "path": BOX, "matte_start": 1 })), "goes with matte");
    s.refused(json!({ "op": "set_mask", "clip": "none", "mask": null }), "no clip with id");
    // A start no source reaches, or finer than any clock, would leave no frame to draw.
    let white = s.import("white.mkv");
    for start in ["1000001", "-1000001", "9000000000000000000", "1/1000001", "1/9000000000000000000"] {
        s.refused(mask(json!({ "matte": white, "matte_start": start })), "matte_start must be within 1000000 s");
    }
    s.mask(json!({ "matte": white, "matte_start": "-999999999999/1000000" }));
    s.frame(3);
    s.ws.project_replay(P).unwrap();
    s.mask(Value::Null);
    let key = |param: Value, value: Value| json!({ "op": "set_keyframe", "clip": "w", "property": "mask", "param": param, "at": 0, "value": value });
    s.refused(key(json!("feather"), json!(1)), "has no mask");
    s.mask(json!({ "path": BOX }));
    s.refused(key(json!("radius"), json!(1)), "a mask lane needs param");
    s.refused(key(json!("position"), json!(1)), "a mask position key is a point");
    s.refused(key(json!("grow"), json!(200)), "from -100 to 100");
    s.refused(mask(json!({ "path": BOX })), "changes nothing");
}

/// An op that asks for what is so already does not stop the others, and a
/// batch of nothing else makes no revision. An op that does not fit is named.
#[test]
fn a_batch_leaves_out_what_is_so_already() {
    let root = Root::new("same");
    let mut s = Studio::new(&root);
    let before = s.head;
    let ops = json!([
        { "op": "set_transform", "clip": "w", "scale": 1 },
        { "op": "set_transform", "clip": "w", "x": 12 },
        { "op": "set_keyframes", "clip": "w", "property": "opacity", "keys": [{ "at": 0, "value": 0.5 }] },
        { "op": "set_keyframes", "clip": "w", "property": "opacity", "keys": [{ "at": 0, "value": 0.5, "ease": "linear" }] },
        { "op": "set_transform", "clip": "w", "x": 12, "scale": 1 },
        { "op": "set_transform", "clip": "w", "y": 3 } ]);
    let done = s.edit(ops.clone());
    assert_eq!((done.ops.len(), done.revision), (3, before + 1));
    let left: Vec<&str> = done.notes.iter().map(|n| n.split(' ').next().unwrap()).collect();
    assert_eq!(left, ["ops[0]", "ops[3]", "ops[4]"], "{:?}", done.notes);
    let clip = s.ws.project_status(P, None).unwrap().state.timeline.unwrap().clips[0].clone();
    assert_eq!(
        (clip.transform.unwrap().x, clip.transform.unwrap().y, clip.keyframes[0].keys.len()),
        (12.0, 3.0, 1)
    );
    s.ws.project_replay(P).unwrap();
    // Sent again under its batch_id, a batch answers with the first result whole, also in another
    // process and after more edits.
    let typed: Vec<Op> =
        serde_json::from_value(json!([{ "op": "set_transform", "clip": "w", "x": 12 }, { "op": "set_transform", "clip": "w", "rotation": 5 }])).unwrap();
    let first = s.ws.edit_apply(P, s.head, &typed, Some("again"), None).unwrap();
    assert_eq!(first.notes, ["ops[0] was left out: set_transform changes nothing"]);
    let after = s.ws.edit_undo(P, first.revision).unwrap();
    for _ in 0..2 {
        let again = s.ws.edit_apply(P, s.head, &typed, Some("again"), None).unwrap();
        assert!(again.retried && !first.retried);
        assert_eq!(tomada::Commit { retried: false, ..again }, first);
        s.ws = Workspace::without_cache(&root.0).unwrap();
    }
    s.head = after.revision;
    // One undo takes back what it did.
    let undone = s.ws.edit_undo(P, s.head).unwrap();
    assert_eq!(undone.state_hash, s.ws.project_status(P, Some(before)).unwrap().state_hash);
    s.head = undone.revision;
    let e = s
        .try_edit(json!([{ "op": "set_transform", "clip": "w", "scale": 1 }, { "op": "set_transform", "clip": "w", "x": 0 }]))
        .unwrap_err();
    assert!(
        e.message.contains("changes nothing") && e.message.contains("Nothing was committed"),
        "{}",
        e.message
    );
    assert_eq!(s.ws.project_status(P, None).unwrap().head_revision, s.head);

    let mut call = |op: Value| {
        let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "edit_apply", "arguments": { "project": P, "expected_revision": 0, "ops": [{ "op": "remove_clip", "id": "x" }, op] } } });
        let reply = tomada::mcp::handle(&mut s.ws, &message).unwrap();
        assert_eq!(reply["result"]["isError"], true);
        reply["result"]["structuredContent"]["error"]["message"].as_str().unwrap().to_string()
    };
    let e = call(json!({ "op": "set_keyframes", "layer": "v", "property": "scale", "keys": [{ "at": 0, "value": 1 }, { "at": 1 }] }));
    assert!(e.contains("ops[1] (set_keyframes), keys[1]: missing field `value`"), "{e}");
    let e = call(json!({ "op": "add_text", "text": "x" }));
    assert!(e.contains("ops[1] (add_text): missing field `font`"), "{e}");
}

/// Framing, then the effect stack with its files, then the mask, then the
/// transform; what is below shows through the mask and through what an
/// effect file makes see-through.
#[test]
fn a_mask_applies_after_effect_files_and_before_the_transform() {
    let root = Root::new("looks");
    let mut s = Studio::new(&root);
    s.ws.keep_allowed_effects_in(root.0.join("home"));
    // Red and green say where on the framed picture a pixel is, moved left by `by` of its width;
    // the lower half is half see-through.
    let source = "/* tomada effect\n{ \"name\": \"where\", \"version\": \"1.0.0\", \"description\": \"d\", \"use_when\": \"u\", \"fails_when\": \"f\", \"kind\": \"filter\", \"inputs\": [\"picture\"], \"params\": [{ \"name\": \"by\", \"type\": \"number\", \"label\": \"By\", \"unit\": \"fraction\", \"min\": 0, \"max\": 1, \"default\": 0 }] }\n*/\nfn effect(uv: vec2f) -> vec4f {\n    let a = select(1.0, 0.5, uv.y > 0.5);\n    return vec4f(uv.x * 0.5 + params.by, uv.y, 0.0, a) * sample(uv).a;\n}\n";
    s.ws.effect_create(P, Some(source), None).unwrap();
    let svg = {
        std::fs::write(
            root.0.join("all.svg"),
            format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {W} {H}\"><path d=\"M0 0H{W}V{H}H0Z\" fill=\"#0000ff\"/></svg>"),
        )
        .unwrap();
        s.ws.asset_import(P, "all.svg", AssetKind::Svg).unwrap().hash
    };
    s.edit(json!([
        { "op": "add_vector", "id": "blue", "svg": svg, "x": 0, "y": 0, "below_track": 1 },
        { "op": "add_effect", "clip": "w", "effect": "where", "id": "where" },
        { "op": "set_mask", "clip": "w", "mask": { "path": BOX } } ]));
    let pixel = |rgb: &[u8], x: usize, y: usize| <[u8; 3]>::try_from(&rgb[(y * W + x) * 3..][..3]).unwrap();
    // What the picture is at (x, y) of its framed size, over blue.
    let made = |x: f64, y: f64, by: f64| {
        let (u, v) = (x / W as f64, y / H as f64);
        let a = if v > 0.5 { 0.5 } else { 1.0 };
        [(u * 0.5 + by) * a, v * a, 1.0 - a].map(|c| c * 255.0)
    };
    let close = |got: [u8; 3], want: [f64; 3], what: &str| {
        assert!(
            got.iter().zip(&want).all(|(g, w)| (*g as f64 - w).abs() <= 2.0),
            "{what}: {got:?}, not {want:?}"
        )
    };
    let blue = [0.0, 0.0, 255.0];
    let rgb = s.frame(5);
    for (x, y) in [(110, 70), (160, 80), (209, 88), (112, 95), (209, 109)] {
        close(pixel(&rgb, x, y), made(x as f64 + 0.5, y as f64 + 0.5, 0.0), &format!("inside at {x}, {y}"));
    }
    for (x, y) in [(109, 80), (210, 80), (160, 69), (160, 110), (5, 5)] {
        close(pixel(&rgb, x, y), blue, &format!("outside at {x}, {y}"));
    }
    let order = serde_json::to_value(s.ws.timeline_inspect(P, Some(s.head), None, None).unwrap().order).unwrap();
    assert_eq!(order[0]["order"], json!([{ "layer": "blue" }, { "clip": "w" }]));

    // The transform takes both along: at half size, 60 right, canvas pixel p is picture pixel (p - middle - 60) * 2 + middle.
    s.edit(json!([{ "op": "set_transform", "clip": "w", "scale": 0.5, "x": 60 }]));
    let rgb = s.frame(5);
    for (x, y) in [(197, 82), (220, 85), (240, 95), (180, 85), (220, 60)] {
        let (px, py) = ((x as f64 + 0.5 - 220.0) * 2.0 + 160.0, (y as f64 + 0.5 - 90.0) * 2.0 + 90.0);
        let inside = (110.0..210.0).contains(&px) && (70.0..110.0).contains(&py);
        close(
            pixel(&rgb, x, y),
            if inside { made(px, py, 0.0) } else { blue },
            &format!("{x}, {y} at half size"),
        );
    }

    // Either change alone is another picture, also from the cache (`frame` compares it with a clean one).
    let before = s.frame(6);
    s.edit(json!([{ "op": "update_effect", "clip": "w", "id": "where", "params": { "by": 0.4 } }]));
    let moved = s.frame(6);
    close(pixel(&moved, 220, 85), made(161.0, 81.0, 0.4), "another value");
    s.mask(json!({ "path": BOX, "invert": true }));
    let inverted = s.frame(6);
    close(pixel(&inverted, 220, 85), blue, "another mask");
    assert!(before != moved && moved != inverted);

    // A blur in the same stack is under the mask too, and its edge stays crisp. Keys move both.
    s.edit(json!([{ "op": "set_transform", "clip": "w", "scale": 1, "x": 0 }, { "op": "set_mask", "clip": "w", "mask": { "path": BOX } }, { "op": "add_effect", "clip": "w", "effect": "blur", "radius": 9 },
        { "op": "set_keyframes", "clip": "w", "property": "effect", "effect": "where", "param": "by", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": 0.5 }] },
        { "op": "set_keyframes", "clip": "w", "property": "mask", "param": "position", "keys": [{ "at": 0, "value": { "x": 0, "y": 0 } }, { "at": 1, "value": { "x": 60, "y": 0 } }] }]));
    let rgb = s.frame(15);
    close(pixel(&rgb, 139, 75), blue, "left of the moved box");
    close(pixel(&rgb, 140, 75), made(140.5, 75.5, 0.25), "the moved box");
    let played =
        s.ws.render_range(P, "looks.mkv", Some(s.head), None, None, false, true)
            .unwrap()
            .frame_hashes
            .unwrap();
    for k in [44i64, 3, 29, 15] {
        assert_eq!(tomada::state::sha256_hex(&s.frame(k)), played[k as usize]);
    }
    assert!(s.ws.render_verify(P, Some(s.head), None, None).unwrap().identical);
    s.ws.project_replay(P).unwrap();
}

/// A person who is all red before a room that is all blue, with a soft edge
/// eight pixels wide from x = 156, and their matte.
fn red_in_blue(root: &Root) {
    let a = "clip((X-155.5)/8,0,1)";
    let blank = format!("color=black:size={W}x{H}:rate=30:duration=2,format=rgb24");
    root.media("person.mkv", &blank, &format!("geq=r='255*{a}':g=0:b='255*(1-{a})'"));
    root.media("matte.mkv", &blank, &format!("geq=r='255*{a}':g='255*{a}':b='255*{a}'"));
}

fn blue(rgb: &[u8], x: usize) -> f64 {
    rgb[(90 * W + x) * 3 + 2] as f64 / 255.0
}

#[test]
fn a_clean_edge_has_nothing_of_the_old_background() {
    let root = Root::new("clean");
    red_in_blue(&root);
    let mut s = Studio::new(&root);
    let (person, matte) = (s.import("person.mkv"), s.import("matte.mkv"));
    s.edit(json!([{ "op": "remove_clip", "id": "w" }, { "op": "add_clip", "id": "w", "media": person, "stream": "video", "track": 1, "start": 0, "duration": 2 }]));
    // As it was: along the edge the room shows, over a black page.
    s.mask(json!({ "matte": matte }));
    let before = s.frame(5);
    near(blue(&before, 160), 0.25, 0.02, "blue half way");
    s.mask(json!({ "matte": matte, "clean_edge": 1 }));
    let clean = s.frame(5);
    for x in [156, 158, 160, 162] {
        let a = (x as f64 - 155.5) / 8.0;
        assert!(blue(&clean, x) < 0.03, "{} blue at {x}", blue(&clean, x));
        near(at(&clean, x, 90), a, 0.05, &format!("their own red at {x}"));
    }
    // What shows in full, and what is hidden in full, is as it was.
    for x in [20, 140, 175, 300] {
        assert_eq!(at(&clean, x, 90), at(&before, x, 90), "{x}");
        assert_eq!(blue(&clean, x), blue(&before, x), "{x}");
    }
    // Half of it, by a key.
    s.edit(json!([{ "op": "set_keyframes", "clip": "w", "property": "mask", "param": "clean_edge", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": 1 }] }]));
    let half = s.frame(15);
    near(blue(&half, 160), 0.125, 0.03, "half as blue half way in time");
}

#[test]
fn what_the_canvas_cuts_off_still_counts() {
    let root = Root::new("cut-off");
    red_in_blue(&root);
    let mut s = Studio::new(&root);
    let (person, matte) = (s.import("person.mkv"), s.import("matte.mkv"));
    // Twice as large, so that much of it lies past the canvas, and its edge right at the border.
    s.edit(json!([{ "op": "remove_clip", "id": "w" }, { "op": "add_clip", "id": "w", "media": person, "stream": "video", "track": 1, "start": 0, "duration": 2 },
        { "op": "set_transform", "clip": "w", "scale": 2, "x": -156 }]));
    let masks = [json!({ "matte": matte, "background_blur": 60, "background_only": true }), json!({ "matte": matte, "clean_edge": 1 })];
    let bare: Vec<Vec<u8>> = masks.iter().map(|m| { s.mask(m.clone()); s.frame(5) }).collect();
    assert!((0..W).all(|x| at(&bare[0], x, 2) < 0.02 && blue(&bare[0], x) > 0.97), "the room alone, to every border");
    // With an effect only what is needed of the picture is worked out. It has to be enough.
    s.edit(json!([{ "op": "add_effect", "clip": "w", "effect": "colour_adjust", "params": { "saturation": 1 }, "id": "c" }]));
    for (mask, bare) in masks.iter().zip(&bare) {
        s.mask(mask.clone());
        let off = s.frame(5).iter().zip(bare).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(off <= 3, "{mask}: {off} of 255 off");
    }
}

#[test]
fn an_edge_is_as_still_as_the_picture() {
    let root = Root::new("steady");
    red_in_blue(&root);
    // The matte is hard, and jumps three pixels to and fro over an edge that holds still.
    let hard = "255*gt(X,159+3*mod(N,2))";
    root.media("jumpy.mkv", &format!("color=black:size={W}x{H}:rate=30:duration=2,format=rgb24"), &format!("geq=r='{hard}':g='{hard}':b='{hard}'"));
    let mut s = Studio::new(&root);
    let (person, matte) = (s.import("person.mkv"), s.import("jumpy.mkv"));
    s.edit(json!([{ "op": "remove_clip", "id": "w" }, { "op": "add_clip", "id": "w", "media": person, "stream": "video", "track": 1, "start": 0, "duration": 2 }]));
    // How much changes from one frame to the next, and how far the edge is from the one filmed.
    let look = |s: &mut Studio| {
        let (a, b) = (s.frame(3), s.frame(4));
        let off = |rgb: &[u8]| (140..180).map(|x| (at(rgb, x, 90) - ((x as f64 - 155.5) / 8.0).clamp(0.0, 1.0)).abs()).sum::<f64>();
        ((140..180).map(|x| (at(&a, x, 90) - at(&b, x, 90)).abs()).sum::<f64>(), off(&a).max(off(&b)))
    };
    s.mask(json!({ "matte": matte }));
    let before = look(&mut s);
    s.mask(json!({ "matte": matte, "clean_edge": 1 }));
    let after = look(&mut s);
    // With its own colour alone the red is how opaque the edge is, and in that the matte jumps by
    // three pixels. In `before` the red is less, by the blue that is mixed into it.
    assert!(before.0 > 1.0 && after.0 < 3.0 * 0.75 && after.1 < before.1 * 0.75, "{before:?}, then {after:?}");
}

#[test]
fn a_soft_background_has_nothing_of_the_person_in_it() {
    let root = Root::new("behind");
    red_in_blue(&root);
    let mut s = Studio::new(&root);
    let (person, matte) = (s.import("person.mkv"), s.import("matte.mkv"));
    s.edit(json!([{ "op": "remove_clip", "id": "w" }, { "op": "add_clip", "id": "w", "media": person, "stream": "video", "track": 1, "start": 0, "duration": 2 }]));
    let plain = s.frame(5);
    // The person sharp and the room soft, from one clip.
    s.mask(json!({ "matte": matte, "background_blur": 45 }));
    let rgb = s.frame(5);
    for x in [5, 100, 130, 145] {
        assert!(at(&rgb, x, 90) < 0.02 && blue(&rgb, x) > 0.97, "{x}: {} red, {} blue", at(&rgb, x, 90), blue(&rgb, x));
    }
    for x in [180, 250, 315] {
        assert!(at(&rgb, x, 90) > 0.98 && blue(&rgb, x) < 0.02, "{x}: {} red, {} blue", at(&rgb, x, 90), blue(&rgb, x));
    }
    // The room alone, with the gap filled as far as it goes.
    s.mask(json!({ "matte": matte, "background_blur": 45, "background_only": true }));
    let rgb = s.frame(5);
    assert!((0..W).all(|x| at(&rgb, x, 90) < 0.02 && blue(&rgb, x) > 0.97));
    // Not soft at all is the picture itself, so a focus pull has no jump.
    s.mask(json!({ "matte": matte, "clean_edge": 1, "background_blur": 0 }));
    assert!(s.frame(5) == plain);
    s.edit(json!([{ "op": "set_keyframes", "clip": "w", "property": "mask", "param": "background_blur", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": 30 }] }]));
    assert!(s.frame(0) == plain);
    let step = s.frame(1).iter().zip(&plain).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(step < 20, "the first frame of the pull is {step} of 255 off");
    s.refused(json!({ "op": "set_mask", "clip": "w", "mask": { "matte": matte } }), "background_blur");
    s.edit(json!([{ "op": "clear_keyframes", "clip": "w", "property": "mask", "param": "background_blur" }]));
    for (mask, needle) in [
        (json!({ "matte": matte, "clean_edge": 1.5 }), "clean_edge"),
        (json!({ "matte": matte, "background_blur": 101 }), "background_blur"),
        (json!({ "matte": matte, "background_only": true }), "background_only"),
    ] {
        s.refused(json!({ "op": "set_mask", "clip": "w", "mask": mask }), needle);
    }
    // A clip with an effect file goes the other way through the renderer.
    s.edit(json!([{ "op": "add_effect", "clip": "w", "effect": "colour_adjust", "id": "c" }, { "op": "set_mask", "clip": "w", "mask": { "matte": matte, "background_blur": 45 } }]));
    let rgb = s.frame(5);
    assert!(at(&rgb, 140, 90) < 0.03 && blue(&rgb, 140) > 0.96 && at(&rgb, 250, 90) > 0.97);
}

/// The person of `red_in_blue` in place of the white clip, and their matte.
fn person_and_matte(s: &mut Studio, root: &Root) -> (String, String) {
    red_in_blue(root);
    let (person, matte) = (s.import("person.mkv"), s.import("matte.mkv"));
    s.edit(json!([{ "op": "remove_clip", "id": "w" }, { "op": "add_clip", "id": "w", "media": person, "stream": "video", "track": 1, "start": 0, "duration": 2 }]));
    (person, matte)
}

/// The most that two frames differ at any pixel, of 255.
fn apart(a: &[u8], b: &[u8]) -> u8 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap()
}

#[test]
fn a_matte_the_other_way_round_cleans_the_same_edge() {
    let root = Root::new("inverted");
    let mut s = Studio::new(&root);
    let (_, matte) = person_and_matte(&mut s, &root);
    let a = "clip((X-155.5)/8,0,1)";
    root.media("other.mkv", &format!("color=black:size={W}x{H}:rate=30:duration=2,format=rgb24"), &format!("geq=r='255*(1-{a})':g='255*(1-{a})':b='255*(1-{a})'"));
    let other = s.import("other.mkv");
    for more in [json!({ "clean_edge": 1 }), json!({ "clean_edge": 1, "background_blur": 45 }), json!({ "background_blur": 45, "background_only": true })] {
        let with = |matte: &String, invert: bool| {
            let mut m = more.clone();
            m["matte"] = json!(matte);
            m["invert"] = json!(invert);
            m
        };
        s.mask(with(&matte, false));
        let plain = s.frame(5);
        s.mask(with(&other, true));
        let off = apart(&s.frame(5), &plain);
        assert!(off <= 4, "{more}: {off} of 255 off");
    }
}

#[test]
fn a_person_who_fills_the_frame_leaves_nothing_to_fill_from() {
    let root = Root::new("fills");
    let mut s = Studio::new(&root);
    person_and_matte(&mut s, &root);
    let plain = s.frame(5);
    let white = s.import("white.mkv");
    // There is no background at all: the picture stays, and nothing goes black.
    for mask in [json!({ "matte": white, "background_blur": 45 }), json!({ "matte": white, "background_blur": 45, "background_only": true }), json!({ "matte": white, "clean_edge": 1 })] {
        s.mask(mask.clone());
        let off = apart(&s.frame(5), &plain);
        assert!(off <= 1, "{mask}: {off} of 255 off");
    }
    // All but a strip on a large canvas: it is filled from there, over the whole width.
    let edge = "255*gte(X,6)";
    root.media("most.mkv", &format!("color=black:size={W}x{H}:rate=30:duration=2,format=rgb24"), &format!("geq=r='{edge}':g='{edge}':b='{edge}'"));
    root.media("strip.mkv", &format!("color=black:size={W}x{H}:rate=30:duration=2,format=rgb24"), &format!("geq=r='{edge}':g=0:b='255-{edge}'"));
    let (most, strip) = (s.import("most.mkv"), s.import("strip.mkv"));
    s.edit(json!([{ "op": "set_canvas", "width": 2560, "height": 1440 }, { "op": "remove_clip", "id": "w" },
        { "op": "add_clip", "id": "w", "media": strip, "stream": "video", "track": 1, "start": 0, "duration": 2 },
        { "op": "set_mask", "clip": "w", "mask": { "matte": most, "background_blur": 20, "background_only": true } }]));
    let (_, rgb) = s.ws.render_frame_pixels(P, Some(s.head), 5).unwrap();
    for x in [10, 400, 900, 1300, 2000, 2550] {
        let [r, _, b]: [u8; 3] = rgb[(700 * 2560 + x) * 3..][..3].try_into().unwrap();
        assert!(r < 12 && b > 240, "{r} red and {b} blue at {x}");
    }
}

#[test]
fn a_background_alone_never_shows_the_person() {
    let root = Root::new("alone");
    let mut s = Studio::new(&root);
    let (_, matte) = person_and_matte(&mut s, &root);
    for blur in [0.0, 1e-200, 0.5, 2.0, 5.0, 45.0] {
        s.mask(json!({ "matte": matte, "background_blur": blur, "background_only": true }));
        let rgb = s.frame(5);
        let red = (0..W).map(|x| at(&rgb, x, 90)).fold(0.0, f64::max);
        assert!(red < 0.12, "blurred by {blur}: {red} of their red");
        assert!((170..W).all(|x| at(&rgb, x, 90) < 0.02 && blue(&rgb, x) > 0.97), "blurred by {blur}: where they stood");
    }
}

#[test]
fn a_value_too_small_to_see_is_none() {
    let root = Root::new("tiny");
    let mut s = Studio::new(&root);
    let (_, matte) = person_and_matte(&mut s, &root);
    s.mask(json!({ "matte": matte }));
    let plain = s.frame(5);
    s.mask(json!({ "matte": matte, "feather": 1e-200 }));
    assert_eq!(s.frame(5), plain);
    s.edit(json!([{ "op": "set_mask", "clip": "w", "mask": null }]));
    let whole = s.frame(5);
    s.mask(json!({ "matte": matte, "clean_edge": 1, "background_blur": 1e-200 }));
    assert_eq!(s.frame(5), whole);
    s.edit(json!([{ "op": "set_mask", "clip": "w", "mask": null }, { "op": "add_effect", "clip": "w", "effect": "blur", "radius": 1e-200 }]));
    assert!(apart(&s.frame(5), &whole) <= 1);
}

#[test]
fn a_drawn_shape_has_no_filmed_edge() {
    let root = Root::new("drawn");
    let mut s = Studio::new(&root);
    let (_, matte) = person_and_matte(&mut s, &root);
    s.refused(json!({ "op": "set_mask", "clip": "w", "mask": { "path": "M0 0H100V100H0Z", "feather": 20, "clean_edge": 1 } }), "clean_edge is for a matte");
    s.mask(json!({ "path": "M0 0H100V100H0Z" }));
    s.refused(json!({ "op": "set_keyframes", "clip": "w", "property": "mask", "param": "clean_edge", "keys": [{ "at": 0, "value": 1 }] }), "clean_edge is for a matte");
    // Asked for with grow, it says what comes of that, once.
    let grown = json!([{ "op": "set_mask", "clip": "w", "mask": { "matte": matte, "clean_edge": 1, "grow": -1 } }]);
    let told = s.edit(grown).notes;
    assert!(told.iter().any(|n| n.contains("grow and clean_edge")), "{told:?}");
    let told = s.edit(json!([{ "op": "set_transform", "clip": "w", "x": 3 }])).notes;
    assert!(told.is_empty(), "{told:?}");
}

#[test]
fn what_is_clear_in_the_picture_darkens_nothing() {
    let root = Root::new("clear");
    let mut s = Studio::new(&root);
    red_in_blue(&root);
    let matte = s.import("matte.mkv");
    // The person of the others, and left of x = 100 the picture itself is clear.
    let a = "clip((X-155.5)/8,0,1)";
    let made = Command::new("ffmpeg")
        .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", &format!("color=black:size={W}x{H}:rate=30:duration=2,format=rgba,geq=r='255*{a}':g=0:b='255*(1-{a})':a='255*gte(X,100)'")])
        .args(["-c:v", "ffv1", "-pix_fmt", "bgra"])
        .arg(root.0.join("clear.mkv"))
        .status()
        .unwrap();
    assert!(made.success());
    let clear = s.import("clear.mkv");
    s.edit(json!([{ "op": "remove_clip", "id": "w" }, { "op": "add_clip", "id": "w", "media": clear, "stream": "video", "track": 1, "start": 0, "duration": 2 }]));
    s.mask(json!({ "matte": matte, "clean_edge": 1, "background_blur": 45 }));
    let rgb = s.frame(5);
    for x in [103, 110, 130, 150] {
        assert!(blue(&rgb, x) > 0.97 && at(&rgb, x, 90) < 0.03, "{} blue at {x}", blue(&rgb, x));
    }
    assert!(blue(&rgb, 90) < 0.01, "clear stays clear");
    // Beside a clear place the edge has its own colour too.
    s.mask(json!({ "matte": matte, "clean_edge": 1 }));
    let rgb = s.frame(5);
    for x in [158, 160, 162] {
        assert!(blue(&rgb, x) < 0.03, "{} blue at {x}", blue(&rgb, x));
        near(at(&rgb, x, 90), (x as f64 - 155.5) / 8.0, 0.05, "their own red");
    }
}

#[test]
fn a_soft_background_goes_through_a_dissolve_and_a_transition() {
    let root = Root::new("mixes");
    let mut s = Studio::new(&root);
    let (person, matte) = person_and_matte(&mut s, &root);
    let made = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "color=c=0x00ff00:s=320x180:d=1,format=rgba", "-frames:v", "1"]).arg(root.0.join("green.png")).status().unwrap();
    assert!(made.success());
    let green = s.import("green.png");
    let mask = json!({ "matte": matte, "clean_edge": 1, "background_blur": 45 });
    let cut = json!([{ "op": "remove_clip", "id": "w" }, { "op": "add_clip", "id": "w", "media": person, "stream": "video", "track": 1, "start": 0, "duration": 1 },
        { "op": "set_mask", "clip": "w", "mask": mask }, { "op": "add_clip", "id": "g", "media": green, "stream": "video", "track": 1, "start": 1, "duration": 1 }]);
    s.edit(cut);
    let (first, second) = (s.frame(5), s.frame(45));
    // With a picture on one side the two are added up, each as strongly as it is there.
    s.edit(json!([{ "op": "add_transition", "id": "t", "transition": "dissolve", "from": "w", "to": "g", "before": "1/2", "after": "1/2" }]));
    let half = s.frame(30);
    let off = half.iter().zip(first.iter().zip(&second)).map(|(h, (a, b))| (*h as i32 - (*a as i32 + *b as i32) / 2).abs()).max().unwrap();
    assert!(off <= 3, "half-way: {off} of 255 off");
    // An effect file draws the two on canvases of their own.
    s.edit(json!([{ "op": "remove_transition", "id": "t" }, { "op": "add_transition", "id": "b", "transition": "block_wipe", "from": "w", "to": "g", "before": "1/2", "after": "1/2" }]));
    let rgb = s.frame(30);
    let of = |k: usize| [(&rgb, &first), (&rgb, &second)][k];
    let same = |k: usize| (0..W * H).filter(|i| (0..3).all(|c| of(k).0[i * 3 + c].abs_diff(of(k).1[i * 3 + c]) <= 3)).count();
    assert!(same(0) > W * H / 10 && same(1) > W * H / 10 && same(0) + same(1) > W * H * 8 / 10, "{} and {} of {}", same(0), same(1), W * H);
}

#[test]
fn a_small_slow_matte_does_nearly_as_well() {
    let root = Root::new("small");
    let mut s = Studio::new(&root);
    person_and_matte(&mut s, &root);
    root.media("small.mkv", "color=black:size=160x90:rate=15:duration=2,format=rgb24", "geq=r='255*clip((X-77.5)/4,0,1)':g='255*clip((X-77.5)/4,0,1)':b='255*clip((X-77.5)/4,0,1)'");
    let small = s.import("small.mkv");
    s.mask(json!({ "matte": small, "clean_edge": 1 }));
    for k in [4, 5] {
        let rgb = s.frame(k);
        for x in [154, 157, 160, 163, 166] {
            near(at(&rgb, x, 90), ((x as f64 - 155.5) / 8.0).clamp(0.0, 1.0), 0.12, &format!("red at {x}, frame {k}"));
            assert!(blue(&rgb, x) < 0.05, "{} blue at {x}", blue(&rgb, x));
        }
    }
}

#[test]
fn the_new_fields_go_through_cuts_undo_the_preview_and_an_export() {
    let root = Root::new("through");
    let mut s = Studio::new(&root);
    let (_, matte) = person_and_matte(&mut s, &root);
    let bare = s.state_hash();
    s.mask(json!({ "matte": matte, "clean_edge": 0.8, "background_blur": 20 }));
    s.edit(json!([{ "op": "set_keyframes", "clip": "w", "property": "mask", "param": "background_blur", "keys": [{ "at": 0, "value": 0 }, { "at": 2, "value": 40 }] }]));
    let (whole, frames) = (s.state_hash(), [5, 29, 30, 50].map(|k| s.frame(k)));
    s.edit(json!([{ "op": "split_clip", "id": "w", "at": 1, "new_id": "v" }]));
    for (k, was) in [5, 29, 30, 50].into_iter().zip(&frames) {
        assert!(s.frame(k) == *was, "frame {k} of the two halves");
    }
    s.edit(json!([{ "op": "join_clips", "id": "w", "next": "v" }]));
    assert_eq!(s.state_hash(), whole);
    for _ in 0..4 {
        s.head = s.ws.edit_undo(P, s.head).unwrap().revision;
    }
    assert_eq!(s.state_hash(), bare);
    for _ in 0..4 {
        s.head = s.ws.edit_redo(P, s.head).unwrap().revision;
    }
    assert_eq!(s.state_hash(), whole);
    s.ws.project_replay(P).unwrap();
    // An export is its frames, and the live preview shows them.
    assert!(s.ws.render_verify(P, Some(s.head), None, None).unwrap().identical);
    let film = s.ws.live_film(P, None).unwrap();
    for (k, was) in [5, 29, 30, 50].into_iter().zip(&frames) {
        let live = s.ws.live_frame(&film, k, (W as u32, H as u32)).unwrap();
        let live: Vec<u8> = live.chunks_exact(live.len() / (W * H)).flat_map(|p| [p[0], p[1], p[2]]).collect();
        assert!(apart(&live, was) <= 2, "frame {k} live: {} of 255 off", apart(&live, was));
    }
    s.ws.live_rest();
}

#[test]
fn the_edge_and_the_blur_hold_little_of_the_card_at_4k() {
    let root = Root::new("large");
    let mut s = Studio::new(&root);
    let a = "clip((X-1866)/96,0,1)";
    let large = |file: &str, filter: &str| root.media(file, "color=black:size=3840x2160:rate=30:duration=0.1,format=rgb24", filter);
    large("large.mkv", &format!("geq=r='255*{a}':g=0:b='255*(1-{a})'"));
    large("matte.mkv", &format!("geq=r='255*{a}':g='255*{a}':b='255*{a}'"));
    let (person, matte) = (s.import("large.mkv"), s.import("matte.mkv"));
    s.edit(json!([{ "op": "set_canvas", "width": 3840, "height": 2160 }, { "op": "remove_clip", "id": "w" },
        { "op": "add_clip", "id": "w", "media": person, "stream": "video", "track": 1, "start": 0, "duration": "1/15" }]));
    let mut held = |more: Value| {
        let mut mask = more;
        mask["matte"] = json!(matte);
        s.mask(mask);
        s.ws.live_rest();
        s.ws.render_frame_pixels(P, Some(s.head), 1).unwrap();
        s.ws.live_card() >> 20
    };
    let (plain, clean, soft) = (held(json!({})), held(json!({ "clean_edge": 1 })), held(json!({ "clean_edge": 1, "background_blur": 5 })));
    eprintln!("on the card at 4K: {plain} MB with a matte, {clean} MB with a clean edge, {soft} MB with a small blur as well");
    assert!(clean <= plain + 100 && soft <= plain + 260, "{plain}, {clean} and {soft} MB");
}
