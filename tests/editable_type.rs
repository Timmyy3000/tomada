//! End-to-end checks of M2a, "editable type": shaped multilingual text with
//! named ranges, and SVG layers whose paths can be selected and edited. The
//! agent story talks to the real `tomada-mcp` binary over stdio; the rest use
//! the SDK. Rendering needs a graphics adapter (llvmpipe is enough).

mod alike;

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};
use tomada::{Align, AssetKind, Code, Direction, Inspection, Op, PixelRect, Rect, TextRange, Time, Workspace};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures");
const LATIN: &str = "Inter-Bold.otf";
const SERIF: &str = "NotoSerif-Bold.ttf";
const ARABIC: &str = "NotoSansArabic-Bold.ttf";

/// A fresh workspace root holding copies of the public fixtures. Removed on drop.
struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-type-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for file in ["still.png", "mark.svg"] {
            std::fs::copy(format!("{FIXTURES}/{file}"), dir.join(file)).unwrap();
        }
        for font in [LATIN, SERIF, ARABIC] {
            std::fs::copy(format!("{FIXTURES}/fonts/{font}"), dir.join(font)).unwrap();
        }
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
    calls: u32,
}

impl Mcp {
    fn start(root: &Path) -> Mcp {
        let mut child =
            Command::new(env!("CARGO_BIN_EXE_tomada-mcp")).arg("--root").arg(root).arg("--no-cache").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("start tomada-mcp");
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut mcp = Mcp { child, stdin, stdout, next_id: 1, calls: 0 };
        let init = mcp.request("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "editable-type", "version": "0" } }));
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
    fn call_raw(&mut self, tool: &str, args: Value) -> (Value, bool) {
        self.calls += 1;
        let reply = self.request("tools/call", json!({ "name": tool, "arguments": args }));
        let result = &reply["result"];
        assert!(result.is_object(), "{tool}: {reply}");
        (result["structuredContent"].clone(), result["isError"].as_bool().unwrap())
    }
    fn call(&mut self, tool: &str, args: Value) -> Value {
        let (body, is_error) = self.call_raw(tool, args);
        assert!(!is_error, "{tool} failed: {body}");
        body
    }
    /// The call must fail with this error code.
    fn refused(&mut self, tool: &str, args: Value, code: &str) -> Value {
        let (body, is_error) = self.call_raw(tool, args);
        assert!(is_error, "{tool} should have been refused: {body}");
        assert_eq!(body["error"]["code"], code, "{body}");
        body["error"].clone()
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

fn png_pixels(path: &Path) -> Vec<u8> {
    let img = tomada::image::decode_png(&std::fs::read(path).unwrap()).unwrap();
    img.data.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect()
}

/// Tight box around every pixel that differs between two RGB images, ends exclusive. `None` when they are equal.
fn changed_box(a: &[u8], b: &[u8], width: u32) -> Option<PixelRect> {
    let mut r = PixelRect { x0: u32::MAX, y0: u32::MAX, x1: 0, y1: 0 };
    for (i, (p, q)) in a.chunks_exact(3).zip(b.chunks_exact(3)).enumerate() {
        if alike::differs(p, q) {
            let (x, y) = (i as u32 % width, i as u32 / width);
            r = PixelRect { x0: r.x0.min(x), y0: r.y0.min(y), x1: r.x1.max(x + 1), y1: r.y1.max(y + 1) };
        }
    }
    (r.x1 > 0).then_some(r)
}

/// The whole-pixel box that holds every one of these outline boxes.
fn cover(rects: &[Rect]) -> PixelRect {
    let f = |pick: fn(&Rect) -> f64, fold: fn(f64, f64) -> f64, start: f64| rects.iter().map(pick).fold(start, fold);
    PixelRect {
        x0: f(|r| r.x0, f64::min, f64::INFINITY).floor() as u32,
        y0: f(|r| r.y0, f64::min, f64::INFINITY).floor() as u32,
        x1: f(|r| r.x1, f64::max, 0.0).ceil() as u32,
        y1: f(|r| r.y1, f64::max, 0.0).ceil() as u32,
    }
}

fn inside(inner: PixelRect, outer: PixelRect) -> bool {
    inner.x0 >= outer.x0 && inner.y0 >= outer.y0 && inner.x1 <= outer.x1 && inner.y1 <= outer.y1
}

fn rect(v: &Value) -> Rect {
    serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("not a rect: {v}: {e}"))
}

/// An inspection without the revision it was read at, to compare a layer across revisions.
fn timeless(mut inspection: Value) -> Value {
    inspection.as_object_mut().unwrap().remove("revision");
    inspection
}

/// Rendered ink agrees with the outlines: nothing is cut off by a tile or the
/// canvas, and nothing is missing. Each ink edge is the outline edge rounded
/// out, or at most one pixel inside it where the outline only grazes a pixel.
fn assert_ink_matches_outline(what: &str, ink: Option<PixelRect>, outline: Option<Rect>) {
    let (ink, outline) = (ink.unwrap_or_else(|| panic!("{what}: no ink")), outline.unwrap_or_else(|| panic!("{what}: no outline")));
    let out = cover(&[outline]);
    assert!(inside(ink, out), "{what}: ink {ink:?} leaves outline {outline:?}");
    for (edge, got, want) in [("left", ink.x0, out.x0), ("top", ink.y0, out.y0), ("right", ink.x1, out.x1), ("bottom", ink.y1, out.y1)] {
        assert!(got.abs_diff(want) <= 1, "{what}: {edge} ink edge {got} is not at the outline edge {want}; ink was clipped or lost");
    }
}

fn ink_matches(seen: &Inspection) {
    assert!(!seen.clipped, "{}: clipped", seen.layer);
    assert_ink_matches_outline(&seen.layer, seen.ink_bounds, seen.outline_bounds);
}

fn text(id: &str, text: &str, font: &str, fallback: &[&str], size_px: f64, x: f64, y: f64) -> Op {
    Op::AddText { start_on: None, end_on: None, number: None, line_height: None, word_times: Vec::new(),
        id: Some(id.into()),
        index: None,
        text: text.into(),
        font: font.into(),
        fallback: fallback.iter().map(|f| f.to_string()).collect(),
        size_px,
        x,
        y,
        align: Align::Left,
        direction: Direction::Auto,
        color: "#ffffff".into(),
        opacity: 1.0,
        tracking_px: 0.0,
        ranges: Vec::new(),
        motion: None,
        start: Time::ZERO,
        duration: None,
        below_track: None, group: None
    }
}

fn range(id: &str, start: u32, end: u32) -> TextRange {
    TextRange { id: id.into(), start, end }
}

/// An SDK workspace with one project and the three fonts imported: `(workspace, latin, serif, arabic)`.
fn studio(root: &Root, project: &str) -> (Workspace, String, String, String) {
    let mut ws = Workspace::without_cache(root.path()).unwrap();
    ws.project_create(project, 960, 320).unwrap();
    let mut font = |file: &str| ws.asset_import(project, file, AssetKind::Font).unwrap().hash;
    let (latin, serif, arabic) = (font(LATIN), font(SERIF), font(ARABIC));
    (ws, latin, serif, arabic)
}

/// Commit ops at the head of `main` and return the new revision.
fn commit(ws: &mut Workspace, project: &str, ops: &[Op]) -> i64 {
    let head = ws.project_status(project, None).unwrap().head_revision;
    ws.edit_apply(project, head, ops, None, None).unwrap().revision
}

fn refuse(ws: &mut Workspace, project: &str, ops: &[Op]) -> tomada::Error {
    let before = ws.project_status(project, None).unwrap();
    let error = ws.edit_apply(project, before.head_revision, ops, None, None).unwrap_err();
    let after = ws.project_status(project, None).unwrap();
    assert_eq!((after.head_revision, &after.state_hash), (before.head_revision, &before.state_hash), "a refused edit commits nothing");
    error
}

// ------------------------------------------------------------------ the agent story

/// An agent with MCP alone swaps a word of a headline and edits one path of a
/// logo. Named ranges, the paths it did not touch and the other layers come
/// through unchanged, and so does everything after undo, restart and replay.
#[test]
fn an_agent_replaces_a_headline_and_edits_one_path() {
    let root = Root::new("story");
    let mut mcp = Mcp::start(root.path());
    let p = "type.toma";

    // Everything needed is discoverable from the tool list alone.
    let tools = mcp.request("tools/list", json!({}));
    let listed = tools["result"]["tools"].as_array().unwrap();
    let edit = listed.iter().find(|t| t["name"] == "edit_apply").unwrap();
    let ops: Vec<&str> = edit["inputSchema"]["properties"]["ops"]["items"]["oneOf"].as_array().unwrap().iter().map(|o| o["properties"]["op"]["const"].as_str().unwrap()).collect();
    for op in ["add_text", "update_text", "edit_text", "set_range", "remove_range", "add_vector", "update_vector", "update_path"] {
        assert!(ops.contains(&op), "{op} is listed");
    }
    let inspect = listed.iter().find(|t| t["name"] == "layer_inspect").unwrap();
    assert!(inspect["inputSchema"]["properties"]["range"].is_object() && inspect["inputSchema"]["properties"]["path"].is_object());

    mcp.call("project_create", json!({ "project": p, "width": 1280, "height": 720 }));
    let mut import = |path: &str, kind: &str| mcp.call("asset_import", json!({ "project": p, "path": path, "kind": kind }))["hash"].as_str().unwrap().to_string();
    let (still, latin, arabic, mark) = (import("still.png", "image"), import(LATIN, "font"), import(ARABIC, "font"), import("mark.svg", "svg"));

    // Revision 1: a logo, a headline with named ranges, and a right-to-left line with an accent.
    let headline = "Open the first cut";
    let greeting = "مرحبًا بالعالم · café";
    let placed = mcp.call(
        "edit_apply",
        json!({ "project": p, "expected_revision": 0, "label": "lay out the card", "ops": [
            { "op": "set_background", "asset": still },
            { "op": "add_vector", "id": "mark", "svg": mark, "x": 64, "y": 60, "scale": 1.5 },
            { "op": "add_text", "id": "headline", "text": headline, "font": latin, "size_px": 96, "x": 64, "y": 420,
              "ranges": [{ "id": "o", "start": 0, "end": 1 }, { "id": "verb", "start": 0, "end": 4 }, { "id": "word", "start": 9, "end": 14 }, { "id": "tail", "start": 15, "end": 18 }] },
            { "op": "add_text", "id": "greeting", "text": greeting, "font": latin, "fallback": [arabic], "size_px": 64, "x": 1216, "y": 600, "align": "right", "color": "#ffd166",
              "ranges": [{ "id": "world", "start": 7, "end": 14 }] }
        ] }),
    );
    assert_eq!(placed["revision"], 1);
    let frame = |mcp: &mut Mcp, revision: i64, file: &str| {
        let r = mcp.call("render_png", json!({ "project": p, "output": file, "revision": revision }));
        (r["file_sha256"].as_str().unwrap().to_string(), png_pixels(&root.path().join(file)))
    };
    let seen = |mcp: &mut Mcp, layer: &str, revision: i64| mcp.call("layer_inspect", json!({ "project": p, "layer": layer, "revision": revision }));
    let part = |inspection: &Value, list: &str, id: &str| inspection[list].as_array().unwrap().iter().find(|r| r["id"] == id).unwrap_or_else(|| panic!("no {id} in {inspection}")).clone();
    let (file_1, px_1) = frame(&mut mcp, 1, "r1.png");
    let (head_1, greet_1, mark_1) = (seen(&mut mcp, "headline", 1), seen(&mut mcp, "greeting", 1), seen(&mut mcp, "mark", 1));
    assert_eq!(part(&head_1, "ranges", "word")["text"], "first");
    assert_eq!(part(&head_1, "ranges", "o")["text"], "O");
    assert_eq!(part(&greet_1, "ranges", "world")["text"], "بالعالم");
    assert_eq!(greet_1["shaping"]["direction"], "rtl");
    for inspection in [&head_1, &greet_1, &mark_1] {
        assert_eq!(inspection["clipped"], false);
        assert!(inspection["ink_pixels"].as_u64().unwrap() > 0);
    }

    // Revision 2: the agent replaces one word, naming only the characters that change.
    let swap = json!({ "project": p, "expected_revision": 1, "batch_id": "swap-first", "label": "second, not first",
        "ops": [{ "op": "edit_text", "id": "headline", "start": 9, "end": 14, "text": "second" }] });
    let swapped = mcp.call("edit_apply", swap.clone());
    assert_eq!((swapped["revision"].as_i64(), swapped["retried"].as_bool()), (Some(2), Some(false)));
    let again = mcp.call("edit_apply", swap);
    assert_eq!((again["revision"].as_i64(), again["retried"].as_bool()), (Some(2), Some(true)), "a retried edit applies once");
    let status = mcp.call("project_status", json!({ "project": p, "detail": "full" }));
    assert_eq!(status["state"]["layers"][1]["text"], "Open the second cut");
    assert_eq!(
        status["state"]["layers"][1]["ranges"],
        json!([{ "id": "o", "start": 0, "end": 1 }, { "id": "tail", "start": 16, "end": 19 }, { "id": "verb", "start": 0, "end": 4 }, { "id": "word", "start": 9, "end": 15 }]),
        "ranges before the edit keep their numbers, the edited one follows the new word, the one after shifts"
    );
    let (file_2, px_2) = frame(&mut mcp, 2, "r2.png");
    let head_2 = seen(&mut mcp, "headline", 2);
    // Unaffected anchors: the ranges before the edit select the same text and sit on exactly the same pixels.
    for id in ["o", "verb"] {
        assert_eq!(part(&head_2, "ranges", id), part(&head_1, "ranges", id), "range {id} is untouched");
    }
    assert_eq!(part(&head_2, "ranges", "word")["text"], "second");
    assert_eq!(part(&head_2, "ranges", "tail")["text"], "cut", "the range after the edit still selects the same word");
    let moved = |inspection: &Value, id: &str| rect(&part(inspection, "ranges", id)["outline_bounds"]);
    let shift = moved(&head_2, "tail").x0 - moved(&head_1, "tail").x0;
    assert!(shift > 20.0, "\"second\" is wider than \"first\": {shift}");
    assert!((moved(&head_2, "tail").x1 - moved(&head_1, "tail").x1 - shift).abs() < 1e-9 && moved(&head_2, "tail").y0 == moved(&head_1, "tail").y0, "the tail moved rigidly");
    // Unrelated layers: the same shaping, paths and measured ink, and no pixel
    // changed outside the two words that moved.
    assert_eq!(timeless(seen(&mut mcp, "greeting", 2)), timeless(greet_1.clone()));
    assert_eq!(timeless(seen(&mut mcp, "mark", 2)), timeless(mark_1.clone()));
    let touched = cover(&[moved(&head_1, "word"), moved(&head_1, "tail"), moved(&head_2, "word"), moved(&head_2, "tail")]);
    let changed = changed_box(&px_1, &px_2, 1280).expect("the headline changed");
    assert!(inside(changed, touched), "pixels changed at {changed:?}, outside the edited words {touched:?}");
    assert!(changed.x0 as f64 >= rect(&part(&head_1, "ranges", "verb")["rects"][0]).x1, "nothing changed under \"Open\"");

    // An edit that would cut through a named range is refused, and says which.
    let cut = mcp.refused("edit_apply", json!({ "project": p, "expected_revision": 2, "ops": [{ "op": "update_text", "id": "headline", "text": "Ship the second cut" }] }), "invalid_op");
    assert!(cut["message"].as_str().unwrap().contains("\"o\" (0..1)"), "{cut}");
    assert_eq!(mcp.call("project_status", json!({ "project": p, "detail": "full" }))["head_revision"], 2);

    // Revision 3: the agent finds the path by id and edits that path only.
    let play_1 = part(&mark_1, "paths", "play");
    assert_eq!((play_1["d"].as_str(), play_1["fill"].as_str(), play_1["edited"].as_bool()), (Some("M50 40L84 60L50 80Z"), Some("#ff5a36"), Some(false)));
    let unknown = mcp.refused("edit_apply", json!({ "project": p, "expected_revision": 2, "ops": [{ "op": "update_path", "layer": "mark", "path": "triangle", "fill": "#000000" }] }), "invalid_op");
    assert!(unknown["message"].as_str().unwrap().contains("[\"ring\", \"play\", \"dot\", \"path-4\"]"), "the error lists the selectable paths: {unknown}");
    let edited = mcp.call(
        "edit_apply",
        json!({ "project": p, "expected_revision": 2, "label": "bigger, warmer play mark",
                "ops": [{ "op": "update_path", "layer": "mark", "path": "play", "d": "M46 38L88 60L46 82Z", "fill": "#FFD166" }] }),
    );
    assert_eq!(edited["revision"], 3);
    assert_eq!(edited["ops"][0]["fill"], "#ffd166", "the stored form is normalised");
    let (_, px_3) = frame(&mut mcp, 3, "r3.png");
    let mark_3 = seen(&mut mcp, "mark", 3);
    let play_3 = part(&mark_3, "paths", "play");
    assert_eq!((play_3["d"].as_str(), play_3["fill"].as_str(), play_3["edited"].as_bool()), (Some("M46 38L88 60L46 82Z"), Some("#ffd166"), Some(true)));
    assert_eq!(rect(&play_3["outline_bounds"]), Rect { x0: 64.0 + 46.0 * 1.5, y0: 60.0 + 38.0 * 1.5, x1: 64.0 + 88.0 * 1.5, y1: 60.0 + 82.0 * 1.5 });
    for id in ["ring", "dot", "path-4"] {
        assert_eq!(part(&mark_3, "paths", id), part(&mark_1, "paths", id), "path {id} is untouched");
    }
    assert_eq!(timeless(seen(&mut mcp, "headline", 3)), timeless(head_2.clone()));
    assert_eq!(timeless(seen(&mut mcp, "greeting", 3)), timeless(greet_1.clone()));
    let touched = cover(&[rect(&play_1["outline_bounds"]), rect(&play_3["outline_bounds"])]);
    let changed = changed_box(&px_2, &px_3, 1280).expect("the path changed");
    assert!(inside(changed, touched), "pixels changed at {changed:?}, outside the edited path {touched:?}");
    let only = mcp.call("layer_inspect", json!({ "project": p, "layer": "mark", "path": "play" }));
    assert_eq!(only["paths"], json!([play_3]), "one path can be asked for by name");

    // Undo twice: the path, then the word. Each state and each frame comes back exactly.
    let undo_path = mcp.call("edit_undo", json!({ "project": p, "expected_revision": 3 }));
    assert_eq!((undo_path["revision"].as_i64(), undo_path["undone_revision"].as_i64()), (Some(4), Some(3)));
    assert_eq!(undo_path["state_hash"], swapped["state_hash"]);
    assert_eq!(frame(&mut mcp, 4, "r4.png").0, file_2, "undoing the path edit restores the frame byte for byte");
    let undo_word = mcp.call("edit_undo", json!({ "project": p, "expected_revision": 4 }));
    assert_eq!((undo_word["revision"].as_i64(), undo_word["undone_revision"].as_i64()), (Some(5), Some(2)));
    assert_eq!(undo_word["state_hash"], placed["state_hash"]);
    assert_eq!(frame(&mut mcp, 5, "r5.png").0, file_1);
    assert_eq!(timeless(seen(&mut mcp, "headline", 5)), timeless(head_1.clone()), "every range is back where it was");

    // Revision 6: replacing the whole text finds the smallest change, so ranges still follow.
    let whole = mcp.call("edit_apply", json!({ "project": p, "expected_revision": 5, "ops": [{ "op": "update_text", "id": "headline", "text": "Open the final cut" }] }));
    assert_eq!(whole["ops"][0]["ranges"].as_array().unwrap().len(), 4, "the stored edit holds where the ranges landed");
    let head_6 = seen(&mut mcp, "headline", 6);
    assert_eq!((part(&head_6, "ranges", "word")["text"].as_str(), part(&head_6, "ranges", "tail")["text"].as_str()), (Some("final"), Some("cut")));
    assert_eq!(part(&head_6, "ranges", "o"), part(&head_1, "ranges", "o"));
    let (_, px_6) = frame(&mut mcp, 6, "r6.png");
    let calls = mcp.calls;
    mcp.stop();

    // A new process: the history verifies, and every revision replays through the SDK to the same pixels.
    let mut sdk = Workspace::without_cache(root.path()).unwrap();
    let replay = sdk.project_replay(p).unwrap();
    assert_eq!((replay.revisions_verified, replay.head_revision), (7, 6));
    assert_eq!(replay.state_hash, whole["state_hash"].as_str().unwrap());
    for (revision, pixels) in [(1, &px_1), (2, &px_2), (3, &px_3), (4, &px_2), (5, &px_1), (6, &px_6)] {
        assert!(alike::alike(&sdk.render_pixels(p, Some(revision)).unwrap().1, pixels), "revision {revision} replays to the frame the agent saw");
    }
    let history = sdk.history_list(p).unwrap();
    assert_eq!(history[2].ops, vec![Op::EditText { id: "headline".into(), start: 9, end: 14, text: "second".into() }], "the history keeps the edit as it was asked for");
    assert_eq!(serde_json::to_value(sdk.layer_inspect(p, "headline", Some(2)).unwrap()).unwrap(), head_2, "the SDK measures what MCP measured");
    eprintln!("agent story: {calls} MCP tool calls");
}

// ------------------------------------------------------------------ shaping

#[test]
fn accents_ligatures_and_arabic_are_shaped_and_measured() {
    let root = Root::new("shaping");
    let p = "shape.toma";
    let (mut ws, latin, serif, arabic) = studio(&root, p);
    let show = |ws: &mut Workspace, op: Op| -> Inspection {
        let Op::AddText { id: Some(id), .. } = &op else { panic!() };
        let id = id.clone();
        let revision = commit(ws, p, &[op]);
        let seen = ws.layer_inspect(p, &id, Some(revision)).unwrap();
        commit(ws, p, &[Op::RemoveLayer { id }]);
        seen
    };
    let names = |seen: &Inspection| -> Vec<Vec<String>> { seen.shaping.as_ref().unwrap().clusters.iter().map(|c| c.glyphs.clone()).collect() };
    let spans = |seen: &Inspection| -> Vec<(u32, u32)> { seen.shaping.as_ref().unwrap().clusters.iter().map(|c| (c.start, c.end)).collect() };

    // Combining accents. A letter and its mark are one cluster. Where the font
    // has the accented letter, composed and decomposed spellings are the same ink.
    let composed = show(&mut ws, text("a", "caf\u{e9}", &latin, &[], 120.0, 40.0, 200.0));
    let decomposed = show(&mut ws, text("a", "cafe\u{301}", &latin, &[], 120.0, 40.0, 200.0));
    assert_eq!(spans(&decomposed), [(0, 1), (1, 2), (2, 3), (3, 5)]);
    assert_eq!((decomposed.ink_bounds, decomposed.ink_pixels), (composed.ink_bounds, composed.ink_pixels));
    assert_eq!(names(&decomposed), names(&composed));
    // Where it has not, the mark is placed over its base by the font's anchors.
    let plain = show(&mut ws, text("a", "x", &latin, &[], 120.0, 40.0, 200.0));
    let hat = show(&mut ws, text("a", "x\u{302}\u{301}", &latin, &[], 120.0, 40.0, 200.0));
    assert_eq!(spans(&hat), [(0, 3)]);
    assert_eq!(names(&hat)[0].len(), 3, "base and two stacked marks: {:?}", names(&hat));
    let (x, stacked) = (plain.ink_bounds.unwrap(), hat.ink_bounds.unwrap());
    assert_eq!((stacked.x0, stacked.x1, stacked.y1), (x.x0, x.x1, x.y1), "the marks sit over the letter, not beside it");
    assert!(stacked.y0 + 30 < x.y0, "and above it: {stacked:?} against {x:?}");
    assert!((stacked.y0 as f64) < hat.line_box.y0 + 20.0 && !hat.clipped, "stacked accents rise to the top of the line box and are still all there");
    for seen in [&composed, &decomposed, &plain, &hat] {
        ink_matches(seen);
    }
    // A range cannot split a letter from its accent.
    let split = refuse(&mut ws, p, &[ranged(text("a", "x\u{302}", &latin, &[], 120.0, 40.0, 200.0), vec![range("base", 0, 1)])]);
    assert!(split.code == Code::InvalidOp && split.message.contains("drawn as one"), "{split}");

    // Ligatures: one cluster, one glyph, several characters.
    let office = show(&mut ws, ranged(text("a", "office", &serif, &[], 120.0, 40.0, 200.0), vec![range("ff", 1, 3), range("ffi", 1, 4), range("c", 4, 5)]));
    assert_eq!(spans(&office), [(0, 1), (1, 4), (4, 5), (5, 6)]);
    assert_eq!(names(&office)[1], ["f_f_i"]);
    let shaping = office.shaping.as_ref().unwrap();
    assert_eq!(shaping.clusters[1].text, "ffi");
    let (ff, ffi, c) = (&office.ranges[1], &office.ranges[2], &office.ranges[0]);
    assert!(ffi.whole_clusters && c.whole_clusters && !ff.whole_clusters, "a range inside a ligature says so");
    assert!((ff.rects[0].x1 - ff.rects[0].x0 - (ffi.rects[0].x1 - ffi.rects[0].x0) * 2.0 / 3.0).abs() < 1e-9, "two of three letters get two thirds of the advance");
    assert_eq!(ff.ink_bounds, ffi.ink_bounds, "its ink is the whole ligature");
    assert_ink_matches_outline("ffi", ffi.ink_bounds, ffi.outline_bounds);
    assert!((shaping.width - (shaping.clusters[3].x1 - shaping.clusters[0].x0)).abs() < 1e-9);
    // Tracking spaces every letter, so it turns the ligature off.
    let tracked = show(&mut ws, tracked(text("a", "office", &serif, &[], 120.0, 40.0, 200.0), 6.0));
    assert_eq!(spans(&tracked), [(0, 1), (1, 2), (2, 3), (3, 4), (4, 5), (5, 6)]);
    assert_eq!(names(&tracked)[1..4], [["f"], ["f"], ["i"]]);
    // Kerning: the font moves A and V together.
    let av = show(&mut ws, text("a", "AV", &latin, &[], 120.0, 40.0, 200.0));
    let a_alone = show(&mut ws, text("a", "A", &latin, &[], 120.0, 40.0, 200.0));
    assert!(av.shaping.as_ref().unwrap().clusters[0].x1 + 1.0 < a_alone.shaping.as_ref().unwrap().clusters[0].x1, "A is kerned towards V");
    for seen in [&office, &tracked, &av] {
        ink_matches(seen);
    }

    // Arabic: right to left, and each letter takes the form its neighbours call for.
    let salam = show(&mut ws, ranged(text("a", "سلام", &arabic, &[], 120.0, 480.0, 200.0), vec![range("all", 0, 4), range("first", 0, 1)]));
    let shaping = salam.shaping.as_ref().unwrap();
    assert_eq!(shaping.direction, Direction::Rtl);
    assert_eq!((shaping.runs.len(), shaping.runs[0].script.as_str(), shaping.runs[0].rtl), (1, "Arab", true));
    assert_eq!(spans(&salam), [(3, 4), (2, 3), (1, 2), (0, 1)], "clusters are listed left to right, so the first letter comes last");
    let forms: Vec<String> = names(&salam).into_iter().rev().map(|g| g[0].clone()).collect();
    assert!(forms[0].contains(".init") && forms[1].contains(".medi") && forms[2].contains(".fina") && !forms[3].contains('.'), "seen starts, lam joins both ways, alef ends, meem stands alone: {forms:?}");
    assert!(salam.ranges[1].rects[0].x0 > shaping.clusters[1].x1, "the first letter is at the right");
    assert_eq!(salam.ranges[0].rects.len(), 1);
    // Joined letters share ink where they meet: no gap between seen, lam and alef.
    let (_, pixels) = {
        let revision = commit(&mut ws, p, &[text("j", "سلام", &arabic, &[], 120.0, 480.0, 200.0)]);
        let out = ws.render_pixels(p, Some(revision)).unwrap();
        commit(&mut ws, p, &[Op::RemoveLayer { id: "j".into() }]);
        out
    };
    let column_has_ink = |x: f64| (0..320).any(|y| pixels[(y * 960 + x.round() as usize) * 3] > 0);
    for joint in [shaping.clusters[3].x0, shaping.clusters[2].x0] {
        assert!(column_has_ink(joint), "the join at x = {joint} is inked");
    }
    // A zero-width non-joiner breaks the join, and the forms change to say so.
    let apart = show(&mut ws, text("a", "س\u{200c}لام", &arabic, &[], 120.0, 480.0, 200.0));
    let seen_form = names(&apart).last().unwrap().clone();
    assert!(!seen_form.iter().any(|g| g.contains(".init")), "seen no longer starts a join: {seen_form:?}");
    // Arabic marks are positioned on their letters and stay in the same cluster.
    let marked = show(&mut ws, text("a", "مرحبًا", &arabic, &[], 120.0, 480.0, 200.0));
    assert!(spans(&marked).contains(&(3, 5)), "beh carries its fathatan: {:?}", spans(&marked));
    for seen in [&salam, &apart, &marked] {
        ink_matches(seen);
    }

    // Both directions on one line, with a second font for the script the first lacks.
    let mixed_text = "Tomada مرحبا now";
    let missing = refuse(&mut ws, p, &[text("a", mixed_text, &latin, &[], 64.0, 40.0, 200.0)]);
    assert!(missing.code == Code::InvalidOp && missing.message.contains("U+0645") && missing.message.contains("fallback"), "a missing glyph is an error that names it: {missing}");
    let mixed = show(&mut ws, ranged(text("a", mixed_text, &latin, &[&arabic], 64.0, 40.0, 200.0), vec![range("arabic", 7, 12), range("straddle", 4, 9)]));
    let shaping = mixed.shaping.as_ref().unwrap();
    assert_eq!(shaping.direction, Direction::Ltr);
    let rtl: Vec<_> = shaping.runs.iter().filter(|r| r.rtl).collect();
    assert_eq!((rtl.len(), rtl[0].start, rtl[0].end, &rtl[0].font, rtl[0].script.as_str()), (1, 7, 12, &arabic, "Arab"));
    assert!(shaping.runs.iter().filter(|r| !r.rtl).all(|r| r.font == latin));
    assert!(shaping.clusters.windows(2).all(|w| w[0].x1 <= w[1].x0 + 1e-9), "clusters are in visual order and do not overlap");
    let at = |ch: u32| shaping.clusters.iter().find(|c| c.start == ch).unwrap();
    assert!(at(0).x0 < at(11).x0 && at(11).x0 < at(7).x0 && at(7).x0 < at(13).x0, "the Arabic word reads right to left between the Latin words");
    let (whole, straddle) = (&mixed.ranges[0], &mixed.ranges[1]);
    assert_eq!((whole.text.as_str(), whole.rects.len()), ("مرحبا", 1));
    assert_eq!(straddle.rects.len(), 2, "a range that crosses the direction change is two boxes on screen: {:?}", straddle.rects);
    assert!(shaping.clusters.iter().all(|c| c.glyphs.iter().all(|g| g != ".notdef")), "no missing-glyph box anywhere");
    ink_matches(&mixed);

    // Ink that leaves the canvas is reported, never silently cut.
    let off = show(&mut ws, text("a", "Edge", &latin, &[], 120.0, -30.0, 60.0));
    assert!(off.clipped && off.ink_bounds.unwrap().x0 == 0 && off.ink_bounds.unwrap().y0 == 0);
    assert!(off.outline_bounds.unwrap().x0 < 0.0 && off.outline_bounds.unwrap().y0 < 0.0);

    // An unshaped title refuses text it would draw wrongly and points at add_text.
    let title = |t: &str, font: &str| Op::AddTitle { id: None, index: None, text: t.into(), font: font.into(), size_px: 64.0, x: 10.0, y: 100.0, align: Align::Left, color: "#ffffff".into(), opacity: 1.0, tracking_px: 0.0 };
    for (words, font) in [("سلام", &arabic), ("x\u{302}", &latin)] {
        let e = refuse(&mut ws, p, &[title(words, font)]);
        assert!(e.code == Code::InvalidOp && e.message.contains("add_text"), "{e}");
    }
    commit(&mut ws, p, &[title("caf\u{e9}", &latin)]);
}

fn ranged(mut op: Op, with: Vec<TextRange>) -> Op {
    if let Op::AddText { ranges, .. } = &mut op {
        *ranges = with;
    }
    op
}

fn tracked(mut op: Op, px: f64) -> Op {
    if let Op::AddText { tracking_px, .. } = &mut op {
        *tracking_px = px;
    }
    op
}

fn with_fallback(mut op: Op, fonts: Vec<String>) -> Op {
    if let Op::AddText { fallback, .. } = &mut op {
        *fallback = fonts;
    }
    op
}

/// `update_text` with a new text and, optionally, new ranges.
fn retext(id: &str, text: &str, ranges: Option<Vec<TextRange>>) -> Op {
    Op::UpdateText { number: None, line_height: None, word_times: None, id: id.into(), text: Some(text.into()), font: None, fallback: None, size_px: None, x: None, y: None, align: None, direction: None, color: None, opacity: None, tracking_px: None, ranges }
}

// ------------------------------------------------------------------ ranges and limits

#[test]
fn ranges_follow_edits_and_limits_are_explicit() {
    let root = Root::new("ranges");
    let p = "ranges.toma";
    let (mut ws, latin, _, arabic) = studio(&root, p);
    let words = "one two three";
    commit(&mut ws, p, &[ranged(text("t", words, &latin, &[&arabic], 48.0, 20.0, 100.0), vec![range("one", 0, 3), range("two", 4, 7), range("three", 8, 13), range("all", 0, 13)])]);
    let ranges = |ws: &mut Workspace| -> Vec<(String, u32, u32)> {
        let status = ws.project_status(p, None).unwrap();
        let tomada::Layer::Text(t) = &status.state.layers[0] else { panic!() };
        t.ranges.iter().map(|r| (r.id.clone(), r.start, r.end)).collect()
    };
    let named = |list: &[(&str, u32, u32)]| -> Vec<(String, u32, u32)> { list.iter().map(|(id, a, b)| (id.to_string(), *a, *b)).collect() };
    let edit = |start: u32, end: u32, with: &str| Op::EditText { id: "t".into(), start, end, text: with.into() };
    let hash = |ws: &mut Workspace| ws.project_status(p, None).unwrap().state_hash;
    let start = hash(&mut ws);

    // Insert at the edges of a range: before it shifts it, after it leaves it alone, inside it grows it.
    commit(&mut ws, p, &[edit(4, 4, ">")]);
    assert_eq!(ranges(&mut ws), named(&[("all", 0, 14), ("one", 0, 3), ("three", 9, 14), ("two", 5, 8)]));
    commit(&mut ws, p, &[edit(8, 8, "<")]);
    assert_eq!(ranges(&mut ws), named(&[("all", 0, 15), ("one", 0, 3), ("three", 10, 15), ("two", 5, 8)]));
    commit(&mut ws, p, &[edit(6, 6, "-")]);
    assert_eq!(ranges(&mut ws), named(&[("all", 0, 16), ("one", 0, 3), ("three", 11, 16), ("two", 5, 9)]));
    // Replace exactly a range: it follows the new text. Delete around ranges: they shift.
    commit(&mut ws, p, &[edit(5, 9, "2"), edit(4, 5, ""), edit(5, 6, "")]);
    assert_eq!(ranges(&mut ws), named(&[("all", 0, 11), ("one", 0, 3), ("three", 6, 11), ("two", 4, 5)]));
    // Arabic goes in like anything else, counted in characters.
    commit(&mut ws, p, &[edit(4, 5, "اثنان")]);
    assert_eq!(ranges(&mut ws), named(&[("all", 0, 15), ("one", 0, 3), ("three", 10, 15), ("two", 4, 9)]));
    let seen = ws.layer_inspect_part(p, "t", None, Some("two"), None).unwrap();
    assert_eq!((seen.ranges.len(), seen.ranges[0].text.as_str()), (1, "اثنان"));
    assert_ink_matches_outline("two", seen.ranges[0].ink_bounds, seen.ranges[0].outline_bounds);

    // What would damage a range is refused: cutting through one, emptying one, splitting a letter.
    for (op, needle) in [
        (edit(2, 5, "x"), "\"one\" (0..3)"),
        (edit(4, 9, ""), "\"two\" (4..9)"),
        (edit(8, 10, "x"), "\"two\" (4..9)"),
        (retext("t", "completely different", None), "cut through"),
        (edit(20, 21, "x"), "not inside 0..15"),
        (edit(3, 3, "\u{301}"), "drawn as one"),
        (Op::SetRange { layer: "t".into(), range: "bad id".into(), start: 0, end: 1 }, "range id"),
        (Op::SetRange { layer: "t".into(), range: "r".into(), start: 3, end: 3 }, "at least one character"),
        (Op::SetRange { layer: "t".into(), range: "r".into(), start: 3, end: 99 }, "end by 15"),
        (Op::RemoveRange { layer: "t".into(), range: "nope".into() }, "its ranges are"),
        (Op::SetRange { layer: "missing".into(), range: "r".into(), start: 0, end: 1 }, "no layer"),
    ] {
        let e = refuse(&mut ws, p, &[op.clone()]);
        assert!(e.code == Code::InvalidOp && e.message.contains(needle), "{op:?}: {e}");
    }
    // Replacing the text and the ranges together is always possible.
    commit(&mut ws, p, &[retext("t", "completely different", Some(vec![range("word", 11, 20)]))]);
    assert_eq!(ranges(&mut ws), named(&[("word", 11, 20)]));
    commit(&mut ws, p, &[Op::SetRange { layer: "t".into(), range: "word".into(), start: 0, end: 10 }, Op::SetRange { layer: "t".into(), range: "d".into(), start: 11, end: 12 }, Op::RemoveRange { layer: "t".into(), range: "word".into() }]);
    assert_eq!(ranges(&mut ws), named(&[("d", 11, 12)]));

    // Undo walks every edit back to the first state, exactly.
    loop {
        let head = ws.project_status(p, None).unwrap().head_revision;
        match ws.edit_undo(p, head) {
            Ok(_) => {}
            Err(e) => {
                assert_eq!(e.code, Code::NothingToUndo);
                break;
            }
        }
    }
    assert_eq!(ws.project_status(p, None).unwrap().state.layers.len(), 0);
    let head = ws.project_status(p, None).unwrap().head_revision;
    let first = ws.history_list(p).unwrap()[1].state_hash.clone();
    assert_eq!(first, start);
    assert!(ws.history_list(p).unwrap().iter().filter(|r| r.state_hash == start).count() >= 2, "undo passed through the first state again");
    assert_eq!(ws.project_replay(p).unwrap().revisions_verified, head + 1);

    // Limits are stated, not discovered by a crash.
    let long = "x".repeat(513);
    let many: Vec<TextRange> = (0..65).map(|i| range(&format!("r{i}"), i, i + 1)).collect();
    let nine: Vec<String> = (0..9).map(|i| format!("{i:064}")).collect();
    for (op, needle) in [
        (text("l", &long, &latin, &[], 20.0, 0.0, 50.0), "1 to 512 characters"),
        (text("l", "two\rlines", &latin, &[], 20.0, 0.0, 50.0), "control character"),
        (text("l", "para\u{2029}graph", &latin, &[], 20.0, 0.0, 50.0), "control character"),
        (ranged(text("l", &"y".repeat(100), &latin, &[], 20.0, 0.0, 50.0), many), "at most 64 named ranges"),
        (with_fallback(text("l", "z", &latin, &[], 20.0, 0.0, 50.0), nine), "at most 8 fallback fonts"),
        (text("l", "z", &latin, &[&latin], 20.0, 0.0, 50.0), "must not repeat"),
        (text("l", "z", &latin, &[], 5000.0, 0.0, 50.0), "between 1 and 4096"),
        (text("l", "z", "not-a-font", &[], 20.0, 0.0, 50.0), "not an imported font"),
        (text("l", "日本", &latin, &[&arabic], 20.0, 0.0, 50.0), "no font in the chain has"),
    ] {
        let e = refuse(&mut ws, p, &[op]);
        assert!(e.code == Code::InvalidOp && e.message.contains(needle), "{needle}: {e}");
    }
}

// ------------------------------------------------------------------ vector layers

#[test]
fn svg_paths_are_placed_selected_and_edited_one_at_a_time() {
    let root = Root::new("vector");
    let p = "vector.toma";
    let (mut ws, latin, _, _) = studio(&root, p);
    let svg = ws.asset_import(p, "mark.svg", AssetKind::Svg).unwrap();
    assert_eq!((svg.kind, svg.width, svg.height), (AssetKind::Svg, Some(120), Some(120)));
    let add = |id: &str, x: f64, y: f64, scale: f64| Op::AddVector { start_on: None, end_on: None, id: Some(id.into()), index: None, svg: svg.hash.clone(), path: None, fill: None, effect: None, params: None, follow: None, x, y, scale, opacity: 1.0, paths: Vec::new(), motion: None, start: Time::ZERO, duration: None, below_track: None, group: None };
    let placed = commit(&mut ws, p, &[add("mark", 100.0, 40.0, 2.0)]);
    let placed_hash = ws.project_status(p, None).unwrap().state_hash;
    let seen = ws.layer_inspect(p, "mark", None).unwrap();
    assert_eq!(seen.kind, tomada::LayerKind::Vector);
    assert_eq!(seen.line_box, Rect { x0: 100.0, y0: 40.0, x1: 340.0, y1: 280.0 }, "the viewBox on the canvas");
    let path = |seen: &Inspection, id: &str| seen.paths.iter().find(|p| p.id == id).unwrap().clone();
    assert_eq!(seen.paths.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["ring", "play", "dot", "path-4"], "paint order; a path without an id is named by position");
    // Placement is exact: viewBox units times scale, through the group's transform.
    assert_eq!(path(&seen, "play").outline_bounds, Some(Rect { x0: 200.0, y0: 120.0, x1: 268.0, y1: 200.0 }));
    assert_eq!(path(&seen, "path-4").outline_bounds, Some(Rect { x0: 256.0, y0: 248.0, x1: 312.0, y1: 256.0 }));
    assert_eq!((path(&seen, "path-4").fill.as_str(), path(&seen, "path-4").opacity), ("#2bb673", 0.6));
    let dot = path(&seen, "dot").outline_bounds.unwrap();
    for (got, want) in [(dot.x0, 268.0), (dot.y0, 208.0), (dot.x1, 300.0), (dot.y1, 240.0)] {
        assert!((got - want).abs() < 1e-9, "the arc reaches its extremes: {dot:?}");
    }
    // Even-odd fill: the ring is a ring. Its ink is the area between the two circles.
    let ring = path(&seen, "ring");
    assert_eq!(ring.fill_rule, "evenodd");
    // Every pixel the two edges pass through counts as inked, so the count lies
    // between the area and the area plus the length of both edges. A filled disc would be twice that.
    let area = std::f64::consts::PI * (52.0f64.powi(2) - 38.0f64.powi(2)) * 4.0;
    let edges = std::f64::consts::TAU * (52.0 + 38.0) * 2.0;
    let inked = ring.ink_pixels.unwrap() as f64;
    assert!(inked > area && inked < area + edges, "ring ink {inked} against an area of {area:.0} and edges of {edges:.0}");
    for part in &seen.paths {
        assert_ink_matches_outline(&part.id, part.ink_bounds, part.outline_bounds);
    }
    ink_matches(&seen);
    let (canvas, before) = ws.render_pixels(p, None).unwrap();
    let px = |pixels: &[u8], x: u32, y: u32| -> [u8; 3] { pixels[((y * canvas.width + x) * 3) as usize..][..3].try_into().unwrap() };
    assert_eq!(px(&before, 220, 60), [0xf4, 0xf1, 0xea], "on the ring");
    assert_eq!(px(&before, 220, 90), [0, 0, 0], "inside the ring, outside the triangle");
    assert_eq!(px(&before, 230, 160), [0xff, 0x5a, 0x36], "on the triangle");
    assert_eq!(px(&before, 284, 252), [26, 109, 69], "the bar at 60% over black");

    // Edit one path: shape, colour and opacity. Only that path changes.
    let update = |path: &str, d: Option<Option<&str>>, fill: Option<Option<&str>>, opacity: Option<Option<f64>>| Op::UpdatePath {
        layer: "mark".into(),
        path: path.into(),
        d: d.map(|v| v.map(str::to_string)),
        fill: fill.map(|v| v.map(str::to_string)),
        opacity,
    };
    commit(&mut ws, p, &[update("dot", Some(Some("M-16 -16h32v32h-32z")), Some(Some("#3366FF")), Some(Some(0.5)))]);
    let edited = ws.layer_inspect(p, "mark", None).unwrap();
    let dot = path(&edited, "dot");
    assert_eq!((dot.edited, dot.d.as_deref(), dot.fill.as_str(), dot.opacity), (true, Some("M-16 -16h32v32h-32z"), "#3366ff", 0.5));
    assert_eq!(dot.outline_bounds, Some(Rect { x0: 268.0, y0: 208.0, x1: 300.0, y1: 240.0 }));
    assert_eq!(dot.ink_pixels, Some(32 * 32), "a square on whole pixels is exactly its area");
    for id in ["ring", "play", "path-4"] {
        assert_eq!(path(&edited, id), path(&seen, id), "{id} is untouched");
    }
    let (_, after) = ws.render_pixels(p, None).unwrap();
    assert_eq!(changed_box(&before, &after, canvas.width), Some(PixelRect { x0: 268, y0: 208, x1: 300, y1: 240 }), "pixels changed only where the dot is");
    assert_eq!(px(&after, 270, 210), [26, 51, 128], "#3366ff at 50% over black, in a corner the circle did not reach");
    // null returns one field to the SVG's own value; clearing them all leaves no edit behind.
    commit(&mut ws, p, &[update("dot", Some(None), None, None)]);
    let reverted = path(&ws.layer_inspect(p, "mark", None).unwrap(), "dot");
    assert_eq!((reverted.edited, reverted.d.as_deref(), reverted.fill.as_str()), (true, path(&seen, "dot").d.as_deref(), "#3366ff"));
    commit(&mut ws, p, &[update("dot", None, Some(None), Some(None))]);
    assert_eq!(ws.project_status(p, None).unwrap().state_hash, placed_hash, "the layer is exactly as placed");
    assert!(ws.render_pixels(p, None).unwrap().1 == before);
    // fill none draws nothing and has no ink.
    commit(&mut ws, p, &[update("play", None, Some(Some("none")), None)]);
    let hidden = ws.layer_inspect_part(p, "mark", None, None, Some("play")).unwrap();
    assert_eq!((hidden.paths.len(), hidden.paths[0].ink_bounds, hidden.paths[0].ink_pixels, hidden.paths[0].fill.as_str()), (1, None, Some(0), "none"));
    assert_eq!(px(&ws.render_pixels(p, None).unwrap().1, 230, 160), [0, 0, 0]);
    let head = ws.project_status(p, None).unwrap().head_revision;
    ws.edit_undo(p, head).unwrap();

    // Moving and scaling the layer moves every path with it, and the selectors hold.
    commit(&mut ws, p, &[Op::UpdateVector { id: "mark".into(), x: Some(40.0), y: None, scale: Some(1.0), opacity: Some(0.5) }]);
    let moved = ws.layer_inspect(p, "mark", None).unwrap();
    assert_eq!(path(&moved, "play").outline_bounds, Some(Rect { x0: 90.0, y0: 80.0, x1: 124.0, y1: 120.0 }));
    assert_eq!(moved.paths.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["ring", "play", "dot", "path-4"]);
    assert_eq!(px(&ws.render_pixels(p, None).unwrap().1, 105, 100), [128, 45, 27], "the layer's opacity multiplies each fill");

    // What cannot be done says why, and commits nothing.
    for (op, needle) in [
        (update("nose", None, Some(Some("#000000")), None), "its paths are [\"ring\", \"play\", \"dot\", \"path-4\"]"),
        (update("dot", Some(Some("M0 0 L")), None, None), "path data is not valid at byte"),
        (update("dot", Some(Some("L1 1")), None, None), "must start with M"),
        (update("dot", None, Some(Some("url(#grad)")), None), "is not supported"),
        (update("dot", None, None, Some(Some(1.5))), "between 0 and 1"),
        (update("dot", None, None, None), "changes nothing"),
        (update("dot", Some(None), None, None), "changes nothing"),
        (Op::UpdatePath { layer: "nope".into(), path: "dot".into(), d: None, fill: Some(None), opacity: None }, "no layer"),
        (add("mark", 0.0, 0.0, 1.0), "already exists"),
        (add("m2", 0.0, 0.0, 0.0), "scale must be greater than 0"),
        (Op::AddVector { start_on: None, end_on: None, id: None, index: None, svg: latin.clone(), path: None, fill: None, effect: None, params: None, follow: None, x: 0.0, y: 0.0, scale: 1.0, opacity: 1.0, paths: Vec::new(), motion: None, start: Time::ZERO, duration: None, below_track: None, group: None }, "not an imported SVG"),
        (retext("mark", "x", None), "not a text layer"),
    ] {
        let e = refuse(&mut ws, p, &[op.clone()]);
        assert!(e.code == Code::InvalidOp && e.message.contains(needle), "{op:?}: {e}");
    }
    let detailed = format!("M0 0{}", "c90 0 90 90 0 90".repeat(3000));
    commit(&mut ws, p, &[update("dot", Some(Some(&detailed)), None, None)]);
    let too_big = refuse(&mut ws, p, &[Op::UpdateVector { id: "mark".into(), x: None, y: None, scale: Some(9000.0), opacity: None }]);
    assert!(too_big.message.contains("path \"dot\"") && too_big.message.contains("the limit is 1000000"), "{too_big}");
    let head = ws.project_status(p, None).unwrap().head_revision;
    ws.edit_undo(p, head).unwrap();
    let big = format!("M0 0{}", "l1 1".repeat(20_000));
    assert!(refuse(&mut ws, p, &[update("dot", Some(Some(&big)), None, None)]).message.contains("limit for an edit is 65536"));

    // Removing the layer and undoing brings it back with its edits.
    commit(&mut ws, p, &[update("dot", None, Some(Some("#112233")), None)]);
    let with_edit = ws.project_status(p, None).unwrap().state_hash;
    let removed = commit(&mut ws, p, &[Op::RemoveLayer { id: "mark".into() }]);
    ws.edit_undo(p, removed).unwrap();
    assert_eq!(ws.project_status(p, None).unwrap().state_hash, with_edit);
    assert_eq!(ws.project_replay(p).unwrap().revisions_verified, removed + 2);
    assert!(placed == 1);

    // Import refuses what the renderer cannot draw exactly, by name, and embeds nothing.
    let assets = ws.project_status(p, None).unwrap().assets.len();
    let wrap = |inner: &str| format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">{inner}</svg>"##);
    for (name, body, code, needle) in [
        ("stroke.svg", wrap(r##"<path d="M0 0h5v5z" stroke="#000" stroke-linecap="triangle" fill="none"/>"##), Code::Unsupported, "stroke-linecap"),
        ("pattern.svg", wrap(r##"<defs><pattern id="g"/></defs><path d="M0 0h5v5z" fill="url(#g)"/>"##), Code::Unsupported, "<pattern>"),
        ("mask.svg", wrap(r##"<rect width="5" height="5" mask="url(#m)"/>"##), Code::Unsupported, "which is not in the file"),
        ("text.svg", wrap(r##"<text x="0" y="5">hi</text>"##), Code::Unsupported, "use a text layer"),
        ("elsewhere.svg", wrap(r##"<use href="other.svg#a"/>"##), Code::Unsupported, "nothing is loaded from elsewhere"),
        ("broken.svg", wrap(r##"<path d="M0 0h5v5q"/>"##), Code::InvalidRequest, "path data is not valid"),
        ("empty.svg", wrap(""), Code::InvalidRequest, "no <path>"),
        ("huge.svg", wrap(&format!("<!--{}-->", "x".repeat(1024 * 1024))), Code::InvalidRequest, "the limit is 1048576"),
    ] {
        std::fs::write(root.path().join(name), body).unwrap();
        let e = ws.asset_import(p, name, AssetKind::Svg).unwrap_err();
        assert!(e.code == code && e.message.contains(needle), "{name}: {e}");
    }
    assert_eq!(ws.asset_import(p, "mark.svg", AssetKind::Image).unwrap_err().code, Code::InvalidRequest, "an SVG is not an image asset");
    assert_eq!(ws.project_status(p, None).unwrap().assets.len(), assets);
}

/// A hash of 64 characters is easily mistyped: text takes the name.
#[test]
fn text_takes_a_font_by_its_name() {
    let root = Root::new("font-name");
    std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/fonts/Inter-Bold.otf"), root.path().join("Inter-Bold.otf")).unwrap();
    let mut ws = Workspace::without_cache(root.path()).unwrap();
    let p = "n.toma";
    ws.project_create(p, 320, 200).unwrap();
    // Refused with something else in the batch, the bundled font does not stay behind.
    let bad = [text("t", "Hello", "DM Sans 700", &[], 40.0, 20.0, 100.0), text("u", "Hello", "Inter Bold", &[], 40.0, 20.0, 100.0)];
    let e = ws.edit_apply(p, 0, &bad, None, None).unwrap_err();
    assert!(e.message.contains("ops[1]") && e.message.contains("\"Inter Bold\" is not an imported font") && e.message.contains("The project has DMSans-700.ttf"), "{e}");
    assert!(ws.project_status(p, None).unwrap().assets.is_empty());

    let inter = ws.asset_import(p, "Inter-Bold.otf", AssetKind::Font).unwrap().hash;
    let made = ws.edit_apply(p, 0, &[text("t", "Hello", "DM Sans 700", &["Inter"], 40.0, 20.0, 100.0)], Some("k"), None).unwrap();
    let bold = ws.asset_import(p, "DM Sans 700", AssetKind::Font).unwrap().hash;
    let Op::AddText { font, fallback, .. } = &made.ops[0] else { panic!() };
    assert_eq!((font, fallback), (&bold, &vec![inter.clone()]), "stored are the hashes");
    assert!(ws.edit_apply(p, 0, &[text("t", "Hello", "DM Sans 700", &["Inter"], 40.0, 20.0, 100.0)], Some("k"), None).unwrap().retried);
    let font = |name: &str| -> Op { serde_json::from_value(serde_json::json!({ "op": "update_text", "id": "t", "font": name, "fallback": [] })).unwrap() };
    let mut head = 1;
    for (name, hash) in [("Inter-Bold.otf", &inter), ("dm sans bold", &bold), ("INTER 700", &inter), ("DMSans-700.ttf", &bold)] {
        let done = ws.edit_apply(p, head, &[font(name)], None, None).unwrap();
        head = done.revision;
        assert!(matches!(&done.ops[0], Op::UpdateText { font: Some(f), .. } if f == hash), "{name}: {:?}", done.ops);
    }
    // One character off is no other font, and two of one name are not guessed between.
    let e = ws.edit_apply(p, head, &[font(&inter[1..])], None, None).unwrap_err();
    assert!(e.message.contains("The project has DMSans-700.ttf, Inter-Bold.otf"), "{e}");
    std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/fonts/NotoSerif-Bold.ttf"), root.path().join("inter bold.ttf")).unwrap();
    let other = ws.asset_import(p, "inter bold.ttf", AssetKind::Font).unwrap().hash;
    let e = ws.edit_apply(p, head, &[font("Inter Bold")], None, None).unwrap_err();
    assert!(e.message.contains("more than one") && e.message.contains(&inter) && e.message.contains(&other), "{e}");
    // A family that is called after a weight, by its name and by the weight it comes in.
    std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/fonts/NotoSansArabic-Bold.ttf"), root.path().join("ArchivoBlack-Regular.ttf")).unwrap();
    let archivo = ws.asset_import(p, "ArchivoBlack-Regular.ttf", AssetKind::Font).unwrap().hash;
    for (i, name) in ["Archivo Black", "archivo-black", "Archivo Black Regular", "ArchivoBlack-Regular.ttf"].into_iter().enumerate() {
        let mut op = font(name);
        if let Op::UpdateText { text, .. } = &mut op {
            *text = Some(format!("\u{645}{}", "\u{627}".repeat(i)));
        }
        let done = ws.edit_apply(p, head, &[op], None, None).unwrap();
        head = done.revision;
        assert!(matches!(&done.ops[0], Op::UpdateText { font: Some(f), .. } if *f == archivo), "{name}");
    }
    ws.project_replay(p).unwrap();
}

/// Nobody has a font file beside a new project: the bundled ones are there by name.
#[test]
fn a_bundled_font_is_imported_by_name() {
    let root = Root::new("bundled-font");
    let mut ws = Workspace::without_cache(root.path()).unwrap();
    ws.project_create("b.toma", 320, 200).unwrap();
    let hash = |ws: &mut Workspace, name: &str| ws.asset_import("b.toma", name, AssetKind::Font).unwrap().hash;
    let (plain, bold, noto) = (hash(&mut ws, "DM Sans"), hash(&mut ws, "DM Sans 700"), hash(&mut ws, "Noto Sans 400"));
    assert_eq!(plain, hash(&mut ws, "DM Sans 600"));
    assert!(plain != bold && bold != noto);
    commit(&mut ws, "b.toma", &[text("t", "Hello", &bold, &[&noto], 40.0, 20.0, 100.0)]);
    // However it is written.
    for name in ["dm sans", "DMSans", "dm-sans 600", "DM SANS", "DMSans-600", "DM Sans Semibold"] {
        assert_eq!(hash(&mut ws, name), plain, "{name}");
    }
    assert_eq!((hash(&mut ws, "dmsans700"), hash(&mut ws, "notosans 400")), (bold, noto));
    // One that is not there is told of those that are.
    for name in ["Inter", "none.ttf", "DM Sans Black", "DM Sansation"] {
        let e = ws.asset_import("b.toma", name, AssetKind::Font).unwrap_err();
        assert!(e.message.contains("\"DM Sans\" or \"Noto Sans\"") && e.message.contains(name), "{name}: {e}");
    }
    let e = ws.edit_apply("b.toma", 1, &[text("u", "Hello", "Comic Sans", &[], 40.0, 20.0, 100.0)], None, None).unwrap_err();
    assert!(e.message.contains("call asset_import first") && e.message.contains("\"DM Sans\" or"), "{e}");
    assert!(!ws.asset_import("b.toma", "mark.gif", AssetKind::Svg).unwrap_err().message.contains("DM Sans"));
    for (name, kind) in [("DM Sans 650", AssetKind::Font), ("Comic Sans", AssetKind::Font), ("DM Sans", AssetKind::Image)] {
        assert_eq!(ws.asset_import("b.toma", name, kind).unwrap_err().code, tomada::Code::InvalidRequest, "{name}");
    }
}
