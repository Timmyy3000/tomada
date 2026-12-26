use std::panic::{catch_unwind, AssertUnwindSafe};

use super::*;

#[path = "../../tests/crafted/mod.rs"]
mod crafted;

/// All a letter draws, to the bit.
#[derive(Default, PartialEq, Debug)]
struct Drawn(Vec<(char, [u32; 6])>);

impl OutlineBuilder for Drawn {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push(('M', [x, y, 0.0, 0.0, 0.0, 0.0].map(f32::to_bits)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.push(('L', [x, y, 0.0, 0.0, 0.0, 0.0].map(f32::to_bits)));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.push(('Q', [x1, y1, x, y, 0.0, 0.0].map(f32::to_bits)));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.push(('C', [x1, y1, x2, y2, x, y].map(f32::to_bits)));
    }
    fn close(&mut self) {
        self.0.push(('Z', [0; 6]));
    }
}

fn fonts() -> Vec<(String, Vec<u8>)> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let files = ["assets/fonts", "fixtures/fonts"].iter().flat_map(|d| std::fs::read_dir(root.join(d)).unwrap()).map(|f| f.unwrap().path());
    let mut out: Vec<_> = files.filter(|p| p.extension().is_some_and(|e| e == "ttf" || e == "otf")).map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap())).collect();
    out.sort();
    out
}

fn ours(face: &Face, g: u16) -> Drawn {
    let mut out = Drawn::default();
    Letters::new().draw(face, GlyphId(g), &mut out).unwrap_or_else(|e| panic!("glyph {g}: {e}"));
    out
}

#[test]
fn every_letter_of_every_font_here_is_drawn_as_the_library_draws_it() {
    let mut kinds = [0, 0];
    for (name, bytes) in fonts() {
        let face = Face::parse(&bytes, 0).unwrap();
        let mut inked = 0;
        for g in 0..face.number_of_glyphs() {
            let mut theirs = Drawn::default();
            face.outline_glyph(GlyphId(g), &mut theirs);
            inked += !theirs.0.is_empty() as usize;
            assert!(ours(&face, g) == theirs, "{name}, glyph {g}");
        }
        assert!(inked > 5, "{name}: {inked} letters with ink");
        kinds[face.tables().glyf.is_none() as usize] += inked;
        // The most a letter of it takes is far from what a line has.
        let most = (0..face.number_of_glyphs()).map(|g| {
            let mut line = Letters::new();
            line.draw(&face, GlyphId(g), &mut Drawn::default()).unwrap();
            STEPS - line.steps
        });
        assert!(most.max().unwrap() < STEPS / 1_000, "{name}");
    }
    assert!(kinds[0] > 1_000 && kinds[1] > 500, "both kinds of outlines: {kinds:?}");
}

/// What no font here has: parts with subroutines of their own, a letter made of two, and a part that is only a few bytes.
#[test]
fn rarer_letters_are_drawn_as_the_library_draws_them() {
    let line = [149u8, 149, 21, 149, 239, 5, 239, 149, 5];
    let nothing = crafted::of_parts(&[Vec::new(), crafted::be16(&[0xffff, 0, 0, 0, 0, 0x22, 2, 0, 0x02, 3, 0]), vec![0; 4], crafted::be16(&[1, 0, 0, 500, 700, 2, 0, 0x0101, 0x0100, 0, 500, 100, 0, 0, 700])]);
    let fonts = [("list", crafted::with_parts(false)), ("ranges", crafted::with_parts(true)), ("accents", crafted::accents(&line)), ("nothing", nothing)];
    for (name, bytes) in fonts {
        let face = Face::parse(&bytes, 0).unwrap();
        let mut theirs = Drawn::default();
        face.outline_glyph(GlyphId(1), &mut theirs);
        assert!(!theirs.0.is_empty(), "{name}: it draws");
        assert!(ours(&face, 1) == theirs, "{name}");
    }
}

/// Marks go where the library puts them, though measuring for them is held to a time.
#[test]
fn measuring_moves_no_letter() {
    let set = |bytes: &[u8], text: &str, measuring: Option<&crate::shape::Measuring>| {
        let font = harfrust::Font::new(bytes.to_vec(), 0).unwrap();
        let shaper = harfrust::ShaperFont::new(&font);
        let shaper = if measuring.is_some() { shaper.with_font_funcs(measuring.map(|m| m as &dyn harfrust::FontFuncs)) } else { shaper };
        let mut buffer = harfrust::Buffer::new();
        text.chars().enumerate().for_each(|(i, c)| buffer.push(c as u32, i as u32));
        buffer.guess_segment_properties();
        harfrust::shape(&shaper, &mut buffer, harfrust::ShapeOptions::new()).unwrap();
        let places = buffer.glyph_positions().iter().map(|p| [p.x_advance, p.y_advance, p.x_offset, p.y_offset]);
        buffer.glyph_infos().iter().map(|i| i.glyph_id).zip(places).collect::<Vec<_>>()
    };
    let mut all = fonts();
    all.push(("accented".into(), crafted::accented()));
    for (name, bytes) in all {
        let measuring = crate::shape::Measuring { spent: Default::default() };
        for text in ["A\u{301}A", "q\u{323}\u{301} AVAT fi e\u{302}", "\u{628}\u{650}\u{633}\u{652}\u{645}\u{651}"] {
            assert_eq!(set(&bytes, text, Some(&measuring)), set(&bytes, text, None), "{name}: {text}");
        }
        assert!(name != "accented" || !measuring.spent.get().is_zero(), "its accent is measured");
    }
}

/// Once the time for a font's rules is over, nothing more is set, however many words wait.
#[test]
fn no_word_is_set_when_the_time_is_over() {
    let fonts = [crate::shape::Font::new(std::sync::Arc::new(crate::captions::bundled(600)[0].to_vec())).unwrap()];
    let word = crate::captions::text_at("word", 40.0, 0.0, 0.0);
    let mut left = Letters::of_words(3);
    assert!(crate::shape::width(&fonts, &word, &mut left).unwrap() > 0.0);
    left.rules = Duration::ZERO;
    for said in [crate::shape::width(&fonts, &word, &mut left).map(|_| ()), crate::shape::layout_in(&fonts, &word, &mut left).map(|_| ())] {
        assert!(said.unwrap_err().message.contains("far too many steps"));
    }
}

/// Damaged letters come out as they did before too: what is drawn until the damage, and no more.
#[test]
fn damaged_letters_are_drawn_as_the_library_draws_them() {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let mut same = 0;
    for (name, bytes) in fonts() {
        let sound = Face::parse(&bytes, 0).unwrap();
        let kind = if sound.tables().glyf.is_some() { b"glyf" } else { b"CFF " };
        let outlines = table(&sound, kind).unwrap();
        let (at, long) = (outlines.as_ptr() as usize - bytes.as_ptr() as usize, outlines.len());
        for _ in 0..150 {
            let mut bad = bytes.clone();
            for _ in 0..1 + next(40) {
                bad[at + next(long)] = next(256) as u8;
            }
            let Ok(face) = Face::parse(&bad, 0) else { continue };
            for _ in 0..40 {
                let g = next(face.number_of_glyphs() as usize) as u16;
                let mut theirs = Drawn::default();
                // The library stops the program over some damage when it is built for testing.
                if catch_unwind(AssertUnwindSafe(|| face.outline_glyph(GlyphId(g), &mut theirs))).is_err() {
                    continue;
                }
                assert!(ours(&face, g) == theirs, "{name}, glyph {g}");
                same += 1;
            }
        }
    }
    assert!(same > 10_000, "{same} letters");
}
