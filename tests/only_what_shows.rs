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

/// What was got ready for playing is got ready again when a look at another state has let some of it go.
#[test]
fn an_undo_after_a_look_at_less_has_everything_ready_again() {
    let mut s = film("undone");
    s.ws.watch_live();
    let all = s.ws.live_film(P, None).unwrap();
    assert!(s.ws.live_prepare(&all, || false));
    assert_eq!(s.ws.layers_held(), 8);
    s.edit(json!([{ "op": "remove_layer", "id": "blue" }, { "op": "remove_layer", "id": "two" }]));
    let less = s.ws.live_film(P, None).unwrap();
    s.ws.live_frame(&less, 2, (160, 90)).unwrap();
    assert_eq!(s.ws.layers_held(), 6);
    s.head = s.ws.edit_undo(P, s.head).unwrap().revision;
    let again = s.ws.live_film(P, None).unwrap();
    assert_eq!(again.state_hash(), all.state_hash());
    assert!(s.ws.live_prepare(&again, || false));
    assert_eq!(s.ws.layers_held(), 8);
}

/// A scene that comes in soon is laid out ahead. Edited again and again before that is through, it is held once.
#[test]
fn a_scene_edited_before_it_shows_is_held_once() {
    let mut s = film("again");
    s.ws.watch_live();
    s.ws.live_limit(1 << 30);
    let mut most = 0;
    for i in 0..5 {
        s.edit(json!([
            { "op": "set_scene", "layer": "blue", "scene": { "parts": { "ball": { "color": format!("#20{i}0e0") } } } },
            { "op": "update_text", "id": "last", "text": format!("Last {i}") }
        ]));
        let film = s.ws.live_film(P, None).unwrap();
        // A second before it.
        s.ws.live_frame(&film, 10, (160, 90)).unwrap();
        // Ended after a few layers.
        let left = std::cell::Cell::new(4);
        assert!(!s.ws.live_prepare(&film, || left.replace(left.get() - 1) == 0));
        most = most.max(s.ws.layers_held());
    }
    assert!(most <= 8, "{most} held of 8");
}

/// What holds on to a point of a 3D scene lies where its camera sees that, also at times when the scene itself is not
/// on screen, or hidden, and so is laid out for nothing else.
#[test]
fn what_holds_on_to_a_scene_that_does_not_show_lies_right() {
    let mut s = film("holds");
    let way = |to: f64| json!({ "op": "set_keyframes", "layer": "blue", "property": "scene", "param": "camera.eye", "keys": [{ "at": 0, "value": [0, 1, 6] }, { "at": 2, "value": [to, 1, 6] }] });
    s.edit(json!([
        way(3.0),
        block("sign", 60, "#ffffff", 0, 6),
        { "op": "set_layer", "layer": "sign", "follow": { "scene": "blue", "at": [0.5, 0.5, 0] } },
        { "op": "set_group", "group": "both", "follow": { "scene": "blue", "at": [-0.5, 0, 0] } }
    ]));
    for hidden in [true, false] {
        s.edit(json!([{ "op": "set_layer", "layer": "blue", "hidden": hidden }]));
        for k in [2, 22, 17, 29, 7] {
            let (now, new) = (s.look(k), s.anew(k));
            assert!(now == new, "frame {k}, hidden: {hidden}");
        }
    }
    // All ready for playing, and another way of the camera is seen at once.
    s.edit(json!([{ "op": "set_layer", "layer": "blue", "hidden": true }]));
    s.ws.watch_live();
    let shown = s.ws.live_film(P, None).unwrap();
    assert!(s.ws.live_prepare(&shown, || false));
    let held = s.ws.layers_held();
    // The film's nine but for the hidden scene.
    assert_eq!(held, 8);
    let before = s.ws.live_frame(&shown, 22, (160, 90)).unwrap();
    assert_eq!(s.ws.layers_held(), held);
    s.edit(json!([way(-3.0)]));
    let turned = s.ws.live_film(P, None).unwrap();
    let after = s.ws.live_frame(&turned, 22, (160, 90)).unwrap();
    assert!(before != after);
    let new = Workspace::without_cache(&s.root).unwrap().live_frame(&turned, 22, (160, 90)).unwrap();
    assert!(after == new);
}

/// A layer that holds on to a scene keeps that with it. Off screen it is let go of when the scene is edited, so that no
/// old scene stays in memory, and is kept while the scene is as it was.
#[test]
fn a_hold_off_screen_keeps_no_old_scene() {
    let mut s = film("old");
    s.edit(json!([block("late", 60, "#ffffff", 4, 2), { "op": "set_layer", "layer": "late", "follow": { "scene": "blue", "at": [0.5, 0.5, 0] } }]));
    s.look(22);
    s.look(2);
    assert_eq!(s.ws.layers_held(), 8);
    s.edit(json!([{ "op": "update_text", "id": "first", "text": "Other" }]));
    s.look(2);
    assert_eq!(s.ws.layers_held(), 8);
    s.edit(json!([{ "op": "set_scene", "layer": "blue", "scene": { "parts": { "ball": { "color": "#20e020" } } } }]));
    s.look(2);
    assert_eq!(s.ws.layers_held(), 7);
    let (now, new) = (s.look(22), s.anew(22));
    assert!(now == new);
}
