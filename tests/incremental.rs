//! End-to-end checks of M2c, "incremental rendering": composited frames are
//! kept by the content that decides them and reused across revisions,
//! branches, ranges and restarts, and a layer can be blurred.
//!
//! Every claim about reuse is checked against a clean render: the same range
//! drawn from the project alone, with the frame cache neither read nor
//! written. The sequence has two shots, each with its own moving headline, a
//! blur, and layers that overlap. Everything runs on a quarter-size canvas
//! (480 × 270, four seconds). Needs ffmpeg and a graphics adapter.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};
use tomada::{AssetKind, CacheConfig, Code, Op, RangeRender, RenderMode, Time, Workspace};

#[path = "../examples/make_media.rs"]
mod make_media;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures");
const FONT: &str = "Inter-Bold.otf";
const RULE: &str = "underline.svg";
const PLATE: &str = "plate.mp4";
const P: &str = "two-shots.toma";

const WIDTH: u32 = 480;
const HEIGHT: u32 = 270;
const FPS: i64 = 30;
const FRAMES: i64 = 120;
/// The second shot starts here.
const CUT: i64 = 60;
/// The first shot's headline and rule are on screen for these frames.
const ONE: [i64; 2] = [6, 54];
/// The second shot's headline is on screen for these.
const TWO: [i64; 2] = [66, 114];
/// The first headline's blur: this many pixels at its first frame, gone after `SHARP` frames.
const BLUR: f64 = 6.0;
const SHARP: i64 = 18;

/// A fresh workspace root holding the public fixtures and a generated plate. Removed on drop.
struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-incremental-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(format!("{FIXTURES}/fonts/{FONT}"), dir.join(FONT)).unwrap();
        std::fs::copy(format!("{FIXTURES}/{RULE}"), dir.join(RULE)).unwrap();
        make_media::plate(&dir, WIDTH, HEIGHT, (FRAMES / FPS) as u32);
        Root(dir.canonicalize().unwrap())
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A minimal MCP client over a child process's stdio.
struct Mcp {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
}

impl Mcp {
    fn start(root: &Path, flags: &[&str]) -> Mcp {
        let mut child =
            Command::new(env!("CARGO_BIN_EXE_tomada-mcp")).arg("--root").arg(root).args(flags).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("start tomada-mcp");
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut mcp = Mcp { child, stdin, stdout, next_id: 1 };
        let init = mcp.request("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "incremental", "version": "0" } }));
        assert_eq!(init["result"]["serverInfo"]["contract"], tomada::CONTRACT_VERSION);
        mcp.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        mcp
    }
    fn send(&mut self, msg: &Value) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{msg}").unwrap();
        stdin.flush().unwrap();
    }
    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).expect("one JSON reply per line");
        assert_eq!(reply["id"], id);
        reply
    }
    fn call(&mut self, tool: &str, args: Value) -> Value {
        let reply = self.request("tools/call", json!({ "name": tool, "arguments": args }));
        let result = &reply["result"];
        assert!(result.is_object(), "{tool}: {reply}");
        assert_eq!(result["isError"], false, "{tool} failed: {}", result["structuredContent"]);
        result["structuredContent"].clone()
    }
    fn stop(mut self) {
        drop(self.stdin.take());
        assert!(self.child.wait().unwrap().success());
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

// ------------------------------------------------------------------ the sequence

/// `n` frames as exact seconds.
fn fr(n: i64) -> String {
    Time::new(n, FPS).unwrap().to_string()
}

fn track(amount: f64, start: i64, duration: i64, stagger: i64, ease: Value) -> Value {
    json!({ "amount": amount, "start": fr(start), "duration": fr(duration), "stagger": fr(stagger), "ease": ease })
}

/// The first headline lands out of depth, letter by letter, and comes into focus.
fn title_motion(blur: bool) -> Value {
    let mut motion = json!({
        "start": fr(ONE[0]), "duration": fr(ONE[1] - ONE[0]),
        "depth": { "base": 300.0, "tracks": [track(-300.0, 0, 12, 2, json!({ "out": 3 }))] },
        "opacity": { "base": 0.0, "tracks": [track(1.0, 0, 12, 2, json!("linear"))] },
        "squash": { "base": 1.0, "tracks": [track(-0.32, 12, 9, 2, json!({ "wobble": { "cycles": 1.0 } }))] },
        "projection": { "vanish_x": 240.0, "vanish_y": 135.0, "focal": 250.0 },
    });
    if blur {
        motion["blur"] = json!({ "base": BLUR, "tracks": [track(-BLUR, 0, SHARP, 0, json!("linear"))] });
    }
    motion
}

/// Two shots cut from one plate, with one sound under both. Paint order: the
/// rule, the first headline over it, the second headline, and a translucent
/// line that lies across the first headline for the whole film.
fn sequence(plate: &str, font: &str, rule: &str) -> Value {
    json!([
        { "op": "add_clip", "id": "one", "media": plate, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": 2 },
        { "op": "add_clip", "id": "two", "media": plate, "stream": "video", "track": 1, "start": 2, "source_in": 2, "duration": 2 },
        { "op": "add_clip", "id": "tone", "media": plate, "stream": "audio", "start": 0, "duration": 4 },
        { "op": "add_vector", "id": "rule", "svg": rule, "x": 0, "y": -18, "scale": 0.25,
          "motion": { "start": fr(ONE[0]), "duration": fr(ONE[1] - ONE[0]), "trim": { "base": 0.0, "tracks": [track(1.0, 4, 20, 0, json!("linear"))] } } },
        { "op": "add_text", "id": "title", "text": "MOTION", "font": font, "size_px": 44, "x": 240, "y": 150, "align": "center", "motion": title_motion(true) },
        { "op": "add_text", "id": "second", "text": "SECOND", "font": font, "size_px": 40, "x": 240, "y": 140, "align": "center", "color": "#ffd166",
          "motion": { "start": fr(TWO[0]), "duration": fr(TWO[1] - TWO[0]),
                      "tracking": { "base": 0.0, "tracks": [track(8.0, 0, 30, 0, json!("linear"))] },
                      "blur": { "base": 2.5 } } },
        { "op": "add_text", "id": "shade", "text": "OVERLAP", "font": font, "size_px": 40, "x": 244, "y": 158, "align": "center", "color": "#ff5a36", "opacity": 0.5 },
    ])
}

fn ops(v: Value) -> Vec<Op> {
    serde_json::from_value(v).expect("operations")
}

/// Create the project and commit the sequence as revision 1.
fn build(ws: &mut Workspace) {
    ws.project_create_timeline(P, WIDTH, HEIGHT, Time::int(FPS), None).unwrap();
    let plate = ws.media_import(P, PLATE).unwrap().hash;
    let font = ws.asset_import(P, FONT, AssetKind::Font).unwrap().hash;
    let rule = ws.asset_import(P, RULE, AssetKind::Svg).unwrap().hash;
    assert_eq!(ws.edit_apply(P, 0, &ops(sequence(&plate, &font, &rule)), None, None).unwrap().revision, 1);
}

fn commit(ws: &mut Workspace, v: Value) -> i64 {
    let head = ws.project_status(P, None).unwrap().head_revision;
    ws.edit_apply(P, head, &ops(v), None, None).unwrap().revision
}

fn runs(pairs: &[[i64; 2]]) -> Vec<[i64; 2]> {
    pairs.to_vec()
}

/// Render a revision incrementally and from the project alone, and require
/// the same frames, the same sound and the same encoded file. Returns the
/// incremental render.
fn same_as_clean(ws: &mut Workspace, revision: i64, name: &str) -> RangeRender {
    let before = ws.cache_status();
    let clean = ws.render_range_clean(P, &format!("{name}-clean.mkv"), Some(revision), None, None, false, true).unwrap();
    let untouched = ws.cache_status();
    assert_eq!((untouched.hits, untouched.stored, untouched.entries), (before.hits, before.stored, before.entries), "a clean render neither reads nor fills the cache");
    assert_eq!((clean.reuse.mode, clean.reuse.reused), (RenderMode::Clean, 0));
    let incremental = ws.render_range(P, &format!("{name}.mkv"), Some(revision), None, None, false, true).unwrap();
    assert_eq!(incremental.reuse.mode, RenderMode::Incremental);
    let (got, want) = (incremental.frame_hashes.as_ref().unwrap(), clean.frame_hashes.as_ref().unwrap());
    let wrong: Vec<usize> = (0..want.len()).filter(|i| got.get(*i) != Some(&want[*i])).collect();
    assert!(wrong.is_empty() && got.len() == want.len(), "{name}: frames {wrong:?} differ from the clean render");
    assert_eq!(incremental.audio_sha256, clean.audio_sha256, "{name}: sound");
    assert_eq!(incremental.file_sha256, clean.file_sha256, "{name}: the encoded file");
    assert_eq!(incremental.reuse.reused + incremental.reuse.rendered + incremental.reuse.direct, incremental.end_frame - incremental.first_frame);
    incremental
}

// ------------------------------------------------------------------ reuse across revisions

/// The roadmap's exit test. A preview that reuses cached frames is the clean
/// render, frame for frame, with blur, motion and overlapping layers on
/// screen. An edit to one shot draws that shot again and reuses the other.
#[test]
fn an_edit_redraws_its_own_shot_and_reuses_the_other() {
    let root = Root::new("shots");
    let mut ws = Workspace::new(root.path()).unwrap();
    build(&mut ws);

    // What is on screen is what the test means to exercise.
    let blurred = ws.layer_inspect_at(P, "title", Some(1), ONE[0] + 6).unwrap();
    let sharp = ws.layer_inspect_at(P, "title", Some(1), ONE[0] + SHARP + 6).unwrap();
    let blur_at = |local: i64| BLUR - BLUR * (local as f64 / SHARP as f64).clamp(0.0, 1.0);
    assert!((blurred.motion.as_ref().unwrap().blur_px.unwrap() - blur_at(6)).abs() < 1e-12);
    assert_eq!(sharp.motion.as_ref().unwrap().blur_px, Some(0.0));
    let (title, shade) = (sharp.ink_bounds.unwrap(), ws.layer_inspect(P, "shade", Some(1)).unwrap().ink_bounds.unwrap());
    assert!(title.x0 < shade.x1 && shade.x0 < title.x1 && title.y0 < shade.y1 && shade.y0 < title.y1, "the translucent line lies across the headline: {title:?} {shade:?}");
    let rule = ws.layer_inspect_at(P, "rule", Some(1), ONE[1] - 1).unwrap().ink_bounds.unwrap();
    let soft = blurred.ink_bounds.unwrap();
    let outline = blurred.outline_bounds.unwrap();
    assert!(soft.y1 > rule.y0 && soft.y1 as f64 > outline.y1 + 3.0 && (soft.y0 as f64) < outline.y0 - 3.0, "the blur spreads the headline past its outlines and down over the rule: {soft:?} {outline:?} {rule:?}");

    // Cold: nothing to reuse. Every frame is composited, since the translucent line is on all of them.
    let cold = ws.render_range(P, "cold.mkv", Some(1), None, None, false, true).unwrap();
    assert_eq!((cold.reuse.mode, cold.reuse.reused, cold.reuse.rendered, cold.reuse.direct), (RenderMode::Incremental, 0, FRAMES, 0));
    assert_eq!(cold.reuse.rendered_frames, runs(&[[0, FRAMES]]));
    let status = ws.cache_status();
    assert_eq!((status.enabled, status.entries, status.stored, status.hits), (true, FRAMES as u64, FRAMES as u64, 0));
    assert!(status.path.as_ref().unwrap().starts_with(root.path().to_str().unwrap()), "the cache is inside the workspace root by default");

    // Warm: everything reused, and still the clean render.
    let warm = same_as_clean(&mut ws, 1, "warm");
    assert_eq!((warm.reuse.reused, warm.reuse.rendered), (FRAMES, 0));
    assert_eq!(warm.reuse.reused_frames, runs(&[[0, FRAMES]]));
    assert_eq!((warm.frames_sha256, warm.file_sha256, &warm.adapter), (cold.frames_sha256.clone(), cold.file_sha256.clone(), &cold.adapter));

    // Change the second shot's headline. Only the frames it is on are drawn again.
    let longer = commit(&mut ws, json!([{ "op": "edit_text", "id": "second", "start": 6, "end": 6, "text": "S" }]));
    let edited = same_as_clean(&mut ws, longer, "second-shot");
    assert_eq!(edited.reuse.rendered_frames, runs(&[TWO]), "the changed shot is drawn again");
    assert_eq!(edited.reuse.reused_frames, runs(&[[0, TWO[0]], [TWO[1], FRAMES]]), "the other shot and the frames round the headline are reused");
    let (before, after) = (cold.frame_hashes.as_ref().unwrap(), edited.frame_hashes.as_ref().unwrap());
    let differing: Vec<i64> = (0..FRAMES).filter(|k| before[*k as usize] != after[*k as usize]).collect();
    assert!(differing.len() >= 40 && differing.iter().all(|k| (TWO[0]..TWO[1]).contains(k)), "the edit shows in the second headline's frames only: {differing:?}");

    // Change the first shot's headline. Its frames are drawn again; the second shot,
    // drawn a moment ago for another revision, is reused.
    let recoloured = commit(&mut ws, json!([{ "op": "update_text", "id": "title", "color": "#90eed1" }]));
    let first = same_as_clean(&mut ws, recoloured, "first-shot");
    assert_eq!(first.reuse.rendered_frames, runs(&[ONE]));
    assert_eq!(first.reuse.reused_frames, runs(&[[0, ONE[0]], [ONE[1], FRAMES]]));
    assert!(CUT > ONE[1] && CUT < TWO[0], "each headline stays inside its own shot");

    // Undo makes a new revision with an old state: nothing is drawn.
    let undone = ws.edit_undo(P, recoloured).unwrap().revision;
    assert_eq!(ws.project_status(P, Some(undone)).unwrap().state_hash, ws.project_status(P, Some(longer)).unwrap().state_hash);
    let back = same_as_clean(&mut ws, undone, "undone");
    assert_eq!((back.reuse.reused, back.reuse.rendered), (FRAMES, 0));
    assert_eq!(back.frame_hashes, edited.frame_hashes);

    // Another version, branched from the first: a different trim on the rule.
    // The rule's frames are drawn; the rest comes from what the main line drew.
    ws.branch_create(P, "alt", 1).unwrap();
    let quicker = json!([{ "op": "set_motion", "layer": "rule", "motion": { "start": fr(ONE[0]), "duration": fr(ONE[1] - ONE[0]), "trim": { "base": 0.0, "tracks": [track(1.0, 0, 10, 0, json!("linear"))] } } }]);
    let alt = ws.edit_apply_on(P, "alt", 1, &ops(quicker), None, None).unwrap().revision;
    let branch = same_as_clean(&mut ws, alt, "branch");
    assert_eq!(branch.reuse.rendered_frames, runs(&[ONE]));
    assert_eq!(branch.reuse.reused, FRAMES - (ONE[1] - ONE[0]));

    // The same check as one call, and the comparison of two revisions agrees with a clean one.
    let verified = ws.render_verify(P, Some(alt), None, None).unwrap();
    assert!(verified.identical && verified.mismatched_frames.is_empty(), "{verified:?}");
    assert_eq!((verified.reuse.reused, verified.reuse.rendered, &verified.incremental_frames_sha256), (FRAMES, 0, &verified.clean_frames_sha256));
    assert_eq!(verified.incremental_frames_sha256, branch.frames_sha256);
    let (reused, clean) = (ws.render_compare(P, 1, longer, None, None).unwrap(), ws.render_compare_clean(P, 1, longer, None, None).unwrap());
    assert_eq!((reused.a_reuse.rendered, reused.b_reuse.rendered, clean.a_reuse.mode, clean.a_reuse.rendered), (0, 0, RenderMode::Clean, FRAMES));
    assert_eq!((&reused.differing_frames, &reused.affected_frames, &reused.unexpected_frames, reused.audio_identical), (&clean.differing_frames, &clean.affected_frames, &clean.unexpected_frames, clean.audio_identical));
    assert!(reused.audio_identical && !reused.differing_frames.is_empty() && reused.differing_frames.iter().all(|r| r[0] >= TWO[0] && r[1] <= TWO[1]));
    assert_eq!(ws.cache_status().rejected, 0);
}

// ------------------------------------------------------------------ time, source and sound

/// Moving a clip, changing what part of the source it plays and changing the
/// sound each leave the incremental render equal to the clean one. A frame is
/// reused exactly when its picture is the same, wherever on the timeline it
/// now sits.
#[test]
fn time_source_and_sound_edits_never_serve_a_stale_frame() {
    let root = Root::new("edits");
    let mut ws = Workspace::new(root.path()).unwrap();
    build(&mut ws);
    let original = ws.render_range(P, "original.mkv", Some(1), None, None, false, true).unwrap();
    assert_eq!(original.reuse.rendered, FRAMES);

    // Time: the second shot starts six frames earlier, over the end of the first.
    let moved = commit(&mut ws, json!([{ "op": "move_clip", "id": "two", "delta_frames": -6 }]));
    let earlier = same_as_clean(&mut ws, moved, "moved");
    // The sound still runs to the end, so the film is as long; its last six frames have no picture.
    let end = FRAMES - 6;
    assert_eq!((earlier.end_frame, earlier.video.last().map(|v| (v.first_frame, v.clip.clone()))), (FRAMES, Some((end, None))));
    // Frames 54..60 now show the plate frames that 60..66 showed, with the same
    // layers over them (neither headline is on screen there): the same pictures
    // at new places. From 60 on every frame pairs a plate frame with a headline
    // pose it was never drawn with. The frames without a picture are all the
    // one frame, drawn once.
    assert_eq!(earlier.reuse.reused_frames, runs(&[[0, CUT], [end + 1, FRAMES]]));
    assert_eq!(earlier.reuse.rendered_frames, runs(&[[CUT, end + 1]]));
    let (was, now) = (original.frame_hashes.as_ref().unwrap(), earlier.frame_hashes.as_ref().unwrap());
    for k in 54..60 {
        assert_eq!(now[k], was[k + 6], "frame {k} is the picture frame {} was", k + 6);
        assert_ne!(now[k], was[k], "frame {k} is not what it was");
    }
    let compared = ws.render_compare(P, 1, moved, None, None).unwrap();
    let clean = ws.render_compare_clean(P, 1, moved, None, None).unwrap();
    assert_eq!((&compared.differing_frames, &compared.affected_frames, &compared.unexpected_frames), (&clean.differing_frames, &clean.affected_frames, &clean.unexpected_frames));
    assert!(compared.audio_identical, "moving the picture leaves the sound alone");

    // Source: the first shot plays the plate from half a second in.
    let plate = ws.project_status(P, None).unwrap().media[0].hash.clone();
    let slipped = commit(
        &mut ws,
        json!([{ "op": "remove_clip", "id": "one" }, { "op": "add_clip", "id": "one", "media": plate, "stream": "video", "track": 0, "start": 0, "source_in": "1/2", "duration": 2 }]),
    );
    let slip = same_as_clean(&mut ws, slipped, "slipped");
    assert_eq!(slip.reuse.rendered_frames, runs(&[[0, 54]]), "every frame of the first shot shows another source frame");
    assert_eq!(slip.reuse.reused_frames, runs(&[[54, FRAMES]]), "the second shot is untouched");
    assert!((0..54).all(|k| slip.frame_hashes.as_ref().unwrap()[k] != now[k]));

    // Sound: the tone plays from half a second in and stops a second early, which
    // also ends the film with the picture. No frame is drawn, and the sound is
    // the new sound: it is mixed from the source on every render.
    let retuned = commit(
        &mut ws,
        json!([{ "op": "remove_clip", "id": "tone" }, { "op": "add_clip", "id": "tone", "media": plate, "stream": "audio", "start": 0, "source_in": "1/2", "duration": 3 }]),
    );
    let sound = same_as_clean(&mut ws, retuned, "retuned");
    assert_eq!((sound.end_frame, sound.reuse.reused, sound.reuse.rendered), (end, end, 0));
    assert_eq!(sound.frame_hashes.as_ref().unwrap()[..], slip.frame_hashes.as_ref().unwrap()[..end as usize]);
    assert_ne!(sound.audio_sha256, slip.audio_sha256);
    let (same_start, _) = (ws.render_range(P, "a.mkv", Some(slipped), None, Some(Time::int(1)), false, false).unwrap(), ());
    assert_ne!(ws.render_range(P, "b.mkv", Some(retuned), None, Some(Time::int(1)), false, false).unwrap().audio_sha256, same_start.audio_sha256, "the first second already sounds different");

    // The file behind the clips changes on disk. Cached frames of the old file
    // are not handed out as if nothing had happened: the render is refused,
    // exactly as a clean one is.
    let file = root.path().join(PLATE);
    let bytes = std::fs::read(&file).unwrap();
    std::fs::write(&file, [&bytes[..], b"changed"].concat()).unwrap();
    for clean in [false, true] {
        let refused = if clean { ws.render_range_clean(P, "gone.mkv", None, None, None, false, false) } else { ws.render_range(P, "gone.mkv", None, None, None, false, false) }.unwrap_err();
        assert_eq!(refused.code, Code::NotFound, "{refused:?}");
        assert!(refused.message.contains("has changed"), "{refused:?}");
    }
    assert_eq!(ws.render_frame_png(P, "gone.png", None, 3, false).unwrap_err().code, Code::NotFound);
    std::fs::write(&file, &bytes).unwrap();
    let restored = ws.render_range(P, "restored.mkv", None, None, None, false, false).unwrap();
    assert_eq!((restored.reuse.rendered, &restored.frames_sha256, &restored.audio_sha256), (0, &sound.frames_sha256, &sound.audio_sha256));
}

// ------------------------------------------------------------------ ranges, seeks and restarts

/// A range preview, a single frame and a whole render share their frames, in
/// whatever order they are asked for, in this process and the next.
#[test]
fn ranges_seeks_and_restarts_share_frames() {
    let root = Root::new("ranges");
    let mut ws = Workspace::new(root.path()).unwrap();
    build(&mut ws);
    let t = |n: i64| Some(Time::new(n, FPS).unwrap());

    let part = ws.render_range(P, "part.mkv", Some(1), t(30), t(50), false, true).unwrap();
    assert_eq!((part.first_frame, part.end_frame, part.reuse.rendered, part.reuse.reused), (30, 50, 20, 0));
    // A frame inside the range is already there; one outside is drawn and kept.
    let inside = ws.render_frame_png(P, "f40.png", Some(1), 40, false).unwrap();
    let outside = ws.render_frame_png(P, "f70.png", Some(1), 70, false).unwrap();
    assert_eq!((inside.reuse.as_ref().unwrap().reused, outside.reuse.as_ref().unwrap().rendered), (1, 1));
    assert_eq!(inside.pixels_sha256, part.frame_hashes.as_ref().unwrap()[10]);
    assert_eq!(ws.render_frame_png_clean(P, "f40-clean.png", Some(1), 40, false).unwrap().file_sha256, inside.file_sha256);
    assert_eq!(ws.render_frame_pixels(P, Some(1), 40).unwrap().1, ws.render_frame_pixels_clean(P, Some(1), 40).unwrap().1);

    // The whole film reuses both and is the clean render.
    let whole = same_as_clean(&mut ws, 1, "whole");
    assert_eq!(whole.reuse.reused_frames, runs(&[[30, 50], [70, 71]]));
    assert_eq!(whole.reuse.rendered, FRAMES - 21);
    assert_eq!(whole.frame_hashes.as_ref().unwrap()[30..50], part.frame_hashes.as_ref().unwrap()[..]);
    // The range again, now wholly from the cache: the same file as a clean render of the range.
    let again = ws.render_range(P, "part-again.mkv", Some(1), t(30), t(50), false, false).unwrap();
    let clean = ws.render_range_clean(P, "part-clean.mkv", Some(1), t(30), t(50), false, false).unwrap();
    assert_eq!((again.reuse.reused, &again.file_sha256, &again.file_sha256), (20, &part.file_sha256, &clean.file_sha256));

    // A new process finds the frames on disk.
    drop(ws);
    let mut reopened = Workspace::new(root.path()).unwrap();
    assert_eq!(reopened.cache_status().entries, FRAMES as u64);
    let warm = reopened.render_range(P, "reopened.mkv", Some(1), None, None, false, true).unwrap();
    assert_eq!((warm.reuse.reused, warm.reuse.rendered, &warm.file_sha256), (FRAMES, 0, &whole.file_sha256));

    // A workspace without a cache draws everything and gets the same film.
    let mut plain = Workspace::without_cache(root.path()).unwrap();
    let drawn = plain.render_range(P, "plain.mkv", Some(1), None, None, false, true).unwrap();
    assert_eq!((drawn.reuse.mode, drawn.reuse.rendered, &drawn.file_sha256), (RenderMode::Clean, FRAMES, &whole.file_sha256));
    let status = plain.cache_status();
    assert!(!status.enabled && status.note.is_some() && status.path.is_none());
    assert!(plain.render_verify(P, Some(1), t(0), t(10)).unwrap().identical);
    assert_eq!(plain.project_replay(P).unwrap().revisions_verified, 2);
}

// ------------------------------------------------------------------ the store

fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for shard in std::fs::read_dir(dir).unwrap().flatten().filter(|s| s.path().is_dir()) {
        found.extend(std::fs::read_dir(shard.path()).unwrap().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "frame")));
    }
    found.sort();
    found
}

/// The cache never grows past its limit, and an entry that is damaged is
/// drawn again instead of shown.
#[test]
fn the_cache_stays_within_its_limit_and_drops_damaged_entries() {
    let root = Root::new("store");
    let mut ws = Workspace::new(root.path()).unwrap();
    build(&mut ws);
    let clean = ws.render_range_clean(P, "clean.mkv", Some(1), None, None, false, true).unwrap();
    let cold = ws.render_range(P, "cold.mkv", Some(1), None, None, false, true).unwrap();
    assert_eq!(cold.frame_hashes, clean.frame_hashes);
    let full = ws.cache_status();
    let dir = PathBuf::from(full.path.clone().unwrap());
    assert_eq!((full.entries, entries(&dir).len()), (FRAMES as u64, FRAMES as usize));
    assert_eq!(full.bytes, entries(&dir).iter().map(|p| p.metadata().unwrap().len()).sum::<u64>());
    assert!(dir.join("CACHEDIR.TAG").exists());

    // Damage three entries in three ways: cut one short, flip a bit in one, and
    // put one frame's pixels under another frame's name.
    let files = entries(&dir);
    let short = std::fs::read(&files[3]).unwrap();
    std::fs::write(&files[3], &short[..short.len() / 2]).unwrap();
    let mut flipped = std::fs::read(&files[40]).unwrap();
    let middle = flipped.len() / 2;
    flipped[middle] ^= 0x10;
    std::fs::write(&files[40], &flipped).unwrap();
    std::fs::copy(&files[80], &files[81]).unwrap();
    let healed = ws.render_range(P, "healed.mkv", Some(1), None, None, false, true).unwrap();
    assert_eq!(healed.frame_hashes, clean.frame_hashes, "a damaged entry is never shown");
    assert_eq!((healed.reuse.rendered, healed.reuse.reused, &healed.file_sha256), (3, FRAMES - 3, &clean.file_sha256));
    let status = ws.cache_status();
    assert_eq!((status.rejected, status.entries), (3, FRAMES as u64), "each was deleted, drawn and stored again");
    assert!(ws.render_verify(P, Some(1), None, None).unwrap().identical);

    // A cache a sixth of the size the film needs: it stays under its limit,
    // reuses what it could keep, and the film is still the clean render.
    let limit = full.bytes / 6;
    let small = root.path().join("small-cache");
    let mut tight = Workspace::with_cache(root.path(), CacheConfig { dir: Some(small.clone()), max_bytes: limit }).unwrap();
    let first = tight.render_range(P, "tight-1.mkv", Some(1), None, None, false, true).unwrap();
    let status = tight.cache_status();
    assert!(status.bytes <= limit && status.entries > 0 && status.entries < FRAMES as u64, "{status:?}");
    assert_eq!(status.bytes, entries(&small).iter().map(|p| p.metadata().unwrap().len()).sum::<u64>());
    let second = tight.render_range(P, "tight-2.mkv", Some(1), None, None, false, true).unwrap();
    assert!(second.reuse.reused > 0 && second.reuse.rendered > 0, "{:?}", second.reuse);
    assert!(tight.cache_status().bytes <= limit);
    assert_eq!((&first.frame_hashes, &second.frame_hashes), (&clean.frame_hashes, &clean.frame_hashes));
    // The first frames were kept, and not pushed out by those after them.
    assert_eq!(second.reuse.reused_frames[0][0], 0);
    assert!(second.reuse.reused >= status.entries as i64, "{:?} of {} kept", second.reuse, status.entries);

    // Clearing deletes the frames and nothing else.
    let cleared = ws.cache_clear();
    assert_eq!((cleared.entries, cleared.bytes), (FRAMES as u64, ws.cache_status().bytes + cleared.bytes));
    assert_eq!((ws.cache_status().entries, entries(&dir).len()), (0, 0));
    let redrawn = ws.render_range(P, "redrawn.mkv", Some(1), None, None, false, true).unwrap();
    assert_eq!((redrawn.reuse.rendered, &redrawn.frame_hashes), (FRAMES, &clean.frame_hashes));
    assert_eq!(ws.project_replay(P).unwrap().revisions_verified, 2);

    // A cache directory that is a link out of the root is not followed.
    #[cfg(unix)]
    {
        let outside = std::env::temp_dir().join(format!("tomada-incremental-{}-outside", std::process::id()));
        std::fs::create_dir_all(&outside).unwrap();
        let inner = root.path().join("linked");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::copy(root.path().join(P), inner.join(P)).unwrap();
        std::os::unix::fs::symlink(&outside, inner.join(".tomada-cache")).unwrap();
        let mut linked = Workspace::new(&inner).unwrap();
        let status = linked.cache_status();
        assert!(!status.enabled && status.note.as_ref().unwrap().contains("outside the workspace root"), "{status:?}");
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "nothing was written through the link");
        let _ = std::fs::remove_dir_all(&outside);
    }
}

// ------------------------------------------------------------------ blur

const SMALL: (u32, u32) = (96, 64);

/// A root with two tiny clips made here: black, and a test pattern.
fn blur_root(name: &str) -> Root {
    let dir = std::env::temp_dir().join(format!("tomada-incremental-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (file, source) in [("black.mp4", "color=c=black:"), ("pattern.mp4", "testsrc2=")] {
        let input = format!("{source}size={}x{}:rate=30:duration=1", SMALL.0, SMALL.1);
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", &input, "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-threads", "1"])
            .arg(dir.join(file))
            .status()
            .expect("run ffmpeg");
        assert!(status.success());
    }
    Root(dir.canonicalize().unwrap())
}

/// The fraction of pixel `(x, y)` that an axis-aligned box covers.
fn coverage(b: [f64; 4], x: i64, y: i64) -> f64 {
    let side = |lo: f64, hi: f64, at: i64| (hi.min(at as f64 + 1.0) - lo.max(at as f64)).max(0.0);
    side(b[0], b[2], x) * side(b[1], b[3], y)
}

/// The test's own Gaussian, from the documentation: standard deviation
/// `sigma`, cut off at three of them, scaled to sum to one.
fn kernel(sigma: f64) -> Vec<f64> {
    let radius = (3.0 * sigma).ceil() as i64;
    let raw: Vec<f64> = (-radius..=radius).map(|i| (-(i * i) as f64 / (2.0 * sigma * sigma)).exp()).collect();
    let total: f64 = raw.iter().sum();
    raw.iter().map(|w| w / total).collect()
}

/// A box's coverage blurred, at one pixel. Ink off the canvas counts.
fn soft(b: [f64; 4], sigma: f64, x: i64, y: i64) -> f64 {
    let k = kernel(sigma);
    let r = (k.len() / 2) as i64;
    let mut sum = 0.0;
    for (j, wy) in k.iter().enumerate() {
        for (i, wx) in k.iter().enumerate() {
            sum += wx * wy * coverage(b, x + i as i64 - r, y + j as i64 - r);
        }
    }
    sum
}

fn svg_box(b: [f64; 4]) -> String {
    format!("M{} {}H{}V{}H{}Z", b[0], b[1], b[2], b[3], b[0])
}

/// The blur is a Gaussian of the layer with the standard deviation that was
/// asked for: checked pixel by pixel against the test's own convolution, on
/// black, over a picture, and at the edge of the canvas.
#[test]
fn a_blurred_layer_is_its_gaussian() {
    let root = blur_root("blur");
    let (w, h) = SMALL;
    let inside = [30.5, 20.25, 60.5, 38.75];
    std::fs::write(root.path().join("box.svg"), format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}"><path id="box" d="{}" fill="#3264c8" fill-opacity="0.5"/></svg>"##, svg_box(inside))).unwrap();
    let p = "blur.toma";
    let mut ws = Workspace::new(root.path()).unwrap();
    ws.project_create_timeline(p, w, h, Time::int(30), None).unwrap();
    let black = ws.media_import(p, "black.mp4").unwrap().hash;
    let pattern = ws.media_import(p, "pattern.mp4").unwrap().hash;
    let art = ws.asset_import(p, "box.svg", AssetKind::Svg).unwrap().hash;
    let mut head = 0;
    let mut edit = |ws: &mut Workspace, v: Value| {
        head = ws.edit_apply(p, head, &ops(v), None, None).unwrap().revision;
        head
    };
    let pixels = |ws: &mut Workspace, revision: i64, frame: i64| {
        let (cold, clean) = (ws.render_frame_pixels(p, Some(revision), frame).unwrap().1, ws.render_frame_pixels_clean(p, Some(revision), frame).unwrap().1);
        assert_eq!(cold, clean, "revision {revision} frame {frame}: incremental and clean");
        clean
    };
    let (color, alpha) = ([50.0, 100.0, 200.0], 0.5);
    // The layer laid over `under` after blurring: premultiplied source-over.
    // On black the engine's own arithmetic decides every level, and a pixel may
    // be one level off. Over a picture the adapter blends into an 8-bit target
    // with arithmetic of its own choosing, which may cost half a level more.
    let check = |what: &str, got: &[u8], under: &[u8], b: [f64; 4], sigma: f64| {
        let tolerance = if under.iter().all(|v| *v == 0) { 1.0 } else { 1.5 };
        let (mut worst, mut lit) = (0.0f64, 0);
        for y in 0..h as i64 {
            for x in 0..w as i64 {
                let at = (y * w as i64 + x) as usize * 3;
                let a = alpha * if sigma > 0.0 { soft(b, sigma, x, y) } else { coverage(b, x, y) };
                lit += usize::from(a > 0.02);
                for c in 0..3 {
                    let want = color[c] * a + under[at + c] as f64 * (1.0 - a);
                    worst = worst.max((got[at + c] as f64 - want).abs());
                }
            }
        }
        assert!(worst <= tolerance, "{what}: a pixel is {worst:.2} levels from the Gaussian");
        lit
    };
    let black_frame = vec![0u8; (w * h * 3) as usize];

    // No motion: the box as it is, on black.
    let plain = edit(&mut ws, json!([
        { "op": "add_clip", "id": "black", "media": black, "stream": "video", "track": 0, "start": 0, "duration": 1 },
        { "op": "add_vector", "id": "box", "svg": art, "x": 0, "y": 0 },
    ]));
    let crisp = pixels(&mut ws, plain, 0);
    let sharp_lit = check("no blur", &crisp, &black_frame, inside, 0.0);

    // A blur that changes over time: 4 px, then 1.5 px from frame 10 on, then none from frame 20 on.
    let step = |amount: f64, at: i64| json!({ "amount": amount, "start": Time::new(at, 30).unwrap().to_string(), "duration": 0, "ease": "linear" });
    let moving = edit(&mut ws, json!([{ "op": "set_motion", "layer": "box", "motion": { "blur": { "base": 4.0, "tracks": [step(-2.5, 10), step(-1.5, 20)] } } }]));
    for (frame, sigma) in [(0, 4.0), (9, 4.0), (10, 1.5), (19, 1.5)] {
        let seen = ws.layer_inspect_at(p, "box", Some(moving), frame).unwrap();
        assert_eq!(seen.motion.as_ref().unwrap().blur_px, Some(sigma), "frame {frame}");
        let lit = check(&format!("{sigma} px on black"), &pixels(&mut ws, moving, frame), &black_frame, inside, sigma);
        assert!(lit > sharp_lit, "the blur spreads the box");
        // Measured ink is the blurred ink: the box widened by the reach of the Gaussian.
        let (ink, reach) = (seen.ink_bounds.unwrap(), (3.0 * sigma).ceil() as u32);
        assert!(ink.x0 < 30 && ink.x0 >= 30 - reach && ink.x1 > 61 && ink.x1 <= 61 + reach, "{ink:?}");
    }
    // The same sum of ink: a blur moves light, it does not make or lose any.
    let total = |rgb: &[u8]| rgb.iter().map(|v| *v as f64).sum::<f64>();
    let wide = pixels(&mut ws, moving, 0);
    assert!((total(&wide) - total(&crisp)).abs() / total(&crisp) < 0.01, "{} against {}", total(&wide), total(&crisp));
    // At zero the layer is drawn exactly as a layer without a blur.
    assert_eq!(ws.layer_inspect_at(p, "box", Some(moving), 20).unwrap().motion.unwrap().blur_px, Some(0.0));
    assert_eq!(pixels(&mut ws, moving, 20), crisp);
    assert_eq!(pixels(&mut ws, moving, 29), crisp);
    let below = edit(&mut ws, json!([{ "op": "set_motion", "layer": "box", "motion": { "blur": { "base": -3.0 } } }]));
    assert_eq!(pixels(&mut ws, below, 0), crisp, "a blur below zero is no blur");

    // Over a picture, under and after the cut to it.
    let steady = edit(&mut ws, json!([
        { "op": "add_clip", "id": "pattern", "media": pattern, "stream": "video", "track": 1, "start": "1/2", "source_in": 0, "duration": "1/2" },
        { "op": "set_motion", "layer": "box", "motion": { "blur": { "base": 2.5 } } },
    ]));
    let bare = edit(&mut ws, json!([{ "op": "remove_layer", "id": "box" }]));
    let under = pixels(&mut ws, bare, 20);
    assert!(under.iter().any(|v| *v > 200) && under.iter().any(|v| *v < 60), "the pattern is a picture");
    check("2.5 px over a picture", &pixels(&mut ws, steady, 20), &under, inside, 2.5);
    check("2.5 px on black", &pixels(&mut ws, steady, 5), &black_frame, inside, 2.5);

    // At the edge: ink that is off the canvas still spreads into it.
    ws.branch_create(p, "edge", steady).unwrap();
    let mut tip = steady;
    for (what, b) in [("half off the left edge", [-10.0, 20.25, 12.0, 38.75]), ("wholly off the top", [40.0, -9.0, 70.0, -1.5]), ("past the bottom right corner", [90.0, 58.0, 110.0, 80.0])] {
        tip = ws.edit_apply_on(p, "edge", tip, &ops(json!([{ "op": "update_path", "layer": "box", "path": "box", "d": svg_box(b) }])), None, None).unwrap().revision;
        let lit = check(what, &pixels(&mut ws, tip, 5), &black_frame, b, 2.5);
        assert!(lit > 0, "{what}: some of its light reaches the canvas");
        check(what, &pixels(&mut ws, tip, 20), &under, b, 2.5);
    }
    // Too far for any light to arrive: the frame is the frame without the layer.
    tip = ws.edit_apply_on(p, "edge", tip, &ops(json!([{ "op": "update_path", "layer": "box", "path": "box", "d": svg_box([40.0, -40.0, 70.0, -9.0]) }])), None, None).unwrap().revision;
    assert_eq!(pixels(&mut ws, tip, 20), under);

    // Limits are refused when the edit is made, with nothing committed.
    let refuse = |ws: &mut Workspace, v: Value, needle: &str| {
        let before = ws.project_status(p, None).unwrap().head_revision;
        let error = ws.edit_apply(p, before, &ops(v), None, None).unwrap_err();
        assert!(error.code == Code::InvalidOp && error.message.contains(needle), "{error:?}");
        assert_eq!(ws.project_status(p, None).unwrap().head_revision, before);
    };
    refuse(&mut ws, json!([{ "op": "add_vector", "id": "more", "svg": art, "x": 0, "y": 0, "motion": { "blur": { "base": 60.0, "tracks": [step(5.0, 3)] } } }]), "the limit is 64");
    refuse(&mut ws, json!([{ "op": "add_vector", "id": "more", "svg": art, "x": 0, "y": 0, "motion": { "depth": { "base": 1.0 } } }]), "trim and blur");
    // The largest blur there is draws, and is the clean render.
    let widest = edit(&mut ws, json!([{ "op": "add_vector", "id": "box", "svg": art, "x": 0, "y": 0, "motion": { "blur": { "base": 64.0 } } }]));
    let faint = pixels(&mut ws, widest, 5);
    assert!(faint.iter().any(|v| *v > 0) && faint.iter().all(|v| *v < 40));
    assert_eq!(ws.project_replay(p).unwrap().revisions_verified, widest + 1);
}

// ------------------------------------------------------------------ the agent story

/// An agent with MCP alone renders, edits and renders again, and reads from
/// each result which frames the edit cost. The same operations through the
/// SDK give the same frames, and replay gives the same states.
#[test]
fn an_agent_reads_what_an_edit_cost() {
    let root = Root::new("agent");
    let mut mcp = Mcp::start(root.path(), &[]);
    let listed = mcp.request("tools/list", json!({}));
    let names: Vec<&str> = listed["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    let shown: Vec<&str> = tomada::TOOLS.iter().copied().filter(|t| !tomada::contract::FOR_APPS.contains(t)).collect();
    assert_eq!(names, shown);
    // Together in one that is listed, and each by its own name as before.
    let upkeep = &listed["result"]["tools"].as_array().unwrap().iter().find(|t| t["name"] == "upkeep").unwrap()["inputSchema"]["properties"]["do"]["enum"];
    assert_eq!(upkeep, &json!(["cache_status", "cache_clear", "render_verify", "project_replay"]));
    mcp.call("project_create", json!({ "project": P, "width": WIDTH, "height": HEIGHT, "frame_rate": FPS }));
    let plate = mcp.call("media_import", json!({ "project": P, "path": PLATE }))["hash"].as_str().unwrap().to_string();
    let font = mcp.call("asset_import", json!({ "project": P, "path": FONT, "kind": "font" }))["hash"].as_str().unwrap().to_string();
    let rule = mcp.call("asset_import", json!({ "project": P, "path": RULE, "kind": "svg" }))["hash"].as_str().unwrap().to_string();
    mcp.call("edit_apply", json!({ "project": P, "expected_revision": 0, "ops": sequence(&plate, &font, &rule) }));

    let first = mcp.call("render_range", json!({ "project": P, "output": "first.mkv", "frame_hashes": true }));
    assert_eq!((first["reuse"]["mode"].as_str(), first["reuse"]["rendered"].as_i64(), first["reuse"]["reused"].as_i64()), (Some("incremental"), Some(FRAMES), Some(0)));
    mcp.call("edit_apply", json!({ "project": P, "expected_revision": 1, "ops": [{ "op": "edit_text", "id": "second", "start": 6, "end": 6, "text": "S" }] }));
    let second = mcp.call("render_range", json!({ "project": P, "output": "second.mp4", "frame_hashes": true }));
    assert_eq!(second["reuse"]["rendered_frames"], json!([TWO]));
    assert_eq!(second["reuse"]["reused_frames"], json!([[0, TWO[0]], [TWO[1], FRAMES]]));
    let verified = mcp.call("upkeep", json!({ "do": "render_verify", "project": P }));
    assert_eq!(verified, mcp.call("render_verify", json!({ "project": P })));
    let replayed = mcp.call("upkeep", json!({ "do": "project_replay", "project": P }));
    assert_eq!(replayed, mcp.call("project_replay", json!({ "project": P })));
    assert_eq!(mcp.call("upkeep", json!({ "do": "cache_status" }))["entries"], mcp.call("cache_status", json!({}))["entries"]);
    for (args, said) in [(json!({ "do": "project_replay" }), "upkeep with do \"project_replay\": missing field `project`"), (json!({ "do": "cache_clear", "project": P }), "upkeep with do \"cache_clear\": unknown field `project`"), (json!({ "do": "tidy" }), "unknown variant `tidy`, expected one of `cache_status`")] {
        let refused = mcp.request("tools/call", json!({ "name": "upkeep", "arguments": args }));
        assert!(refused["result"]["isError"] == true && refused["result"]["structuredContent"]["error"]["message"].as_str().unwrap().contains(said), "{refused}");
    }
    assert_eq!((verified["identical"].as_bool(), verified["reuse"]["reused"].as_i64(), verified["mismatched_frames"].as_array().map(Vec::len)), (Some(true), Some(FRAMES), Some(0)));
    let frame = mcp.call("render_png", json!({ "project": P, "output": "f80.png", "frame": 80 }));
    assert_eq!((frame["reuse"]["reused"].as_i64(), &frame["pixels_sha256"]), (Some(1), &second["frame_hashes"][80]));
    let drawn = mcp.call("render_png", json!({ "project": P, "output": "f80-clean.png", "frame": 80, "clean": true }));
    assert_eq!((drawn["reuse"]["mode"].as_str(), drawn["reuse"]["rendered"].as_i64(), &drawn["file_sha256"]), (Some("clean"), Some(1), &frame["file_sha256"]));
    let still = mcp.call("render_png", json!({ "project": P, "output": "rest.png" }));
    assert!(still.get("reuse").is_none(), "layers at rest are one still and are simply drawn");
    let compared = mcp.call("render_compare", json!({ "project": P, "a": 1, "b": 2 }));
    assert_eq!((compared["a_reuse"]["rendered"].as_i64(), compared["b_reuse"]["rendered"].as_i64(), compared["audio_identical"].as_bool()), (Some(0), Some(0), Some(true)));
    let status = mcp.call("cache_status", json!({}));
    let stored = FRAMES + TWO[1] - TWO[0];
    assert_eq!((status["enabled"].as_bool(), status["entries"].as_i64(), status["stored"].as_i64(), status["rejected"].as_i64()), (Some(true), Some(stored), Some(stored), Some(0)));
    assert!(status["bytes"].as_u64().unwrap() <= status["max_bytes"].as_u64().unwrap());
    mcp.stop();

    // A new server finds the frames, and a clean render through it is the same film.
    let mut mcp = Mcp::start(root.path(), &[]);
    let warm = mcp.call("render_range", json!({ "project": P, "output": "warm.mkv", "revision": 1, "frame_hashes": true }));
    assert_eq!((warm["reuse"]["reused"].as_i64(), &warm["file_sha256"], &warm["frame_hashes"]), (Some(FRAMES), &first["file_sha256"], &first["frame_hashes"]));
    let clean = mcp.call("render_range", json!({ "project": P, "output": "clean.mkv", "revision": 1, "frame_hashes": true, "clean": true }));
    assert_eq!((clean["reuse"]["mode"].as_str(), clean["reuse"]["rendered"].as_i64(), &clean["file_sha256"]), (Some("clean"), Some(FRAMES), &first["file_sha256"]));
    let cleared = mcp.call("cache_clear", json!({}));
    assert_eq!((cleared["entries"].as_i64(), mcp.call("cache_status", json!({}))["entries"].as_i64()), (Some(stored), Some(0)));
    mcp.stop();

    // A server told not to cache draws everything, in a directory of its own choosing or none.
    let mut mcp = Mcp::start(root.path(), &["--no-cache"]);
    let off = mcp.call("render_range", json!({ "project": P, "output": "off.mkv", "revision": 2, "frame_hashes": true }));
    assert_eq!((off["reuse"]["mode"].as_str(), off["reuse"]["rendered"].as_i64(), &off["frame_hashes"]), (Some("clean"), Some(FRAMES), &second["frame_hashes"]));
    assert_eq!(mcp.call("cache_status", json!({}))["enabled"], false);
    mcp.stop();
    let elsewhere = root.path().join("frames");
    let mut mcp = Mcp::start(root.path(), &["--cache-dir", elsewhere.to_str().unwrap(), "--cache-max-bytes", "50000000"]);
    mcp.call("render_range", json!({ "project": P, "output": "elsewhere.mkv", "revision": 2, "start": 2, "end": 3 }));
    let status = mcp.call("cache_status", json!({}));
    assert_eq!((status["path"].as_str(), status["max_bytes"].as_i64(), status["entries"].as_i64()), (elsewhere.to_str(), Some(50_000_000), Some(30)));
    mcp.stop();

    // The SDK runs the same operations: the same frames, and every state replays.
    let mut sdk = Workspace::new(root.path()).unwrap();
    let through_sdk = sdk.render_range(P, "sdk.mkv", Some(2), None, None, false, true).unwrap();
    assert_eq!(serde_json::to_value(through_sdk.frame_hashes).unwrap(), second["frame_hashes"]);
    assert_eq!(sdk.render_range_clean(P, "sdk-clean.mkv", Some(1), None, None, false, false).unwrap().file_sha256, first["file_sha256"].as_str().unwrap());
    assert_eq!(sdk.project_replay(P).unwrap().revisions_verified, 3);
}
