//! End-to-end checks of the M0 story. The MCP tests talk to the real
//! `tomada-mcp` binary over stdio; nothing is mocked. Rendering needs a
//! graphics adapter (a software one such as llvmpipe is enough).

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};
use tomada::{Align, Code, Op, Workspace};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures");

/// A fresh workspace root holding copies of the public fixtures. Removed on drop.
struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(format!("{FIXTURES}/still.png"), dir.join("still.png")).unwrap();
        std::fs::copy(format!("{FIXTURES}/fonts/Inter-Bold.otf"), dir.join("Inter-Bold.otf")).unwrap();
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
        let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp"))
            .arg("--root")
            .arg(root)
            .arg("--no-cache")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start tomada-mcp");
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut mcp = Mcp { child, stdin, stdout, next_id: 1, calls: 0 };
        let init = mcp.request("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "e2e", "version": "0" } }));
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(init["result"]["serverInfo"]["name"], "tomada");
        assert!(init["result"]["capabilities"]["tools"].is_object());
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
        assert_eq!(reply["jsonrpc"], "2.0");
        assert_eq!(reply["id"], id, "replies arrive in order; notifications get none");
        reply
    }
    fn call_raw(&mut self, tool: &str, args: Value) -> (Value, bool) {
        self.calls += 1;
        let reply = self.request("tools/call", json!({ "name": tool, "arguments": args }));
        let result = &reply["result"];
        assert!(result.is_object(), "{tool}: {reply}");
        let text: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(text, result["structuredContent"], "text and structured content agree");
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
    /// Close stdin and wait: the server must exit cleanly.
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

/// Tight box around every pixel that differs between two RGB images: `[x0, y0, x1, y1]`, ends exclusive.
fn changed_box(a: &[u8], b: &[u8], width: u32) -> [u32; 4] {
    let mut r = [u32::MAX, u32::MAX, 0, 0];
    for (i, (p, q)) in a.chunks_exact(3).zip(b.chunks_exact(3)).enumerate() {
        if p != q {
            let (x, y) = (i as u32 % width, i as u32 / width);
            r = [r[0].min(x), r[1].min(y), r[2].max(x + 1), r[3].max(y + 1)];
        }
    }
    r
}

#[test]
fn mcp_story_survives_restart_and_replays_through_the_sdk() {
    let root = Root::new("story");
    let mut mcp = Mcp::start(root.path());
    assert_eq!(mcp.request("ping", json!({}))["result"], json!({}));

    // Discovery: every tool has a description and an object schema.
    let listed = mcp.request("tools/list", json!({}));
    let tools = listed["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names[..11], ["project_create", "project_status", "asset_import", "edit_apply", "edit_undo", "edit_redo", "history_list", "render_png", "render_sheet", "layer_inspect", "project_replay"]);
    let shown: Vec<&str> = tomada::TOOLS.iter().copied().filter(|t| !tomada::contract::FOR_APPS.contains(t)).collect();
    assert_eq!(names, shown);
    for t in tools {
        assert!(t["description"].as_str().unwrap().len() > 20);
        assert_eq!(t["inputSchema"]["type"], "object");
    }
    let unknown = mcp.request("tools/call", json!({ "name": "no_such_tool", "arguments": {} }));
    assert_eq!(unknown["error"]["code"], -32602);
    assert_eq!(mcp.request("no/such/method", json!({}))["error"]["code"], -32601);

    // Create, import, place the title.
    let p = "hello.toma";
    let created = mcp.call("project_create", json!({ "project": p, "width": 1280, "height": 720 }));
    assert_eq!(created["head_revision"], 0);
    let still = mcp.call("asset_import", json!({ "project": p, "path": "still.png", "kind": "image" }));
    assert_eq!((still["width"].as_u64(), still["height"].as_u64()), (Some(1280), Some(720)));
    let font = mcp.call("asset_import", json!({ "project": p, "path": "Inter-Bold.otf", "kind": "font" }));
    let font = font["hash"].as_str().unwrap();
    let placed = mcp.call(
        "edit_apply",
        json!({ "project": p, "expected_revision": 0, "label": "place the title", "ops": [
            { "op": "set_background", "asset": still["hash"] },
            { "op": "add_title", "text": "HELLO FRAME", "font": font, "size_px": 120, "x": 640, "y": 400, "align": "center" }
        ] }),
    );
    assert_eq!(placed["revision"], 1);
    let layer = placed["ops"][1]["id"].as_str().unwrap().to_string();
    let hash_1 = placed["state_hash"].as_str().unwrap().to_string();

    // Render and check the ink three ways: reported bounds, outline bounds and the PNG itself.
    let frame_1 = mcp.call("render_png", json!({ "project": p, "output": "frame-1.png" }));
    assert_eq!(frame_1["path"], root.path().join("frame-1.png").to_str().unwrap());
    let seen = mcp.call("layer_inspect", json!({ "project": p, "layer": layer }));
    let ink: Vec<u32> = ["x0", "y0", "x1", "y1"].iter().map(|k| seen["ink_bounds"][k].as_u64().unwrap() as u32).collect();
    let outline: Vec<f64> = ["x0", "y0", "x1", "y1"].iter().map(|k| seen["outline_bounds"][k].as_f64().unwrap()).collect();
    assert_eq!(seen["clipped"], false);
    assert!(ink[0] > 0 && ink[1] > 0 && ink[2] < 1280 && ink[3] < 720, "ink stays inside the canvas: {ink:?}");
    assert!(seen["ink_pixels"].as_u64().unwrap() > 10_000);
    // Rasterised ink agrees with the outlines to within one pixel on every side.
    let expected = [outline[0].floor(), outline[1].floor(), outline[2].ceil(), outline[3].ceil()];
    for i in 0..4 {
        assert!((ink[i] as f64 - expected[i]).abs() <= 1.0, "side {i}: ink {ink:?} vs outline {outline:?}");
    }
    // Independent of the engine's report: the pixels that differ from the still in the PNG on disk.
    let still_px = png_pixels(&root.path().join("still.png"));
    let frame_1_px = png_pixels(&root.path().join("frame-1.png"));
    assert_eq!(changed_box(&still_px, &frame_1_px, 1280).to_vec(), ink, "ink bounds match the rendered PNG");
    // A centred advance line: the ink is roughly centred on x = 640.
    assert!(((ink[0] + ink[2]) as f64 / 2.0 - 640.0).abs() < 8.0);

    // Edit the title as one grouped batch, sent twice with the same retry key.
    let edit = json!({ "project": p, "expected_revision": 1, "batch_id": "retitle-1", "label": "shorter, warmer title", "ops": [
        { "op": "update_title", "id": layer, "text": "HELLO TOMADA", "size_px": 96 },
        { "op": "update_title", "id": layer, "color": "#ffd166", "y": 380 }
    ] });
    let edited = mcp.call("edit_apply", edit.clone());
    assert_eq!((edited["revision"].as_i64(), edited["retried"].as_bool()), (Some(2), Some(false)));
    let again = mcp.call("edit_apply", edit.clone());
    assert_eq!((again["revision"].as_i64(), again["retried"].as_bool()), (Some(2), Some(true)));
    assert_eq!(again["state_hash"], edited["state_hash"]);
    let mut conflicting = edit.clone();
    conflicting["ops"][0]["text"] = json!("SOMETHING ELSE");
    mcp.refused("edit_apply", conflicting, "batch_conflict");
    let frame_2 = mcp.call("render_png", json!({ "project": p, "output": "frame-2.png" }));
    assert_ne!(frame_2["pixels_sha256"], frame_1["pixels_sha256"]);

    // Stale revision: refused, tells the caller the head, changes nothing.
    let stale = mcp.refused(
        "edit_apply",
        json!({ "project": p, "expected_revision": 1, "ops": [{ "op": "remove_layer", "id": layer }] }),
        "stale_revision",
    );
    assert_eq!(stale["head_revision"], 2);
    mcp.refused("edit_undo", json!({ "project": p, "expected_revision": 0 }), "stale_revision");

    // Failed edit: the first op is valid, the second is not. Neither is committed.
    let failed = mcp.refused(
        "edit_apply",
        json!({ "project": p, "expected_revision": 2, "ops": [
            { "op": "update_title", "id": layer, "x": 100 },
            { "op": "add_title", "text": "中文", "font": font, "size_px": 64, "x": 10, "y": 100 }
        ] }),
        "invalid_op",
    );
    assert!(failed["message"].as_str().unwrap().contains("ops[1]"), "{failed}");
    mcp.refused("edit_apply", json!({ "project": p, "expected_revision": 2, "ops": [{ "op": "update_title", "id": layer, "sise_px": 3 }] }), "invalid_request");
    mcp.refused("render_png", json!({ "project": p, "output": "typo.png", "overwite": true }), "invalid_request");
    let status = mcp.call("project_status", json!({ "project": p, "detail": "full" }));
    assert_eq!(status["head_revision"], 2);
    assert_eq!(status["state_hash"], edited["state_hash"]);
    assert_eq!(status["state"]["layers"][0]["x"], 640.0);
    assert_eq!(status["state"]["layers"].as_array().unwrap().len(), 1);

    // Output paths: nothing outside the root, nothing that is not a PNG, nothing replaced by accident.
    let outside = root.path().parent().unwrap().join(format!("tomada-escape-{}.png", std::process::id()));
    std::fs::write(root.path().join("notes.png"), "not an image").unwrap();
    std::fs::create_dir(root.path().join("sub")).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.path().join("still.png"), root.path().join("link.png")).unwrap();
        std::os::unix::fs::symlink(root.path().parent().unwrap(), root.path().join("up")).unwrap();
        std::fs::hard_link(root.path().join("frame-2.png"), root.path().join("twin.png")).unwrap();
    }
    let still_before = std::fs::read(root.path().join("still.png")).unwrap();
    let mut bad: Vec<(String, bool)> = vec![
        (format!("../{}", outside.file_name().unwrap().to_str().unwrap()), true),
        (outside.to_str().unwrap().to_string(), true),
        ("sub/../../x.png".into(), true),
        ("frame.txt".into(), true),
        ("hello.toma".into(), true),
        ("missing-dir/x.png".into(), true),
        ("sub".into(), true),
        ("frame-1.png".into(), false), // exists, overwrite not requested
        ("notes.png".into(), true),    // exists but is not a PNG
    ];
    if cfg!(unix) {
        bad.extend([("link.png".to_string(), true), (format!("up/{}", outside.file_name().unwrap().to_str().unwrap()), true), ("twin.png".to_string(), true)]);
    }
    for (output, overwrite) in &bad {
        let code = if output.starts_with("missing-dir") { "not_found" } else { "unsafe_path" };
        mcp.refused("render_png", json!({ "project": p, "output": output, "overwrite": overwrite }), code);
    }
    assert!(!outside.exists());
    assert_eq!(std::fs::read(root.path().join("still.png")).unwrap(), still_before, "a symlink's target is never written through");
    assert_eq!(std::fs::read(root.path().join("notes.png")).unwrap(), b"not an image");
    assert_eq!(png_pixels(&root.path().join("frame-1.png")), frame_1_px);
    let leftovers: Vec<_> = std::fs::read_dir(root.path()).unwrap().map(|e| e.unwrap().file_name()).filter(|n| n.to_string_lossy().ends_with(".tmp")).collect();
    assert!(leftovers.is_empty(), "no temporary files remain: {leftovers:?}");
    // Projects and imports are confined the same way.
    mcp.refused("project_create", json!({ "project": "../escape.toma", "width": 64, "height": 64 }), "unsafe_path");
    mcp.refused("project_create", json!({ "project": p, "width": 64, "height": 64 }), "unsafe_path");
    mcp.refused("asset_import", json!({ "project": p, "path": "/etc/hostname.png", "kind": "image" }), "unsafe_path");
    // A requested overwrite of a real PNG is allowed (once it is no longer hard-linked elsewhere).
    let _ = std::fs::remove_file(root.path().join("twin.png"));
    let rewritten = mcp.call("render_png", json!({ "project": p, "output": "frame-2.png", "overwrite": true }));
    assert_eq!(rewritten["file_sha256"], frame_2["file_sha256"], "same state, same adapter, same file");

    // Undo the grouped edit: both of its operations go, as one new revision.
    let undone = mcp.call("edit_undo", json!({ "project": p, "expected_revision": 2 }));
    assert_eq!((undone["revision"].as_i64(), undone["undone_revision"].as_i64()), (Some(3), Some(2)));
    assert_eq!(undone["state_hash"], hash_1.as_str());
    let frame_3 = mcp.call("render_png", json!({ "project": p, "output": "frame-3.png" }));
    assert_eq!(frame_3["pixels_sha256"], frame_1["pixels_sha256"]);
    let history = mcp.call("history_list", json!({ "project": p }));
    let kinds: Vec<&str> = history["revisions"].as_array().unwrap().iter().map(|r| r["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["create", "edit", "edit", "undo"]);
    assert_eq!(history["revisions"][2]["label"], "shorter, warmer title");
    let status_before = mcp.call("project_status", json!({ "project": p, "detail": "full" }));
    eprintln!("story: {} tool calls before restart", mcp.calls);
    mcp.stop();

    // Restart: a new server process sees the same project and renders the same bytes.
    let mut mcp = Mcp::start(root.path());
    assert_eq!(mcp.call("project_status", json!({ "project": p, "detail": "full" })), status_before);
    let after = mcp.call("render_png", json!({ "project": p, "output": "frame-restart.png" }));
    assert_eq!(after["adapter"], frame_3["adapter"]);
    assert_eq!(after["file_sha256"], frame_3["file_sha256"]);
    assert_eq!(mcp.call("project_replay", json!({ "project": p }))["revisions_verified"], 4);
    mcp.stop();

    // Replay through the SDK, in this process: same state, same pixels at every revision.
    let mut sdk = Workspace::without_cache(root.path()).unwrap();
    let replay = sdk.project_replay(p).unwrap();
    assert_eq!((replay.revisions_verified, replay.head_revision), (4, 3));
    assert_eq!(replay.state_hash, hash_1);
    assert_eq!(serde_json::to_value(&replay.state).unwrap(), status_before["state"]);
    let sdk_render = sdk.render_png(p, "frame-sdk.png", None, false).unwrap();
    assert_eq!(serde_json::to_value(&sdk_render.adapter).unwrap(), frame_3["adapter"], "pixel equality is claimed for one adapter");
    assert_eq!(sdk_render.file_sha256, frame_3["file_sha256"].as_str().unwrap());
    for (revision, file) in [(1, "frame-1.png"), (2, "frame-2.png"), (3, "frame-3.png")] {
        let (_, px) = sdk.render_pixels(p, Some(revision)).unwrap();
        assert!(px == png_pixels(&root.path().join(file)), "revision {revision} re-renders to the pixels in {file}");
    }
    assert_eq!(sdk.project_status(p, Some(2)).unwrap().state_hash, edited["state_hash"].as_str().unwrap(), "old revisions stay readable");
}

fn title(font: &str, text: &str, x: f64, y: f64) -> Op {
    Op::AddTitle {
        id: None,
        index: None,
        text: text.into(),
        font: font.into(),
        size_px: 64.0,
        x,
        y,
        align: Align::Left,
        color: "#ffffff".into(),
        opacity: 1.0,
        tracking_px: 0.0,
    }
}

#[test]
fn sdk_history_is_linear_undoable_and_tamper_evident() {
    let root = Root::new("history");
    let mut ws = Workspace::without_cache(root.path()).unwrap();
    let p = "h.toma";
    ws.project_create(p, 320, 200).unwrap();
    let font = ws.asset_import(p, "Inter-Bold.otf", tomada::AssetKind::Font).unwrap().hash;
    assert_eq!(ws.asset_import(p, "Inter-Bold.otf", tomada::AssetKind::Font).unwrap().hash, font, "importing twice is a no-op");
    assert_eq!(ws.asset_import(p, "still.png", tomada::AssetKind::Font).unwrap_err().code, Code::InvalidRequest);

    let empty = ws.project_status(p, None).unwrap().state_hash;
    let a = ws.edit_apply(p, 0, &[title(&font, "A", 10.0, 80.0)], None, None).unwrap();
    let b = ws.edit_apply(p, 1, &[title(&font, "B", 10.0, 160.0), Op::RemoveLayer { id: "title-1-0".into() }], None, None).unwrap();
    assert_eq!(ws.edit_undo(p, 2).unwrap().state_hash, a.state_hash); // rev 3 undoes b
    let c = ws.edit_apply(p, 3, &[title(&font, "C", 100.0, 80.0)], None, None).unwrap(); // rev 4
    assert_ne!(c.state_hash, b.state_hash);
    let u = ws.edit_undo(p, 4).unwrap(); // rev 5 undoes c
    assert_eq!((u.undone_revision, u.state_hash.as_str()), (4, a.state_hash.as_str()));
    let u = ws.edit_undo(p, 5).unwrap(); // rev 6 undoes a, skipping the already undone b
    assert_eq!((u.undone_revision, u.state_hash), (1, empty));
    assert_eq!(ws.edit_undo(p, 6).unwrap_err().code, Code::NothingToUndo);
    assert_eq!(ws.project_replay(p).unwrap().revisions_verified, 7);
    // Every earlier revision is still there to read.
    assert_eq!(ws.project_status(p, Some(2)).unwrap().state_hash, b.state_hash);
    assert_eq!(ws.project_status(p, Some(9)).unwrap_err().code, Code::NotFound);

    // A second handle on the same file sees the same head and is refused when stale.
    let mut other = Workspace::without_cache(root.path()).unwrap();
    other.edit_apply(p, 6, &[title(&font, "D", 10.0, 80.0)], None, None).unwrap();
    let stale = ws.edit_apply(p, 6, &[title(&font, "E", 10.0, 80.0)], None, None).unwrap_err();
    assert_eq!((stale.code, stale.head_revision), (Code::StaleRevision, Some(7)));

    // Change a stored operation behind the engine's back: replay refuses the file.
    let db = rusqlite::Connection::open(root.path().join(p)).unwrap();
    assert_eq!(db.execute("UPDATE revisions SET ops = replace(ops, '\"A\"', '\"Z\"') WHERE id = 1", []).unwrap(), 1);
    drop(db);
    assert_eq!(ws.project_replay(p).unwrap_err().code, Code::Corrupt);
    assert_eq!(ws.edit_apply(p, 7, &[title(&font, "F", 10.0, 80.0)], None, None).unwrap_err().code, Code::Corrupt);

    std::fs::write(root.path().join("fake.toma"), "not a database").unwrap();
    assert_eq!(ws.project_status("fake.toma", None).unwrap_err().code, Code::Corrupt);
}

#[test]
fn glyphs_rasterise_identically_wherever_they_sit() {
    // Tile-local precision: moving a title by whole pixels moves its pixels and
    // changes none of them, even far from the origin. Also covers a canvas whose
    // row size needs readback padding (width not a multiple of 64).
    let root = Root::new("precision");
    let mut ws = Workspace::without_cache(root.path()).unwrap();
    let p = "p.toma";
    let (w, h) = (3001u32, 1501u32);
    ws.project_create(p, w, h).unwrap();
    let font = ws.asset_import(p, "Inter-Bold.otf", tomada::AssetKind::Font).unwrap().hash;
    let (x, y) = (20.37, 90.61);
    let (dx, dy) = (2711u32, 1300u32);
    ws.edit_apply(p, 0, &[title(&font, "Og&8", x, y)], None, None).unwrap();
    ws.edit_apply(p, 1, &[Op::RemoveLayer { id: "title-1-0".into() }, title(&font, "Og&8", x + dx as f64, y + dy as f64)], None, None).unwrap();

    let near = ws.layer_inspect(p, "title-1-0", Some(1)).unwrap();
    let far = ws.layer_inspect(p, "title-2-1", Some(2)).unwrap();
    let (n, f) = (near.ink_bounds.unwrap(), far.ink_bounds.unwrap());
    assert_eq!((f.x0, f.y0, f.x1, f.y1), (n.x0 + dx, n.y0 + dy, n.x1 + dx, n.y1 + dy));
    assert_eq!(near.ink_pixels, far.ink_pixels);
    assert!(!near.clipped && !far.clipped);

    let (_, a) = ws.render_pixels(p, Some(1)).unwrap();
    let (_, b) = ws.render_pixels(p, Some(2)).unwrap();
    let px = |img: &[u8], x: u32, y: u32| img[((y * w + x) * 3) as usize];
    let (mut solid, mut partial) = (0, 0);
    for yy in n.y0..n.y1 {
        for xx in n.x0..n.x1 {
            let v = px(&a, xx, yy);
            assert_eq!(v, px(&b, xx + dx, yy + dy), "pixel ({xx}, {yy})");
            solid += (v == 255) as u32;
            partial += (v > 0 && v < 255) as u32;
        }
    }
    assert!(solid > 500 && partial > 100, "the comparison saw filled and antialiased pixels: {solid} / {partial}");
    // Nothing outside the reported ink box is touched.
    let outside = a.chunks_exact(3).enumerate().filter(|(i, p)| {
        let (xx, yy) = (*i as u32 % w, *i as u32 / w);
        p[0] > 0 && !(xx >= n.x0 && xx < n.x1 && yy >= n.y0 && yy < n.y1)
    });
    assert_eq!(outside.count(), 0);

    // A title pushed past the edge is reported as clipped and its ink stops at the canvas.
    ws.edit_apply(p, 2, &[title(&font, "EDGE", w as f64 - 60.0, 30.0)], None, None).unwrap();
    let edge = ws.layer_inspect(p, "title-3-0", None).unwrap();
    assert!(edge.clipped);
    assert_eq!((edge.ink_bounds.unwrap().x1, edge.ink_bounds.unwrap().y0), (w, 0));
}
