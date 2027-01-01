//! A computer without memory, and an FFmpeg that ends: the call says what
//! happened, nothing half-made is kept, and the next call works. Needs ffmpeg
//! and a graphics adapter.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};
use tomada::{Op, Stream, Time, Workspace};

const P: &str = "film.toma";

struct Root(PathBuf);

impl Root {
    /// Two seconds of a clip on a canvas of another size, with a caption, so that every frame is drawn.
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-memory-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = Root(dir.canonicalize().unwrap());
        let made = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=30:duration=2", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"]).arg(root.0.join("clip.mp4")).status();
        assert!(made.expect("run ffmpeg").success());
        let mut ws = Workspace::without_cache(&root.0).unwrap();
        ws.project_create_timeline(P, 640, 360, Time::int(30), None).unwrap();
        let media = ws.media_import(P, "clip.mp4").unwrap().hash;
        let ops: Vec<Op> = serde_json::from_value(json!([
            { "op": "add_clip", "id": "one", "media": media, "stream": Stream::Video, "start": 0, "duration": 2 },
            { "op": "add_cue", "id": "c", "start": 0, "end": 2, "text": "Hello" }
        ]))
        .unwrap();
        ws.edit_apply(P, 0, &ops, None, None).unwrap();
        root
    }

    /// What is in it besides what the engine keeps for itself.
    fn names(&self) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n != ".tomada-cache").collect();
        out.sort();
        out
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Server {
    process: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    asked: i64,
}

impl Server {
    fn start(root: &Path, with: &[(&str, &str)]) -> Server {
        let mut process = Command::new(env!("CARGO_BIN_EXE_tomada-mcp"))
            .args(["--no-app", "--no-cache", "--root"])
            .arg(root)
            .envs(with.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (stdin, stdout) = (process.stdin.take(), BufReader::new(process.stdout.take().unwrap()));
        Server { process, stdin, stdout, asked: 0 }
    }

    /// An export with its progress, as an agent asks for one: the error's code and words, or none.
    fn export(&mut self) -> Option<(String, String)> {
        self.asked += 1;
        let params = json!({ "name": "render_range", "arguments": { "project": P, "output": "film.mp4", "overwrite": true }, "_meta": { "progressToken": 1 } });
        writeln!(self.stdin.as_mut().unwrap(), "{}", json!({ "jsonrpc": "2.0", "id": self.asked, "method": "tools/call", "params": params })).unwrap();
        loop {
            let mut line = String::new();
            assert!(self.stdout.read_line(&mut line).unwrap() > 0, "the server ended without an answer");
            let said: Value = serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line}"));
            if said["id"] == self.asked {
                let e = &said["result"]["structuredContent"]["error"];
                assert_eq!(said["result"]["isError"], json!(e.is_object()), "{line}");
                return e.is_object().then(|| (e["code"].as_str().unwrap().into(), e["message"].as_str().unwrap().into()));
            }
        }
    }

    /// Its exit code and what it logged, once its input is closed.
    fn end(mut self) -> (Option<i32>, String) {
        self.stdin = None;
        let mut log = String::new();
        self.process.stderr.take().unwrap().read_to_string(&mut log).unwrap();
        (self.process.wait().unwrap().code(), log)
    }
}

/// Waits until no part file is in `dir`: an encoder that isn't wanted any more has a moment to let go of its own.
fn let_go(dir: &std::path::Path) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::fs::read_dir(dir).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().ends_with(".tmp")) {
        assert!(std::time::Instant::now() < until, "a part file is left in {dir:?}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// The first refusal is met with what was kept aside: the call ends with an error and the engine goes on.
#[test]
fn a_call_that_runs_out_of_memory_says_so_and_the_next_one_works() {
    let root = Root::new("once");
    // Before the first frame, and with half of them drawn.
    for refused in ["2,1", "80,1"] {
        let mut server = Server::start(&root.0, &[("TOMADA_TEST_MEMORY", refused)]);
        let (code, words) = server.export().expect("memory was refused");
        assert_eq!(code, "out_of_memory", "{words}");
        assert!(words.starts_with("The computer ran out of memory") && words.contains("Close other programs"), "{words}");
        let_go(&root.0);
        assert_eq!(root.names(), ["clip.mp4", P], "nothing half-made is left");
        assert_eq!(server.export(), None);
        assert_eq!(root.names(), ["clip.mp4", "film.mp4", P]);
        std::fs::remove_file(root.0.join("film.mp4")).unwrap();
        let (exit, log) = server.end();
        assert_eq!(exit, Some(0), "{log}");
    }
}

/// When even that is not enough the engine ends, but not without an answer.
#[test]
fn an_engine_that_has_to_end_answers_first() {
    let root = Root::new("ends");
    let mut server = Server::start(&root.0, &[("TOMADA_TEST_MEMORY", "80,1000000")]);
    let (code, words) = server.export().expect("memory was refused");
    assert_eq!(code, "out_of_memory", "{words}");
    assert!(words.starts_with("The computer ran out of memory") && words.contains("has to be started again"), "{words}");
    let (exit, log) = server.end();
    assert_eq!(exit, Some(tomada::memory::REFUSED), "{log}");
    assert!(log.lines().last().unwrap().contains("the computer ran out of memory"), "{log}");
    // Started again, it goes on as if nothing had been.
    let mut server = Server::start(&root.0, &[]);
    assert_eq!(server.export(), None);
    // What the first had begun is left under a hidden name, as by any program that is ended.
    let seen: Vec<String> = root.names().into_iter().filter(|n| !n.starts_with('.')).collect();
    assert_eq!(seen, ["clip.mp4", "film.mp4", P]);
}

/// An FFmpeg that ends by itself, while it encodes or while it reads.
#[cfg(unix)]
#[test]
fn an_ffmpeg_that_ends_is_told_apart_from_a_computer_without_memory() {
    use std::os::unix::fs::PermissionsExt;
    let root = Root::new("ffmpeg");
    let tools = Root(std::env::temp_dir().join(format!("tomada-memory-{}-tools", std::process::id())));
    std::fs::create_dir_all(&tools.0).unwrap();
    let (program, how) = (tools.0.join("ffmpeg"), tools.0.join("how"));
    // As FFmpeg, unless told how to end in one of its two parts.
    std::fs::write(&program, format!("#!/bin/sh\ncase \"$*\" in *libx264*) part=encode;; *rawvideo*) part=read;; *) part=other;; esac\n[ -e '{0}' ] && . '{0}'\nexec ffmpeg \"$@\"\n", how.display())).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut server = Server::start(&root.0, &[("TOMADA_FFMPEG", program.to_str().unwrap())]);
    for (part, ending, code, says) in [
        ("encode", "head -c 2000000 >/dev/null; kill -9 $$", "media", "FFmpeg ended unexpectedly (was ended by signal 9, as the system does when memory runs out)"),
        ("encode", "head -c 2000000 >/dev/null; exit 3", "media", "FFmpeg ended unexpectedly (ended with exit code 3)"),
        ("encode", "echo 'x264 [error]: malloc of size 3133440 failed' >&2; exit 1", "out_of_memory", "The computer ran out of memory"),
        ("encode", "echo 'film.mp4: No space left on device' >&2; exit 1", "no_space", "the disk is full"),
        ("encode", "echo 'Unknown encoder' >&2; exit 1", "media", "encoding failed: Unknown encoder"),
        ("read", "exit 244", "out_of_memory", "FFmpeg had too little for reading \"clip.mp4\""),
        ("read", "kill -11 $$", "media", "reading source frame 0 of \"clip.mp4\" failed: FFmpeg ended unexpectedly (was ended by signal 11)"),
    ] {
        std::fs::write(&how, format!("[ $part = {part} ] && {{ {ending}; }}\n")).unwrap();
        let (got, words) = server.export().unwrap_or_else(|| panic!("{ending}: the export went well"));
        assert!(got == code && words.contains(says), "{part}, {ending}: {got}: {words}");
        let_go(&root.0);
        assert_eq!(root.names(), ["clip.mp4", P], "{ending}");
        std::fs::remove_file(&how).unwrap();
        assert_eq!(server.export(), None, "after {ending}");
        std::fs::remove_file(root.0.join("film.mp4")).unwrap();
    }
    assert_eq!(server.end().0, Some(0));
}
