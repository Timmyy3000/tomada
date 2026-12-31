//! How much a project can hold of pictures, models and drawings, what that costs, and what gives room back.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const P: &str = "film.toma";
const MB: u64 = 1024 * 1024;
const MOST: u64 = 1024 * MB;

struct Studio {
    root: PathBuf,
    server: Child,
    to: Option<ChildStdin>,
    from: BufReader<ChildStdout>,
    id: i64,
    head: i64,
}

impl Studio {
    fn new(name: &str) -> Studio {
        let root = std::env::temp_dir().join(format!("tomada-room-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let mut server = Command::new(env!("CARGO_BIN_EXE_tomada-mcp")).args(["--no-app", "--root"]).arg(&root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let (to, from) = (server.stdin.take(), BufReader::new(server.stdout.take().unwrap()));
        let mut s = Studio { root, server, to, from, id: 0, head: 0 };
        s.ask("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "0" } }));
        s.call("project_create", json!({ "width": 640, "height": 360, "frame_rate": 30 })).unwrap();
        s
    }

    /// The same project in an engine that has just begun.
    fn anew(&mut self) {
        drop(self.to.take());
        let _ = self.server.wait();
        self.server = Command::new(env!("CARGO_BIN_EXE_tomada-mcp")).args(["--no-app", "--root"]).arg(&self.root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        (self.to, self.from) = (self.server.stdin.take(), BufReader::new(self.server.stdout.take().unwrap()));
        self.ask("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "0" } }));
    }

    /// Bytes this engine has read from files.
    #[cfg(target_os = "linux")]
    fn read(&self) -> u64 {
        let io = std::fs::read_to_string(format!("/proc/{}/io", self.server.id())).unwrap();
        io.lines().find_map(|l| l.strip_prefix("rchar: ")).unwrap().parse::<u64>().unwrap()
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        writeln!(self.to.as_mut().unwrap(), "{}", json!({ "jsonrpc": "2.0", "id": self.id, "method": method, "params": params })).unwrap();
        let mut line = String::new();
        assert!(self.from.read_line(&mut line).unwrap() > 0, "the engine ended");
        serde_json::from_str::<Value>(&line).unwrap()["result"].clone()
    }

    fn call(&mut self, tool: &str, mut args: Value) -> Result<Value, String> {
        args["project"] = json!(P);
        let said = self.ask("tools/call", json!({ "name": tool, "arguments": args }));
        match said["isError"].as_bool().unwrap_or(false) {
            true => Err(said["structuredContent"]["error"]["message"].as_str().unwrap().to_string()),
            false => Ok(said["structuredContent"].clone()),
        }
    }

    fn edit(&mut self, ops: Value) {
        self.head = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap()["revision"].as_i64().unwrap();
    }

    fn import(&mut self, name: &str, more: Value) -> Result<Value, String> {
        let kind = if name.ends_with("svg") { "svg" } else { "image" };
        let mut args = json!({ "path": name, "kind": kind });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        self.call("asset_import", args)
    }

    /// A drawing of its own, as a file.
    fn drawing(&self, name: &str) {
        std::fs::write(self.root.join(name), format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 90 90"><title>{name}</title><path d="M0 0H90V90H0Z" fill="red"/></svg>"#)).unwrap();
    }

    fn assets(&mut self) -> Vec<String> {
        let mut all: Vec<String> = self.call("project_status", json!({ "detail": "full" })).unwrap()["assets"].as_array().unwrap().iter().map(|a| a["name"].as_str().unwrap().to_string()).collect();
        all.sort();
        all
    }

    /// Put `count` large pictures in, straight into the file: nobody looks at them.
    fn fill(&self, name: &str, count: u64, bytes: u64) {
        let db = rusqlite::Connection::open(self.root.join(P)).unwrap();
        for i in 0..count {
            // Different ones, and quick to make.
            let mut picture = vec![0u8; bytes as usize];
            picture[..8].copy_from_slice(&i.to_le_bytes());
            picture[8..8 + name.len()].copy_from_slice(name.as_bytes());
            let hash = Sha256::digest(&picture).iter().map(|b| format!("{b:02x}")).collect::<String>();
            db.execute("INSERT INTO assets VALUES (?1, 'image', ?2, ?3, 9, 9)", rusqlite::params![hash, format!("{name}-{i}.png"), picture]).unwrap();
        }
    }
}

impl Drop for Studio {
    fn drop(&mut self) {
        drop(self.to.take());
        let _ = self.server.wait();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn many_tries_fit_and_the_reply_says_how_much_is_left() {
    let mut s = Studio::new("tries");
    s.fill("try", 8, 15 * MB);
    s.drawing("logo.svg");
    let made = s.import("logo.svg", json!({})).unwrap();
    let (used, left) = (made["project_bytes"].as_u64().unwrap(), made["project_bytes_left"].as_u64().unwrap());
    assert_eq!((used, left), (120 * MB + made["bytes"].as_u64().unwrap(), MOST - used));
    // The same again counts once, by whatever name.
    std::fs::copy(s.root.join("logo.svg"), s.root.join("again.svg")).unwrap();
    assert_eq!(s.import("again.svg", json!({})).unwrap()["project_bytes"], used);
    // Words, too, bring in a font.
    s.edit(json!([{ "op": "add_text", "id": "t", "text": "Hi", "font": "DM Sans", "size_px": 40, "x": 90, "y": 90 }]));
}

/// Looking one up reads that one, and none of the others on the way to it.
#[cfg(target_os = "linux")]
#[test]
fn a_word_does_not_read_the_pictures_of_the_project() {
    let mut s = Studio::new("reads");
    s.edit(json!([{ "op": "add_text", "id": "t", "text": "Hi", "font": "DM Sans", "size_px": 40, "x": 90, "y": 90 }]));
    s.fill("large", 24, 4 * MB);
    let before = s.read();
    s.edit(json!([{ "op": "add_text", "id": "u", "text": "Ho", "font": "DM Sans", "size_px": 40, "x": 90, "y": 190 }]));
    let more = s.read() - before;
    assert!(more < 8 * MB, "{} MB were read for a word", more / MB);
}

/// Neither does a list of them, with how large each is.
#[cfg(target_os = "linux")]
#[test]
fn a_status_does_not_read_the_pictures_of_the_project() {
    let mut s = Studio::new("status");
    for i in 0..6 {
        let made = Command::new("ffmpeg").current_dir(&s.root).args(["-v", "error", "-nostdin", "-f", "lavfi", "-i", &format!("color=gray:s=1200x900,noise=alls=100:all_seed={i}"), "-frames:v", "1", "-pix_fmt", "rgb24", &format!("p{i}.png")]).status().unwrap();
        assert!(made.success());
        assert!(s.import(&format!("p{i}.png"), json!({})).unwrap()["bytes"].as_u64().unwrap() > MB);
    }
    s.anew();
    let before = s.read();
    let status = s.call("project_status", json!({ "detail": "full" })).unwrap();
    s.call("project_status", json!({ "detail": "start" })).unwrap();
    let more = s.read() - before;
    assert!(status["assets"].as_array().unwrap().iter().all(|a| (a["width"].as_u64(), a["height"].as_u64()) == (Some(1200), Some(900))), "{}", status["assets"]);
    assert!(more < 2 * MB, "{} MB were read for a list", more / MB);
    // One an older engine brought in is read once, and says the same.
    let db = rusqlite::Connection::open(s.root.join(P)).unwrap();
    db.execute("DROP TABLE asset_sizes", []).unwrap();
    // A table of that name that is another: all goes on without it, bringing in more too.
    db.execute("CREATE TABLE asset_sizes (something TEXT)", []).unwrap();
    drop(db);
    s.anew();
    assert_eq!(s.call("project_status", json!({ "detail": "full" })).unwrap()["assets"], status["assets"]);
    let before = s.read();
    s.call("project_status", json!({ "detail": "full" })).unwrap();
    assert!(s.read() - before < 2 * MB);
    s.drawing("logo.svg");
    assert_eq!(s.import("logo.svg", json!({})).unwrap()["width"], 90);
    assert_eq!(s.assets().len(), 7);
}

#[test]
fn a_full_project_says_what_helps_and_gives_up_only_what_nobody_can_ask_for() {
    let mut s = Studio::new("full");
    for name in ["placed.svg", "undone.svg", "elsewhere.svg", "removed.svg", "idle.svg", "new.svg", "last.svg"] {
        s.drawing(name);
    }
    let vector = |id: &str, made: &Value| json!({ "op": "add_vector", "id": id, "svg": made["hash"], "x": 0, "y": 0 });
    let placed = s.import("placed.svg", json!({})).unwrap();
    s.edit(json!([vector("a", &placed)]));
    // On another version only.
    s.call("branch_create", json!({ "name": "other", "revision": s.head })).unwrap();
    let elsewhere = s.import("elsewhere.svg", json!({})).unwrap();
    s.call("edit_apply", json!({ "branch": "other", "expected_revision": s.head, "ops": [vector("b", &elsewhere)] })).unwrap();
    // Taken back, and taken away: both can come again.
    let undone = s.import("undone.svg", json!({})).unwrap();
    s.edit(json!([vector("c", &undone)]));
    s.head = s.call("edit_undo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
    let removed = s.import("removed.svg", json!({})).unwrap();
    s.edit(json!([vector("d", &removed)]));
    s.edit(json!([{ "op": "remove_layer", "id": "d" }]));
    // What the engine makes itself: a drawing of a path, one of a graph, a font by its name.
    s.edit(json!([{ "op": "add_vector", "id": "e", "path": "M0 0H50V50H0Z", "fill": "#ff0000", "x": 5, "y": 5 }, { "op": "add_text", "id": "f", "text": "Hi", "font": "DM Sans", "size_px": 40, "x": 90, "y": 90 }]));
    // A font of captions, a still background, and a picture on a scene.
    let still = Command::new("ffmpeg").current_dir(&s.root).args(["-v", "error", "-nostdin", "-f", "lavfi", "-i", "color=red:s=640x360", "-frames:v", "1", "back.png", "-f", "lavfi", "-i", "color=blue:s=64x64", "-map", "1", "-frames:v", "1", "label.png"]).status().unwrap();
    assert!(still.success());
    std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/fonts/Inter-Bold.otf"), s.root.join("Inter-Bold.otf")).unwrap();
    let font = s.call("asset_import", json!({ "path": "Inter-Bold.otf", "kind": "font" })).unwrap()["hash"].clone();
    let (back, label) = (s.import("back.png", json!({})).unwrap()["hash"].clone(), s.import("label.png", json!({})).unwrap()["hash"].clone());
    s.edit(json!([{ "op": "set_background", "asset": back }, { "op": "set_captions", "captions": { "style": { "size": 40, "font": font }, "cues": [{ "id": "a", "start": 0, "end": 1, "text": "One" }] } },
        { "op": "set_scene", "layer": "box", "scene": { "parts": { "box": { "shape": "box", "picture": label } } } }]));
    let kept = s.assets();
    s.import("idle.svg", json!({})).unwrap();

    let used = s.call("project_status", json!({ "detail": "full" })).unwrap()["embedded_bytes"].as_u64().unwrap();
    s.fill("try", 63, 16 * MB);
    s.fill("rest", 1, MOST - 63 * 16 * MB - used);
    let e = s.import("new.svg", json!({})).unwrap_err();
    assert!(e.contains("holds 1073.7 MB") && e.contains("of at most 1073.7 MB: 0.0 MB are left") && e.contains("65 files of") && e.contains("make_room: true"), "{e}");
    // Were the large ones named anywhere in the history, the one small drawing would not do, and it stays.
    let db = rusqlite::Connection::open(s.root.join(P)).unwrap();
    db.execute("UPDATE revisions SET inverse = (SELECT group_concat(hash) FROM assets WHERE length(bytes) > 1000000) WHERE id = 0", []).unwrap();
    std::fs::copy(s.root.join("Inter-Bold.otf"), s.root.join("other.otf")).unwrap();
    std::fs::write(s.root.join("wide.svg"), format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 90 90"><title>{}</title><path d="M0 0H90V90H0Z"/></svg>"#, "w".repeat(9000))).unwrap();
    for more in [json!({}), json!({ "make_room": true })] {
        let e = s.import("wide.svg", more).unwrap_err();
        assert!(e.contains("0.0 MB are left") && e.contains("1 files of 0.0 MB together were imported and never placed (idle.svg), but without them it would not fit either. Go on in a new project"), "{e}");
        assert_eq!(s.assets().len(), kept.len() + 65);
    }
    db.execute("UPDATE revisions SET inverse = '[]' WHERE id = 0", []).unwrap();
    drop(db);
    // What an edit draws by itself still fits.
    s.edit(json!([{ "op": "add_vector", "id": "z", "path": "M0 0H51V50H0Z", "fill": "#ff0000", "x": 5, "y": 5 }]));
    // As long as what is kept for that lasts. Then it too says what would help.
    s.fill("reserve", 1, 16 * MB);
    let e = s.call("edit_apply", json!({ "expected_revision": s.head, "ops": [{ "op": "add_vector", "id": "y", "path": "M0 0H52V50H0Z", "fill": "#ff0000", "x": 5, "y": 5 }] })).unwrap_err();
    assert!(e.contains("were imported and never placed") && e.contains("an asset_import with make_room: true"), "{e}");
    let db = rusqlite::Connection::open(s.root.join(P)).unwrap();
    db.execute("DELETE FROM assets WHERE name = 'reserve-0.png'", []).unwrap();
    drop(db);
    let kept = s.assets();
    // As much goes as it takes: one of them.
    let made = s.import("new.svg", json!({ "make_room": true })).unwrap();
    let gone = made["taken_out"].as_array().unwrap();
    assert!(gone.len() == 1 && gone[0]["name"].as_str().unwrap().starts_with("try-") && gone[0]["hash"].as_str().unwrap().len() == 64, "{gone:?}");
    let left = made["project_bytes_left"].as_u64().unwrap();
    assert!((15 * MB..16 * MB).contains(&left), "{left}");
    assert_eq!(s.assets().len(), kept.len());
    // Every step of the history, the other version and what was undone are as they were.
    s.call("project_replay", json!({})).unwrap();
    s.head = s.call("edit_undo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
    s.call("render_png", json!({ "output": "other.png", "branch": "other" })).unwrap();
    s.edit(json!([vector("g", &undone), vector("h", &removed)]));
    s.call("render_png", json!({ "output": "again.png" })).unwrap();

    // Room is made only when it is needed, and one that is placed since then stays.
    assert!(s.import("last.svg", json!({ "make_room": true })).unwrap()["taken_out"].is_null());
    s.edit(json!([vector("i", &made)]));
}
