//! Fonts made to keep the engine busy for ever, a few kilobytes each, in every
//! place that draws letters. Needs a graphics adapter.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tomada::{Request, Workspace};

mod crafted;
use crafted::*;

const P: &str = "film.toma";

struct Desk {
    ws: Workspace,
    root: PathBuf,
    head: i64,
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Desk {
    fn new(name: &str) -> Desk {
        let dir = std::env::temp_dir().join(format!("tomada-fonts-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let mut desk = Desk { ws: Workspace::without_cache(&root).unwrap(), root, head: 0 };
        desk.call("project_create", json!({ "width": 320, "height": 180, "frame_rate": 10 })).unwrap();
        desk
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        self.ws.execute(serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).unwrap_or_else(|e| panic!("{e}: {args}")))
    }

    fn font(&mut self, name: &str, bytes: &[u8]) -> String {
        std::fs::write(self.root.join(name), bytes).unwrap();
        self.call("asset_import", json!({ "path": name, "kind": "font" })).unwrap_or_else(|e| panic!("{name}: {e}"))["hash"].as_str().unwrap().to_string()
    }

    /// The edit and then a picture of it: what the first refusal says, if there is one.
    fn shown(&mut self, ops: Value) -> Option<String> {
        match self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })) {
            Err(e) => return Some(e.message),
            Ok(done) => self.head = done["revision"].as_i64().unwrap(),
        }
        let drawn = self.call("render_png", json!({ "frame": 2, "output": format!("{}.png", self.head) }));
        drawn.err().map(|e| e.message)
    }
}

/// Every place that draws letters, with `text` in this font.
fn places(font: &str, text: &str) -> Vec<(&'static str, Value)> {
    let end = json!({ "op": "add_vector", "path": "M0 0H9V9H0Z", "duration": 2 });
    vec![
        ("a title", json!([end, { "op": "add_title", "text": text, "font": font, "size_px": 40, "x": 10, "y": 90 }])),
        ("a text layer", json!([end, { "op": "add_text", "text": text, "font": font, "size_px": 40, "x": 10, "y": 90 }])),
        ("a caption", json!([end, { "op": "add_cue", "start": 0, "end": 1, "text": text }, { "op": "set_caption_style", "font": font }])),
        ("a word in a scene", json!([end, { "op": "set_scene", "layer": "s", "scene": { "parts": { "w": { "word": text, "font": font } } } }])),
    ]
}

/// The same way of making them gives fonts that draw, so that what is refused below is refused for what it asks.
#[test]
fn an_ordinary_font_of_either_kind_draws_everywhere() {
    for (kind, bytes) in [("parts.ttf", parts(2, 12, false)), ("calls.otf", calls(1, &[149, 239, 5, 239, 149, 5]))] {
        for nth in 0..4 {
            let mut desk = Desk::new(&format!("{nth}-{}", kind.replace('.', "-")));
            let font = desk.font(kind, &bytes);
            let (place, ops) = places(&font, "AAA").swap_remove(nth);
            assert_eq!(desk.shown(ops), None, "{kind}, {place}");
        }
    }
}

#[test]
fn a_font_that_would_never_end_is_told_soon_everywhere() {
    let line = [140u8, 140, 5];
    let hints = [139u8, 139, 1];
    for (name, bytes) in [
        ("points.ttf", parts(30, 1500, false)),
        ("cut.ttf", parts(30, 1500, true)),
        ("lines.otf", calls(1000, &line.repeat(600))),
        // Nothing is drawn by these, and it takes as long.
        ("empty.ttf", empty_parts(6000)),
        ("hints.otf", calls(1000, &hints.repeat(8000))),
        ("large.otf", calls(60, &hints.repeat(1_000_000))),
        ("accents.otf", accents(&hints.repeat(20_000))),
        ("head.otf", with_head(&[vec![14], vec![14]], &[], &vec![0; 7_000_000])),
    ] {
        for nth in 0..4 {
            let mut desk = Desk::new(&format!("{nth}-{}", name.replace('.', "-")));
            let font = desk.font(name, &bytes);
            let (place, ops) = places(&font, "AAA").swap_remove(nth);
            let began = Instant::now();
            let said = desk.shown(ops).unwrap_or_else(|| panic!("{name}, {place}: taken"));
            let took = began.elapsed();
            assert!(took < Duration::from_secs(15), "{name}, {place}: {took:?}");
            assert!(said.contains("far too many steps"), "{name}, {place}: {said}");
            println!("{name}, {place}: {took:?}");
        }
    }
}

/// A few curves in large letters are millions of edges, each of 32 bytes.
#[test]
fn letters_that_would_fill_the_memory_are_refused() {
    let bytes = wide(400);
    assert!(bytes.len() < 10_000);
    for op in ["add_title", "add_text"] {
        let mut desk = Desk::new(op);
        let font = desk.font("wide.ttf", &bytes);
        let of = |many: usize, size: u32| json!([{ "op": "add_vector", "path": "M0 0H9V9H0Z", "duration": 2 }, { "op": op, "text": "A".repeat(many), "font": font, "size_px": size, "x": 10, "y": 90 }]);
        assert_eq!(desk.shown(of(3, 20)), None, "{op}: small, it is a letter like others");
        let said = desk.shown(of(512, 4096)).unwrap_or_else(|| panic!("{op}: taken"));
        assert!(said.contains("far too many steps"), "{op}: {said}");
    }
}

/// A letter with thousands of peaks, and letters that are fine by themselves in lines without end.
#[test]
fn a_caption_shares_what_it_may_take() {
    let lines = vec!["A".repeat(4); 200].join("\n");
    for (name, bytes, text, style) in [
        // Each edge of a letter is looked at from each of its peaks.
        ("peaks", &peaks(), "A", json!({ "size": 200, "outline_width": 5 })),
        ("lines", &wide(400), lines.as_str(), json!({ "size": 200 })),
    ] {
        let mut desk = Desk::new(name);
        let mut style = style;
        style["op"] = json!("set_caption_style");
        style["font"] = json!(desk.font(&format!("{name}.ttf"), bytes));
        let began = Instant::now();
        let said = desk.shown(json!([{ "op": "add_vector", "path": "M0 0H9V9H0Z", "duration": 2 }, { "op": "add_cue", "start": 0, "end": 1, "text": text }, style]));
        let took = began.elapsed();
        assert!(said.as_ref().is_some_and(|s| s.contains("far too many steps")), "{name}: {said:?}");
        assert!(took < Duration::from_secs(40), "{name}: {took:?}");
        println!("{name}: {took:?}");
    }
}

/// Curves along the line cover nothing, and are split all the same.
#[test]
fn level_curves_count() {
    let mut desk = Desk::new("level");
    let font = desk.font("level.ttf", &level(5000));
    let said = desk.shown(json!([{ "op": "add_vector", "path": "M0 0H9V9H0Z", "duration": 2 }, { "op": "add_title", "text": "A".repeat(100), "font": font, "size_px": 4096, "x": 0, "y": 0 }]));
    assert!(said.as_ref().is_some_and(|s| s.contains("far too many steps")), "{said:?}");
}

#[test]
fn a_map_that_takes_long_to_go_through_is_refused() {
    let mut desk = Desk::new("map");
    desk.font("short.ttf", &long_map(1000));
    std::fs::write(desk.root.join("long.ttf"), long_map(1_000_000)).unwrap();
    let said = desk.call("asset_import", json!({ "path": "long.ttf", "kind": "font" })).unwrap_err().message;
    assert!(said.contains("character maps"), "{said}");
}
