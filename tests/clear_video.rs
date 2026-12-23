//! Videos with transparency: one file is an overlay with its sound. ProRes
//! 4444 and VP9, drawn over what is below. Needs ffmpeg with libvpx and a
//! graphics adapter.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};
use tomada::{CacheConfig, Request, Time, Workspace};

const P: &str = "film.toma";
const W: usize = 320;
const H: usize = 180;

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ffmpeg(root: &Path, args: &[&str]) -> Vec<u8> {
    let done = Command::new("ffmpeg").current_dir(root).args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).output().expect("run ffmpeg");
    assert!(done.status.success(), "{args:?}: {}", String::from_utf8_lossy(&done.stderr));
    done.stdout
}

struct Studio {
    ws: Workspace,
    root: Root,
    head: i64,
}

impl Studio {
    /// A blue video, and one with transparency and a tone: red, of which the left third is
    /// solid, the middle one half transparent and the right one clear.
    fn new(name: &str, overlay: &str) -> Studio {
        let dir = std::env::temp_dir().join(format!("tomada-clear-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = Root(dir.canonicalize().unwrap());
        ffmpeg(&root.0, &["-f", "lavfi", "-i", "color=c=0x0000ff:s=320x180:r=30:d=4", "-c:v", "ffv1", "-pix_fmt", "bgr0", "blue.mkv"]);
        let red = "color=c=red:s=320x180:r=30:d=4,format=yuva444p,geq=lum='lum(X,Y)':cb='cb(X,Y)':cr='cr(X,Y)':a='if(lt(X,106),255,if(lt(X,214),128,0))'";
        let codec: &[&str] = match overlay.ends_with(".mov") {
            true => &["-c:v", "prores_ks", "-profile:v", "4444", "-pix_fmt", "yuva444p10le", "-c:a", "pcm_s16le"],
            false => &["-c:v", "libvpx-vp9", "-pix_fmt", "yuva420p", "-crf", "10", "-b:v", "0", "-deadline", "realtime", "-cpu-used", "8", "-g", "30", "-auto-alt-ref", "0", "-c:a", "libopus"],
        };
        ffmpeg(&root.0, &[&["-f", "lavfi", "-i", red, "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=4"], codec, &[overlay]].concat());
        let cache = CacheConfig { dir: Some(root.0.join("cache")), ..Default::default() };
        let mut ws = Workspace::with_cache(&root.0, cache).unwrap();
        ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), Some(48000)).unwrap();
        Studio { ws, root, head: 0 }
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        let request: Request = serde_json::from_value(json!({ "tool": tool, "args": args })).expect("a call a client may send");
        self.ws.execute(request)
    }

    fn import(&mut self, file: &str) -> Value {
        self.call("media_import", json!({ "path": file })).unwrap()
    }

    fn edit(&mut self, ops: Value) -> Value {
        let done = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap();
        self.head = done["revision"].as_i64().unwrap();
        done
    }

    fn undo(&mut self) {
        self.head = self.call("edit_undo", json!({ "expected_revision": self.head })).unwrap()["revision"].as_i64().unwrap();
    }

    fn clips(&mut self) -> Vec<Value> {
        let state = self.call("project_status", json!({ "detail": "full" })).unwrap()["state"].clone();
        state["timeline"]["clips"].as_array().unwrap().clone()
    }

    /// The pixels of a frame: the same with the cache, with source frames from memory, and without either.
    fn frame(&mut self, k: i64) -> Vec<u8> {
        let (_, clean) = self.ws.render_frame_pixels_clean(P, None, k).unwrap();
        for _ in 0..2 {
            assert!(self.ws.render_frame_pixels(P, None, k).unwrap().1 == clean, "frame {k} from the cache");
        }
        clean
    }

    /// The solid, the half transparent and the clear third of a frame.
    fn thirds(&mut self, k: i64) -> [[u8; 3]; 3] {
        thirds(&self.frame(k))
    }

    /// Change what is stored of the overlay, as an older engine had it.
    fn record(&self, hash: &Value, set: &str) {
        let done = rusqlite::Connection::open(self.root.0.join(P)).unwrap().execute(&format!("UPDATE media SET info = {set} WHERE hash = ?1"), [hash.as_str().unwrap()]);
        assert_eq!(done.unwrap(), 1);
    }
}

fn thirds(rgb: &[u8]) -> [[u8; 3]; 3] {
    [50, 160, 270].map(|x| rgb[(90 * W + x) * 3..][..3].try_into().unwrap())
}

fn near(got: [[u8; 3]; 3], want: [[u8; 3]; 3], what: &str) {
    let off = got.iter().flatten().zip(want.iter().flatten()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(off <= 5, "{what}: {got:?}, not {want:?}");
}

const BLUE: [u8; 3] = [0, 0, 255];
const RED: [u8; 3] = [255, 0, 0];
const BOTH: [u8; 3] = [128, 0, 127];
const BLACK: [u8; 3] = [0; 3];

fn clip(id: &str, media: &Value, track: u32, source_in: i64, duration: i64) -> Value {
    json!({ "op": "add_clip", "id": id, "media": media, "stream": "video", "track": track, "start": 0, "source_in": source_in, "duration": duration })
}

fn drawn_with_its_transparency(name: &str, overlay: &str) {
    let mut s = Studio::new(name, overlay);
    let (blue, over) = (s.import("blue.mkv"), s.import(overlay));
    assert_eq!((&over["video"]["clear"], &over["warnings"], &blue["video"]["clear"]), (&json!(true), &Value::Null, &Value::Null));
    let (blue, over) = (blue["hash"].clone(), over["hash"].clone());

    // By itself it is over black. Then over the blue, with the sound of the same file.
    let done = s.edit(json!([clip("o", &over, 1, 0, 4)]));
    assert_eq!(done["ops"][0]["clear"], json!(true));
    near(s.thirds(10), [RED, [128, 0, 0], BLACK], "over nothing");
    s.edit(json!([clip("b", &blue, 0, 0, 4), { "op": "add_clip", "id": "s", "media": over, "stream": "audio", "track": 0, "start": 0, "duration": 4 }]));
    assert!(s.clips().iter().all(|c| c["clear"].is_null() == (c["id"] != "o")), "only the video clip of it is marked");
    near(s.thirds(10), [RED, BOTH, BLUE], "over blue");

    // Whatever is done to it, what is below shows through.
    for (what, op, want) in [
        ("opacity", json!({ "op": "set_transform", "clip": "o", "opacity": 0.5 }), [BOTH, [64, 0, 191], BLUE]),
        ("keys", json!({ "op": "set_keyframes", "clip": "o", "property": "opacity", "keys": [{ "at": 0, "value": 0 }, { "at": 2, "value": 1 }] }), [[43, 0, 212], [21, 0, 234], BLUE]),
        ("moved", json!({ "op": "set_transform", "clip": "o", "x": 108 }), [BLUE, RED, BOTH]),
        ("blur", json!({ "op": "add_effect", "clip": "o", "effect": "blur", "radius": 6 }), [RED, BOTH, BLUE]),
        ("effect", json!({ "op": "add_effect", "clip": "o", "effect": "colour_adjust", "params": { "saturation": 1 } }), [RED, BOTH, BLUE]),
        ("mask", json!({ "op": "set_mask", "clip": "o", "mask": { "path": "M106 0H320V180H106Z" } }), [BLUE, BOTH, BLUE]),
    ] {
        s.edit(json!([op]));
        near(s.thirds(10), want, what);
        s.undo();
    }

    // Cut, trimmed and joined it is the same picture, and the mark goes along.
    let whole = s.clips();
    s.edit(json!([{ "op": "split_clip", "id": "o", "at": 2, "new_id": "p" }, { "op": "trim_clip", "id": "p", "edge": "start", "to": 3 }]));
    near(s.thirds(59), [RED, BOTH, BLUE], "before the cut");
    near(s.thirds(75), [BLUE; 3], "trimmed away");
    near(s.thirds(100), [RED, BOTH, BLUE], "after the trim");
    s.edit(json!([{ "op": "trim_clip", "id": "p", "edge": "start", "to": 2 }, { "op": "join_clips", "id": "o", "next": "p" }]));
    assert_eq!(s.clips(), whole);
    s.edit(json!([{ "op": "remove_clip", "id": "o" }]));
    s.undo();
    assert_eq!(s.clips(), whole, "undone, it is marked as it was");

    // Mixed with a clip that comes in: in the middle, half of each, and nothing of it stays.
    s.edit(json!([{ "op": "trim_clip", "id": "o", "edge": "end", "to": 2 }]));
    let mut next = clip("n", &over, 1, 2, 2);
    next["start"] = json!(2);
    s.edit(json!([next, { "op": "set_transform", "clip": "n", "x": 108 }, { "op": "add_transition", "id": "t", "transition": "dissolve", "from": "o", "to": "n", "before": "1/2", "after": "1/2" }]));
    near(s.thirds(60), [BOTH, [191, 0, 64], [64, 0, 191]], "half-way through a dissolve");
    near(s.thirds(80), [BLUE, RED, BOTH], "after it");

    // A live preview shows what a frame does, while it rests and once small copies could be there.
    let film = s.ws.live_film(P, None).unwrap();
    for k in [10, 60, 80] {
        let live = s.ws.live_frame(&film, k, (W as u32, H as u32)).unwrap();
        let live: Vec<u8> = live.chunks_exact(live.len() / (W * H)).flat_map(|p| [p[0], p[1], p[2]]).collect();
        near(thirds(&live), s.thirds(k), "live");
    }
    s.ws.live_rest();

    // An export is its frames, read ahead or not, with the sound.
    let range = s.ws.render_range(P, "r.mkv", None, Some(Time::ZERO), Some(Time::int(4)), false, true).unwrap();
    let clean = s.ws.render_range_clean(P, "c.mkv", None, Some(Time::ZERO), Some(Time::int(4)), false, true).unwrap();
    assert_eq!(range.frame_hashes, clean.frame_hashes);
    let film = ffmpeg(&s.root.0, &["-i", "c.mkv", "-map", "0:v:0", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
    for k in [10, 60, 80] {
        assert!(film[k * W * H * 3..][..W * H * 3] == s.frame(k as i64)[..], "frame {k} of the export");
    }
    let sound = ffmpeg(&s.root.0, &["-i", "c.mkv", "-map", "0:a:0", "-f", "f32le", "-"]);
    let loudest = sound.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap()).abs()).fold(0.0, f32::max);
    assert!(loudest > 0.1, "the tone: {loudest}");
}

#[test]
fn prores_with_transparency_is_drawn_with_it() {
    drawn_with_its_transparency("prores", "over.mov");
}

#[test]
fn vp9_with_transparency_is_drawn_with_it() {
    drawn_with_its_transparency("vp9", "over.webm");
}

#[test]
fn many_at_once_are_read_like_one() {
    let mut s = Studio::new("many", "over.webm");
    let (blue, over) = (s.import("blue.mkv")["hash"].clone(), s.import("over.webm")["hash"].clone());
    // More than there are decoders kept for: the frames of all come out of shared ones, beside one without.
    let clips: Vec<Value> = (0..6).map(|i| clip(&format!("o{i}"), &over, i + 1, i64::from(i % 3), 1)).chain([clip("b", &blue, 0, 0, 1)]).collect();
    s.edit(json!(clips));
    // Six halves over each other leave a 64th of the blue.
    near(s.thirds(10), [RED, [251, 0, 4], BLUE], "six of them");
}

#[test]
fn a_clip_from_before_stays_as_it_was() {
    let mut s = Studio::new("before", "over.mov");
    let (blue, over) = (s.import("blue.mkv")["hash"].clone(), s.import("over.mov")["hash"].clone());
    // As an engine before contract 0.50.0 stored it: nothing but a warning, and a clip without the mark.
    s.record(&over, "json_remove(info, '$.video.clear')");
    s.edit(json!([clip("b", &blue, 0, 0, 4), clip("old", &over, 1, 0, 4)]));
    s.record(&over, "json_set(info, '$.warnings', json_array('this video has transparency, which is not drawn: it shows as a whole rectangle.'))");
    assert!(s.clips().iter().all(|c| c["clear"].is_null()));
    near(s.thirds(10), [RED; 3], "the whole rectangle");

    // Imported again it says what to do, and changes nothing by that.
    let again = s.import("over.mov");
    assert!(again["warnings"][0].as_str().unwrap().contains("add it again"), "{again}");
    near(s.thirds(10), [RED; 3], "still the whole rectangle");

    // Added again it has its transparency, also beside the old one: frames of the two are not mixed up in memory.
    s.edit(json!([{ "op": "trim_clip", "id": "old", "edge": "end", "to": 2 }]));
    let mut new = clip("new", &over, 1, 0, 2);
    new["start"] = json!(2);
    s.edit(json!([new]));
    for _ in 0..2 {
        near(s.thirds(10), [RED; 3], "the old one");
        near(s.thirds(70), [RED, BOTH, BLUE], "the new one, of the same source frame");
    }
    // The mark is the engine's to set.
    let mut marked = clip("x", &over, 2, 0, 1);
    marked["clear"] = json!(true);
    let refused = s.call("edit_apply", json!({ "expected_revision": s.head, "ops": [marked] })).unwrap_err();
    assert!(refused.message.contains("leave it out"), "{refused:?}");
}
