//! An edit with characters no font has is refused once, with all of them.

use serde_json::{json, Value};
use tomada::{Code, Request, Workspace};

const P: &str = "film.toma";

struct Desk(Workspace, std::path::PathBuf, i64);

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.1);
    }
}

impl Desk {
    fn new(name: &str) -> Desk {
        let dir = std::env::temp_dir().join(format!("tomada-unwritten-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let mut d = Desk(Workspace::new(&root).unwrap(), root, 0);
        d.call("project_create", json!({ "width": 640, "height": 360, "frame_rate": 10 })).unwrap();
        d
    }
    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        self.0.execute(serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).unwrap_or_else(|e| panic!("{e}: {args}")))
    }
    fn edit(&mut self, ops: Value) -> tomada::Result<Value> {
        let done = self.call("edit_apply", json!({ "expected_revision": self.2, "ops": ops }))?;
        self.2 = done["revision"].as_i64().unwrap();
        Ok(done)
    }
    fn refused(&mut self, ops: Value) -> String {
        let e = self.edit(ops.clone()).expect_err(&ops.to_string());
        assert!(e.code == Code::InvalidOp && e.message.contains("Nothing was committed"), "{e}");
        e.message
    }
}

fn text(id: &str, text: &str) -> Value {
    json!({ "op": "add_text", "id": id, "text": text, "font": "DM Sans 700", "fallback": ["Noto Sans 700"], "size_px": 40, "x": 20, "y": 100 })
}

fn names(said: &str, chars: &str) -> bool {
    chars.chars().all(|c| said.matches(&format!("{c:?} (U+{:04X})", c as u32)).count() == 1)
}

#[test]
fn all_of_a_text_and_of_the_operations_after_it_are_named() {
    let mut d = Desk::new("texts");
    let said = d.refused(json!([text("a", "日本 and 日\nnext line 語")]));
    assert!(names(&said, "日本語") && said.starts_with("ops[0]: no font in the chain has a glyph for") && !said.contains("Further on"), "{said}");
    // Those that are fine, and what is no text, are passed by. What comes later names what it lacks itself.
    let said = d.refused(json!([
        text("fine", "Hello, Привет"),
        text("a", "一"),
        { "op": "add_vector", "id": "v", "path": "M0 0H9V9H0Z", "fill": "#ffffff" },
        text("b", "Hello"),
        text("c", "二 三"),
        { "op": "add_cue", "start": 0, "end": 1, "text": "four\n四" },
        { "op": "set_scene", "layer": "s", "scene": { "parts": { "w": { "word": "五", "font": "DM Sans 700" }, "x": { "word": "OK", "font": "DM Sans 700" } } } },
        { "op": "update_text", "id": "fine", "text": "六" },
        { "op": "update_text", "id": "fine", "size_px": 30 }
    ]));
    assert!(names(&said, "一二三四五六"), "{said}");
    for there in ["ops[1]: no font", "ops[4]: ", "ops[5]: ", "ops[6]: ", "ops[7]: "] {
        assert_eq!(said.matches(there).count(), 1, "{there}: {said}");
    }
    assert!(!said.contains("ops[3]") && !said.contains("ops[0]"), "{said}");
    // A great many are counted.
    let many: String = (0..30u32).map(|i| char::from_u32(0x4E00 + i).unwrap()).collect();
    let said = d.refused(json!([text("a", &many)]));
    assert!(said.contains(" and 10 more") && said.matches("U+").count() == 20, "{said}");
    let said = d.refused(Value::Array((0..12u32).map(|i| text(&format!("t{i}"), &char::from_u32(0x4E00 + i).unwrap().to_string())).collect()));
    assert!(said.contains("; and more") && said.matches("U+").count() == 9, "{said}");
    // What an operation on the way changes is not judged by what was there before it, and what is fine is not named.
    let sure = json!([
        text("a", "一"),
        { "op": "set_caption_style", "weight": 700 },
        { "op": "add_cue", "start": 0, "end": 1, "text": "二" },
        { "op": "set_scene", "layer": "s", "scene": { "parts": { "w": null, "x": { "word": null, "font": null }, "y": { "color": "#ff0000" } } } },
        { "op": "add_text", "id": "long", "text": "三", "font": "DM Sans 700", "fallback": vec!["Noto Sans 700"; 2000], "size_px": 40, "x": 20, "y": 100 }
    ]);
    let said = d.refused(sure);
    assert!(names(&said, "一") && !said.contains("Further on"), "{said}");
    // Another mistake says only what it is.
    let said = d.refused(json!([{ "op": "remove_layer", "id": "nobody" }, text("a", "日")]));
    assert!(!said.contains("U+"), "{said}");
    d.edit(json!([text("a", "Hello")])).unwrap();
    let said = d.refused(json!([text("b", "一"), { "op": "update_text", "id": "a", "font": "DM Sans 400" }, { "op": "update_text", "id": "a", "text": "二" }]));
    assert!(!said.contains("Further on"), "{said}");
    // Another text of that name has fonts of its own.
    let said = d.refused(json!([text("b", "一"), { "op": "remove_layer", "id": "a" }, { "op": "add_text", "id": "a", "text": "x", "font": "DM Sans 400", "size_px": 40, "x": 20, "y": 100 }, { "op": "update_text", "id": "a", "text": "二" }]));
    assert!(!said.contains("Further on"), "{said}");
    let said = d.refused(json!([text("b", "一"), { "op": "update_text", "id": "a", "text": "二" }]));
    assert!(names(&said, "一二") && said.contains("ops[1]: "), "{said}");
    assert!(names(&d.refused(json!([{ "op": "update_text", "id": "a", "text": "日本" }])), "日本"));
    // A title takes its font by hash alone.
    let font = d.call("project_status", json!({ "detail": "full" })).unwrap()["state"]["layers"][0]["font"].clone();
    assert!(names(&d.refused(json!([{ "op": "add_title", "text": "日本", "font": font, "size_px": 40, "x": 20, "y": 100 }])), "日本"));
}

#[test]
fn all_of_the_captions_are_named_with_their_scripts() {
    let mut d = Desk::new("cues");
    let cue = |i: i64, text: &str| json!({ "op": "add_cue", "start": i, "end": i + 1, "text": text });
    let said = d.refused(json!([cue(0, "fine"), cue(1, "日本"), cue(2, "한\n국")]));
    assert!(names(&said, "日本한국") && said.contains("ops[2]: ") && said.contains("Han"), "{said}");
    // What shows nothing is nothing to look for.
    let mut board = text("board", "There");
    board["duration"] = json!(12);
    d.edit(json!([board])).unwrap();
    d.edit(json!([{ "op": "add_cue", "start": 9, "end": 10, "text": "Hel\u{200b}lo\u{fe0f}" }])).unwrap();
    // It is drawn, too, and what the drawing does need is still asked for.
    d.call("render_png", json!({ "frame": 95, "output": "cue.png" })).unwrap();
    for blank in ['\u{3164}', '\u{2800}', '\u{115f}', '\u{2028}'] {
        assert!(names(&d.refused(json!([cue(0, &format!("a{blank}b"))])), &blank.to_string()));
    }
    assert!(d.refused(json!([cue(0, "\u{200b} \u{fe0f}")])).contains("text"));
    // One with a style of its own is not judged by that of all.
    d.edit(json!([{ "op": "add_cue", "id": "own", "start": 11, "end": 12, "text": "own" }, { "op": "set_caption_style", "cue": "own", "weight": 700 }])).unwrap();
    let said = d.refused(json!([cue(0, "日"), { "op": "update_cue", "id": "own", "text": "本" }]));
    assert!(names(&said, "日") && !said.contains("Further on"), "{said}");
    let cues: Vec<Value> = ["日", "ก", "本"].iter().enumerate().map(|(i, t)| json!({ "id": format!("c{i}"), "start": i, "end": i + 1, "text": t })).collect();
    let said = d.refused(json!([{ "op": "set_captions", "captions": { "cues": cues } }]));
    assert!(names(&said, "日本ก") && said.contains("Han, Thai"), "{said}");
}

#[test]
fn a_word_in_a_3d_scene_is_whole_or_refused() {
    let mut d = Desk::new("words");
    let word = |w: &str| json!({ "word": w, "font": "DM Sans 700" });
    let scene = |parts: Value| json!([{ "op": "set_scene", "layer": "s", "scene": { "parts": parts } }]);
    let said = d.refused(scene(json!({ "a": word("日 本"), "b": word("OK"), "c": word("語") })));
    assert!(names(&said, "日本語") && said.contains("\"a\", \"c\""), "{said}");
    d.edit(scene(json!({ "a": word("A\u{200b} word") }))).unwrap();
    assert!(names(&d.refused(scene(json!({ "a": { "word": "日" } }))), "日"));
    d.edit(scene(json!({ "a": { "color": "#ff0000" } }))).unwrap();
}

/// Captions and texts take every blank there is a width for, and a letter with its mark comes from one font or not at all.
#[test]
fn blanks_and_marks_are_drawn_or_refused_at_the_edit() {
    let mut d = Desk::new("blanks");
    std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/fonts/NotoSansArabic-Bold.ttf"), d.1.join("arabic.ttf")).unwrap();
    let arabic = d.call("asset_import", json!({ "path": "arabic.ttf", "kind": "font" })).unwrap()["hash"].clone();
    let cue = |i: usize, text: &str| json!({ "op": "add_cue", "start": i, "end": i + 1, "text": text });
    let mut board = text("board", "There");
    board["duration"] = json!(30);
    d.edit(json!([board])).unwrap();
    // The letter is in one font only, and the mark in the others.
    let pair = "\u{628}\u{301}";
    let blanks = ["Oui\u{202f}!", "a\u{2009}b", "a\u{3000}b", "a\u{a0}b", "\u{628}\u{3000}\u{628}\u{202f}!", "e\u{301}t\u{e9}", "\u{628}\u{64e}"];
    d.edit(json!([cue(0, "x"), { "op": "set_caption_style", "font": arabic }])).unwrap();
    for (i, t) in blanks.iter().enumerate() {
        d.edit(json!([cue(i + 1, t)])).unwrap_or_else(|e| panic!("{t:?}: {e}"));
        let mut line = text(&format!("t{i}"), t);
        line["fallback"] = json!(["Noto Sans 700", arabic]);
        d.edit(json!([line])).unwrap_or_else(|e| panic!("{t:?}: {e}"));
        d.call("render_png", json!({ "frame": i * 10 + 15, "output": "o.png", "overwrite": true })).unwrap_or_else(|e| panic!("{t:?}: {e}"));
    }
    let mut line = text("pair", pair);
    line["fallback"] = json!(["Noto Sans 700", arabic]);
    for op in [cue(20, pair), line] {
        let said = d.refused(json!([op]));
        assert!(names(&said, pair), "{said}");
    }
    // Two cues beside each other are no letter with a mark, and further on in an edit the same holds.
    d.edit(json!([cue(21, "\u{628}"), cue(22, "\u{301}x")])).unwrap();
    // It is the cue with the pair that is named, not those with the letter alone.
    let cues: Vec<Value> = (0..6).map(|i| json!({ "id": format!("c{i}"), "start": i, "end": i + 1, "text": if i == 5 { pair } else { "\u{628}" } })).collect();
    let said = d.refused(json!([{ "op": "set_captions", "captions": { "style": { "font": arabic }, "cues": cues } }]));
    assert!(names(&said, pair) && said.contains("in cue \"c5\". "), "{said}");
    let said = d.refused(json!([cue(23, "日"), cue(24, pair), cue(25, "Oui\u{202f}!")]));
    assert!(names(&said, "日\u{628}\u{301}") && said.contains("ops[1]: ") && !said.contains("ops[2]"), "{said}");
}

/// A font without a plain space of its own leaves a blank to the next one, and what no font draws is refused at the edit.
#[test]
fn what_the_check_of_a_caption_takes_can_be_drawn() {
    let mut d = Desk::new("same-rule");
    let mut font = |name: &str| {
        std::fs::copy(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/fonts").join(name), d.1.join(name)).unwrap();
        d.call("asset_import", json!({ "path": name, "kind": "font" })).unwrap()["hash"].clone()
    };
    let (emoji, serif) = (font("NotoEmoji-few-Bold.ttf"), font("NotoSerif-Bold.ttf"));
    let cue = |i: usize, text: &str| json!({ "op": "add_cue", "start": i, "end": i + 1, "text": text });
    let mut board = text("board", "There");
    board["duration"] = json!(30);
    d.edit(json!([board, cue(0, "x"), { "op": "set_caption_style", "font": emoji }])).unwrap();
    for (i, t) in ["\u{1f600}\u{3000}x", "\u{1f600}\u{202f}!", "\u{1f600}\u{a0}\u{1f600}"].iter().enumerate() {
        d.edit(json!([cue(i + 1, t)])).unwrap_or_else(|e| panic!("{t:?}: {e}"));
        d.call("render_png", json!({ "frame": i * 10 + 15, "output": "o.png", "overwrite": true })).unwrap_or_else(|e| panic!("{t:?}: {e}"));
    }
    // A blank that is varied, fillers alone and in a letter, one with a mark, and a break that the font has a glyph for.
    for font in [emoji, serif] {
        if font != d.call("project_status", json!({ "detail": "full" })).unwrap()["state"]["timeline"]["captions"]["style"]["font"] {
            d.edit(json!([{ "op": "set_captions", "captions": null }, cue(0, "x"), { "op": "set_caption_style", "font": font }])).unwrap();
        }
        for t in ["a\u{3000}\u{fe0f}b", "a\u{3164}b", "\u{1100}\u{1160}", "\u{2800}\u{301}", "a\u{2028}b"] {
            let said = d.refused(json!([cue(18, t)]));
            assert!(said.contains("in cue ") || said.contains("line break"), "{t:?}: {said}");
        }
    }
}

/// An edit inside a scene of a film is held to the same, and what is taken there is drawn in the film as it is alone.
#[test]
fn in_a_scene_of_a_film_it_is_the_same() {
    let mut d = Desk::new("in-a-scene");
    // The film has a layer of the same name with another font: it is not what the scene is judged by.
    let mut film = text("a", "Film");
    (film["duration"], film["font"], film["fallback"]) = (json!(4), json!("DM Sans 400"), json!([]));
    d.edit(json!([film, { "op": "set_sequence", "id": "part" }])).unwrap();
    let within = |d: &mut Desk, ops: Value| {
        let done = d.call("edit_apply", json!({ "expected_revision": d.2, "sequence": "part", "ops": ops }))?;
        d.2 = done["revision"].as_i64().unwrap();
        tomada::Result::Ok(done)
    };
    let on = d.2;
    let long = "漢字".repeat(300);
    let said = within(&mut d, json!([text("a", "一"), text("b", "二"), { "op": "add_cue", "start": 0, "end": 1, "text": "三" }, { "op": "set_scene", "layer": "s", "scene": { "parts": { "w": { "word": "四", "font": "DM Sans 700" } } } }])).unwrap_err();
    assert!(said.code == Code::InvalidOp && names(&said.message, "一二三四"), "{said}");
    assert!(within(&mut d, json!([{ "op": "add_cue", "start": 0, "end": 1, "text": long }])).unwrap_err().message.contains("Han"));
    assert_eq!(d.call("project_status", json!({})).unwrap()["revision"], json!(on));

    // Longer than a line can be drawn, with a narrow space and a letter with its mark.
    let word = format!("{} e\u{301}t\u{202f}!", "abc-".repeat(150));
    within(&mut d, json!([text("a", "Привет"), { "op": "set_layer", "layer": "a", "start": 0, "duration": 2 }, { "op": "add_cue", "start": 0, "end": 2, "text": word }])).unwrap();
    d.edit(json!([{ "op": "remove_layer", "id": "a" }, { "op": "add_clip", "id": "shown", "media": "sequence:part", "stream": "video", "track": 0, "start": 1, "source_in": 0, "duration": 2 }])).unwrap();
    let there = d.0.render_frame_pixels_clean(P, None, 15).unwrap().1;
    d.0.set_sequence(Some("part"));
    let alone = d.0.render_frame_pixels_clean(P, None, 5).unwrap().1;
    d.0.set_sequence(None);
    assert!(alone.iter().any(|v| *v > 200), "the caption shows");
    let most = there.iter().zip(&alone).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(most <= 1, "the film shows it as it is alone, but for {most}");
}
