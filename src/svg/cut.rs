//! What of a shape is inside others: `clip-path`. Worked out on the outlines
//! themselves, so that a cut edge is as smooth as any other and nothing is
//! drawn twice.
//!
//! The canvas is taken in bands between every height at which an edge begins,
//! ends or crosses another. Within one the edges lie side by side, and going
//! across it, how often the shape winds round and whether the clip is there
//! are known between any two of them. Where the product of both changes, an
//! edge of the cut shape is.

use crate::contract::Rect;
use crate::text::Shape;

/// Most pairs of edges compared for one drawing.
pub const MOST: u64 = 60_000_000;

/// What clips, on the canvas: inside any of these shapes, each by its rule (`true`: even-odd).
pub type Clip = Vec<(Shape, bool)>;

#[derive(Clone, Copy)]
struct Edge {
    /// Top to bottom.
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    /// +1 when it was drawn that way, -1 the other.
    way: i64,
    /// 0 is the shape, the others those of the clip.
    of: usize,
}

impl Edge {
    fn at(&self, y: f64) -> f64 {
        if y <= self.y0 {
            self.x0
        } else if y >= self.y1 {
            self.x1
        } else {
            self.x0 + (self.x1 - self.x0) * ((y - self.y0) / (self.y1 - self.y0))
        }
    }
}

fn edges(s: &Shape, of: usize) -> impl Iterator<Item = Edge> + '_ {
    s.segs.iter().map(move |&[x0, y0, x1, y1]| if y0 < y1 { Edge { x0, y0, x1, y1, way: 1, of } } else { Edge { x0: x1, y0: y1, x1: x0, y1: y0, way: -1, of } })
}

fn inside(winding: i64, even_odd: bool) -> bool {
    if even_odd { winding % 2 != 0 } else { winding != 0 }
}

/// Whether an edge gets into a box, and not only along its side.
fn enters(e: &Edge, r: &Rect) -> bool {
    e.y0 < r.y1 && e.y1 > r.y0 && e.x0.min(e.x1) < r.x1 && e.x0.max(e.x1) > r.x0
}

/// How many pairs of edges [`cut`] looks at.
pub fn work(shape: &Shape, clip: &Clip) -> u64 {
    let n = clip.iter().map(|(s, _)| s.segs.len() as u64).sum::<u64>();
    n * (n + shape.segs.len() as u64)
}

/// The part of `shape` that is inside `clip`, to be filled by the shape's own rule.
pub fn cut(shape: Shape, clip: &Clip) -> Shape {
    if shape.is_empty() {
        return shape;
    }
    let bounds = shape.bounds;
    let mut all: Vec<Edge> = clip.iter().enumerate().flat_map(|(i, (s, _))| edges(s, i + 1)).collect();
    if !all.iter().any(|e| enters(e, &bounds)) {
        // The clip has no edge there: it holds all of the shape or none.
        let (x, y) = ((bounds.x0 + bounds.x1) / 2.0, (bounds.y0 + bounds.y1) / 2.0);
        let held = clip.iter().enumerate().any(|(i, (_, even_odd))| inside(all.iter().filter(|e| e.of == i + 1 && e.y0 <= y && y < e.y1 && e.at(y) < x).map(|e| e.way).sum(), *even_odd));
        return if held { shape } else { Shape::new() };
    }
    let first = all.len();
    all.extend(edges(&shape, 0));

    // The bands: only as far down and up as the shape goes.
    let mut heights: Vec<f64> = all.iter().flat_map(|e| [e.y0, e.y1]).collect();
    for i in 0..first {
        let a = all[i];
        for b in &all[i + 1..] {
            let (top, bottom) = (a.y0.max(b.y0), a.y1.min(b.y1));
            if bottom <= top || a.x0.max(a.x1) < b.x0.min(b.x1) || b.x0.max(b.x1) < a.x0.min(a.x1) {
                continue;
            }
            let (over, under) = (a.at(top) - b.at(top), a.at(bottom) - b.at(bottom));
            if (over < 0.0) != (under < 0.0) && over != under {
                heights.push(top + (bottom - top) * (over / (over - under)));
            }
        }
    }
    heights.retain(|y| (bounds.y0..=bounds.y1).contains(y));
    heights.sort_by(f64::total_cmp);
    heights.dedup();

    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by(|a, b| all[*a].y0.total_cmp(&all[*b].y0));
    let mut waiting = order.into_iter().peekable();
    let mut now: Vec<usize> = Vec::new();
    // Of each edge the piece being made: from where, to where, and how often it counts.
    let mut open: Vec<Option<(f64, f64, i64)>> = vec![None; all.len()];
    let mut out = Shape::new();
    let mut lay = |e: &Edge, (from, to, times): (f64, f64, i64)| {
        // On heights that coverage is added up in exactly: pieces end anywhere, and what
        // rounding leaves of many would be seen beside the shape.
        let on = |y: f64| (e.at(y), (y * 256.0).round() / 256.0);
        let (a, b) = (on(from), on(to));
        for _ in 0..times.unsigned_abs() {
            if times > 0 { out.seg(a, b) } else { out.seg(b, a) }
        }
    };
    let mut across: Vec<(f64, usize)> = Vec::new();
    let mut windings = vec![0i64; clip.len() + 1];
    for band in heights.windows(2) {
        let (top, bottom) = (band[0], band[1]);
        let y = top + (bottom - top) / 2.0;
        while let Some(i) = waiting.next_if(|i| all[*i].y0 <= top) {
            now.push(i);
        }
        now.retain(|i| all[*i].y1 > top);
        across.clear();
        across.extend(now.iter().map(|i| (all[*i].at(y), *i)));
        across.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        windings.fill(0);
        let mut was = 0;
        for (_, i) in &across {
            let e = &all[*i];
            windings[e.of] += e.way;
            let held = clip.iter().zip(&windings[1..]).any(|((_, even_odd), w)| inside(*w, *even_odd));
            let product = if held { windings[0] } else { 0 };
            let step = product - was;
            was = product;
            match &mut open[*i] {
                Some((_, to, times)) if *to == top && *times == step => *to = bottom,
                piece => {
                    if let Some(done) = piece.take().filter(|p| p.2 != 0) {
                        lay(e, done);
                    }
                    *piece = Some((top, bottom, step));
                }
            }
        }
    }
    for (e, piece) in all.iter().zip(open) {
        if let Some(done) = piece.filter(|p| p.2 != 0) {
            lay(e, done);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::{parse_path, shape, IDENTITY};
    use super::*;

    fn of(d: &str) -> Shape {
        shape(&parse_path(d).unwrap(), IDENTITY).unwrap()
    }

    /// The area it winds round, each part as often as it does, and its box.
    fn area(s: &Shape) -> (f64, [f64; 4]) {
        let sum: f64 = s.segs.iter().map(|[x0, y0, x1, y1]| (x0 + x1) / 2.0 * (y1 - y0)).sum();
        (sum, [s.bounds.x0, s.bounds.y0, s.bounds.x1, s.bounds.y1])
    }

    #[test]
    fn only_what_is_inside_is_left() {
        let square = of("M0 0H10V10H0Z");
        let whole = area(&square).0;
        let is = |clip: &Clip, want: f64, what: &str| {
            let got = area(&cut(of("M0 0H10V10H0Z"), clip));
            assert!((got.0 * whole.signum() - want).abs() < 1.0e-6, "{what}: {got:?}");
            got.1
        };
        assert_eq!(is(&vec![(of("M4 -5H20V5H4Z"), false)], 30.0, "a corner"), [4.0, 0.0, 10.0, 5.0]);
        // The other way round, and turned.
        assert_eq!(is(&vec![(of("M4 -5V5H20V-5Z"), false)], 30.0, "backwards"), [4.0, 0.0, 10.0, 5.0]);
        is(&vec![(of("M5 0L10 5L5 10L0 5Z"), false)], 50.0, "a diamond");
        // One with a hole, by either rule, and one that crosses itself.
        is(&vec![(of("M1 1H9V9H1ZM3 3V7H7V3Z"), false)], 48.0, "a ring");
        is(&vec![(of("M1 1H9V9H1ZM3 3H7V7H3Z"), true)], 48.0, "a ring by parity");
        is(&vec![(of("M1 1H9V9H1ZM3 3H7V7H3Z"), false)], 64.0, "no ring");
        is(&vec![(of("M0 0L10 10H0L10 0Z"), false)], 50.0, "an hourglass");
        // Two of them, over each other and with a side in common.
        is(&vec![(of("M0 0H6V6H0Z"), false), (of("M4 4H10V10H4Z"), false)], 68.0, "two");
        is(&vec![(of("M0 0H5V10H0Z"), false), (of("M5 0V10H10V0Z"), false)], 100.0, "side by side");
        is(&vec![(of("M0 0H10V10H0Z"), false)], 100.0, "itself");
        assert!(cut(square, &vec![(of("M20 0H30V10H20Z"), false)]).is_empty());
        assert!(cut(of("M0 0H10V10H0Z"), &Vec::new()).is_empty(), "nothing is inside nothing");
        // What is held whole is left as it is.
        let circle = "M0 5A5 5 0 1 1 10 5A5 5 0 1 1 0 5Z";
        assert_eq!(cut(of(circle), &vec![(of("M0 0H10V10H0Z"), false)]).segs, of(circle).segs);
        // Parity of the shape goes on in the cut one.
        let ring = cut(of("M0 0H10V10H0ZM2 2H8V8H2Z"), &vec![(of("M0 0H5V10H0Z"), false)]);
        let mut row: Vec<(f64, f64)> = ring.segs.iter().filter(|s| s[1].min(s[3]) < 5.0 && s[1].max(s[3]) > 5.0).map(|s| (s[0], (s[3] - s[1]).signum())).collect();
        row.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(row.iter().map(|r| r.0).collect::<Vec<_>>(), [0.0, 2.0, 5.0, 5.0]);
    }

    /// Whatever the edges, what comes out is closed: no row is filled on to the side.
    #[test]
    fn a_cut_shape_is_closed() {
        let mut seed = 7u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            // On a coarse grid, so that points and sides often fall on each other.
            ((seed >> 40) % 12) as f64
        };
        for _ in 0..400 {
            let mut path = || (0..6).map(|i| format!("{}{} {}", if i % 3 == 0 { "M" } else { "L" }, next(), next())).collect::<Vec<_>>().concat();
            let (shape, clip) = (of(&path()), vec![(of(&path()), false), (of(&path()), true)]);
            let out = cut(shape, &clip);
            for y in (0..240).map(|i| i as f64 / 20.0 + 0.013) {
                let around: i64 = edges(&out, 0).filter(|e| e.y0 <= y && y < e.y1).map(|e| e.way).sum();
                assert_eq!(around, 0, "at {y}");
            }
        }
    }
}
