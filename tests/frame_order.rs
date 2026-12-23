//! Every frame of a render is the frame drawn alone, in its own place, where
//! frames that wait for the card, frames that need no drawing and frames
//! taken from the cache follow each other. Needs ffmpeg and a graphics adapter.

use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};
use tomada::{contract::*, Workspace};

const P: &str = "order.toma";

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("tomada-order-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn shot(&self, name: &str, source: &str) {
        let made = Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", source, "-c:v", "ffv1", "-pix_fmt", "bgr0"]).arg(self.0.join(name)).status().unwrap();
        assert!(made.success());
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn clip(id: &str, media: &str, start: i64) -> Op {
    Op::AddClip { id: Some(id.into()), media: media.into(), stream: Stream::Video, track: Some(0), start: Time::int(start), source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None }
}

/// The hash of each frame, drawn alone.
fn alone(ws: &mut Workspace, frames: i64) -> Vec<String> {
    (0..frames).map(|k| Sha256::digest(ws.render_frame_pixels_clean(P, None, k).unwrap().1).iter().map(|b| format!("{b:02x}")).collect()).collect()
}

/// A title that holds still over a gap, a clip, a gap and a clip. Without
/// frame keys the gaps are one picture, drawn once.
#[test]
fn a_still_title_over_clips_and_gaps_keeps_every_frame_in_its_place() {
    let dir = Dir::new("gap");
    dir.shot("a.mkv", "testsrc2=size=160x90:rate=10:duration=2");
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/fonts/Inter-Bold.otf"), dir.0.join("Inter-Bold.otf")).unwrap();
    for cached in [false, true] {
        let mut ws = if cached { Workspace::new(&dir.0) } else { Workspace::without_cache(&dir.0) }.unwrap();
        if !cached {
            ws.project_create_timeline(P, 160, 90, Time::int(10), Some(48000)).unwrap();
            let media = ws.media_import(P, "a.mkv").unwrap().hash;
            let font = ws.asset_import(P, "Inter-Bold.otf", AssetKind::Font).unwrap().hash;
            let title = Op::AddTitle { id: Some("t".into()), index: None, text: "HI".into(), font, size_px: 40.0, x: 20.0, y: 60.0, align: Align::Left, color: "#ffffff".into(), opacity: 1.0, tracking_px: 0.0 };
            ws.edit_apply(P, 0, &[clip("a", &media, 1), clip("b", &media, 3), title], None, None).unwrap();
        }
        let right = alone(&mut ws, 40);
        assert!(right[0] == right[25] && right[19] != right[20] && right[18] != right[19], "gaps are one picture, the clip moves");
        assert_eq!(ws.render_range_clean(P, "clean.mkv", None, None, None, true, true).unwrap().frame_hashes.unwrap(), right);
        assert_eq!(ws.render_range(P, "file.mkv", None, None, None, true, true).unwrap().frame_hashes.unwrap(), right);
        assert!(ws.render_verify(P, None, None, None).unwrap().identical);
    }
}

/// Each source frame shows twice. The first goes out twice in different ways:
/// as it is, and then under a caption, from an entry that is damaged.
#[test]
fn a_source_frame_that_goes_out_as_it_is_is_also_drawn_when_its_entry_is_damaged() {
    let dir = Dir::new("damaged");
    dir.shot("a.mkv", "testsrc2=size=160x90:rate=30:duration=1");
    let mut ws = Workspace::new(&dir.0).unwrap();
    ws.project_create_timeline(P, 160, 90, Time::int(60), Some(48000)).unwrap();
    let media = ws.media_import(P, "a.mkv").unwrap().hash;
    let cue: Op = serde_json::from_value(serde_json::json!({ "op": "add_cue", "id": "c", "start": "1/60", "end": "31/60", "text": "Hello" })).unwrap();
    ws.edit_apply(P, 0, &[clip("a", &media, 0), cue], None, None).unwrap();
    let right = alone(&mut ws, 60);
    assert_eq!(ws.render_range(P, "file.mkv", None, None, None, true, true).unwrap().frame_hashes.unwrap(), right);
    let mut damaged = 0;
    for shard in std::fs::read_dir(dir.0.join(".tomada-cache")).unwrap().flatten().filter(|s| s.path().is_dir()) {
        for entry in std::fs::read_dir(shard.path()).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "frame")) {
            let mut bytes = std::fs::read(entry.path()).unwrap();
            bytes[50] ^= 1;
            std::fs::write(entry.path(), bytes).unwrap();
            damaged += 1;
        }
    }
    assert!(damaged > 0);
    let mut fresh = Workspace::new(&dir.0).unwrap();
    let again = fresh.render_range(P, "file.mkv", None, None, None, true, true).unwrap();
    assert_eq!(again.frame_hashes.unwrap(), right);
    assert_eq!(again.reuse.rendered as usize, damaged, "every damaged entry was drawn again");
}
