//! Captions that name no colour and no outline are what they were before
//! those fields came: the same stored state and the same pictures. The
//! pictures in `fixtures/captions` and the hashes below were made by the
//! engine of contract 0.49.0. Needs ffmpeg and a graphics adapter.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use tomada::{AssetKind, CacheConfig, Request, Time, Workspace};

const P: &str = "defaults.toma";

/// A folder of its own, gone when the test ends.
struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

/// Every look the fields of contract 0.49.0 give, a second each: the default, a box at the top, Greek
/// and Vietnamese at the top level in another weight, two lines in the middle, and Arabic in a font of
/// its own beside Latin.
fn ops(backdrop: &str, arabic: &str) -> Value {
    json!([
        { "op": "add_clip", "id": "v", "media": backdrop, "stream": "video", "track": 0, "start": 0, "duration": 5 },
        { "op": "set_captions", "captions": { "style": { "size": 30 }, "cues": [
            { "id": "plain", "start": 0, "end": 1, "text": "Welcome back, a caption that wraps" },
            { "id": "boxed", "start": 1, "end": 2, "text": "On a box", "style": { "position": "top", "background": "box" } },
            { "id": "greek", "start": 2, "end": 3, "text": "Ωμέγα Tiếng", "style": { "weight": 700 } },
            { "id": "lines", "start": 3, "end": 4, "text": "One\nTwo jumps", "style": { "position": "middle", "size": 41.5 } },
            { "id": "arabic", "start": 4, "end": 5, "text": "مرحبا you", "style": { "font": arabic } }
        ] } },
        { "op": "set_caption_style", "weight": 500 }
    ])
}

const NAMES: [&str; 5] = ["plain", "boxed", "greek", "lines", "arabic"];

#[test]
fn a_project_without_colour_or_outline_keeps_its_hash_and_its_pictures() {
    let dir = std::env::temp_dir().join(format!("tomada-caption-defaults-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let root = Root(dir.canonicalize().unwrap());
    std::fs::copy(fixtures().join("captions/backdrop.png"), root.0.join("backdrop.png")).unwrap();
    std::fs::copy(fixtures().join("fonts/NotoSansArabic-Bold.ttf"), root.0.join("arabic.ttf")).unwrap();
    let mut ws = Workspace::with_cache(&root.0, CacheConfig { dir: Some(root.0.join("cache")), ..Default::default() }).unwrap();
    ws.project_create_timeline(P, 320, 180, Time::int(30), None).unwrap();
    let backdrop = ws.media_import(P, "backdrop.png").unwrap().hash;
    let arabic = ws.asset_import(P, "arabic.ttf", AssetKind::Font).unwrap().hash;
    let request: Request = serde_json::from_value(json!({ "tool": "edit_apply", "args": { "project": P, "expected_revision": 0, "ops": ops(&backdrop, &arabic) } })).unwrap();
    let made = ws.execute(request).unwrap();
    assert_eq!(made["state_hash"], "7ae47a30d544fc1c276886a541bf5837dbda4ae52420f21da731fa8fe4167c17");
    for (i, name) in NAMES.iter().enumerate() {
        let rgb = ws.render_frame_pixels_clean(P, None, i as i64 * 30 + 10).unwrap().1;
        let before = tomada::image::decode_png(&std::fs::read(fixtures().join(format!("captions/{name}.png"))).unwrap()).unwrap();
        // Another graphics driver may round a colour the other way, and nothing more.
        let off = rgb.chunks(3).zip(before.data.chunks(4)).map(|(a, b)| (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap());
        let (most, differ) = off.fold((0, 0), |(most, n), d| (most.max(d), n + (d > 0) as usize));
        println!("{name}: {differ} pixels differ, by {most} at most");
        // The pictures are of Linux. A Mac's card is 2 off in up to 23 pixels of one, at letters and in their shadow: measured
        // on 1 January 2027.
        let round = if cfg!(target_os = "macos") { 2 } else { 1 };
        assert!(most <= round, "{name}: a pixel is {most} off");
    }
}
