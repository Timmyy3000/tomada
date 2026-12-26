use std::panic::{catch_unwind, AssertUnwindSafe};

use super::*;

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
