//! Drawing the letters of a font. A font can come with a film from somebody
//! else, and a few kilobytes of it can ask for billions of steps: letters made
//! of parts within parts, subroutines that call each other, accents on accents.
//! Whatever draws a letter does it here, and nowhere else.
//!
//! The outlines are read by [`glyf`] and [`cff`], which do what `ttf-parser`
//! does, to the bit, and count every step on the way: each byte of a program,
//! each part of a letter, each point. A line of text has so many of them, and
//! is refused in the middle of a letter when they are spent. That depends on
//! the font and the text alone, not on how fast a computer is.

mod cff;
mod glyf;
#[cfg(test)]
mod tests;

use ttf_parser::{Face, GlyphId, OutlineBuilder};

use crate::contract::{Code, Error, Result};

/// Most steps of one line of text: a fraction of a second. A Chinese letter
/// takes some hundreds, the most intricate lettering some ten thousands.
const STEPS: u64 = 20_000_000;
/// Most lines and curves of one line of text, which are held in memory.
const PIECES: u64 = 2_000_000;
/// Most straight edges the curves of one line of text are split into.
const EDGES: usize = 4_000_000;

/// One line of letters being drawn.
pub(crate) struct Letters {
    steps: u64,
    pieces: u64,
    edges: usize,
}

/// Why a letter ends early.
enum Stop {
    /// The font is malformed there. What is drawn until then stays, as it always did.
    Broken,
    /// It takes too much.
    Spent,
}

type Done<T = ()> = std::result::Result<T, Stop>;

/// What a letter is drawn on, and what is left for it.
struct Pen<'a> {
    out: &'a mut dyn OutlineBuilder,
    left: &'a mut Letters,
}

impl Pen<'_> {
    fn steps(&mut self, n: u64) -> Done {
        self.left.steps = self.left.steps.checked_sub(n).ok_or(Stop::Spent)?;
        Ok(())
    }
    fn piece(&mut self) -> Done {
        self.left.pieces = self.left.pieces.checked_sub(1).ok_or(Stop::Spent)?;
        self.steps(1)
    }
    fn move_to(&mut self, x: f32, y: f32) -> Done {
        self.piece()?;
        self.out.move_to(x, y);
        Ok(())
    }
    fn line_to(&mut self, x: f32, y: f32) -> Done {
        self.piece()?;
        self.out.line_to(x, y);
        Ok(())
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) -> Done {
        self.piece()?;
        self.out.quad_to(x1, y1, x, y);
        Ok(())
    }
    fn curve_to(&mut self, [x1, y1, x2, y2, x, y]: [f32; 6]) -> Done {
        self.piece()?;
        self.out.curve_to(x1, y1, x2, y2, x, y);
        Ok(())
    }
    fn close(&mut self) -> Done {
        self.piece()?;
        self.out.close();
        Ok(())
    }
}

/// Bytes read one after the other, big end first. `None` past the end.
#[derive(Clone, Copy)]
struct Read<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Read<'a> {
    fn new(data: &'a [u8], at: usize) -> Read<'a> {
        Read { data, at }
    }
    fn ends(&self) -> bool {
        self.at >= self.data.len()
    }
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let out = self.data.get(self.at..end)?;
        self.at = end;
        Some(out)
    }
    fn u8(&mut self) -> Option<u8> {
        self.bytes(1).map(|b| b[0])
    }
    fn u16(&mut self) -> Option<u16> {
        self.bytes(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }
    fn i16(&mut self) -> Option<i16> {
        self.u16().map(|v| v as i16)
    }
    fn i32(&mut self) -> Option<i32> {
        self.bytes(4).map(|b| i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    /// The whole number of `size` bytes at place `i` of a list of them.
    fn nth(data: &[u8], i: usize, size: usize) -> Option<u32> {
        let at = i.checked_mul(size)?;
        Some(data.get(at..at.checked_add(size)?)?.iter().fold(0, |sum, b| sum << 8 | *b as u32))
    }
}

/// A table of the font. Of two with one name the last counts, as for [`Face`].
fn table<'a>(face: &Face<'a>, name: &[u8; 4]) -> Option<&'a [u8]> {
    let raw = face.raw_face();
    let of_name = raw.table_records.into_iter().filter(|r| r.tag == ttf_parser::Tag::from_bytes(name) && (r.offset as usize).checked_add(r.length as usize).is_some());
    of_name.last().and_then(|r| raw.data.get(r.offset as usize..r.offset as usize + r.length as usize))
}

fn refused() -> Error {
    Error::new(Code::InvalidRequest, "this font takes far too many steps to draw these letters, more than any ordinary font. Use another one, or fewer letters in one line")
}

impl Letters {
    pub fn new() -> Letters {
        Letters { steps: STEPS, pieces: PIECES, edges: EDGES }
    }

    /// Draw a letter in the font's own units. One without an outline draws nothing.
    pub fn draw(&mut self, face: &Face, glyph: GlyphId, out: &mut dyn OutlineBuilder) -> Result<()> {
        // Each letter takes something, also one that is empty.
        let mut pen = Pen { out, left: self };
        let done = pen.steps(1).and_then(|()| match (face.tables().glyf, face.tables().cff) {
            (Some(_), _) => glyf::draw(face, glyph.0, &mut pen),
            (None, Some(_)) => cff::draw(table(face, b"CFF ").ok_or(Stop::Broken)?, glyph.0, &mut pen),
            (None, None) => Ok(()),
        });
        match done {
            Ok(()) | Err(Stop::Broken) => Ok(()),
            Err(Stop::Spent) => Err(refused()),
        }
    }

    /// So many straight edges were made of a letter.
    pub fn split(&mut self, edges: usize) -> Result<()> {
        self.edges = self.edges.checked_sub(edges).ok_or_else(refused)?;
        Ok(())
    }
}
