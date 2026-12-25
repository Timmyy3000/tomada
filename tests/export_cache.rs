//! An export with a graphics card keeps only the frames that hold nothing up,
//! and one drawn by software keeps them all. The film is the same, byte for
//! byte, whatever was kept and whatever was reused. Needs ffmpeg.

use std::path::PathBuf;
use std::process::Command;

use serde_json::json;
use tomada::{CacheConfig, RangeRender, Time, Workspace};

const P: &str = "film.toma";
const FRAMES: i64 = 75;

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Three seconds of a picture that moves, with a line that moves over it: no two frames are alike.
fn film(name: &str) -> (Root, Workspace) {
    let dir = std::env::temp_dir().join(format!("tomada-export-cache-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let root = Root(dir.canonicalize().unwrap());
    let made = Command::new("ffmpeg").current_dir(&root.0).args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=25:d=3", "-vf", "noise=alls=20:allf=t", "-c:v", "libx264", "-pix_fmt", "yuv420p", "shot.mp4"]).status().unwrap();
    assert!(made.success());
    let mut ws = Workspace::with_cache(&root.0, CacheConfig::default()).unwrap();
    ws.project_create_timeline(P, 640, 360, Time::int(25), Some(48000)).unwrap();
    let media = ws.media_import(P, "shot.mp4").unwrap().hash;
    let ops = json!([
        { "op": "add_clip", "id": "shot", "media": media, "stream": "video", "track": 0, "start": 0, "duration": 3 },
        { "op": "add_text", "id": "line", "text": "Kat", "font": "DM Sans 700", "size_px": 60, "x": 20, "y": 100, "start": 0, "duration": 3 },
        { "op": "set_keyframes", "layer": "line", "property": "position", "keys": [{ "at": 0, "value": { "x": 20, "y": 100 } }, { "at": 3, "value": { "x": 400, "y": 300 } }] }
    ]);
    ws.edit_apply(P, 0, &serde_json::from_value::<Vec<_>>(ops).unwrap(), None, None).unwrap();
    (root, ws)
}

fn bytes(r: &RangeRender) -> (&str, &str, &str) {
    (&r.frames_sha256, &r.audio_sha256, &r.file_sha256)
}

#[test]
fn the_film_is_the_same_whatever_is_kept_of_it() {
    let (_root, mut ws) = film("same");
    for output in ["film.mp4", "film.mkv"] {
        let clean = ws.render_range_clean(P, output, None, None, None, true, false).unwrap();
        for software in [false, true] {
            ws.count_as_software(software);
            ws.cache_clear();
            let first = ws.render_range(P, output, None, None, None, true, false).unwrap();
            assert_eq!((first.reuse.rendered, first.reuse.reused), (FRAMES, 0));
            let kept = ws.cache_status().entries as i64;
            // Now some are read back and others drawn, in between each other.
            let again = ws.render_range(P, output, None, None, None, true, false).unwrap();
            assert_eq!((again.reuse.reused, again.reuse.rendered), (kept, FRAMES - kept), "software {software}");
            assert!(if software { kept == FRAMES } else { kept > 0 }, "software {software}: {kept} kept");
            assert_eq!((bytes(&first), bytes(&again)), (bytes(&clean), bytes(&clean)), "{output}, software {software}");
        }
    }
    assert!(ws.render_verify(P, None, None, None).unwrap().identical);
}
