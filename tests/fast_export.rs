//! `fast` of `render_range`: an NVIDIA card encodes the file where that works, and where it does not, or gives up on
//! the way, the file is the one without `fast`. There is no such card here, so on Unix a program stands in for FFmpeg
//! and gives the card's part to libx264, or fails at it.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};

const P: &str = "film.toma";
const FRAMES: i64 = 40;

struct Studio {
    root: PathBuf,
    server: Child,
    to: Option<ChildStdin>,
    from: BufReader<ChildStdout>,
    id: i64,
    /// How far the last call had got, each time it said so.
    progress: Vec<f64>,
}

impl Studio {
    /// `ffmpeg`: what stands in for it, when something does.
    fn new(name: &str, ffmpeg: Option<&dyn Fn(&Path) -> PathBuf>) -> Studio {
        let root = std::env::temp_dir().join(format!("tomada-fast-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let made = Command::new("ffmpeg").current_dir(&root).args(["-v", "error", "-nostdin", "-y", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=20:duration=2", "-c:v", "ffv1", "-pix_fmt", "bgr0", "shot.mkv"]).status().unwrap();
        assert!(made.success());
        let mut c = Command::new(env!("CARGO_BIN_EXE_tomada-mcp"));
        c.args(["--no-app", "--root"]).arg(&root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        if let Some(ffmpeg) = ffmpeg {
            c.env("TOMADA_FFMPEG", ffmpeg(&root));
        }
        let mut server = c.spawn().unwrap();
        let (to, from) = (server.stdin.take(), BufReader::new(server.stdout.take().unwrap()));
        let mut s = Studio { root, server, to, from, id: 0, progress: Vec::new() };
        s.ask("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "0" } }));
        s.call("project_create", json!({ "project": P, "width": 320, "height": 180, "frame_rate": 20 })).unwrap();
        let shot = s.call("media_import", json!({ "project": P, "path": "shot.mkv" })).unwrap()["hash"].clone();
        let clip = json!({ "op": "add_clip", "id": "a", "media": shot, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": 2 });
        s.call("edit_apply", json!({ "project": P, "expected_revision": 0, "ops": [clip] })).unwrap();
        s
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        self.progress.clear();
        writeln!(self.to.as_mut().unwrap(), "{}", json!({ "jsonrpc": "2.0", "id": self.id, "method": method, "params": params })).unwrap();
        loop {
            let mut line = String::new();
            assert!(self.from.read_line(&mut line).unwrap() > 0, "the engine ended");
            let said: Value = serde_json::from_str(&line).unwrap();
            if said["id"] == self.id {
                return said["result"].clone();
            }
            self.progress.extend(said["params"]["progress"].as_f64());
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let said = self.ask("tools/call", json!({ "name": tool, "arguments": args, "_meta": { "progressToken": "t" } }));
        match said["isError"].as_bool().unwrap_or(false) {
            true => Err(said["structuredContent"]["error"]["message"].as_str().unwrap().to_string()),
            false => Ok(said["structuredContent"].clone()),
        }
    }

    fn export(&mut self, output: &str, more: Value) -> Result<Value, String> {
        let mut args = json!({ "project": P, "output": output });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        self.call("render_range", args)
    }

    /// Exported as usual and with `fast`: the second is the first, to the byte, and says so in one sentence.
    fn falls_back(&mut self) {
        let usual = self.export("usual.mp4", json!({})).unwrap();
        assert!(usual["fast"].is_null() && !said_so(&usual), "{usual}");
        // Drawn anew, so that the frames of a second go are not all from the cache.
        let fast = self.export("fast.mp4", json!({ "fast": true, "clean": true, "frame_hashes": true })).unwrap();
        assert!(fast["fast"] == false && said_so(&fast), "{fast}");
        for same in ["file_sha256", "frames_sha256", "audio_sha256"] {
            assert_eq!(fast[same], usual[same], "{same}");
        }
        assert_eq!(fast["frame_hashes"].as_array().unwrap().len() as i64, FRAMES);
        assert!(self.progress.is_sorted() && self.progress.last() == Some(&100.0), "{:?}", self.progress);
        self.nothing_left(&["fast.mp4", "usual.mp4"]);
    }

    /// Only these files of all that were made.
    fn nothing_left(&self, films: &[&str]) {
        // An encoder that isn't wanted any more has a moment to let go of its file.
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while std::fs::read_dir(&self.root).unwrap().any(|f| f.unwrap().file_name().to_string_lossy().ends_with(".tmp")) && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let mut there: Vec<String> = std::fs::read_dir(&self.root).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).filter(|f| f.contains(".mp4") || f.ends_with(".tmp")).collect();
        there.sort();
        assert_eq!(there, films);
    }
}

impl Drop for Studio {
    fn drop(&mut self) {
        drop(self.to.take());
        let _ = self.server.wait();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn said_so(made: &Value) -> bool {
    made["warnings"].as_array().unwrap().iter().filter(|w| w.as_str().unwrap().starts_with("fast: ")).count() == 1
}

#[test]
fn fast_is_for_an_mp4_in_standard_quality() {
    let mut s = Studio::new("refused", None);
    for (output, more) in [("a.mkv", json!({ "fast": true })), ("a.mp4", json!({ "fast": true, "quality": "high" })), ("a.mp4", json!({ "fast": true, "quality": "draft" }))] {
        let e = s.export(output, more).unwrap_err();
        assert!(e.contains("fast is for an .mp4 in standard quality"), "{e}");
    }
    s.nothing_left(&[]);
}

/// Whatever this computer has: the reply says which it was, and the film is whole.
#[test]
fn fast_works_or_says_that_it_does_not() {
    let mut s = Studio::new("here", None);
    let check = s.call("fast_check", json!({ "project": P })).unwrap();
    let works = check["works"].as_bool().unwrap();
    assert_eq!(works, check["why"].is_null(), "{check}");
    if !works {
        return s.falls_back();
    }
    let made = s.export("fast.mp4", json!({ "fast": true, "quality": "standard" })).unwrap();
    assert!(made["fast"] == true && !said_so(&made), "{made}");
    assert_eq!(frames(&s.root.join("fast.mp4")), FRAMES);
}

fn frames(film: &Path) -> i64 {
    let said = Command::new("ffprobe").args(["-v", "error", "-count_frames", "-select_streams", "v", "-show_entries", "stream=nb_read_frames", "-of", "csv=p=0"]).arg(film).output().unwrap();
    String::from_utf8_lossy(&said.stdout).trim().trim_end_matches(',').parse().unwrap()
}

#[cfg(unix)]
mod with_a_stand_in {
    use super::*;

    /// A program in FFmpeg's place. What asks for the card's encoder gets libx264 with `card` before it; `card` is
    /// shell, and knows `$trying` and, in `$bytes`, how much ten frames are.
    fn ffmpeg(root: &Path, card: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let script = format!(
            r#"#!/bin/sh
bytes=$((320 * 180 * 3 * 10))
case " $* " in
*" h264_nvenc "*)
  case " $* " in *" -preset p4 -rc vbr -cq 25 -b:v 0 "*) ;; *) echo "other settings: $*" >&2; exit 9 ;; esac
  trying=
  case " $* " in *" lavfi "*) trying=1 ;; esac
  before=
  for a; do
    shift
    case "$before $a" in
    *" h264_nvenc") set -- "$@" libx264 ;;
    "-preset p4") set -- "$@" ultrafast ;;
    *" -rc" | "-rc vbr" | *" -b:v" | "-b:v 0") ;;
    *" -cq") set -- "$@" -crf ;;
    *) set -- "$@" "$a" ;;
    esac
    before=$a
  done
  {card}
  ;;
esac
exec ffmpeg "$@"
"#
        );
        let file = root.join("stand-in");
        std::fs::write(&file, script).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        file
    }

    #[test]
    fn the_card_makes_the_file_when_it_can() {
        let mut s = Studio::new("works", Some(&|root| ffmpeg(root, ":")));
        assert_eq!(s.call("fast_check", json!({ "project": P })).unwrap(), json!({ "works": true }));
        let (usual, fast) = (s.export("usual.mp4", json!({})).unwrap(), s.export("fast.mp4", json!({ "fast": true })).unwrap());
        assert!(fast["fast"] == true && !said_so(&fast), "{fast}");
        assert_ne!(fast["file_sha256"], usual["file_sha256"]);
        // The film and its sound are what they are without it.
        assert_eq!((&fast["frames_sha256"], &fast["audio_sha256"]), (&usual["frames_sha256"], &usual["audio_sha256"]));
        assert_eq!(frames(&s.root.join("fast.mp4")), FRAMES);
        s.nothing_left(&["fast.mp4", "usual.mp4"]);
    }

    #[test]
    fn a_card_that_refuses_changes_nothing() {
        let mut s = Studio::new("refuses", Some(&|root| ffmpeg(root, "echo 'No capable devices found' >&2; exit 1")));
        let check = s.call("fast_check", json!({ "project": P })).unwrap();
        assert!(check["works"] == false && check["why"].as_str().unwrap().contains("No capable devices"), "{check}");
        s.falls_back();
    }

    #[test]
    fn a_card_that_fails_on_the_way_leaves_no_part_of_its_file() {
        let mut s = Studio::new("fails", Some(&|root| ffmpeg(root, r#"[ $trying ] || { head -c $bytes | ffmpeg "$@"; echo 'the device was lost' >&2; exit 1; }"#)));
        assert_eq!(s.call("fast_check", json!({ "project": P })).unwrap()["works"], true);
        s.falls_back();
    }

    #[test]
    fn a_file_with_too_few_frames_is_made_again() {
        let mut s = Studio::new("short", Some(&|root| ffmpeg(root, r#"[ $trying ] || { { head -c $bytes; cat > /dev/null; } | (head -c $bytes | ffmpeg "$@"); exit 0; }"#)));
        s.falls_back();
    }

    /// Another encoder needs the disk as well, so nothing is tried again.
    #[test]
    fn a_full_disk_is_said_and_not_tried_again() {
        let mut s = Studio::new("full", Some(&|root| ffmpeg(root, r#"[ $trying ] || { head -c $bytes > /dev/null; echo 'No space left on device' >&2; exit 1; }"#)));
        let e = s.export("fast.mp4", json!({ "fast": true })).unwrap_err();
        assert!(e.contains("the disk is full"), "{e}");
        s.nothing_left(&[]);
    }

    #[test]
    fn a_cancel_ends_a_trial_that_hangs() {
        let mut s = Studio::new("cancel", Some(&|root| ffmpeg(root, "[ $trying ] && exec sleep 60")));
        s.id += 1;
        let (id, begun) = (s.id, std::time::Instant::now());
        let call = json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": "render_range", "arguments": { "project": P, "output": "fast.mp4", "fast": true } } });
        writeln!(s.to.as_mut().unwrap(), "{call}").unwrap();
        std::thread::sleep(std::time::Duration::from_secs(1));
        writeln!(s.to.as_mut().unwrap(), "{}", json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": id } })).unwrap();
        let mut line = String::new();
        s.from.read_line(&mut line).unwrap();
        let said: Value = serde_json::from_str(&line).unwrap();
        assert_eq!((&said["id"], &said["result"]["structuredContent"]["error"]["code"]), (&json!(id), &json!("cancelled")), "{said}");
        assert!(begun.elapsed().as_secs() < 15, "{:?}", begun.elapsed());
        s.nothing_left(&[]);
    }

    /// By the number of pixels, so an upright film counts as one that lies.
    #[test]
    fn a_film_larger_than_1080p_goes_the_usual_way_without_a_word() {
        let mut s = Studio::new("large", Some(&|root| ffmpeg(root, ":")));
        let shot = s.call("media_import", json!({ "project": P, "path": "shot.mkv" })).unwrap()["hash"].clone();
        for (width, height, fits) in [(1920, 1080, true), (1080, 1920, true), (1920, 1082, false), (3840, 2160, false), (2160, 3840, false)] {
            let film = format!("{width}x{height}.toma");
            s.call("project_create", json!({ "project": film, "width": width, "height": height, "frame_rate": 20 })).unwrap();
            assert_eq!(s.call("fast_check", json!({ "project": film })).unwrap()["works"], fits, "{film}");
            s.call("media_import", json!({ "project": film, "path": "shot.mkv" })).unwrap();
            let clip = json!({ "op": "add_clip", "id": "a", "media": shot, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": "1/10" });
            s.call("edit_apply", json!({ "project": film, "expected_revision": 0, "ops": [clip] })).unwrap();
            let mut made = |name: &str, fast: bool| s.call("render_range", json!({ "project": film, "output": format!("{width}-{height}-{name}.mp4"), "fast": fast })).unwrap();
            let (usual, fast) = (made("usual", false), made("fast", true));
            assert!(fast["fast"] == fits && !said_so(&fast), "{fast}");
            assert_eq!(fast["file_sha256"] == usual["file_sha256"], !fits, "{film}");
        }
    }
}
