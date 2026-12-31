//! `--read-only`: a look at a project changes nothing in its file. Without it
//! even a frame does: what was found out about the media is kept there. Needs
//! ffmpeg.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::{json, Value};
use tomada::{Op, Stream, Time, Workspace};

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What an engine of its own process answers to `calls`.
fn ask(root: &Path, more: &[&str], calls: &[(&str, Value)]) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp")).arg("--root").arg(root).args(["--no-app", "--no-cache"]).args(more).env("TOMADA_HOME", root.join("home")).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut to = child.stdin.take().unwrap();
    let mut from = BufReader::new(child.stdout.take().unwrap()).lines();
    let said = calls
        .iter()
        .enumerate()
        .map(|(id, (name, arguments))| {
            writeln!(to, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name, "arguments": arguments } })).unwrap();
            let answer: Value = serde_json::from_str(&from.next().unwrap().unwrap()).unwrap();
            serde_json::from_str(answer["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
        })
        .collect();
    drop(to);
    child.wait().unwrap();
    said
}

#[test]
fn a_look_leaves_the_project_as_it_was() {
    let root = Root(std::env::temp_dir().join(format!("tomada-read-only-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let card = root.0.join("card.mp4");
    assert!(Command::new("ffmpeg").args(["-v", "error", "-f", "lavfi", "-i", "testsrc=size=64x36:rate=30:duration=1", "-pix_fmt", "yuv420p"]).arg(&card).status().unwrap().success());
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline("film.toma", 64, 36, Time::int(30), None).unwrap();
    let media = ws.media_import("film.toma", "card.mp4").unwrap().hash;
    let clip = Op::AddClip { id: Some("c".into()), media, stream: Stream::Video, track: Some(0), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None };
    ws.edit_apply("film.toma", 0, &[clip], None, None).unwrap();
    drop(ws);
    // Brought from another computer: the file's time is another than the project has noted.
    let later = std::fs::metadata(&card).unwrap().modified().unwrap() + Duration::from_secs(60);
    std::fs::File::options().write(true).open(&card).unwrap().set_modified(later).unwrap();

    let film = root.0.join("film.toma");
    let is = |file: &Path| (std::fs::read(file).unwrap(), std::fs::metadata(file).unwrap().modified().unwrap());
    let before = is(&film);
    let frame = ("render_png", json!({ "project": "film.toma", "frame": 3 }));
    let edit = ("edit_apply", json!({ "project": "film.toma", "expected_revision": 1, "label": "no", "ops": [{ "op": "remove_clip", "id": "c" }] }));
    let said = ask(&root.0, &["--read-only"], &[frame.clone(), edit, frame.clone()]);
    assert!(said[0]["picture"]["width"].is_u64() && said[2]["pixels_sha256"] == said[0]["pixels_sha256"], "{said:?}");
    assert_eq!(said[1]["error"]["code"], "io", "{said:?}");
    assert!(is(&film) == before, "a look changed the project");
    // The same frame from an engine that may write: this is what the look must not do.
    ask(&root.0, &[], &[frame.clone()]);
    assert!(is(&film) != before);

    // One of the first format would be made over.
    let old = root.0.join("old.toma");
    std::fs::copy(&film, &old).unwrap();
    rusqlite::Connection::open(&old).unwrap().execute_batch("PRAGMA user_version = 1").unwrap();
    let before = is(&old);
    let said = ask(&root.0, &["--read-only"], &[("project_status", json!({ "project": "old.toma" }))]);
    assert_eq!(said[0]["error"]["code"], "unsupported", "{said:?}");
    assert!(is(&old) == before);
}
