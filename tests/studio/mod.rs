//! A small film for the tests of a clip's speed, whose frames and samples say where in the file they are from.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};
use tomada::{CacheConfig, Request, Time, Workspace};

pub const P: &str = "film.toma";
pub const W: usize = 160;
pub const H: usize = 90;

pub struct Root(pub PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn ffmpeg(root: &Path, args: &[&str]) -> Vec<u8> {
    let done = Command::new("ffmpeg").current_dir(root).args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).output().expect("run ffmpeg");
    assert!(done.status.success(), "{args:?}: {}", String::from_utf8_lossy(&done.stderr));
    done.stdout
}

pub struct Studio {
    pub ws: Workspace,
    pub root: Root,
    pub head: i64,
    pub media: String,
}

impl Studio {
    /// A clip `a` of four seconds with its sound, from a file of six seconds in which frame `n` is
    /// `2 n` bright and the sound rises all the way.
    pub fn new(name: &str) -> Studio {
        let dir = std::env::temp_dir().join(format!("tomada-speed-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = Root(dir.canonicalize().unwrap());
        // MOV, whose clock tells 30 frames a second exactly.
        ffmpeg(&root.0, &["-f", "lavfi", "-i", "color=black:s=160x90:r=30:d=6,format=gbrp,geq=r='mod(N,120)*2':g='N':b=0", "-f", "lavfi", "-i", "aevalsrc='t/8':s=48000:d=6", "-c:v", "ffv1", "-pix_fmt", "bgr0", "-c:a", "pcm_f32le", "count.mov"]);
        let mut ws = Workspace::with_cache(&root.0, CacheConfig { dir: Some(root.0.join("cache")), ..Default::default() }).unwrap();
        ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), Some(48000)).unwrap();
        let media = ws.media_import(P, "count.mov").unwrap().hash;
        let mut s = Studio { ws, root, head: 0, media };
        let media = s.media.clone();
        s.edit(json!([{ "op": "add_clip", "id": "a", "media": media, "stream": "video", "track": 0, "start": 0, "duration": 4, "sound": 0 }]));
        s
    }

    pub fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        let request: Request = serde_json::from_value(json!({ "tool": tool, "args": args })).expect("a call a client may send");
        self.ws.execute(request)
    }

    pub fn try_edit(&mut self, ops: Value) -> tomada::Result<Value> {
        self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops }))
    }

    pub fn edit(&mut self, ops: Value) -> Value {
        let done = self.try_edit(ops.clone()).unwrap_or_else(|e| panic!("{ops}: {e}"));
        self.head = done["revision"].as_i64().unwrap();
        done
    }

    pub fn refused(&mut self, op: Value, needle: &str) {
        let e = self.try_edit(json!([op])).expect_err("refused");
        assert!(e.message.contains(needle), "{op}: {}", e.message);
    }

    pub fn undo(&mut self) {
        self.head = self.call("edit_undo", json!({ "expected_revision": self.head })).unwrap()["revision"].as_i64().unwrap();
    }

    /// Which source frame an output frame shows, with the cache and without. `None`: black.
    pub fn shows(&mut self, k: i64) -> Option<u8> {
        let (_, clean) = self.ws.render_frame_pixels_clean(P, None, k).unwrap();
        assert!(self.ws.render_frame_pixels(P, None, k).unwrap().1 == clean, "frame {k} from the cache");
        let at = (H / 2 * W + W / 2) * 3;
        assert!(clean[at + 1] == 0 || clean[at] == (clean[at + 1] % 120) * 2, "frame {k}: {:?}", &clean[at..at + 3]);
        (clean[at + 1] > 0).then_some(clean[at + 1])
    }

    /// Samples of the mix, left and right.
    pub fn samples(&mut self, first: i64, count: i64) -> Vec<(f32, f32)> {
        let pcm = self.ws.render_pcm_window(P, self.head, first, count, None, None, false).unwrap().pcm;
        let six = |c: u8| b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/".iter().position(|b| *b == c).unwrap_or(0) as u32;
        let bytes: Vec<u8> = pcm.as_bytes().chunks(4).flat_map(|four| four.iter().fold(0, |all, c| all << 6 | six(*c)).to_be_bytes()[1..].to_vec()).collect();
        let float = |b: &[u8]| f32::from_le_bytes(b.try_into().unwrap());
        bytes.chunks_exact(8).map(|b| (float(&b[..4]), float(&b[4..]))).collect()
    }

    /// The source time of the sound at a time of the timeline, and `None` where there is silence.
    pub fn hears(&mut self, at: f64) -> Option<f64> {
        let first = (at * 48000.0).round() as i64;
        let v = f64::from(self.samples(first, 1)[0].0) * 8.0;
        (v > 1e-6).then_some(v)
    }

    /// Id, start, duration and link of every clip, by track and time.
    pub fn clips(&mut self) -> Vec<Value> {
        let state = self.call("project_status", json!({ "detail": "full" })).unwrap()["state"].clone();
        state["timeline"]["clips"].as_array().unwrap().clone()
    }

    pub fn hash(&mut self) -> String {
        self.ws.project_status(P, None).unwrap().state_hash
    }
}

pub fn close(got: Option<f64>, want: f64) {
    assert!(got.is_some_and(|g| (g - want).abs() < 1e-3), "{got:?}, not {want}");
}
