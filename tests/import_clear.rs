//! A video with transparency is imported with a warning, and doing what the
//! warning says gives the cutout. Needs ffmpeg and a graphics adapter.

use std::process::Command;

use serde_json::json;
use tomada::{Op, Time, Workspace};

#[test]
fn transparency_that_is_not_drawn_is_told_of_with_the_way_to_keep_it() {
    let dir = std::env::temp_dir().join(format!("tomada-clear-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let root = dir.canonicalize().unwrap();
    let ffmpeg = |args: &[&str]| {
        let done = Command::new("ffmpeg").current_dir(&root).args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).status().expect("run ffmpeg");
        assert!(done.success(), "{args:?}");
    };
    // Red on the left half, clear on the right.
    let half = "color=c=red:s=160x90:r=30:d=1,format=yuva444p,geq=lum='lum(X,Y)':cb='cb(X,Y)':cr='cr(X,Y)':a='255*lt(X,80)'";
    ffmpeg(&["-f", "lavfi", "-i", half, "-c:v", "prores_ks", "-profile:v", "4444", "-pix_fmt", "yuva444p10le", "half one.mov"]);
    ffmpeg(&["-f", "lavfi", "-i", half, "-c:v", "libvpx-vp9", "-pix_fmt", "yuva420p", "half.webm"]);
    ffmpeg(&["-f", "lavfi", "-i", "color=c=red:s=160x90:r=30:d=1", "-pix_fmt", "yuv420p", "whole.mp4"]);

    let mut ws = Workspace::without_cache(&root).unwrap();
    for (i, name) in ["half one.mov", "half.webm"].into_iter().enumerate() {
        let p = format!("p{i}.toma");
        ws.project_create_timeline(&p, 160, 90, Time::int(30), None).unwrap();
        assert!(ws.media_import(&p, "whole.mp4").unwrap().warnings.is_empty());
        let media = ws.media_import(&p, name).unwrap();
        let told = media.warnings.iter().find(|w| w.contains("transparency")).unwrap_or_else(|| panic!("{name}: {:?}", media.warnings));
        // What it says to run, run as it stands.
        let command = told.split_once("(ffmpeg ").unwrap().1.split_once(')').unwrap().0;
        let done = Command::new("sh").current_dir(&root).arg("-c").arg(format!("ffmpeg -v error -y {command}")).status().unwrap();
        assert!(done.success(), "{command}");
        let matte = ws.media_import(&p, "matte.mkv").unwrap().hash;
        let ops: Vec<Op> = serde_json::from_value(json!([
            { "op": "add_clip", "id": "c", "media": media.hash, "stream": "video", "track": 0, "start": 0, "duration": 1 },
            { "op": "set_mask", "clip": "c", "mask": { "matte": matte } },
        ]))
        .unwrap();
        ws.edit_apply(&p, 0, &ops, None, None).unwrap();
        let (_, rgb) = ws.render_frame_pixels(&p, None, 10).unwrap();
        let red = |x: usize| rgb[(45 * 160 + x) * 3];
        assert!(red(20) > 200 && red(140) < 20, "{name}: {} and {}", red(20), red(140));
    }
    let _ = std::fs::remove_dir_all(&root);
}
