//! Parts of a film as groups: clips, sound, captions and layers that belong
//! together. Every edit goes in as the JSON an agent sends. Needs ffmpeg and
//! a graphics adapter.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::{Code, Request, State, Workspace};

const P: &str = "film.toma";
const W: usize = 64;
const H: usize = 36;

struct Studio {
    ws: Workspace,
    root: PathBuf,
    head: i64,
    film: String,
}

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Studio {
    /// A project of ten frames a second and a file of 40 s with picture and sound.
    fn new(name: &str) -> Studio {
        let dir = std::env::temp_dir().join(format!("tomada-film-parts-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let (picture, sound) = ("testsrc2=size=64x36:rate=10:duration=40", "sine=frequency=330:sample_rate=48000:duration=40");
        let made = Command::new("ffmpeg").current_dir(&root).args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", picture, "-f", "lavfi", "-i", sound, "-c:v", "ffv1", "-pix_fmt", "bgr0", "-c:a", "pcm_s16le", "film.mkv"]).status().expect("run ffmpeg");
        assert!(made.success());
        let ws = Workspace::without_cache(&root).unwrap();
        let mut s = Studio { ws, root, head: 0, film: String::new() };
        s.call("project_create", json!({ "width": W, "height": H, "frame_rate": 10 })).unwrap();
        s.film = s.call("media_import", json!({ "path": "film.mkv" })).unwrap()["hash"].as_str().unwrap().to_string();
        s
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        self.ws.execute(serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).expect("a call a client may send"))
    }

    fn edit(&mut self, ops: Value) -> Value {
        let done = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap_or_else(|e| panic!("{e}: {ops}"));
        self.head = done["revision"].as_i64().unwrap();
        done
    }

    #[allow(dead_code)]
    fn refused(&mut self, ops: Value) -> String {
        let before = self.hash();
        let e = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap_err();
        assert!(e.code == Code::InvalidOp && self.hash() == before, "{e}");
        e.message
    }

    #[allow(dead_code)]
    fn state(&mut self) -> State {
        self.ws.project_status(P, None).unwrap().state
    }

    fn hash(&mut self) -> String {
        self.ws.project_status(P, None).unwrap().state_hash
    }

    fn frame(&mut self, k: i64) -> Vec<u8> {
        self.ws.render_frame_pixels(P, None, k).unwrap().1
    }
}

/// The example of `docs/moving-graphics.md`, on a canvas of this size.
#[test]
fn a_part_fades_to_black_as_one() {
    let mut s = Studio::new("black");
    let film = s.film.clone();
    s.edit(json!([
        { "op": "add_clip", "id": "under", "media": film, "stream": "video", "track": 0, "start": 0, "duration": 4, "sound": true },
        { "op": "add_clip", "id": "over", "media": film, "stream": "video", "track": 1, "start": 0, "source_in": 9, "duration": 4 }
    ]));
    let (plain, last) = (s.frame(35), s.frame(39));
    s.edit(json!([
        { "op": "add_vector", "id": "to-black", "path": "M0 0H64V36H0Z", "fill": "#000000", "x": 0, "y": 0, "start": 3, "duration": 1 },
        { "op": "set_keyframes", "layer": "to-black", "property": "opacity", "keys": [{ "at": 0, "value": 0 }, { "at": "9/10", "value": 1 }] },
        { "op": "set_fade", "clip": "under-sound", "fade_out": 1 }
    ]));
    // Five ninths of the way, what is left of the upper picture and nothing of the one under it.
    let part = s.frame(35);
    for (now, was) in part.iter().zip(&plain) {
        assert!((*now as f64 - *was as f64 * 4.0 / 9.0).abs() <= 2.0, "{now} of {was}");
    }
    assert!(last.iter().any(|v| *v > 50) && s.frame(39).iter().all(|v| *v == 0), "the last frame is black");
}
