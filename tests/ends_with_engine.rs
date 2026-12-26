//! An engine that is stopped by force in an export: the FFmpeg it started ends
//! with it and writes nothing more, and what the export left is removed by the
//! next engine, but no file of another one that runs, and none that isn't
//! Tomada's. Needs rustc and a graphics adapter.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// In place of FFmpeg, and slow: it begins its file a while after its input
/// ended, and then stays. A program that starts the real one and waits for it,
/// as some installations of FFmpeg do. `beat` beside it grows while it runs.
const SLOW: &str = r#"
use std::io::{Read, Write};
use std::time::Duration;
fn main() {
    let own = std::env::current_exe().unwrap();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if std::env::var_os("TOMADA_TRIAL_INNER").is_none() {
        let done = std::process::Command::new(&own).args(&args).env("TOMADA_TRIAL_INNER", "1").status().unwrap();
        std::process::exit(done.code().unwrap_or(1));
    }
    std::thread::spawn(move || {
        let mut beat = std::fs::OpenOptions::new().create(true).append(true).open(own.with_file_name("beat")).unwrap();
        for _ in 0..1500 {
            beat.write_all(b".").unwrap();
            std::thread::sleep(Duration::from_millis(20));
        }
        std::process::exit(1);
    });
    let mut input = std::io::stdin();
    let mut some = vec![0; 1 << 16];
    while input.read(&mut some).is_ok_and(|n| n > 0) {}
    std::thread::sleep(Duration::from_millis(300));
    std::fs::write(args.last().unwrap(), "late").unwrap();
    loop { std::thread::park(); }
}
"#;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Engine {
    child: Child,
    to: std::process::ChildStdin,
    from: BufReader<std::process::ChildStdout>,
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Engine {
    fn send(&mut self, method: &str, params: Value) {
        writeln!(self.to, "{}", json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })).unwrap();
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.send(method, params);
        let mut line = String::new();
        self.from.read_line(&mut line).unwrap();
        serde_json::from_str::<Value>(&line).unwrap_or_else(|e| panic!("{e}: {line:?}"))["result"].clone()
    }

    fn call(&mut self, tool: &str, args: Value) {
        let said = self.ask("tools/call", json!({ "name": tool, "arguments": args }));
        assert_eq!(said["isError"], false, "{said}");
    }

    /// By force: it does nothing more itself. Then wait as docs/engine-process.md says.
    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = std::io::copy(self.child.stderr.as_mut().unwrap(), &mut std::io::stderr());
        let _ = self.child.wait();
    }
}

impl Folder {
    fn new(name: &str) -> Folder {
        let f = Folder(std::env::temp_dir().join(format!("tomada-ends-{}-{name}", std::process::id())));
        let _ = std::fs::remove_dir_all(&f.0);
        std::fs::create_dir_all(f.films()).unwrap();
        f
    }

    fn films(&self) -> PathBuf {
        self.0.join("films")
    }

    fn engine(&self, ffmpeg: Option<&Path>) -> Engine {
        let mut c = Command::new(env!("CARGO_BIN_EXE_tomada-mcp"));
        c.args(["--no-app", "--no-cache", "--root"]).arg(self.films()).env("TOMADA_HOME", self.0.join("home")).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if let Some(ffmpeg) = ffmpeg {
            c.env("TOMADA_FFMPEG", ffmpeg);
        }
        let mut child = c.spawn().unwrap();
        let (to, from) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        let mut e = Engine { child, to, from };
        e.ask("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "0" } }));
        e
    }

    /// An engine in the middle of an export to `<name>.mp4`, with a slow FFmpeg of its own, and where that beats.
    fn exporting(&self, name: &str) -> (Engine, PathBuf) {
        let tools = self.0.join(name);
        std::fs::create_dir_all(&tools).unwrap();
        let (source, slow) = (tools.join("slow.rs"), tools.join(format!("slow{}", std::env::consts::EXE_SUFFIX)));
        std::fs::write(&source, SLOW).unwrap();
        let made = Command::new(std::env::var_os("RUSTC").unwrap_or("rustc".into())).args(["--edition", "2021", "-o"]).arg(&slow).arg(&source).output().expect("run rustc");
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let mut e = self.engine(Some(&slow));
        let project = format!("{name}.toma");
        e.call("project_create", json!({ "project": project, "width": 64, "height": 36, "frame_rate": 30 }));
        e.call("edit_apply", json!({ "project": project, "expected_revision": 0, "ops": [{ "op": "add_text", "id": "t", "text": "a", "font": "DM Sans 700", "size_px": 12, "x": 2, "y": 20, "start": 0, "duration": 1 }] }));
        e.send("tools/call", json!({ "name": "render_range", "arguments": { "project": project, "output": format!("{name}.mp4") } }));
        let beat = tools.join("beat");
        until("FFmpeg runs", || size(&beat) > 0);
        (e, beat)
    }

    /// The temporary files of an export.
    fn scraps(&self, name: &str) -> Vec<PathBuf> {
        let start = format!(".{name}.mp4.");
        std::fs::read_dir(self.films()).unwrap().map(|e| e.unwrap().path()).filter(|p| p.file_name().unwrap().to_str().unwrap().starts_with(&start)).collect()
    }
}

fn size(file: &Path) -> u64 {
    std::fs::metadata(file).map_or(0, |m| m.len())
}

fn until(what: &str, is: impl Fn() -> bool) {
    let start = Instant::now();
    while !is() {
        assert!(start.elapsed() < Duration::from_secs(60), "waited for: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn ffmpeg_ends_with_an_engine_that_is_stopped() {
    let f = Folder::new("ffmpeg");
    let (mut engine, beat) = f.exporting("film");
    engine.stop();
    // Whoever stopped it tidies up, as the app does.
    std::thread::sleep(Duration::from_millis(100));
    f.scraps("film").iter().for_each(|s| std::fs::remove_file(s).unwrap());
    let beats = size(&beat);
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!(f.scraps("film"), Vec::<PathBuf>::new(), "written after the engine ended");
    assert_eq!(size(&beat), beats, "FFmpeg still runs");
}

#[test]
fn the_next_engine_removes_what_a_stopped_one_left_and_nothing_else() {
    let f = Folder::new("left");
    let (mut stopped, _) = f.exporting("stopped");
    let (running, beat) = f.exporting("running");
    // Named as one of Tomada's, but no engine said that it writes it.
    let other = f.films().join(".stopped.mp4.1-1.tmp");
    std::fs::write(&other, "mine").unwrap();
    stopped.stop();
    let mut left = f.scraps("stopped");
    left.retain(|p| *p != other);
    assert!(!left.is_empty(), "this shows nothing");
    let held = f.scraps("running");
    assert!(!held.is_empty());

    let _next = f.engine(None);
    until("the leftovers are gone", || left.iter().all(|p| !p.exists()));
    // Long enough for the rest to have gone too.
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "mine");
    assert!(held.iter().all(|p| p.exists()), "{held:?}");
    let beats = size(&beat);
    until("the other export goes on", || size(&beat) > beats);
    drop(running);
}
