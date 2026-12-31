//! A frame lays out the layers it shows and no others, and looks the same however it is come to: alone, in any order,
//! after an edit, or as one of a range that lays out more. Needs a graphics adapter.

use std::path::PathBuf;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tomada::{Op, Time, Workspace};

const P: &str = "film.toma";
const FRAMES: i64 = 30;

struct Studio {
    root: PathBuf,
    head: i64,
    ws: Workspace,
}

impl Studio {
    fn new(name: &str) -> Studio {
        let root = std::env::temp_dir().join(format!("tomada-only-what-shows-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let mut ws = Workspace::without_cache(&root).unwrap();
        ws.project_create_timeline(P, 160, 90, Time::int(5), None).unwrap();
        Studio { root, head: 0, ws }
    }

    fn edit(&mut self, ops: Value) {
        let ops: Vec<Op> = serde_json::from_value(ops).unwrap();
        self.head = self.ws.edit_apply(P, self.head, &ops, None, None).unwrap().revision;
    }

    fn look(&mut self, frame: i64) -> Vec<u8> {
        self.ws.render_frame_pixels_clean(P, None, frame).unwrap().1
    }

    /// As an engine draws it that has seen nothing before.
    fn anew(&self, frame: i64) -> Vec<u8> {
        Workspace::without_cache(&self.root).unwrap().render_frame_pixels_clean(P, None, frame).unwrap().1
    }
}

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn text(id: &str, text: &str, y: i64, start: i64, duration: i64) -> Value {
    json!({ "op": "add_text", "id": id, "text": text, "font": "DM Sans 700", "size_px": 18, "x": 8, "y": y, "color": "#ffffff", "start": start, "duration": duration })
}

fn block(id: &str, x: i64, fill: &str, start: i64, duration: i64) -> Value {
    json!({ "op": "add_vector", "id": id, "path": "M0 0H50V40H0Z", "fill": fill, "x": x, "y": 30, "start": start, "duration": duration })
}

fn ball(layer: &str, color: &str, start: i64, duration: i64) -> [Value; 2] {
    [
        json!({ "op": "set_scene", "layer": layer, "scene": { "parts": { "ball": { "shape": "ball", "color": color } } } }),
        json!({ "op": "set_layer", "layer": layer, "start": start, "duration": duration }),
    ]
}

/// Six seconds: words that come and go, a count to the end of the film, a group drawn as one picture whose layers show
/// at other times than each other, two 3D scenes, and a layer that is always there.
fn film(name: &str) -> Studio {
    let mut s = Studio::new(name);
    let mut ops = vec![
        text("first", "First", 20, 0, 2),
        text("last", "Last", 20, 4, 2),
        json!({ "op": "add_text", "id": "n", "text": "{number} on", "number": {}, "font": "DM Sans 700", "size_px": 18, "x": 90, "y": 20, "color": "#ffd400", "start": 2, "duration": 4 }),
        json!({ "op": "set_keyframes", "layer": "n", "property": "number", "keys": [{ "at": 0, "value": 0 }, { "at": 4, "value": 400 }] }),
        block("one", 20, "#3366aa", 1, 2),
        block("two", 45, "#aa6633", 2, 3),
        json!({ "op": "group_range", "group": "both", "clips": [], "layers": ["one", "two"] }),
        json!({ "op": "set_group", "group": "both", "keyframes": [{ "property": "opacity", "keys": [{ "at": 0, "value": 1 }, { "at": 4, "value": 0.3 }] }] }),
        json!({ "op": "add_vector", "id": "always", "path": "M0 0H160V6H0Z", "fill": "#22cc66", "x": 0, "y": 84 }),
    ];
    ops.extend(ball("red", "#e02020", 0, 2));
    ops.extend(ball("blue", "#2020e0", 3, 2));
    s.edit(json!(ops));
    s
}

#[test]
fn a_frame_come_to_alone_is_the_one_of_the_range() {
    let mut s = film("range");
    let range = s.ws.render_verify(P, None, None, None).unwrap();
    assert!(range.identical && range.end_frame == FRAMES);
    // In an order that goes back and forth, by an engine that has laid out nothing yet.
    s.ws = Workspace::without_cache(&s.root).unwrap();
    let mut frames = vec![Vec::new(); FRAMES as usize];
    for i in 0..FRAMES {
        let k = i * 11 % FRAMES;
        frames[k as usize] = s.look(k);
    }
    let mut all = Sha256::new();
    frames.iter().for_each(|f| all.update(f));
    let all: String = all.finalize().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(all, range.clean_frames_sha256);
}

#[test]
fn only_what_shows_is_laid_out_and_what_was_is_kept() {
    let mut s = film("held");
    // The first words, the bar and the red ball.
    s.look(2);
    assert_eq!(s.ws.layers_held(), 3);
    // And at another place the last words, the count, the second block and the blue ball.
    s.look(22);
    assert_eq!(s.ws.layers_held(), 7);
    s.look(2);
    assert_eq!(s.ws.layers_held(), 7);
    // All of them, for playing: nothing is laid out on the way.
    s.ws.watch_live();
    let shown = s.ws.live_film(P, None).unwrap();
    assert!(!s.ws.live_prepare(&shown, || true));
    assert_eq!(s.ws.layers_held(), 7);
    assert!(s.ws.live_prepare(&shown, || false));
    assert_eq!(s.ws.layers_held(), 8);
    // One that is taken away is let go of, also when it does not show.
    s.edit(json!([{ "op": "remove_layer", "id": "blue" }]));
    s.look(2);
    assert_eq!(s.ws.layers_held(), 7);
}

#[test]
fn a_layer_edited_where_it_does_not_show_is_the_new_one_there() {
    let mut s = film("edited");
    (0..FRAMES).step_by(5).for_each(|k| drop(s.look(k)));
    s.edit(json!([
        { "op": "update_text", "id": "last", "text": "Other" },
        { "op": "set_scene", "layer": "blue", "scene": { "parts": { "ball": { "color": "#20e020" } } } },
        { "op": "set_layer", "layer": "one", "start": 0 }
    ]));
    for k in [2, 22, 17, 7, 0, 29] {
        let (now, new) = (s.look(k), s.anew(k));
        assert!(now == new, "frame {k}");
    }
    assert_eq!(s.ws.layers_held(), 8);
    s.head = s.ws.edit_undo(P, s.head).unwrap().revision;
    for k in [22, 2, 7] {
        let (now, new) = (s.look(k), s.anew(k));
        assert!(now == new, "frame {k} after undo");
    }
}
