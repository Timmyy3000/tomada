//! The contact sheet: the cutout over a bright colour, the frames most
//! likely to be wrong first.

use super::grid::{planes, resize, Rect};
use crate::contract::{Error, MatteDoubt, Result, Time};
use crate::media::Index;

/// A colour people seldom wear and skin never is.
const BEHIND: [f32; 3] = [0.0, 255.0, 60.0];
const COLUMNS: usize = 4;
const CELLS: usize = 12;
/// The longer side of a cell.
const SIDE: usize = 480;

struct Cell {
    frame: i64,
    doubt: f32,
    why: &'static str,
    rgb: Vec<u8>,
}

/// The stretch in equal parts, and the most doubtful frame of each: the
/// sheet covers all of it, and shows the worst of all of it.
pub struct Sheet {
    part: Rect,
    width: usize,
    count: i64,
    size: (usize, usize),
    cells: Vec<Option<Cell>>,
}

impl Sheet {
    pub fn new(part: Rect, width: usize, count: i64) -> Sheet {
        let (w, h) = (part.2 - part.0, part.3 - part.1);
        let scale = SIDE as f32 / w.max(h) as f32;
        let size = (((w as f32 * scale) as usize).max(8), ((h as f32 * scale) as usize).max(8));
        Sheet {
            part,
            width,
            count,
            size,
            cells: (0..CELLS.min(count as usize)).map(|_| None).collect(),
        }
    }

    pub fn offer(&mut self, frame: i64, nth: i64, doubt: f32, why: &'static str, rgb: &[u8], alpha: &[u8]) {
        let slot = (nth * self.cells.len() as i64 / self.count) as usize;
        if self.cells[slot].as_ref().is_some_and(|c| c.doubt >= doubt) {
            return;
        }
        let (w, h) = self.size;
        let p = planes(rgb, self.width, self.part, w, h);
        let (x0, y0, x1, y1) = self.part;
        let cut: Vec<f32> = (y0..y1)
            .flat_map(|y| alpha[y * self.width + x0..y * self.width + x1].iter().map(|a| *a as f32 / 255.0))
            .collect();
        let a = resize(&cut, (x1 - x0, y1 - y0), (0.0, 0.0, (x1 - x0) as f32, (y1 - y0) as f32), (w, h));
        let rgb = (0..w * h)
            .flat_map(|i| [0, 1, 2].map(|c| (p[c * w * h + i] * a[i] + BEHIND[c] * (1.0 - a[i])) as u8))
            .collect();
        self.cells[slot] = Some(Cell { frame, doubt, why, rgb });
    }

    fn worst_first(&self) -> Vec<&Cell> {
        let mut cells: Vec<&Cell> = self.cells.iter().flatten().collect();
        cells.sort_by(|a, b| b.doubt.total_cmp(&a.doubt));
        cells
    }

    pub fn doubts(&self, index: &Index) -> Result<Vec<MatteDoubt>> {
        self.worst_first()
            .iter()
            .map(|c| {
                Ok(MatteDoubt {
                    at: index.time_of(c.frame)?,
                    doubt: (c.doubt as f64 * 1000.0).round() / 1000.0,
                    why: c.why.into(),
                })
            })
            .collect()
    }

    /// The part of the source picture each cell shows, in its pixels.
    pub fn part(&self) -> Rect {
        self.part
    }

    pub fn cell(&self) -> (usize, usize) {
        self.size
    }

    /// The sheet as a PNG, each cell marked with its source time in seconds.
    pub fn png(&self, index: &Index) -> std::result::Result<Vec<u8>, Error> {
        let cells = self.worst_first();
        let (w, h) = self.size;
        let (columns, rows) = (COLUMNS.min(cells.len()).max(1), cells.len().div_ceil(COLUMNS).max(1));
        let across = columns * w;
        let mut out = vec![0u8; across * rows * h * 3];
        for (i, c) in cells.iter().enumerate() {
            let (x, y) = (i % COLUMNS * w, i / COLUMNS * h);
            for (row, line) in c.rgb.chunks_exact(w * 3).enumerate() {
                out[((y + row) * across + x) * 3..][..w * 3].copy_from_slice(line);
            }
            label(&mut out, across, (x + 6, y + 6), index.time_of(c.frame)?);
        }
        crate::image::encode_png(across as u32, (rows * h) as u32, &out, true)
    }
}

/// Digits and a point, three by five, a row in each three bits.
const DIGITS: [u16; 11] = [
    0b111101101101111,
    0b010110010010111,
    0b111001111100111,
    0b111001111001111,
    0b101101111001001,
    0b111100111001111,
    0b111100111101111,
    0b111001010010010,
    0b111101111101111,
    0b111101111001111,
    0b000000000000010,
];

/// Write a time in seconds, white on black, with its top left at `at`.
fn label(out: &mut [u8], across: usize, at: (usize, usize), time: Time) {
    const DOT: usize = 3;
    let text = format!("{:.2}", time.as_f64().max(0.0));
    let rows = out.len() / 3 / across;
    for y in 0..7 * DOT {
        for x in 0..(text.len() * 4 + 1) * DOT {
            let (px, py) = (at.0 + x, at.1 + y);
            if px >= across || py >= rows {
                continue;
            }
            let (col, row) = (x / DOT, y / DOT);
            let lit = (1..6).contains(&row) && col % 4 != 0 && {
                let glyph = text
                    .as_bytes()
                    .get(col / 4)
                    .map_or(0, |b| DIGITS[if b.is_ascii_digit() { (b - b'0') as usize } else { 10 }]);
                glyph >> (14 - ((row - 1) * 3 + col % 4 - 1)) & 1 == 1
            };
            out[(py * across + px) * 3..][..3].fill(if lit { 255 } else { 0 });
        }
    }
}
