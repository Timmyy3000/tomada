//! How much work a drawing may be: one count for reading a file, one for each
//! time a drawing is placed or posed for a frame, and one for painting that. It counts what is done
//! and not how long it takes, so a file gets the same answer on every computer
//! and every day.
//!
//! Files come from strangers, and a short one can say a long thing a thousand
//! times. Whatever says it, and however it is said, it is counted here before
//! it is done. One unit is about a byte read, a step from one element to
//! another, or a pair of edges compared: some nanoseconds.

use std::cell::Cell;

use super::unsupported;
use crate::contract::{Canvas, Result};
use crate::text::Shape;

/// To read a file. One of the size that is allowed, each byte once, takes a small part of it.
const READING: u64 = 64_000_000;
/// To place a drawing.
const PLACING: u64 = 48_000_000;
/// An edge that is made, with the memory it takes: so 3 million of them at the most.
pub const EDGE: u64 = 16;

/// To paint a drawing on the card, in pictures as large as the canvas: so many times may all of
/// it be gone over. A real logo takes less than a twentieth.
const PAINTING: u64 = 4000;
/// What a pixel takes beside one that an edge goes through: in a shape of one colour, in one with a
/// gradient, and of a canvas that a faded group is drawn on first.
const PLAIN: u64 = 6;
const SHADED: u64 = 18;
const FADED: u64 = 8;

pub struct Work {
    left: Cell<u64>,
    all: u64,
    says: &'static str,
}

impl Work {
    pub fn reading() -> Work {
        Work::of(READING, "the SVG is too much work to read: it repeats long values, styles, references or elements too often. Save it again as plain paths")
    }

    /// `times` as much as it takes to place a drawing once.
    pub fn placing(times: u64) -> Work {
        Work::of(PLACING * times, "the drawing is too much work at this size: too many line segments, dashes or round ends, or clip paths with too many pieces, everything used again counted each time. Use a smaller scale or a simpler drawing")
    }

    /// To paint one on a canvas.
    pub fn painting(canvas: Canvas) -> Work {
        Work::of(PAINTING * canvas.width as u64 * canvas.height as u64, "the drawing is too much work to paint: too many large shapes, gradients or edges over each other. Use a simpler drawing, or a picture of it")
    }

    /// Count a shape to be painted, with a gradient or without.
    pub fn paint(&self, shape: &Shape, shaded: bool, canvas: Canvas) -> Result<()> {
        let (edges, box_) = shape.pixels(canvas.width, canvas.height);
        self.take(edges + box_ * if shaded { SHADED } else { PLAIN })
    }

    /// Count a group that is drawn by itself to be faded.
    pub fn fold(&self, canvas: Canvas) -> Result<()> {
        self.take(FADED * canvas.width as u64 * canvas.height as u64)
    }

    fn of(all: u64, says: &'static str) -> Work {
        Work { left: Cell::new(all), all, says }
    }

    /// Count something about to be done. Past the limit it is refused, and so is all after it.
    pub fn take(&self, n: u64) -> Result<()> {
        self.spend(n);
        self.going()
    }

    /// The same where nothing can be refused: whatever goes on asks [`Work::going`].
    pub fn spend(&self, n: u64) {
        self.left.set(self.left.get().saturating_sub(n));
    }

    pub fn going(&self) -> Result<()> {
        if self.left.get() == 0 { Err(unsupported(self.says)) } else { Ok(()) }
    }

    /// How much is done, and of how much.
    pub fn done(&self) -> (u64, u64) {
        (self.all - self.left.get(), self.all)
    }
}
