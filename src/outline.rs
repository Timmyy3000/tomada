//! The outline round a letter: everything within a distance of it.
//!
//! Widening the letter's edge as [`stroke`](crate::stroke) does makes loops wherever the edge bends more
//! tightly than the outline is wide, such as inside a small `e`, and those would show as holes. So the
//! region is worked out instead: at a height, a letter's outline is a few stretches from left to right,
//! each the union of what the discs round its points, the bars along its edges and its own ink cover
//! there. Heights are looked at where a stretch can begin or end and as closely between as the sides
//! bend, and straight edges join them. What comes out is wound once everywhere, whatever the letter and the
//! width: a renderer can fill it exactly, and nothing in it covers twice.

use crate::contract::{Rect, Result};
use crate::letters::Letters;
use crate::stroke;
use crate::text::{Cmd, Shape};

/// Largest distance between two heights that are looked at, in pixels.
const STEP: f64 = 1.0;
/// Between heights closer than this nothing more is looked at.
const CLOSE: f64 = 1.0 / 64.0;
/// How far a straight edge may pass from the points it stands for, in pixels.
const OFF: f64 = 0.01;

/// A stretch of one height, from left to right.
type Stretch = (f64, f64);

/// Something convex that covers part of the region.
enum Part {
    /// Everything within the reach of a point.
    Disc(f64, f64),
    /// Everything within the reach of an edge, straight out from it.
    Bar([(f64, f64); 4]),
}

impl Part {
    fn heights(&self, reach: f64) -> (f64, f64) {
        match self {
            Part::Disc(_, y) => (y - reach, y + reach),
            Part::Bar(p) => p.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p.1), hi.max(p.1))),
        }
    }

    fn at(&self, y: f64, reach: f64) -> Option<Stretch> {
        match self {
            Part::Disc(cx, cy) => {
                let left = reach * reach - (y - cy) * (y - cy);
                (left > 0.0).then(|| (cx - left.sqrt(), cx + left.sqrt()))
            }
            Part::Bar(p) => {
                let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
                for i in 0..4 {
                    let (a, b) = (p[i], p[(i + 1) % 4]);
                    if (a.1 <= y) != (b.1 <= y) {
                        let x = a.0 + (b.0 - a.0) * ((y - a.1) / (b.1 - a.1));
                        (lo, hi) = (lo.min(x), hi.max(x));
                    }
                }
                (lo < hi).then_some((lo, hi))
            }
        }
    }
}

/// A side of a stretch followed from height to height, and the slopes that keep one straight edge
/// near every point passed since `from`.
struct Side {
    from: (f64, f64),
    to: (f64, f64),
    slopes: (f64, f64),
}

impl Side {
    fn new(x: f64, y: f64) -> Side {
        Side { from: (x, y), to: (x, y), slopes: (f64::NEG_INFINITY, f64::INFINITY) }
    }

    /// Go on to a point below. Returns the edge that ends where this turns.
    fn on(&mut self, x: f64, y: f64) -> Option<((f64, f64), (f64, f64))> {
        let slope = |s: &Side, x: f64| (x - s.from.0) / (y - s.from.1);
        let mut done = None;
        if !(self.slopes.0..=self.slopes.1).contains(&slope(self, x)) {
            done = Some((self.from, self.to));
            *self = Side::new(self.to.0, self.to.1);
        }
        self.slopes = (self.slopes.0.max(slope(self, x - OFF)), self.slopes.1.min(slope(self, x + OFF)));
        self.to = (x, y);
        done
    }
}

struct Sweep {
    reach: f64,
    /// By where they begin, the topmost first.
    parts: Vec<(f64, f64, Part)>,
    /// The parts that reach the heights being looked at, and the next one to begin.
    active: Vec<usize>,
    next: usize,
    /// The letter's own edges.
    edges: Vec<[(f64, f64); 2]>,
    /// The sides being followed: left and right of each stretch.
    sides: Vec<Side>,
    shape: Shape,
    /// How many edges and parts were gone through, those that were sorted eight times.
    looked: std::cell::Cell<u64>,
}

impl Sweep {
    /// What is covered at one height: left and right of each stretch.
    fn at(&self, y: f64) -> Vec<f64> {
        let mut found: Vec<Stretch> = self.active.iter().filter_map(|i| self.parts[*i].2.at(y, self.reach)).collect();
        // The letter's own ink, by the non-zero rule.
        let mut crossed: Vec<(f64, i32)> = Vec::new();
        for [a, b] in &self.edges {
            if (a.1 <= y) != (b.1 <= y) {
                crossed.push((a.0 + (b.0 - a.0) * ((y - a.1) / (b.1 - a.1)), if a.1 <= y { 1 } else { -1 }));
            }
        }
        crossed.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut winding = 0;
        for pair in crossed.windows(2) {
            winding += pair[0].1;
            if winding != 0 {
                found.push((pair[0].0, pair[1].0));
            }
        }
        // What is there at this height is sorted too, which takes far longer than to look at it.
        let there = found.len() + crossed.len();
        self.looked.set(self.looked.get() + (1 + self.active.len() + self.edges.len() + 8 * there) as u64);
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out: Vec<f64> = Vec::new();
        for (lo, hi) in found {
            match out.last_mut() {
                Some(last) if lo <= *last + 1e-9 => *last = last.max(hi),
                _ => out.extend([lo, hi]),
            }
        }
        out
    }

    /// A left side runs down and a right side up, so what lies between them is wound once.
    fn edge(&mut self, side: usize, (a, b): ((f64, f64), (f64, f64))) {
        if side.is_multiple_of(2) {
            self.shape.seg(a, b);
        } else {
            self.shape.seg(b, a);
        }
    }

    fn end_sides(&mut self) {
        for (i, side) in std::mem::take(&mut self.sides).into_iter().enumerate() {
            self.edge(i, (side.from, side.to));
        }
    }

    /// The region between two heights, given what is covered just below the first and just above the
    /// second: left and right of each stretch.
    fn between(&mut self, (y0, upper): (f64, &[f64]), (y1, lower): (f64, &[f64])) {
        let y = (y0 + y1) / 2.0;
        let middle = self.at(y);
        let straight = upper.len() == lower.len() && middle.len() == upper.len() && (0..middle.len()).all(|i| ((upper[i] + lower[i]) / 2.0 - middle[i]).abs() < OFF);
        if !straight && y1 - y0 > CLOSE {
            self.between((y0, upper), (y, &middle));
            self.between((y, &middle), (y1, lower));
            return;
        }
        if upper.len() != lower.len() {
            // Two stretches meet or part right here.
            self.end_sides();
            for side in middle.chunks(2) {
                self.shape.seg((side[0], y0), (side[0], y1));
                self.shape.seg((side[1], y1), (side[1], y0));
            }
            return;
        }
        let follows = self.sides.len() == upper.len() && self.sides.iter().zip(upper).all(|(s, x)| (s.to.0 - x).abs() < OFF);
        if !follows {
            self.end_sides();
            self.sides = upper.iter().map(|x| Side::new(*x, y0)).collect();
        }
        for (i, x) in lower.iter().enumerate() {
            if let Some(done) = self.sides[i].on(*x, y1) {
                self.edge(i, done);
            }
        }
    }
}

/// A letter, given as path commands in pixels, and everything within `reach` pixels of it, with round
/// corners. Fill it with the non-zero rule. A letter with peaks without end is refused: at each height
/// all of its edges are looked at.
pub(crate) fn grown(cmds: &[Cmd], reach: f64, letters: &mut Letters) -> Result<Shape> {
    let loops = stroke::flatten(cmds);
    let mut parts: Vec<Part> = Vec::new();
    let mut edges = Vec::new();
    let mut heights = Vec::new();
    for points in loops.iter().map(|l| &l.points) {
        for (i, a) in points.iter().enumerate() {
            let b = points[(i + 1) % points.len()];
            // A stretch begins above a point that has none higher beside it, and ends below one that has none lower.
            let before = points[(i + points.len() - 1) % points.len()];
            if before.1 >= a.1 && b.1 >= a.1 {
                heights.extend([a.1 - reach, a.1]);
            }
            if before.1 <= a.1 && b.1 <= a.1 {
                heights.extend([a.1, a.1 + reach]);
            }
            parts.push(Part::Disc(a.0, a.1));
            edges.push([*a, b]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let long = (dx * dx + dy * dy).sqrt();
            if long > 0.0 {
                let (nx, ny) = (-dy / long * reach, dx / long * reach);
                parts.push(Part::Bar([(a.0 + nx, a.1 + ny), (b.0 + nx, b.1 + ny), (b.0 - nx, b.1 - ny), (a.0 - nx, a.1 - ny)]));
            }
        }
    }
    let mut parts: Vec<(f64, f64, Part)> = parts.into_iter().map(|p| (p.heights(reach).0, p.heights(reach).1, p)).collect();
    parts.sort_by(|a, b| a.0.total_cmp(&b.0));
    heights.sort_by(f64::total_cmp);
    let mut sweep = Sweep { reach, parts, active: Vec::new(), next: 0, edges, sides: Vec::new(), shape: Shape::new(), looked: Default::default() };
    heights.dedup();
    for pair in heights.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let steps = ((to - from) / STEP).ceil().max(1.0) as usize;
        let place = |k: usize| if k == steps { to } else { from + (to - from) * k as f64 / steps as f64 };
        // Just inside, for something may begin or end at the height itself.
        let inside = (to - from) / steps as f64 * 1e-4;
        let mut above: Option<Vec<f64>> = None;
        for k in 0..steps {
            let (y0, y1) = (place(k), place(k + 1));
            while sweep.next < sweep.parts.len() && sweep.parts[sweep.next].0 < y1 {
                sweep.active.push(sweep.next);
                sweep.next += 1;
            }
            let parts = &sweep.parts;
            sweep.active.retain(|i| parts[*i].1 > y0);
            let upper = above.take().unwrap_or_else(|| sweep.at(y0 + inside));
            let lower = sweep.at(if k + 1 == steps { y1 - inside } else { y1 });
            sweep.between((y0, &upper), (y1, &lower));
            above = Some(lower);
            letters.swept(sweep.looked.take())?;
        }
    }
    sweep.end_sides();
    letters.split(sweep.shape.segs.len())?;
    Ok(sweep.shape)
}

/// A shape somewhere else.
pub fn moved(shape: &Shape, dx: f64, dy: f64) -> Shape {
    let b = shape.bounds;
    Shape {
        segs: shape.segs.iter().map(|s| [s[0] + dx, s[1] + dy, s[2] + dx, s[3] + dy]).collect(),
        bounds: Rect { x0: b.x0 + dx, y0: b.y0 + dy, x1: b.x1 + dx, y1: b.y1 + dy },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A closed loop of straight edges.
    fn of(loops: &[&[(f64, f64)]]) -> Vec<Cmd> {
        let mut out = Vec::new();
        for l in loops {
            out.push(Cmd::Move(l[0].0, l[0].1));
            out.extend(l[1..].iter().map(|p| Cmd::Line(p.0, p.1)));
            out.push(Cmd::Close);
        }
        out
    }

    fn ring(x: f64, y: f64, r: f64, way: f64) -> Vec<(f64, f64)> {
        (0..96).map(|i| (i as f64 * way * std::f64::consts::TAU / 96.0).sin_cos()).map(|(s, c)| (x + r * c, y + r * s)).collect()
    }

    /// How often the shape winds round a point.
    fn winding(shape: &Shape, x: f64, y: f64) -> i32 {
        shape.segs.iter().filter(|s| (s[1] <= y) != (s[3] <= y)).filter(|s| s[0] + (s[2] - s[0]) * (y - s[1]) / (s[3] - s[1]) < x).map(|s| if s[3] > s[1] { 1 } else { -1 }).sum()
    }

    /// How far a point is from the letter's edge.
    fn away(cmds: &[Cmd], x: f64, y: f64) -> f64 {
        let mut least = f64::INFINITY;
        for l in stroke::flatten(cmds) {
            for (i, a) in l.points.iter().enumerate() {
                let b = l.points[(i + 1) % l.points.len()];
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                least = least.min((x - a.0 - t * dx).hypot(y - a.1 - t * dy));
            }
        }
        least
    }

    /// Everywhere, the outline is what lies within its reach of the letter, and it is there once.
    fn holds(name: &str, cmds: &[Cmd], reach: f64) {
        let made = grown(cmds, reach, &mut Letters::new()).unwrap();
        let mut ink = Shape::new();
        ink.add_outline(cmds, crate::text::Xf { sx: 1.0, sy: 1.0, tx: 0.0, ty: 0.0 });
        let b = made.bounds;
        let (w, h) = (b.x1 - b.x0, b.y1 - b.y0);
        for i in 0..90 {
            for j in 0..90 {
                let (x, y) = (b.x0 - 3.0 + (w + 6.0) * i as f64 / 89.0, b.y0 - 3.0 + (h + 6.0) * j as f64 / 89.0 + 0.001);
                let edge = away(cmds, x, y);
                if (edge - reach).abs() < 0.1 {
                    continue;
                }
                let inside = edge < reach || winding(&ink, x, y) != 0;
                assert_eq!(winding(&made, x, y).abs(), inside as i32, "{name}, {reach} wide, at {x:.2}, {y:.2}: {edge:.2} from the letter");
            }
        }
    }

    #[test]
    fn it_is_all_within_reach_of_the_letter_and_nothing_twice() {
        // A ring whose hole is narrower than most of the widths: between half of one and all of it, an edge that is
        // merely widened leaves a hole.
        let o = of(&[&ring(50.0, 50.0, 30.0, 1.0), &ring(50.0, 50.0, 12.0, -1.0)]);
        // Two loops over each other, as in fonts that vary in weight, and a sharp zigzag.
        let plus = of(&[&[(10.0, 40.0), (90.0, 40.0), (90.0, 60.0), (10.0, 60.0)], &[(40.0, 10.0), (60.0, 10.0), (60.0, 90.0), (40.0, 90.0)]]);
        let zigzag = of(&[&[(0.0, 0.0), (40.0, 60.0), (45.0, 2.0), (50.0, 60.0), (90.0, 0.0), (52.0, 90.0), (43.0, 90.0)]]);
        // A face: a disc, two eyes cut from it and a mouth, and a dot beside it far off.
        let face = of(&[&ring(60.0, 60.0, 50.0, 1.0), &ring(42.0, 45.0, 6.0, -1.0), &ring(78.0, 45.0, 6.0, -1.0), &[(40.0, 75.0), (60.0, 88.0), (80.0, 75.0), (60.0, 80.0)], &ring(160.0, 20.0, 4.0, 1.0)]);
        for (name, cmds) in [("ring", o), ("plus", plus), ("zigzag", zigzag), ("face", face)] {
            for reach in [0.4, 3.0, 8.0, 11.0, 14.0, 23.0, 60.0, 200.0] {
                holds(name, &cmds, reach);
            }
        }
    }

    #[test]
    fn a_square_gets_straight_sides_and_round_corners() {
        let made = grown(&of(&[&[(10.0, 10.0), (30.0, 10.0), (30.0, 30.0), (10.0, 30.0)]]), 6.0, &mut Letters::new()).unwrap();
        let area: f64 = made.segs.iter().map(|s| (s[3] - s[1]) * (s[0] + s[2]) / 2.0).sum::<f64>().abs();
        let expected = 400.0 + 4.0 * 20.0 * 6.0 + std::f64::consts::PI * 36.0;
        assert!((area - expected).abs() < 0.6, "{area}, not {expected}");
        let b = made.bounds;
        assert!([b.x0 - 4.0, b.y0 - 4.0, b.x1 - 36.0, b.y1 - 36.0].iter().all(|d| d.abs() < 1e-6), "{b:?}");
        assert!(made.segs.len() < 130, "{} edges", made.segs.len());
    }

    /// Letters as the bundled font has them, among them the ones that narrow to a point inside.
    #[test]
    fn the_letters_of_a_font_hold_too() {
        let font = crate::captions::bundled(700)[0];
        let line = crate::shape::layout(&[font], &crate::captions::text_at("eg@A&8ß", 60.0, 200.0, 100.0)).unwrap();
        for g in &line.glyphs {
            let cmds = crate::svg::moved(&g.outline, [g.scale, 0.0, 0.0, -g.scale, 0.0, 0.0]);
            for reach in [1.0, 4.0, 6.5, 12.0, 40.0] {
                holds(&g.name, &cmds, reach);
            }
        }
    }
}
