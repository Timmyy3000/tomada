//! Fonts made to keep the engine busy for ever, a few kilobytes each, in every
//! place that draws letters. Needs a graphics adapter.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tomada::{Request, Workspace};

const P: &str = "film.toma";

fn be16(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// A font of 1000 units with `glyphs` glyphs in which A is glyph 1, of these outlines.
fn font(glyphs: u16, outlines: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    let of_type = outlines.iter().any(|(name, _)| name == b"CFF ");
    let mut head = vec![0u8; 54];
    head[..4].copy_from_slice(&[0, 1, 0, 0]);
    head[12..16].copy_from_slice(&0x5f0f_3cf5u32.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    head[51] = 1;
    let mut maxp = if of_type { vec![0, 0, 0x50, 0] } else { vec![0, 1, 0, 0] };
    maxp.extend(glyphs.to_be_bytes());
    if !of_type {
        maxp.resize(32, 0);
    }
    let mut hhea = vec![0u8; 36];
    hhea[..4].copy_from_slice(&[0, 1, 0, 0]);
    hhea[4..8].copy_from_slice(&be16(&[800, (-200i16) as u16]));
    hhea[34..36].copy_from_slice(&glyphs.to_be_bytes());
    let mut cmap = be16(&[0, 1, 3, 10]);
    for v in [12u32, 12 << 16, 28, 0, 1, 'A' as u32, 'A' as u32, 1] {
        cmap.extend(v.to_be_bytes());
    }
    let mut tables = outlines;
    tables.extend([(*b"head", head), (*b"maxp", maxp), (*b"hhea", hhea), (*b"cmap", cmap), (*b"hmtx", be16(&[600, 0].repeat(glyphs as usize)))]);
    tables.sort_by_key(|t| t.0);
    let mut out = if of_type { b"OTTO".to_vec() } else { vec![0, 1, 0, 0] };
    out.extend(be16(&[tables.len() as u16, 0, 0, 0]));
    let mut at = 12 + 16 * tables.len();
    for (name, data) in &tables {
        out.extend(name);
        [0, at as u32, data.len() as u32].iter().for_each(|v| out.extend(v.to_be_bytes()));
        at += data.len().next_multiple_of(4);
    }
    for (_, data) in &tables {
        out.extend(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

/// TrueType: each glyph is the next one twice, `deep` times, and the last has
/// so many points. `cut`: each says that one more part follows, where its data ends.
fn parts(deep: u16, points: u16, cut: bool) -> Vec<u8> {
    let mut glyphs = vec![Vec::new()];
    for i in 1..=deep {
        let last = if cut { 0x22 } else { 0x02 };
        glyphs.push(be16(&[0xffff, 0, 0, 0, 0, 0x22, i + 1, 0, last, i + 1, 0]));
    }
    let mut leaf = be16(&[1, 0, 0, 500, 700, points - 1, 0]);
    // On the curve, a byte across and a byte up: right and up, then left and down.
    leaf.extend((0..points).map(|i| if i % 2 == 0 { 0x37u8 } else { 0x07 }));
    leaf.extend((0..points).map(|i| 100 + (i % 90) as u8));
    leaf.extend((0..points).map(|i| 90 + (i % 97) as u8));
    leaf.resize(leaf.len().next_multiple_of(2), 0);
    glyphs.push(leaf);
    of_parts(&glyphs)
}

/// Two letters of so many parts each: the first names the second, and that one a letter that is empty.
fn empty_parts(many: usize) -> Vec<u8> {
    let of = |part: u16| {
        let mut g = be16(&[0xffff, 0, 0, 0, 0]);
        (0..many).for_each(|i| g.extend(be16(&[if i + 1 < many { 0x22 } else { 0x02 }, part, 0])));
        g
    };
    of_parts(&[Vec::new(), of(2), of(3), Vec::new()])
}

/// One letter of so many arches, each far wider than the letter.
fn wide(arches: u16) -> Vec<u8> {
    let mut g = be16(&[1, 0, 0, 0, 0, 2 * arches - 1, 0]);
    // On the curve and beside it in turn, all in whole words.
    g.extend((0..2 * arches).map(|i| (i % 2 == 0) as u8));
    (0..2 * arches).for_each(|i| g.extend(be16(&[if i % 4 < 2 { 15_000 } else { -15_000i16 as u16 }])));
    (0..2 * arches).for_each(|i| g.extend(be16(&[if i % 2 == 0 { 29_000 } else { -29_000i16 as u16 }])));
    g.resize(g.len().next_multiple_of(2), 0);
    of_parts(&[Vec::new(), g])
}

/// A TrueType font of these glyphs.
fn of_parts(glyphs: &[Vec<u8>]) -> Vec<u8> {
    let (mut glyf, mut loca) = (Vec::new(), vec![0u32]);
    for g in glyphs {
        glyf.extend(g);
        loca.push(glyf.len() as u32);
    }
    font(glyphs.len() as u16, vec![(*b"glyf", glyf), (*b"loca", loca.iter().flat_map(|v| v.to_be_bytes()).collect())])
}

fn index(items: &[Vec<u8>]) -> Vec<u8> {
    let mut out = (items.len() as u16).to_be_bytes().to_vec();
    if items.is_empty() {
        return out;
    }
    out.push(4);
    let mut at = 1u32;
    out.extend(at.to_be_bytes());
    for i in items {
        at += i.len() as u32;
        out.extend(at.to_be_bytes());
    }
    items.iter().for_each(|i| out.extend(i));
    out
}

/// OpenType: a letter calls a subroutine that calls the next `calls` times, nine deep, and the last does `leaf`.
fn calls(calls: usize, leaf: &[u8]) -> Vec<u8> {
    let mut subs: Vec<Vec<u8>> = (1..9u8).map(|next| [[next + 32, 29].repeat(calls), vec![11]].concat()).collect();
    subs.push([leaf, &[11]].concat());
    let a = [&[149u8, 149, 21][..], &[32, 29], &[14]].concat();
    of_programs(&[vec![14], a], &subs)
}

/// OpenType: each letter is the next one with the next one as its accent, nine deep, and the last does `leaf`.
fn accents(leaf: &[u8]) -> Vec<u8> {
    // In a font without names of its own the letter 2 has the code 33, and so on.
    let of = |next: u8| vec![139, 139, next + 31 + 139, next + 31 + 139, 14];
    let mut letters: Vec<Vec<u8>> = std::iter::once(vec![14]).chain((2..11).map(of)).collect();
    letters.push([leaf, &[14]].concat());
    of_programs(&letters, &[])
}

/// An OpenType font of these letters and subroutines.
fn of_programs(letters: &[Vec<u8>], subs: &[Vec<u8>]) -> Vec<u8> {
    let start = [vec![1, 0, 4, 4], index(&[b"A".to_vec()])].concat();
    let rest = [index(&[]), index(subs)].concat();
    let top = |at: u32| index(&[[&[29u8][..], &at.to_be_bytes(), &[17]].concat()]);
    let at = start.len() + top(0).len() + rest.len();
    font(letters.len() as u16, vec![(*b"CFF ", [start, top(at as u32), rest, index(letters)].concat())])
}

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
