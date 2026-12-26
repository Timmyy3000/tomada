//! Video as its decoder has it, a plane of brightness and two of colour, made
//! into RGB8 by whole numbers alone, so that every way of doing it gives the
//! same bytes: FFmpeg's scaler with the flags of [`crate::media`], a graphics
//! card ([`crate::yuv_pass`]), and the processor, here.
//!
//! The steps are those of FFmpeg's `libswscale`: colour that comes at half
//! the size is stretched by a bicubic filter whose weights are whole numbers,
//! first across and then down, and each pixel is then put through one matrix.

use std::sync::{Arc, OnceLock};

/// The forms of video that are read so: FFmpeg's name, bits to a sample, and
/// whether colour comes at half the width and at half the height. Others go
/// through FFmpeg's scaler.
const FORMATS: [(&str, u32, bool, bool); 6] = [
    ("yuv420p", 8, true, true),
    ("yuv422p", 8, true, false),
    ("yuv444p", 8, false, false),
    ("yuv420p10le", 10, true, true),
    ("yuv422p10le", 10, true, false),
    ("yuv420p12le", 12, true, true),
];

/// The matrices by the scaler's names: how much of each colour difference
/// goes into red, blue and, taken away, green.
const MATRICES: [(&str, [i64; 4]); 5] = [
    ("bt709", [117489, 138438, 13975, 34925]),
    ("bt601", [104597, 132201, 25675, 53279]),
    ("bt2020", [110013, 140363, 12277, 42626]),
    ("fcc", [104448, 132798, 24759, 53109]),
    ("smpte240m", [117579, 136230, 16907, 35559]),
];

/// How samples stand for colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Kind {
    format: u8,
    matrix: u8,
    /// Whether the samples use the whole of their range, as those of a camera's JPEGs do.
    full: bool,
}

impl Kind {
    /// `None`: not one that is read so. `pix_fmt` is in FFmpeg's words, and
    /// `matrix` in its scaler's.
    pub fn of(pix_fmt: &str, matrix: &str, full: bool) -> Option<Kind> {
        // Older names for 8 bits and the whole range.
        let (pix_fmt, full) = match pix_fmt.strip_prefix("yuvj") {
            Some(rest) => (format!("yuv{rest}"), true),
            None => (pix_fmt.to_string(), full),
        };
        let format = FORMATS.iter().position(|f| f.0 == pix_fmt)? as u8;
        let matrix = MATRICES.iter().position(|m| m.0 == matrix)? as u8;
        Some(Kind { format, matrix, full })
    }

    pub fn all() -> impl Iterator<Item = Kind> {
        (0..FORMATS.len() * MATRICES.len() * 2).map(|i| Kind { format: (i % FORMATS.len()) as u8, matrix: (i / FORMATS.len() % MATRICES.len()) as u8, full: i >= FORMATS.len() * MATRICES.len() })
    }

    pub fn pix_fmt(&self) -> &'static str {
        FORMATS[self.format as usize].0
    }

    pub fn matrix(&self) -> &'static str {
        MATRICES[self.matrix as usize].0
    }

    pub fn full(&self) -> bool {
        self.full
    }

    fn depth(&self) -> u32 {
        FORMATS[self.format as usize].1
    }

    /// Bytes to a sample.
    pub fn sample(&self) -> usize {
        if self.depth() > 8 { 2 } else { 1 }
    }

    fn halved(&self) -> (bool, bool) {
        let (_, _, across, down) = FORMATS[self.format as usize];
        (across, down)
    }
}

/// Where a filter reads for each place it makes, and with what weights:
/// `each` pairs to a place.
pub struct Taps {
    pub each: usize,
    pub pairs: Vec<[i32; 2]>,
}

fn rounded(a: i64, b: i64) -> i64 {
    // As the scaler rounds: `/` cuts towards nothing in both languages.
    if a >= 0 { (a + (b >> 1)) / b } else { (a - (b >> 1)) / b }
}

impl Taps {
    /// The scaler's bicubic filter from `from` samples to `to`, `from` being
    /// the smaller or the same, with weights that add up to `one`.
    fn new(from: usize, to: usize, one: i64) -> Taps {
        let (src, dst) = (from as i64, to as i64);
        let step = ((src << 16) + (dst >> 1)) / dst;
        if (step - 0x10000).abs() < 10 {
            return Taps { each: 1, pairs: (0..to).map(|i| [i.min(from - 1) as i32, one as i32]).collect() };
        }
        const ONE: i64 = 1 << 54;
        const SHARP: i64 = (0.6 * (1 << 24) as f64) as i64;
        let size = (src - 2).clamp(1, 5) as usize;
        let mut x = step - 0x10000;
        let (mut places, mut weights): (Vec<i64>, Vec<Vec<i64>>) = (Vec::new(), Vec::new());
        for _ in 0..to {
            let first = (x - (size as i64 - 2) * (1 << 16)) / (1 << 17);
            places.push(first);
            let weight = |j: usize| {
                let d = ((first + j as i64) * (1 << 17) - x).abs() << 13;
                if d >= 1 << 31 {
                    return 0;
                }
                let (dd, ddd) = ((d * d) >> 30, (((d * d) >> 30) * d) >> 30);
                match d {
                    d if d < 1 << 30 => ((12 << 24) - 6 * SHARP) * ddd + (6 * SHARP - (18 << 24)) * dd + (6 << 24) * (1 << 30),
                    d => -6 * SHARP * ddd + 30 * SHARP * dd - 48 * SHARP * d + 24 * SHARP * (1 << 30),
                }
            };
            weights.push((0..size).map(weight).collect());
            x += 2 * step;
        }
        // Weights next to nothing go, from the left as long as the places keep rising, then from the right.
        const LITTLE: i64 = (0.002 * ONE as f64) as i64;
        let mut each = 0;
        for i in (0..to).rev() {
            let mut cut = 0;
            for _ in 0..size {
                cut += weights[i][0].abs();
                if cut > LITTLE || (i + 1 < to && places[i] >= places[i + 1]) {
                    break;
                }
                weights[i].rotate_left(1);
                weights[i][size - 1] = 0;
                places[i] += 1;
            }
            let (mut cut, mut kept) = (0, size);
            for j in (1..size).rev() {
                cut += weights[i][j].abs();
                if cut > LITTLE {
                    break;
                }
                kept -= 1;
            }
            each = each.max(kept);
        }
        let mut pairs = Vec::with_capacity(to * each);
        for (place, weight) in places.iter().zip(&weights) {
            // What lies past the edge counts as the edge.
            let base = (*place).clamp(0, (src - each as i64).max(0));
            let mut row = vec![0i64; each];
            for (j, w) in weight.iter().take(each).enumerate() {
                let at = ((place + j as i64).clamp(0, src - 1) - base) as usize;
                if let Some(sum) = row.get_mut(at) {
                    *sum += w;
                }
            }
            let sum = (row.iter().sum::<i64>() + one / 2) / one;
            let mut left = 0;
            for (j, w) in row.into_iter().enumerate() {
                let whole = rounded(w + left, sum);
                left += w - whole * sum;
                pairs.push([(base + j as i64).min(src - 1) as i32, whole as i32]);
            }
        }
        Taps { each, pairs }
    }

    fn of(&self, place: usize) -> &[[i32; 2]] {
        &self.pairs[place * self.each..][..self.each]
    }
}

/// The numbers of a [`Kind`]'s matrix, as they are used.
#[derive(Clone, Copy)]
pub struct Numbers {
    pub black: i32,
    pub light: i32,
    pub red: i32,
    pub green_red: i32,
    pub green_blue: i32,
    pub blue: i32,
    /// Bits a sample is shifted down by after a multiplication by `1 << 14`.
    pub shift: u32,
}

impl Numbers {
    fn of(kind: Kind) -> Numbers {
        let [red, blue, green_blue, green_red] = MATRICES[kind.matrix as usize].1;
        let (light, black) = if kind.full { (1 << 16, 0) } else { ((1 << 16) * 255 / 219, 16 << 16) };
        let of = |c: i64| if kind.full { c * 224 / 255 } else { c };
        let short = |v: i64| ((v + (1 << 15)) >> 16).clamp(-32768, 32767) as i32;
        Numbers { black: short(black << 9), light: short(light << 13), red: short(of(red) << 13), green_red: short(of(-green_red) << 13), green_blue: short(of(-green_blue) << 13), blue: short(of(blue) << 13), shift: if kind.depth() == 8 { 7 } else { kind.depth() - 1 } }
    }
}

/// The form of a video's frames.
pub struct Shape {
    pub kind: Kind,
    pub width: u32,
    pub height: u32,
    taps: OnceLock<(Taps, Taps)>,
}

impl Shape {
    pub fn new(kind: Kind, width: u32, height: u32) -> Shape {
        Shape { kind, width, height, taps: OnceLock::new() }
    }

    /// The size of the planes of colour.
    fn small(&self) -> (u32, u32) {
        let (across, down) = self.kind.halved();
        (if across { self.width.div_ceil(2) } else { self.width }, if down { self.height.div_ceil(2) } else { self.height })
    }

    /// The three planes: where each begins in a frame, and its size in samples.
    pub fn planes(&self) -> [(usize, u32, u32); 3] {
        let (w, h) = self.small();
        let (first, other) = (self.width as usize * self.height as usize * self.kind.sample(), w as usize * h as usize * self.kind.sample());
        [(0, self.width, self.height), (first, w, h), (first + other, w, h)]
    }

    /// Bytes of a frame.
    pub fn bytes(&self) -> usize {
        let [_, _, (last, w, h)] = self.planes();
        last + w as usize * h as usize * self.kind.sample()
    }

    pub fn numbers(&self) -> Numbers {
        Numbers::of(self.kind)
    }

    /// How the colour is stretched, across and down.
    pub fn taps(&self) -> &(Taps, Taps) {
        self.taps.get_or_init(|| {
            let (w, h) = self.small();
            (Taps::new(w as usize, self.width as usize, 1 << 14), Taps::new(h as usize, self.height as usize, 1 << 12))
        })
    }

    /// A frame as packed RGB8, made by the processor. Slower than FFmpeg: for
    /// what is seldom needed, and to hold others against.
    pub fn rgb(&self, frame: &[u8]) -> Vec<u8> {
        assert_eq!(frame.len(), self.bytes(), "a frame of another form");
        let (n, (across, down)) = (self.numbers(), self.taps());
        let [_, (u, w, h), (v, ..)] = self.planes();
        let sample = |at: usize| if self.kind.sample() == 1 { frame[at] as i32 } else { u16::from_le_bytes([frame[at * 2], frame[at * 2 + 1]]) as i32 };
        let lines = |from: usize| -> Vec<i32> {
            let from = from / self.kind.sample();
            (0..h as usize).flat_map(|y| (0..self.width as usize).map(move |x| (x, from + y * w as usize))).map(|(x, line)| (across.of(x).iter().map(|[at, weight]| sample(line + *at as usize) * weight).sum::<i32>() >> n.shift).min(32767)).collect()
        };
        let (u, v) = (lines(u), lines(v));
        let mut out = Vec::with_capacity(self.width as usize * self.height as usize * 3);
        for y in 0..self.height as usize {
            for x in 0..self.width as usize {
                let light = (((sample(y * self.width as usize + x) * 16384) >> n.shift).min(32767) * 4096 + 512) >> 10;
                let stretched = |of: &[i32]| down.of(y).iter().fold(512 - (128 << 19), |sum: i32, [at, weight]| sum + of[*at as usize * self.width as usize + x] * weight) >> 10;
                let (u, v) = (stretched(&u), stretched(&v));
                let light = (light - n.black).wrapping_mul(n.light).wrapping_add(1 << 21);
                let sum = |a: i32, b: i32| (light.wrapping_add(a).wrapping_add(b).clamp(0, (1 << 30) - 1) >> 22) as u8;
                out.extend([sum(v.wrapping_mul(n.red), 0), sum(v.wrapping_mul(n.green_red), u.wrapping_mul(n.green_blue)), sum(u.wrapping_mul(n.blue), 0)]);
            }
        }
        out
    }

    /// A frame to try a conversion on: every brightness with every step of
    /// colour somewhere, then noise, the ends of the range among it.
    pub fn trial(&self) -> Vec<u8> {
        let top = (1u32 << self.kind.depth()) - 1;
        let mut seed = 0x9e37_79b9u32;
        let mut out = Vec::with_capacity(self.bytes());
        for (plane, (_, w, h)) in self.planes().into_iter().enumerate() {
            for i in 0..w * h {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let (x, y) = (i % w, i / w);
                let value = match (y * 4 / h.max(1), plane) {
                    (0, 0) => x * top / w.max(2).saturating_sub(1),
                    (0, _) => top / 2 + 1,
                    (1, _) => (x * (3 + plane as u32 * 2) + y * 7) * top / 97 % (top + 1),
                    (2, _) => [0, top, top / 2, seed % (top + 1)][(seed >> 20) as usize % 4],
                    _ => seed % (top + 1),
                };
                match self.kind.sample() {
                    1 => out.push(value as u8),
                    _ => out.extend((value as u16).to_le_bytes()),
                }
            }
        }
        out
    }
}

/// One frame as its decoder gave it.
#[derive(Clone)]
pub struct Planes {
    pub shape: Arc<Shape>,
    pub data: Arc<Vec<u8>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_add_up_and_read_inside_the_plane() {
        for (from, to) in [(1, 2), (2, 3), (2, 4), (3, 5), (4, 7), (33, 66), (91, 181), (960, 1920), (1080, 2160), (4096, 8191)] {
            for one in [1 << 14, 1 << 12] {
                let taps = Taps::new(from, to, one);
                assert_eq!(taps.pairs.len(), to * taps.each);
                for place in 0..to {
                    let of = taps.of(place);
                    assert_eq!(of.iter().map(|p| p[1] as i64).sum::<i64>(), one, "{from} to {to}, place {place}");
                    assert!(of.iter().all(|p| (0..from as i32).contains(&p[0])), "{from} to {to}, place {place}");
                }
            }
        }
    }

    #[test]
    fn grey_stays_grey() {
        for kind in Kind::all() {
            let shape = Shape::new(kind, 7, 5);
            let half = 1u16 << (kind.depth() - 1);
            let frame: Vec<u8> = if kind.sample() == 1 { vec![128; shape.bytes()] } else { half.to_le_bytes().repeat(shape.bytes() / 2) };
            let rgb = shape.rgb(&frame);
            assert!(rgb.iter().all(|v| *v == rgb[0]), "{kind:?}: {rgb:?}");
            assert_eq!(rgb[0], if kind.full { 128 } else { 130 }, "{kind:?}");
        }
    }

    #[test]
    fn only_forms_that_are_read_so_have_a_kind() {
        assert!(Kind::of("yuvj420p", "bt601", false).is_some_and(|k| k.full && k.pix_fmt() == "yuv420p"));
        for (format, matrix) in [("yuva420p", "bt709"), ("rgb24", "bt709"), ("nv12", "bt709"), ("yuv444p10le", "bt709"), ("yuv420p", "ictcp")] {
            assert_eq!(Kind::of(format, matrix, false), None, "{format} {matrix}");
        }
        assert_eq!(Kind::all().collect::<std::collections::HashSet<_>>().len(), 60);
    }
}
