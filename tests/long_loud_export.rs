//! A film longer than the 87 seconds of sound that are kept in memory, exported at a loudness, as an agent asks for it:
//! with an estimate of how long it takes before it begins.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};

const P: &str = "film.toma";
const SECONDS: i64 = 90;
const RATE: i64 = 12;

struct Studio {
    root: PathBuf,
    server: Child,
    to: Option<ChildStdin>,
    from: BufReader<ChildStdout>,
    id: i64,
}

impl Studio {
    fn new() -> Studio {
        let root = std::env::temp_dir().join(format!("tomada-long-loud-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        // Quiet, with a short loud place every ten seconds, for the limiter.
        let sound = "aevalsrc='0.05*sin(2*PI*330*t)+0.8*sin(2*PI*440*t)*lt(mod(t,10),0.05)':s=48000";
        let made = Command::new("ffmpeg")
            .current_dir(&root)
            .args(["-v", "error", "-nostdin", "-y", "-f", "lavfi", "-i", &format!("testsrc2=size=160x90:rate={RATE}"), "-f", "lavfi", "-i", sound])
            .args(["-t", &SECONDS.to_string(), "-c:v", "ffv1", "-pix_fmt", "bgr0", "-c:a", "pcm_s16le", "shot.mkv"])
            .status()
            .unwrap();
        assert!(made.success());
        let mut server = Command::new(env!("CARGO_BIN_EXE_tomada-mcp")).args(["--no-app", "--root"]).arg(&root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let (to, from) = (server.stdin.take(), BufReader::new(server.stdout.take().unwrap()));
        let mut s = Studio { root, server, to, from, id: 0 };
        s.ask("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "0" } }));
        s.call("project_create", json!({ "project": P, "width": 160, "height": 90, "frame_rate": RATE })).unwrap();
        let shot = s.call("media_import", json!({ "project": P, "path": "shot.mkv" })).unwrap()["hash"].clone();
        let clip = |id: &str, stream: &str| json!({ "op": "add_clip", "id": id, "media": shot, "stream": stream, "track": 0, "start": 0, "source_in": 0, "duration": SECONDS });
        // Smaller than the canvas: a frame that is shown as it is needs no drawing, and so no estimate.
        let ops = json!([clip("v", "video"), clip("a", "audio"), { "op": "set_transform", "clip": "v", "scale": 0.5 }]);
        s.call("edit_apply", json!({ "project": P, "expected_revision": 0, "ops": ops })).unwrap();
        s
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        writeln!(self.to.as_mut().unwrap(), "{}", json!({ "jsonrpc": "2.0", "id": self.id, "method": method, "params": params })).unwrap();
        let mut line = String::new();
        assert!(self.from.read_line(&mut line).unwrap() > 0, "the engine ended");
        serde_json::from_str::<Value>(&line).unwrap()["result"].clone()
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let said = self.ask("tools/call", json!({ "name": tool, "arguments": args }));
        match said["isError"].as_bool().unwrap_or(false) {
            true => Err(said["structuredContent"]["error"]["message"].as_str().unwrap().to_string()),
            false => Ok(said["structuredContent"].clone()),
        }
    }

    /// What lies beside the project that a render made.
    fn made(&self) -> Vec<String> {
        let mut there: Vec<String> = std::fs::read_dir(&self.root).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).filter(|f| f.contains(".mp4")).collect();
        there.sort();
        there
    }
}

impl Drop for Studio {
    fn drop(&mut self) {
        drop(self.to.take());
        let _ = self.server.wait();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Samples a channel, and the loudness as FFmpeg measures it.
fn heard(film: &Path) -> (i64, f64) {
    let raw = Command::new("ffmpeg").args(["-v", "error", "-nostdin", "-i"]).arg(film).args(["-map", "0:a:0", "-f", "f32le", "-"]).output().unwrap().stdout;
    let said = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-i"]).arg(film).args(["-map", "0:a:0", "-af", "ebur128", "-f", "null", "-"]).output().unwrap().stderr;
    let said = String::from_utf8_lossy(&said).into_owned();
    let loudness = said.rsplit("I:").next().unwrap().trim().split(' ').next().unwrap().parse().unwrap();
    (raw.len() as i64 / 8, loudness)
}

#[test]
fn a_long_film_is_exported_at_a_loudness() {
    let mut s = Studio::new();
    for (name, more) in [("limited.mp4", json!({ "limiter": true, "minutes": 60 })), ("plain.mp4", json!({})), ("unasked.mp4", json!({ "limiter": true, "minutes": 0 }))] {
        let mut args = json!({ "project": P, "output": name, "loudness_target": -14 });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let done = s.call("render_range", args).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((&done["end_frame"], &done["end_sample"]), (&json!(SECONDS * RATE), &json!(SECONDS * 48000)), "{name}");
        let (samples, loudness) = heard(&s.root.join(name));
        // AAC fills its last packet.
        assert!((0..2048).contains(&(samples - SECONDS * 48000)), "{name}: {samples} samples");
        if more["limiter"] == true {
            assert!((loudness + 14.0).abs() < 0.3, "{name}: {loudness} LUFS, {}", done["normalization"]);
        } else {
            // Without the limiter the peaks hold it down, and the reply says how loud it is.
            let said = done["normalization"]["result"]["integrated_lufs"].as_f64().unwrap();
            assert!(loudness < -15.0 && (loudness - said).abs() < 0.3, "{loudness} and {said}");
        }
    }
    assert_eq!(s.made(), ["limited.mp4", "plain.mp4", "unasked.mp4"]);
}
