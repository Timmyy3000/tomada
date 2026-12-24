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

/// How much is worked out for one drawing: edges looked at, pairs of them
/// compared, and those in each band. About half a second.
pub const MOST: u64 = 40_000_000;
/// Most heights at which edges begin, end or cross, for one shape.
const MAX_HEIGHTS: usize = 1_000_000;

/// What is left of [`MOST`].
pub struct Budget(pub u64);

impl Budget {
    /// `None`: it is used up.
    fn take(&mut self, n: usize) -> Option<()> {
        self.0 = self.0.checked_sub(n as u64)?;
        Some(())
    }
}

/// What clips, on the canvas: inside any of some shapes, each by its rule (`true`: even-odd).
pub struct Clip {
    rules: Vec<bool>,
    /// The upper ones first.
    edges: Vec<Edge>,
}

impl Clip {
    pub fn new(shapes: impl Iterator<Item = (Shape, bool)>) -> Clip {
        let mut out = Clip { rules: Vec::new(), edges: Vec::new() };
        for (shape, even_odd) in shapes {
            out.rules.push(even_odd);
            out.edges.extend(edges(&shape, out.rules.len() as u32));
        }
        out.edges.sort_by(|a, b| a.y0.total_cmp(&b.y0));
        out
    }

    fn holds(&self, windings: &[i64]) -> bool {
        self.rules.iter().zip(&windings[1..]).any(|(even_odd, w)| if *even_odd { w % 2 != 0 } else { *w != 0 })
    }
}

#[derive(Clone, Copy)]
struct Edge {
    /// Top to bottom.
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    /// +1 when it was drawn that way, -1 the other.
    way: i32,
    /// 0 is the shape, the others those of the clip.
    of: u32,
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

fn edges(s: &Shape, of: u32) -> impl Iterator<Item = Edge> + '_ {
    s.segs.iter().map(move |&[x0, y0, x1, y1]| if y0 < y1 { Edge { x0, y0, x1, y1, way: 1, of } } else { Edge { x0: x1, y0: y1, x1: x0, y1: y0, way: -1, of } })
}

/// Whether an edge gets into a box, and not only along its side.
fn enters(e: &Edge, r: &Rect) -> bool {
    e.y0 < r.y1 && e.y1 > r.y0 && e.x0.min(e.x1) < r.x1 && e.x0.max(e.x1) > r.x0
}

/// Whether a level edge of the clip crosses a box that none of these enter:
/// at some height in it another number of them goes on than came.
fn level(left: &[Edge], r: &Rect) -> bool {
    let ends = left.iter().flat_map(|e| [(e.y0, e.of, e.way as i64), (e.y1, e.of, -(e.way as i64))]);
    let mut ends: Vec<(f64, u32, i64)> = ends.filter(|(y, ..)| r.y0 < *y && *y < r.y1).collect();
    ends.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    ends.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)).any(|same| same.iter().map(|e| e.2).sum::<i64>() != 0)
}

/// What is left of a shape.
pub enum Left {
    /// All of it: draw it as if there were no clip.
    Whole,
    Part(Shape),
}

/// The part of `shape` that is inside `clip`, to be filled by the shape's own
/// rule. `None`: it takes more than is left of the budget.
pub fn cut(shape: &Shape, clip: &Clip, budget: &mut Budget) -> Option<Left> {
    if shape.is_empty() {
        return Some(Left::Whole);
    }
    let bounds = shape.bounds;
    // Of the clip only what is beside the shape, or left of it: how often that winds round goes on into it.
    let upper = clip.edges.partition_point(|e| e.y0 < bounds.y1);
    budget.take(1 + upper / 8)?;
    let mut all: Vec<Edge> = clip.edges[..upper].iter().filter(|e| e.y1 > bounds.y0 && e.x0.min(e.x1) < bounds.x1).copied().collect();
    let mut windings = vec![0i64; clip.rules.len() + 1];
    if !all.iter().any(|e| enters(e, &bounds)) && !level(&all, &bounds) {
        // The clip has no edge there: it holds all of the shape or none.
        let (x, y) = ((bounds.x0 + bounds.x1) / 2.0, (bounds.y0 + bounds.y1) / 2.0);
        all.iter().filter(|e| e.y0 <= y && y < e.y1 && e.at(y) < x).for_each(|e| windings[e.of as usize] += e.way as i64);
        return Some(if clip.holds(&windings) { Left::Whole } else { Left::Part(Shape::new()) });
    }
    all.extend(edges(shape, 0));
    all.sort_by(|a, b| a.y0.total_cmp(&b.y0));

    // The bands: only as far down and up as the shape goes.
    let mut heights: Vec<f64> = all.iter().flat_map(|e| [e.y0, e.y1]).collect();
    for (i, a) in all.iter().enumerate() {
        // Where those left of the shape cross changes nothing in it. Its own left side is not left of it.
        if a.x0.max(a.x1) < bounds.x0 {
            continue;
        }
        let (left, right) = (a.x0.min(a.x1), a.x0.max(a.x1));
        let beside = all[i + 1..].partition_point(|b| b.y0 < a.y1);
        budget.take(beside)?;
        for b in &all[i + 1..][..beside] {
            // Nor where the shape crosses itself.
            if (a.of == 0 && b.of == 0) || right < b.x0.min(b.x1) || b.x0.max(b.x1) < left {
                continue;
            }
            let (top, bottom) = (b.y0, a.y1.min(b.y1));
            let (over, under) = (a.at(top) - b.at(top), a.at(bottom) - b.at(bottom));
            if (over < 0.0) != (under < 0.0) && over != under {
                heights.push(top + (bottom - top) * (over / (over - under)));
            }
        }
        if heights.len() > MAX_HEIGHTS {
            return None;
        }
    }
    heights.retain(|y| (bounds.y0..=bounds.y1).contains(y));
    heights.sort_by(f64::total_cmp);
    heights.dedup();

    let mut waiting = 0;
    let mut now: Vec<usize> = Vec::new();
    // Of each edge the piece being made: from where, to where, and how often it counts.
    let mut open: Vec<Option<(f64, f64, i64)>> = vec![None; all.len()];
    let mut out = Shape::new();
    let mut lay = |e: &Edge, (from, to, times): (f64, f64, i64), budget: &mut Budget| {
        // On heights that coverage is added up in exactly: pieces end anywhere, and what
        // rounding leaves of many would be seen beside the shape.
        let on = |y: f64| (e.at(y), (y * 256.0).round() / 256.0);
        let (a, b) = (on(from), on(to));
        budget.take(times.unsigned_abs() as usize)?;
        for _ in 0..times.unsigned_abs() {
            if times > 0 { out.seg(a, b) } else { out.seg(b, a) }
        }
        Some(())
    };
    let mut across: Vec<(f64, usize)> = Vec::new();
    for band in heights.windows(2) {
        let (top, bottom) = (band[0], band[1]);
        let y = top + (bottom - top) / 2.0;
        while waiting < all.len() && all[waiting].y0 <= top {
            now.push(waiting);
            waiting += 1;
        }
        now.retain(|i| all[*i].y1 > top);
        budget.take(1 + now.len() * (4 + clip.rules.len() / 4))?;
        across.clear();
        across.extend(now.iter().map(|i| (all[*i].at(y), *i)));
        across.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        windings.fill(0);
        let mut was = 0;
        for (_, i) in &across {
            let e = &all[*i];
            windings[e.of as usize] += e.way as i64;
            let product = if windings[0] != 0 && clip.holds(&windings) { windings[0] } else { 0 };
            let step = product - was;
            was = product;
            match &mut open[*i] {
                Some((_, to, times)) if *to == top && *times == step => *to = bottom,
                piece => {
                    if let Some(done) = piece.take().filter(|p| p.2 != 0) {
                        lay(e, done, budget)?;
                    }
                    *piece = Some((top, bottom, step));
                }
            }
        }
    }
    for (e, piece) in all.iter().zip(open) {
        if let Some(done) = piece.filter(|p| p.2 != 0) {
            lay(e, done, budget)?;
        }
    }
    Some(Left::Part(out))
}

/// The edges of a shape with the level ones it leaves out, so that it can be
/// turned: at every height, from where more end than begin to where more begin.
pub fn closed(s: &Shape) -> Vec<[f64; 4]> {
    let mut ends: Vec<(f64, f64, i64)> = s.segs.iter().flat_map(|&[x0, y0, x1, y1]| [(y0, x0, -1), (y1, x1, 1)]).collect();
    ends.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut out = s.segs.clone();
    let mut owed = 0;
    for pair in ends.windows(2) {
        let ((y, from, n), (next, to, _)) = (pair[0], pair[1]);
        owed += n;
        if y != next {
            owed = 0;
        } else if from != to {
            for _ in 0..owed.unsigned_abs() {
                out.push(if owed > 0 { [from, y, to, y] } else { [to, y, from, y] });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::{parse_path, shape, IDENTITY};
    use super::*;

    /// As it was before there were budgets.
    fn cut(shape: Shape, clip: &[(Shape, bool)]) -> Shape {
        let clip = Clip::new(clip.iter().map(|(s, r)| (Shape { segs: s.segs.clone(), bounds: s.bounds }, *r)));
        match super::cut(&shape, &clip, &mut Budget(MOST)).unwrap() {
            Left::Whole => shape,
            Left::Part(part) => part,
        }
    }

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
        let is = |clip: &[(Shape, bool)], want: f64, what: &str| {
            let got = area(&cut(of("M0 0H10V10H0Z"), clip));
            assert!((got.0 * whole.signum() - want).abs() < 1.0e-6, "{what}: {got:?}");
            got.1
        };
        assert_eq!(is(&[(of("M4 -5H20V5H4Z"), false)], 30.0, "a corner"), [4.0, 0.0, 10.0, 5.0]);
        // The other way round, and turned.
        assert_eq!(is(&[(of("M4 -5V5H20V-5Z"), false)], 30.0, "backwards"), [4.0, 0.0, 10.0, 5.0]);
        is(&[(of("M5 0L10 5L5 10L0 5Z"), false)], 50.0, "a diamond");
        // One with a hole, by either rule, and one that crosses itself.
        is(&[(of("M1 1H9V9H1ZM3 3V7H7V3Z"), false)], 48.0, "a ring");
        is(&[(of("M1 1H9V9H1ZM3 3H7V7H3Z"), true)], 48.0, "a ring by parity");
        is(&[(of("M1 1H9V9H1ZM3 3H7V7H3Z"), false)], 64.0, "no ring");
        is(&[(of("M0 0L10 10H0L10 0Z"), false)], 50.0, "an hourglass");
        // Two of them, over each other and with a side in common.
        is(&[(of("M0 0H6V6H0Z"), false), (of("M4 4H10V10H4Z"), false)], 68.0, "two");
        is(&[(of("M0 0H5V10H0Z"), false), (of("M5 0V10H10V0Z"), false)], 100.0, "side by side");
        is(&[(of("M0 0H10V10H0Z"), false)], 100.0, "itself");
        assert!(cut(square, &[(of("M20 0H30V10H20Z"), false)]).is_empty());
        assert!(cut(of("M0 0H10V10H0Z"), &[]).is_empty(), "nothing is inside nothing");
        // What is held whole is left as it is.
        let circle = "M0 5A5 5 0 1 1 10 5A5 5 0 1 1 0 5Z";
        assert_eq!(cut(of(circle), &[(of("M0 0H10V10H0Z"), false)]).segs, of(circle).segs);
        // A slope that begins left of the shape and ends in it.
        is(&[(of("M-5 0L5 10H-5Z"), false)], 12.5, "across its left side");
        // Parity of the shape goes on in the cut one.
        let ring = cut(of("M0 0H10V10H0ZM2 2H8V8H2Z"), &[(of("M0 0H5V10H0Z"), false)]);
        let mut row: Vec<(f64, f64)> = ring.segs.iter().filter(|s| s[1].min(s[3]) < 5.0 && s[1].max(s[3]) > 5.0).map(|s| (s[0], (s[3] - s[1]).signum())).collect();
        row.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(row.iter().map(|r| r.0).collect::<Vec<_>>(), [0.0, 2.0, 5.0, 5.0]);
        // As wide as the shape, only its level side cuts.
        assert_eq!(area(&cut(of("M0 0H10V10H0Z"), &[(of("M0 0H20V4H0Z"), false)])).1, [0.0, 0.0, 10.0, 4.0]);
        assert_eq!(area(&cut(of("M0 0H10V10H0Z"), &[(of("M-5 6H10V20H-5Z"), false)])).1, [0.0, 6.0, 10.0, 10.0]);
    }

    /// A star that crosses itself everywhere has more bands than anyone waits for, and says so soon.
    #[test]
    fn what_takes_too_long_is_given_up() {
        let star = |n: usize| of(&(0..n).map(|i| { let a = (i * (n / 2)) as f64 / n as f64 * std::f64::consts::TAU; format!("{}{} {}", if i == 0 { "M" } else { "L" }, 500.0 + 500.0 * a.cos(), 500.0 + 500.0 * a.sin()) }).collect::<String>());
        let square = of("M0 0H1000V1000H0Z");
        for n in [1201, 20_001] {
            let began = std::time::Instant::now();
            assert!(super::cut(&square, &Clip::new([(star(n), false)].into_iter()), &mut Budget(MOST)).is_none());
            assert!(began.elapsed().as_secs() < 10, "{n}: {:?}", began.elapsed());
        }
        assert!(super::cut(&square, &Clip::new([(star(101), false)].into_iter()), &mut Budget(MOST)).is_some());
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
        for n in 0..1000 {
            // Every other one of level and upright sides only, which lie beside each other as often as not.
            let mut path = |square: bool| {
                (0..6).map(|i| {
                    let (x, y, w, h) = (next(), next(), next(), next());
                    match (square, i) {
                        (true, 0 | 1) => format!("M{x} {y}h{w}v{h}h-{w}Z"),
                        (true, _) => String::new(),
                        _ => format!("{}{x} {y}", if i % 3 == 0 { "M" } else { "L" }),
                    }
                }).collect::<Vec<_>>().concat()
            };
            let (shape_path, clips) = (path(n % 2 == 0), [path(n % 2 == 0), path(n % 2 == 0)]);
            let (shape, clip) = (of(&shape_path), [(of(&clips[0]), false), (of(&clips[1]), true)]);
            let out = cut(shape, &clip);
            for y in (0..240).map(|i| i as f64 / 20.0 + 0.013) {
                let around: i64 = edges(&out, 0).filter(|e| e.y0 <= y && y < e.y1).map(|e| e.way as i64).sum();
                assert_eq!(around, 0, "at {y}");
            }
            // Everywhere it winds round as often as the shape does, where the clip is.
            let (before, held) = (of(&shape_path), [(of(&clips[0]), false), (of(&clips[1]), true)]);
            let winds = |s: &Shape, x: f64, y: f64| edges(s, 0).filter(|e| e.y0 <= y && y < e.y1 && e.at(y) < x).map(|e| e.way as i64).sum::<i64>();
            for (x, y) in (0..400).map(|i| ((i % 20) as f64 * 0.6 + 0.137, (i / 20) as f64 * 0.6 + 0.071)) {
                let inside = held.iter().any(|(s, even_odd)| if *even_odd { winds(s, x, y) % 2 != 0 } else { winds(s, x, y) != 0 });
                // Heights are put on steps of 1/256, so right beside an edge it can be either.
                let beside = [&before, &held[0].0, &held[1].0].iter().any(|s| edges(s, 0).any(|e| e.y0 - 0.01 <= y && y <= e.y1 + 0.01 && [-0.01, 0.0, 0.01].iter().any(|d| (e.at(y + d) - x).abs() < 0.02)));
                assert!(beside || winds(&out, x, y) == if inside { winds(&before, x, y) } else { 0 }, "{shape_path} by {clips:?} at {x}, {y}");
            }
            // With its level edges it is closed however it is turned.
            let mut turned = Shape::new();
            closed(&out).iter().for_each(|s| turned.seg((s[1], s[0]), (s[3], s[2])));
            for y in (0..240).map(|i| i as f64 / 20.0 + 0.0131) {
                let around: i64 = edges(&turned, 0).filter(|e| e.y0 <= y && y < e.y1).map(|e| e.way as i64).sum();
                assert_eq!(around, 0, "turned, at {y}");
            }
            assert!((area(&turned).0 + area(&out).0).abs() < 1.0e-6);
        }
    }
}
