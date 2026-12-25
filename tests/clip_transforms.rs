//! A transform on a video clip: where its picture is drawn and how strongly,
//! with the tracks below showing round it and through it. A clip without one
//! fills the canvas as it always did.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::{json, Value};
use tomada::{Align, AssetKind, CacheConfig, Clip, Code, Edge, Framing, Op, Stream, Time, Transform, Workspace};

const P: &str = "transforms.toma";
const W: usize = 64;
const H: usize = 36;

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-transforms-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ffmpeg = |args: &[&str], file: &str| {
            let status = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).arg(dir.join(file)).status().expect("run ffmpeg");
            assert!(status.success());
        };
        // Lossless, so a frame that is passed through is the source's own pixels.
        ffmpeg(&["-f", "lavfi", "-i", "testsrc2=size=64x36:rate=30:duration=2", "-c:v", "ffv1"], "top.mkv");
        ffmpeg(&["-f", "lavfi", "-i", "smptebars=size=64x36:rate=30:duration=2", "-c:v", "ffv1"], "under.mkv");
        // Sources of other shapes than the 64 x 36 canvas: 4:3, and upright.
        ffmpeg(&["-f", "lavfi", "-i", "testsrc2=size=48x36:rate=30:duration=2", "-c:v", "ffv1"], "wide.mkv");
        ffmpeg(&["-f", "lavfi", "-i", "testsrc2=size=16x32:rate=30:duration=2", "-c:v", "ffv1"], "tall.mkv");
        std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/fonts/Inter-Bold.otf"), dir.join("Inter-Bold.otf")).unwrap();
        ffmpeg(&["-f", "lavfi", "-i", "aevalsrc=0.2*sin(2*PI*220*t):s=48000:d=2", "-c:a", "pcm_f32le", "-ac", "2"], "sound.wav");
        Root(dir.canonicalize().unwrap())
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn t(n: i64, d: i64) -> Time {
    Time::new(n, d).unwrap()
}

fn add(id: &str, media: &str, stream: Stream, track: u32, duration: Time) -> Op {
    Op::AddClip { id: Some(id.into()), media: media.into(), stream, track: Some(track), start: Time::ZERO, source_in: Time::ZERO, duration, gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None }
}

/// A request that gives every field.
fn set(clip: &str, x: f64, y: f64, scale: f64, rotation: f64, opacity: f64) -> Op {
    Op::SetTransform { clip: clip.into(), x: Some(x), y: Some(y), scale: Some(scale), rotation: Some(rotation), opacity: Some(opacity), framing: Some(Framing::Stretch), zoom: None }
}

/// A request that gives some fields.
#[derive(Default)]
struct Part {
    x: Option<f64>,
    y: Option<f64>,
    scale: Option<f64>,
    rotation: Option<f64>,
    opacity: Option<f64>,
    framing: Option<Framing>,
}

fn part(clip: &str, p: Part) -> Op {
    Op::SetTransform { clip: clip.into(), x: p.x, y: p.y, scale: p.scale, rotation: p.rotation, opacity: p.opacity, framing: p.framing, zoom: None }
}

fn only(clip: &str) -> Op {
    part(clip, Part::default())
}

fn clip(ws: &mut Workspace, id: &str) -> Clip {
    ws.project_status(P, None).unwrap().state.timeline.unwrap().clips.into_iter().find(|c| c.id == id).unwrap()
}

fn frame(ws: &mut Workspace, k: i64) -> Vec<u8> {
    let (canvas, rgb) = ws.render_frame_pixels(P, None, k).unwrap();
    assert_eq!((canvas.width as usize, canvas.height as usize, rgb.len()), (W, H, W * H * 3));
    rgb
}

fn px(rgb: &[u8], x: usize, y: usize) -> [u8; 3] {
    let i = (y * W + x) * 3;
    [rgb[i], rgb[i + 1], rgb[i + 2]]
}

/// Compare a frame with what `want` says each pixel is, to within `slack` a channel.
fn check(what: &str, got: &[u8], slack: f64, want: impl Fn(usize, usize) -> [f64; 3]) {
    for y in 0..H {
        for x in 0..W {
            let (g, w) = (px(got, x, y), want(x, y));
            for c in 0..3 {
                assert!((g[c] as f64 - w[c]).abs() <= slack, "{what}: pixel ({x}, {y}) is {g:?}, expected {w:?}");
            }
        }
    }
}

fn as_f(p: [u8; 3]) -> [f64; 3] {
    p.map(f64::from)
}

/// Two clips, the test pattern over the bars, and the frame each shows alone at frame `k`.
fn two_tracks(ws: &mut Workspace) -> (i64, String) {
    ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), Some(48000)).unwrap();
    let top = ws.media_import(P, "top.mkv").unwrap().hash;
    let under = ws.media_import(P, "under.mkv").unwrap().hash;
    let made = ws.edit_apply(P, 0, &[add("under", &under, Stream::Video, 0, Time::int(2)), add("top", &top, Stream::Video, 1, Time::int(1))], None, None).unwrap();
    (made.revision, made.state_hash)
}

#[test]
fn a_transform_places_the_picture_over_the_tracks_below() {
    let root = Root::new("pixels");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    let (base, base_hash) = two_tracks(&mut ws);
    const K: i64 = 7;
    // Each clip's own picture: the top one covers the canvas, and past its end the lower one shows.
    let top = frame(&mut ws, K);
    let under = {
        let only_under = ws.edit_apply(P, base, &[Op::RemoveClip { id: "top".into(), alone: false }], None, None).unwrap();
        let rgb = frame(&mut ws, K);
        assert_eq!(ws.edit_undo(P, only_under.revision).unwrap().state_hash, base_hash);
        rgb
    };
    assert_ne!(top, under);
    assert_eq!(frame(&mut ws, K), top, "without a transform the clip on top is all there is");
    assert!(!serde_json::to_string(&clip(&mut ws, "top")).unwrap().contains("transform"), "a clip without a transform is stored as it always was");
    let mut head = base + 2;
    let mut apply = |ws: &mut Workspace, op: Op| -> Vec<u8> {
        head = ws.edit_apply(P, head, &[op], None, None).unwrap().revision;
        frame(ws, K)
    };

    // Moved by whole pixels: the picture's own pixels, shifted, and the lower track everywhere else.
    let moved = apply(&mut ws, set("top", 10.0, -4.0, 1.0, 0.0, 1.0));
    check("moved", &moved, 0.0, |x, y| if x >= 10 && y + 4 < H { as_f(px(&top, x - 10, y + 4)) } else { as_f(px(&under, x, y)) });

    // Half size at the centre: each pixel inside is the mean of a 2 x 2 block of the picture.
    let half = apply(&mut ws, set("top", 0.0, 0.0, 0.5, 0.0, 1.0));
    check("half size", &half, 1.0, |x, y| {
        if (16..48).contains(&x) && (9..27).contains(&y) {
            let (sx, sy) = (2 * (x - 16), 2 * (y - 9));
            let block = [px(&top, sx, sy), px(&top, sx + 1, sy), px(&top, sx, sy + 1), px(&top, sx + 1, sy + 1)];
            [0, 1, 2].map(|c| block.iter().map(|p| p[c] as f64).sum::<f64>() / 4.0)
        } else {
            as_f(px(&under, x, y))
        }
    });
    // Outside the inset the lower track is untouched, to the bit.
    check("round the inset", &half, 0.0, |x, y| if (16..48).contains(&x) && (9..27).contains(&y) { as_f(px(&half, x, y)) } else { as_f(px(&under, x, y)) });

    // Half a turn: the same pixels, upside down.
    let turned = apply(&mut ws, set("top", 0.0, 0.0, 1.0, 180.0, 1.0));
    check("half a turn", &turned, 0.0, |x, y| as_f(px(&top, W - 1 - x, H - 1 - y)));
    // A quarter turn clockwise: the picture's left edge is at the top, and it no longer covers the sides.
    let quarter = apply(&mut ws, set("top", 0.0, 0.0, 1.0, 90.0, 1.0));
    check("a quarter turn", &quarter, 0.0, |x, y| if (14..50).contains(&x) { as_f(px(&top, y + 14, 49 - x)) } else { as_f(px(&under, x, y)) });
    // The same picture a whole turn on.
    assert_eq!(apply(&mut ws, set("top", 0.0, 0.0, 1.0, -270.0, 1.0)), quarter);

    // Half opacity is half of each; none is the lower track alone.
    let faint = apply(&mut ws, set("top", 0.0, 0.0, 1.0, 0.0, 0.5));
    check("half opacity", &faint, 1.0, |x, y| [0, 1, 2].map(|c| (px(&top, x, y)[c] as f64 + px(&under, x, y)[c] as f64) / 2.0));
    assert_eq!(apply(&mut ws, set("top", 0.0, 0.0, 1.0, 0.0, 0.0)), under);

    // A turn that is not a quarter: the corners of the canvas show the lower track, the centre the picture.
    let tilted = apply(&mut ws, set("top", 0.0, 0.0, 0.5, 30.0, 1.0));
    for (x, y) in [(0, 0), (W - 1, 0), (0, H - 1), (W - 1, H - 1), (16, 9), (47, 26)] {
        assert_eq!(px(&tilted, x, y), px(&under, x, y), "({x}, {y}) is outside the tilted inset");
    }
    assert_ne!(px(&tilted, 32, 18), px(&under, 32, 18));

    // With no clip below, the canvas is black round the inset.
    let alone = {
        let short = ws.edit_apply(P, head, &[Op::TrimClip { id: "under".into(), edge: Edge::End, to: Some(t(1, 10)), delta_frames: None, restore: None, shortens: false, source_in: None, alone: false }, set("top", 0.0, 0.0, 0.5, 0.0, 1.0)], None, None).unwrap();
        let rgb = frame(&mut ws, K);
        head = ws.edit_undo(P, short.revision).unwrap().revision;
        rgb
    };
    check("over black", &alone, 0.0, |x, y| if (16..48).contains(&x) && (9..27).contains(&y) { as_f(px(&half, x, y)) } else { [0.0; 3] });

    // Back to the defaults: no transform, the state it started from, the picture it started with.
    let reset = ws.edit_apply(P, head, &[set("top", 0.0, 0.0, 1.0, 0.0, 1.0)], None, None).unwrap();
    assert_eq!((reset.state_hash.as_str(), clip(&mut ws, "top").transform), (base_hash.as_str(), None));
    assert_eq!(frame(&mut ws, K), top);
}

#[test]
fn a_transform_is_one_undoable_edit_that_stays_with_the_clip() {
    let root = Root::new("edits");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    let (base, base_hash) = two_tracks(&mut ws);
    let sound = ws.media_import(P, "sound.wav").unwrap().hash;
    let base = ws.edit_apply(P, base, &[add("sound", &sound, Stream::Audio, 0, Time::int(1))], None, None).unwrap();
    assert_ne!(base.state_hash, base_hash);

    // Only the fields given change, and the stored operation has all five.
    let scaled = ws.edit_apply(P, base.revision, &[part("top", Part { scale: Some(0.5), ..Part::default() })], None, None).unwrap();
    assert_eq!(scaled.ops[0], set("top", 0.0, 0.0, 0.5, 0.0, 1.0));
    let placed = ws.edit_apply(P, scaled.revision, &[part("top", Part { x: Some(-12.0), opacity: Some(0.75), ..Part::default() })], None, None).unwrap();
    let want = Transform { x: -12.0, y: 0.0, scale: 0.5, rotation: 0.0, opacity: 0.75 };
    assert_eq!((placed.ops[0].clone(), clip(&mut ws, "top").transform), (set("top", -12.0, 0.0, 0.5, 0.0, 0.75), Some(want)));
    let inset = ws.render_frame_pixels(P, None, 3).unwrap().1;

    // The frames say what is under the clip, and only while it is there.
    let seen = ws.timeline_inspect(P, None, None, None).unwrap();
    assert_eq!(seen.video.iter().map(|s| (s.first_frame, s.end_frame, s.clip.as_deref(), s.under.clone())).collect::<Vec<_>>(), [(0, 30, Some("top"), vec!["under".to_string()]), (30, 60, Some("under"), vec![])]);

    // Refusals change nothing.
    let refused = |ws: &mut Workspace, ops: &[Op], what: &str| {
        let e = ws.edit_apply(P, placed.revision, ops, None, None).unwrap_err();
        assert!(e.code == Code::InvalidOp && e.message.contains(what), "{what}: {}", e.message);
        let status = ws.project_status(P, None).unwrap();
        assert_eq!((status.revision, status.state_hash.as_str()), (placed.revision, placed.state_hash.as_str()));
    };
    refused(&mut ws, &[only("top")], "needs at least one");
    refused(&mut ws, &[part("top", Part { scale: Some(0.5), ..Part::default() })], "changes nothing");
    refused(&mut ws, &[part("sound", Part { opacity: Some(0.5), ..Part::default() })], "is an audio clip");
    refused(&mut ws, &[part("top", Part { scale: Some(0.0), ..Part::default() })], "scale must be from");
    refused(&mut ws, &[part("top", Part { scale: Some(f64::NAN), ..Part::default() })], "scale must be from");
    refused(&mut ws, &[part("top", Part { opacity: Some(1.5), ..Part::default() })], "opacity must be from");
    refused(&mut ws, &[part("top", Part { x: Some(1e9), ..Part::default() })], "x must be from");
    refused(&mut ws, &[part("top", Part { rotation: Some(f64::INFINITY), ..Part::default() })], "rotation must be from");
    refused(&mut ws, &[part("nobody", Part { x: Some(1.0), ..Part::default() })], "no clip");
    // A good transform before a bad one in a batch is not kept.
    let e = ws.edit_apply(P, placed.revision, &[part("top", Part { rotation: Some(15.0), ..Part::default() }), part("under", Part { opacity: Some(-0.1), ..Part::default() })], None, None).unwrap_err();
    assert!(e.message.starts_with("ops[1]") && e.message.contains("Nothing was committed"), "{}", e.message);
    assert_eq!(clip(&mut ws, "top").transform, Some(want));

    // A move to another track and time and a trim keep it; so does taking the clip away and undoing that.
    let moved = ws
        .edit_apply(
            P,
            placed.revision,
            &[Op::MoveClip { id: "top".into(), start: Some(t(1, 2)), delta_frames: None, track: Some(3), alone: false }, Op::TrimClip { id: "top".into(), edge: Edge::End, to: None, delta_frames: Some(-6), restore: None, shortens: false, source_in: None, alone: false }],
            None,
            None,
        )
        .unwrap();
    assert_eq!(clip(&mut ws, "top"), Clip { track: 3, start: t(1, 2), duration: t(4, 5), ..Clip { transform: Some(want), ..clip(&mut ws, "top") } });
    let gone = ws.edit_apply(P, moved.revision, &[Op::RemoveClip { id: "top".into(), alone: false }], None, None).unwrap();
    let back = ws.edit_undo(P, gone.revision).unwrap();
    assert_eq!((back.state_hash.as_str(), clip(&mut ws, "top").transform), (moved.state_hash.as_str(), Some(want)));
    // Undo the move and trim: the inset is where it was, to the pixel.
    let undone = ws.edit_undo(P, back.revision).unwrap();
    assert_eq!(undone.state_hash, placed.state_hash);
    assert_eq!(ws.render_frame_pixels(P, None, 3).unwrap().1, inset);

    // Undo each transform in turn, down to a clip that never had one.
    let once = ws.edit_undo(P, undone.revision).unwrap();
    assert_eq!((once.state_hash.as_str(), clip(&mut ws, "top").transform.map(|t| t.x)), (scaled.state_hash.as_str(), Some(0.0)));
    let twice = ws.edit_undo(P, once.revision).unwrap();
    assert_eq!((twice.state_hash.as_str(), clip(&mut ws, "top").transform), (base.state_hash.as_str(), None));

    // A new process replays all of it and draws the same inset from the revision that had it.
    drop(ws);
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    assert_eq!(ws.project_replay(P).unwrap().head_revision, twice.revision);
    assert_eq!(ws.render_frame_pixels(P, Some(placed.revision), 3).unwrap().1, inset);

    // With the frame cache, the same pixels as a clean render, and a change of transform is seen.
    drop(ws);
    let mut ws = Workspace::with_cache(&root.0, CacheConfig::default()).unwrap();
    let again = ws.edit_apply(P, twice.revision, &[set("top", -12.0, 0.0, 0.5, 0.0, 0.75)], None, None).unwrap();
    assert_eq!(ws.render_frame_pixels(P, None, 3).unwrap().1, inset);
    assert_eq!(ws.render_frame_pixels(P, None, 3).unwrap().1, inset, "from the cache");
    let nudged = ws.edit_apply(P, again.revision, &[part("top", Part { x: Some(-11.0), ..Part::default() })], None, None).unwrap();
    assert_ne!(ws.render_frame_pixels(P, None, 3).unwrap().1, inset);
    let verified = ws.render_verify(P, None, None, None).unwrap();
    assert!(verified.identical, "{:?}", verified.mismatched_frames);
    let compared = ws.render_compare(P, again.revision, nudged.revision, None, None).unwrap();
    assert_eq!(serde_json::to_value(&compared).unwrap()["differing_frames"], json!([[0, 30]]), "only the frames with the inset differ");

    // A cuts-only export says the transform does not travel.
    let export = ws.timeline_export(P, "cut.otio", None, false, false).unwrap();
    assert!(serde_json::to_string(&export).unwrap().contains("the transform of this clip"));
}

#[test]
fn a_transform_through_the_mcp_server() {
    let root = Root::new("mcp");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    let (base, base_hash) = two_tracks(&mut ws);
    drop(ws);

    type Server = (std::process::Child, std::process::ChildStdin, BufReader<std::process::ChildStdout>, i64);
    let start = || -> Server {
        let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp")).arg("--root").arg(&root.0).arg("--no-cache").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("start tomada-mcp");
        let (stdin, stdout) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        let mut server = (child, stdin, stdout, 0);
        request(&mut server, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "transforms", "version": "0" } }));
        writeln!(server.1, "{}", json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).unwrap();
        server
    };
    fn request(server: &mut Server, method: &str, params: Value) -> Value {
        server.3 += 1;
        writeln!(server.1, "{}", json!({ "jsonrpc": "2.0", "id": server.3, "method": method, "params": params })).unwrap();
        server.1.flush().unwrap();
        let mut line = String::new();
        server.2.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
    fn call(server: &mut Server, tool: &str, args: Value) -> (Value, bool) {
        let reply = request(server, "tools/call", json!({ "name": tool, "arguments": args }));
        (reply["result"]["structuredContent"].clone(), reply["result"]["isError"].as_bool().unwrap())
    }
    let top = |server: &mut Server| -> Value {
        let clips = call(server, "project_status", json!({ "project": P, "detail": "full" })).0["state"]["timeline"]["clips"].clone();
        clips.as_array().unwrap().iter().find(|c| c["id"] == "top").unwrap().clone()
    };

    let mut server = start();
    assert!(serde_json::to_string(&request(&mut server, "tools/list", json!({}))).unwrap().contains("set_transform"));
    assert!(top(&mut server).get("transform").is_none());
    let (made, failed) = call(&mut server, "edit_apply", json!({ "project": P, "expected_revision": base, "ops": [{ "op": "set_transform", "clip": "top", "scale": 0.5, "x": 16, "y": -9 }] }));
    assert!(!failed, "{made}");
    assert_eq!(made["ops"], json!([{ "op": "set_transform", "clip": "top", "x": 16.0, "y": -9.0, "scale": 0.5, "rotation": 0.0, "opacity": 1.0, "framing": "stretch" }]));
    assert_eq!(top(&mut server)["transform"], json!({ "x": 16.0, "y": -9.0, "scale": 0.5, "rotation": 0.0, "opacity": 1.0 }));
    let (seen, _) = call(&mut server, "timeline_inspect", json!({ "project": P }));
    assert_eq!(seen["video"][0]["under"], json!(["under"]));
    for (bad, code) in [
        (json!({ "op": "set_transform", "clip": "top", "scale": "half" }), "invalid_request"),
        (json!({ "op": "set_transform", "clip": "top", "skew": 2 }), "invalid_request"),
        (json!({ "op": "set_transform", "clip": "top", "scale": 1000 }), "invalid_op"),
        (json!({ "op": "set_transform", "clip": "top" }), "invalid_op"),
    ] {
        let (refused, failed) = call(&mut server, "edit_apply", json!({ "project": P, "expected_revision": made["revision"], "ops": [bad] }));
        assert!(failed && refused["error"]["code"] == code, "{refused}");
    }

    // A new server process sees it, undoes it, and the history replays.
    drop(server.1);
    assert!(server.0.wait().unwrap().success());
    let mut server = start();
    assert_eq!(top(&mut server)["transform"]["scale"], json!(0.5));
    let (undone, failed) = call(&mut server, "edit_undo", json!({ "project": P, "expected_revision": made["revision"] }));
    assert!(!failed && undone["state_hash"] == json!(base_hash), "{undone}");
    assert!(top(&mut server).get("transform").is_none());
    let (replayed, failed) = call(&mut server, "project_replay", json!({ "project": P }));
    assert!(!failed && replayed["revisions_verified"] == json!(base + 3), "{replayed}");
    let _ = server.0.kill();
}

/// A source's own pixels at frame `k`: a project whose canvas is the source's size passes the frame through.
fn source_pixels(ws: &mut Workspace, file: &str, width: usize, height: usize, k: i64) -> Vec<u8> {
    let project = format!("{}.toma", file.replace('.', "-"));
    ws.project_create_timeline(&project, width as u32, height as u32, Time::int(30), Some(48000)).unwrap();
    let media = ws.media_import(&project, file).unwrap().hash;
    ws.edit_apply(&project, 0, &[add("only", &media, Stream::Video, 0, Time::int(1))], None, None).unwrap();
    let (canvas, rgb) = ws.render_frame_pixels(&project, None, k).unwrap();
    assert_eq!((canvas.width as usize, canvas.height as usize), (width, height));
    rgb
}

/// The source at a place between its pixels, as the compositor samples it: the four nearest, weighted, clamped at the edges.
fn sampled(source: &[u8], width: usize, height: usize, x: f64, y: f64) -> [f64; 3] {
    let (x, y) = ((x - 0.5).clamp(0.0, width as f64 - 1.0), (y - 0.5).clamp(0.0, height as f64 - 1.0));
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1, fx, fy) = ((x0 + 1).min(width - 1), (y0 + 1).min(height - 1), x - x.floor(), y - y.floor());
    let at = |x: usize, y: usize, c: usize| source[(y * width + x) * 3 + c] as f64;
    [0, 1, 2].map(|c| (at(x0, y0, c) * (1.0 - fx) + at(x1, y0, c) * fx) * (1.0 - fy) + (at(x0, y1, c) * (1.0 - fx) + at(x1, y1, c) * fx) * fy)
}

#[test]
fn framing_sizes_the_picture_and_only_the_canvas_cuts_it_off() {
    let root = Root::new("framing");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    const K: i64 = 7;
    let wide_px = source_pixels(&mut ws, "wide.mkv", 48, 36, K);
    let tall_px = source_pixels(&mut ws, "tall.mkv", 16, 32, K);
    ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), Some(48000)).unwrap();
    let [under, wide, tall, top] = ["under.mkv", "wide.mkv", "tall.mkv", "top.mkv"].map(|f| ws.media_import(P, f).unwrap().hash);
    let base = ws.edit_apply(P, 0, &[add("under", &under, Stream::Video, 0, Time::int(2))], None, None).unwrap();
    let below = frame(&mut ws, K);
    let framed = |id: &str, media: &str, framing: Option<Framing>| Op::AddClip { id: Some(id.into()), media: media.into(), stream: Stream::Video, track: Some(1), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing, still: false, clear: false, sound: None, link: None };
    let under_spans = |ws: &mut Workspace| ws.timeline_inspect(P, None, None, None).unwrap().video[0].under.clone();
    // Each case starts from the lower track alone.
    let head = std::cell::Cell::new(base.revision);
    let with = |ws: &mut Workspace, ops: &[Op]| -> Vec<u8> {
        let made = ws.edit_apply(P, head.get(), ops, None, None).unwrap();
        let rgb = frame(ws, K);
        head.set(made.revision);
        rgb
    };

    // Without framing, and with stretch said out loud: the 4:3 source pulled to the canvas, as it always was, hiding the track below.
    let stretched = with(&mut ws, &[framed("wide", &wide, None)]);
    check("stretched", &stretched, 1.0, |x, y| sampled(&wide_px, 48, 36, (x as f64 + 0.5) * 0.75, y as f64 + 0.5));
    assert_eq!((clip(&mut ws, "wide").framing, under_spans(&mut ws)), (None, vec![]));
    let plain = ws.project_status(P, None).unwrap().state_hash;
    head.set(ws.edit_undo(P, head.get()).unwrap().revision);
    let said = ws.edit_apply(P, head.get(), &[framed("wide", &wide, Some(Framing::Stretch))], None, None).unwrap();
    assert_eq!((said.state_hash.as_str(), &said.ops[0]), (plain.as_str(), &framed("wide", &wide, None)), "stretch is what a clip has without the field, and is not stored");
    assert_eq!(frame(&mut ws, K), stretched);
    head.set(said.revision);

    // Fit, 4:3 in 16:9: the source's own pixels, 48 wide in the middle, and the track below in the bars.
    let fit = with(&mut ws, &[part("wide", Part { framing: Some(Framing::Fit), ..Part::default() })]);
    check("4:3 fitted", &fit, 0.0, |x, y| if (8..56).contains(&x) { [0, 1, 2].map(|c| wide_px[(y * 48 + x - 8) * 3 + c] as f64) } else { as_f(px(&below, x, y)) });
    assert_eq!((clip(&mut ws, "wide").framing, clip(&mut ws, "wide").transform, under_spans(&mut ws)), (Some(Framing::Fit), None, vec!["under".to_string()]));
    let stored = ws.history_list(P).unwrap().last().unwrap().ops[0].clone();
    assert_eq!(stored, Op::SetTransform { clip: "wide".into(), x: Some(0.0), y: Some(0.0), scale: Some(1.0), rotation: Some(0.0), opacity: Some(1.0), framing: Some(Framing::Fit), zoom: None });

    // Moved 40 px right, the fitted picture runs off the canvas and is cut there, nowhere else.
    let off = with(&mut ws, &[part("wide", Part { x: Some(40.0), ..Part::default() })]);
    check("fitted and moved off the edge", &off, 0.0, |x, y| if x >= 48 { [0, 1, 2].map(|c| wide_px[(y * 48 + x - 48) * 3 + c] as f64) } else { as_f(px(&below, x, y)) });

    // Fill: one scale for both directions, 64 x 48, the top and bottom six rows outside the canvas. Nothing below shows.
    let fill = with(&mut ws, &[part("wide", Part { x: Some(0.0), framing: Some(Framing::Fill), ..Part::default() })]);
    check("4:3 filled", &fill, 1.0, |x, y| sampled(&wide_px, 48, 36, (x as f64 + 0.5) * 0.75, (y as f64 + 6.5) * 0.75));
    assert_eq!((clip(&mut ws, "wide").transform, under_spans(&mut ws)), (None, vec![]), "a filled clip with no transform covers the canvas");

    // Fill at half size: the whole filled picture, 32 x 24, with the rows that overflowed at full size.
    let small = with(&mut ws, &[part("wide", Part { scale: Some(0.5), ..Part::default() })]);
    check("filled at half size", &small, 1.0, |x, y| {
        if (16..48).contains(&x) && (6..30).contains(&y) {
            sampled(&wide_px, 48, 36, (2.0 * x as f64 - 31.0) * 0.75, (2.0 * y as f64 - 11.0) * 0.75)
        } else {
            as_f(px(&below, x, y))
        }
    });
    // Its top row is the top of the source, which the canvas cut off at full size.
    let top_of_source = sampled(&wide_px, 48, 36, 24.75, 0.75);
    assert!((0..3).all(|c| (px(&small, 32, 6)[c] as f64 - top_of_source[c]).abs() <= 1.0), "{:?} against {top_of_source:?}", px(&small, 32, 6));
    assert_eq!(under_spans(&mut ws), vec!["under".to_string()]);

    // An upright source fitted: 16 x 32 becomes 18 x 36 in the middle, bars at the sides.
    let upright = with(&mut ws, &[Op::RemoveClip { id: "wide".into(), alone: false }, framed("tall", &tall, Some(Framing::Fit))]);
    check("upright fitted", &upright, 1.0, |x, y| if (23..41).contains(&x) { sampled(&tall_px, 16, 32, (x as f64 - 22.5) * 16.0 / 18.0, (y as f64 + 0.5) * 32.0 / 36.0) } else { as_f(px(&below, x, y)) });
    check("the bars beside it", &upright, 0.0, |x, y| if (23..41).contains(&x) { as_f(px(&upright, x, y)) } else { as_f(px(&below, x, y)) });
    assert_eq!(ws.history_list(P).unwrap().last().unwrap().ops[1], framed("tall", &tall, Some(Framing::Fit)), "add_clip keeps the framing it was given");
    // Filled, it covers the canvas: 64 x 128, the middle 36 rows of it.
    let upright_filled = with(&mut ws, &[part("tall", Part { framing: Some(Framing::Fill), ..Part::default() })]);
    check("upright filled", &upright_filled, 1.0, |x, y| sampled(&tall_px, 16, 32, (x as f64 + 0.5) / 4.0, (y as f64 + 46.5) / 4.0));
    // Turned a quarter, the filled upright picture lies across the canvas, 128 wide: only the canvas cuts it.
    let lying = with(&mut ws, &[part("tall", Part { rotation: Some(90.0), ..Part::default() })]);
    check("upright filled and turned", &lying, 1.0, |x, y| sampled(&tall_px, 16, 32, (y as f64 + 14.5) / 4.0, (95.5 - x as f64) / 4.0));

    // A source with the canvas's own shape is the same picture under every framing, and hides what is below.
    let same = with(&mut ws, &[Op::RemoveClip { id: "tall".into(), alone: false }, framed("top", &top, Some(Framing::Fit))]);
    assert_eq!((clip(&mut ws, "top").framing, under_spans(&mut ws)), (Some(Framing::Fit), vec![]));
    let filled = with(&mut ws, &[part("top", Part { framing: Some(Framing::Fill), ..Part::default() })]);
    let pulled = with(&mut ws, &[part("top", Part { framing: Some(Framing::Stretch), ..Part::default() })]);
    assert!(same == filled && filled == pulled);
    assert_eq!(clip(&mut ws, "top").framing, None);

    // A title over a fitted clip is drawn over picture and bars alike, and changes nothing else.
    let before_title = with(&mut ws, &[Op::RemoveClip { id: "top".into(), alone: false }, framed("wide", &wide, Some(Framing::Fit))]);
    assert_eq!(before_title, fit);
    let font = ws.asset_import(P, "Inter-Bold.otf", AssetKind::Font).unwrap().hash;
    let titled = with(&mut ws, &[Op::AddTitle { id: Some("t".into()), index: None, text: "HI".into(), font, size_px: 16.0, x: 2.0, y: 26.0, align: Align::Left, color: "#ffffff".into(), opacity: 1.0, tracking_px: 0.0 }]);
    let ink = ws.layer_inspect(P, "t", None).unwrap().ink_bounds.expect("the title has ink");
    assert!(ink.x0 < 8 && ink.x1 > 8, "the title lies across the left bar and the picture: {ink:?}");
    let mut changed = 0;
    for y in 0..H {
        for x in 0..W {
            let inside = (ink.x0 as usize..ink.x1 as usize).contains(&x) && (ink.y0 as usize..ink.y1 as usize).contains(&y);
            if !inside {
                assert_eq!(px(&titled, x, y), px(&fit, x, y), "({x}, {y}) is outside the title");
            } else if px(&titled, x, y) != px(&fit, x, y) {
                changed += 1;
            }
        }
    }
    assert!(changed > 10, "the title is drawn: {changed} pixels");

    // Framing is refused on sound, and an unknown one never gets in.
    let sound_free = ws.edit_apply(P, head.get(), &[Op::AddClip { id: Some("s".into()), media: wide.clone(), stream: Stream::Audio, track: Some(0), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing: Some(Framing::Fit), still: false, clear: false, sound: None, link: None }], None, None).unwrap_err();
    assert!(sound_free.code == Code::InvalidOp && sound_free.message.contains("framing needs a video clip"), "{}", sound_free.message);

    // Two halves of a cut keep the framing; they join again only while they are drawn alike.
    let cut = ws.edit_apply(P, head.get(), &[Op::SplitClip { id: "wide".into(), at: Some(t(1, 2)), frame: None, new_id: Some("wide-b".into()), source_in: None, alone: false, links: None }], None, None).unwrap();
    assert_eq!((clip(&mut ws, "wide").framing, clip(&mut ws, "wide-b").framing), (Some(Framing::Fit), Some(Framing::Fit)));
    assert_eq!(frame(&mut ws, K), titled);
    let e = ws.edit_apply(P, cut.revision, &[part("wide-b", Part { framing: Some(Framing::Fill), ..Part::default() }), Op::JoinClips { id: "wide".into(), next: "wide-b".into(), alone: false, link: None }], None, None).unwrap_err();
    assert!(e.message.contains("not drawn alike"), "{}", e.message);
    let joined = ws.edit_apply(P, cut.revision, &[Op::JoinClips { id: "wide".into(), next: "wide-b".into(), alone: false, link: None }], None, None).unwrap();
    assert_eq!(clip(&mut ws, "wide").framing, Some(Framing::Fit));

    // With the frame cache: the same pixels as a clean render, and a change of framing alone is seen.
    drop(ws);
    let mut ws = Workspace::with_cache(&root.0, CacheConfig::default()).unwrap();
    assert_eq!(frame(&mut ws, K), titled);
    assert_eq!(frame(&mut ws, K), titled, "from the cache");
    let refilled = ws.edit_apply(P, joined.revision, &[part("wide", Part { framing: Some(Framing::Fill), ..Part::default() })], None, None).unwrap();
    assert_ne!(frame(&mut ws, K), titled);
    assert!(ws.render_verify(P, None, None, None).unwrap().identical);
    let compared = ws.render_compare(P, joined.revision, refilled.revision, None, None).unwrap();
    assert_eq!(serde_json::to_value(&compared).unwrap()["unexpected_frames"], json!([]), "a change of framing is a reason for frames to differ");
    assert_eq!(ws.project_replay(P).unwrap().head_revision, refilled.revision);
    let export = serde_json::to_string(&ws.timeline_export(P, "cut.otio", None, false, false).unwrap()).unwrap();
    assert!(export.contains("the framing of this clip"), "{export}");
    // No clip that is framed is also said to be stretched.
    fn notes(v: &serde_json::Value, out: &mut Vec<(String, String)>) {
        match v {
            serde_json::Value::Object(o) => {
                if let (Some(item), Some(note)) = (o.get("item").and_then(|i| i.as_str()), o.get("note").and_then(|n| n.as_str())) {
                    out.push((item.to_string(), note.to_string()));
                }
                o.values().for_each(|v| notes(v, out));
            }
            serde_json::Value::Array(a) => a.iter().for_each(|v| notes(v, out)),
            _ => {}
        }
    }
    let mut all = Vec::new();
    notes(&serde_json::from_str(&export).unwrap(), &mut all);
    let framed: Vec<String> = ws.project_status(P, None).unwrap().state.timeline.unwrap().clips.into_iter().filter(|c| c.framing.is_some()).map(|c| c.id).collect();
    assert!(!framed.is_empty() && all.iter().any(|(item, _)| framed.contains(item)));
    assert!(!all.iter().any(|(item, note)| framed.contains(item) && note.contains("stretches")), "{all:?}");
}
