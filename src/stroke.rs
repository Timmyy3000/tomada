//! Strokes: a path's centre line, cut to a length and widened into an outline
//! the renderer fills like any other shape.
//!
//! Caps, joins and dashes are those of SVG; round ones are made of short
//! straight pieces, as curves are. A stroke's outline is
//! one closed contour per open piece of line (left side out, right side
//! back), or two per closed loop, so the area filled is the stroke itself and
//! not a sum of overlapping parts.
//!
//! Lengths use `sqrt` of a sum of squares, which IEEE 754 defines exactly, so
//! a trim cuts the line at the same point on every machine.

use crate::svg::{point, Affine};
use crate::text::{Cmd, Shape, FLATTEN_TOL};

/// A run of straight segments in canvas pixels. `closed` joins the last
/// point back to the first.
#[derive(Clone, Debug, PartialEq)]
pub struct Polyline {
    pub points: Vec<(f64, f64)>,
    pub closed: bool,
    /// The way a line of a single point faces: no length, and all it can show is its caps.
    pub dot: Option<(f64, f64)>,
}

/// What a line has at its ends.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Cap {
    #[default]
    Butt,
    Round,
    Square,
}

/// What is outside a corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Join {
    /// A point, while it is at most so many half widths long; else a bevel.
    Miter(f64),
    Round,
    Bevel,
}

/// How a line is widened, in canvas pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Pen {
    pub width: f64,
    pub cap: Cap,
    pub join: Join,
    /// On and off in turn, an even number of them. Empty: one line.
    pub dashes: Vec<f64>,
    /// How far into the dashes every subpath begins, from 0 to all of them.
    pub offset: f64,
}

impl Pen {
    /// `by` times as large.
    pub fn sized(&self, by: f64) -> Pen {
        Pen { width: self.width * by, dashes: self.dashes.iter().map(|d| d * by).collect(), offset: self.offset * by, ..self.clone() }
    }
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    (dx * dx + dy * dy).sqrt()
}

/// Path commands, already in canvas pixels, as polylines: one per subpath.
/// Curves are split by the same rule the fill flattener uses. Points that
/// repeat the one before are dropped, so every segment has a length; a
/// subpath that goes nowhere is a [`dot`](Polyline::dot), one that is only a
/// point to start from is nothing.
/// Past [`MAX_SEGMENTS`](crate::svg::MAX_SEGMENTS) a curve is one segment.
pub fn flatten(cmds: &[Cmd]) -> Vec<Polyline> {
    let made = std::cell::Cell::new(0);
    let steps = |deviation: f64| {
        let n = ((deviation / (8.0 * FLATTEN_TOL)).sqrt().ceil() as usize).clamp(1, 8192);
        let n = if made.get() + n > crate::svg::MAX_SEGMENTS { 1 } else { n };
        made.set(made.get() + n);
        n
    };
    let mut out: Vec<Polyline> = Vec::new();
    let mut cur = (0.0, 0.0);
    let mut start = (0.0, 0.0);
    let mut open: Option<Polyline> = None;
    fn push(line: &mut Option<Polyline>, p: (f64, f64)) {
        if let Some(line) = line {
            if line.points.last() != Some(&p) {
                line.points.push(p);
            } else if line.points.len() == 1 {
                line.dot = Some((1.0, 0.0));
            }
        }
    }
    let finish = |line: &mut Option<Polyline>, out: &mut Vec<Polyline>, closed: bool| {
        if let Some(mut line) = line.take() {
            if closed && line.points.len() > 1 && line.points.first() == line.points.last() {
                line.points.pop();
            }
            if line.points.len() >= 2 {
                (line.closed, line.dot) = (closed, None);
                out.push(line);
            } else if closed || line.dot.is_some() {
                line.dot = Some((1.0, 0.0));
                out.push(line);
            }
        }
    };
    for c in cmds {
        match *c {
            Cmd::Move(x, y) => {
                finish(&mut open, &mut out, false);
                cur = (x, y);
                start = cur;
                open = Some(Polyline { points: vec![cur], closed: false, dot: None });
            }
            Cmd::Line(x, y) => {
                if open.is_none() {
                    open = Some(Polyline { points: vec![cur], closed: false, dot: None });
                }
                cur = (x, y);
                push(&mut open, cur);
            }
            Cmd::Quad(x1, y1, x, y) => {
                if open.is_none() {
                    open = Some(Polyline { points: vec![cur], closed: false, dot: None });
                }
                let (p0, c1, p) = (cur, (x1, y1), (x, y));
                let m = (p0.0 - 2.0 * c1.0 + p.0).hypot(p0.1 - 2.0 * c1.1 + p.1);
                let n = steps(2.0 * m);
                for i in 1..=n {
                    let q = if i == n {
                        p
                    } else {
                        let t = i as f64 / n as f64;
                        let u = 1.0 - t;
                        (u * u * p0.0 + 2.0 * u * t * c1.0 + t * t * p.0, u * u * p0.1 + 2.0 * u * t * c1.1 + t * t * p.1)
                    };
                    push(&mut open, q);
                }
                cur = p;
            }
            Cmd::Cubic(x1, y1, x2, y2, x, y) => {
                if open.is_none() {
                    open = Some(Polyline { points: vec![cur], closed: false, dot: None });
                }
                let (p0, c1, c2, p) = (cur, (x1, y1), (x2, y2), (x, y));
                let m1 = (p0.0 - 2.0 * c1.0 + c2.0).hypot(p0.1 - 2.0 * c1.1 + c2.1);
                let m2 = (c1.0 - 2.0 * c2.0 + p.0).hypot(c1.1 - 2.0 * c2.1 + p.1);
                let n = steps(6.0 * m1.max(m2));
                for i in 1..=n {
                    let q = if i == n {
                        p
                    } else {
                        let t = i as f64 / n as f64;
                        let u = 1.0 - t;
                        let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                        (a * p0.0 + b * c1.0 + c * c2.0 + d * p.0, a * p0.1 + b * c1.1 + c * c2.1 + d * p.1)
                    };
                    push(&mut open, q);
                }
                cur = p;
            }
            Cmd::Close => {
                finish(&mut open, &mut out, true);
                cur = start;
            }
        }
    }
    finish(&mut open, &mut out, false);
    out
}

/// Length of the centre line in pixels, every subpath in order.
pub fn length(lines: &[Polyline]) -> f64 {
    let mut total = 0.0;
    for line in lines {
        for pair in line.points.windows(2) {
            total += distance(pair[0], pair[1]);
        }
        if line.closed {
            total += distance(*line.points.last().unwrap(), line.points[0]);
        }
    }
    total
}

/// The first `drawn` pixels of the centre line. A loop that is cut is open.
/// Nothing is returned for a length of zero or less.
pub fn trim(lines: &[Polyline], drawn: f64) -> Vec<Polyline> {
    let mut out = Vec::new();
    let mut left = drawn;
    for line in lines {
        if !(left > 0.0) {
            break;
        }
        if line.dot.is_some() {
            out.push(line.clone());
            continue;
        }
        let mut points = line.points.clone();
        if line.closed {
            points.push(line.points[0]);
        }
        let mut kept = vec![points[0]];
        let mut whole = true;
        for pair in points.windows(2) {
            let d = distance(pair[0], pair[1]);
            if d <= left {
                kept.push(pair[1]);
                left -= d;
            } else {
                let f = left / d;
                let cut = (pair[0].0 + (pair[1].0 - pair[0].0) * f, pair[0].1 + (pair[1].1 - pair[0].1) * f);
                if cut != pair[0] {
                    kept.push(cut);
                }
                left = 0.0;
                whole = false;
                break;
            }
        }
        if whole && line.closed {
            out.push(line.clone());
        } else if kept.len() >= 2 {
            out.push(Polyline { points: kept, closed: false, dot: None });
        }
    }
    out
}

/// The most dashes one path is cut into.
pub const MAX_DASHES: f64 = 100_000.0;

/// How many dashes, about, `pen` cuts `lines` into.
pub fn dashes(lines: &[Polyline], pen: &Pen) -> f64 {
    let period: f64 = pen.dashes.iter().sum();
    if pen.dashes.is_empty() { 0.0 } else { length(lines) / period * (pen.dashes.len() / 2) as f64 }
}

/// About how much work the outline of `lines` is, for [`Work`](crate::svg::work::Work): every
/// edge there will be, of dashes, corners and caps, and every step along the dashes.
pub fn work(lines: &[Polyline], pen: &Pen) -> u64 {
    let half = pen.width / 2.0;
    // The edges of a whole circle: made by halving, so up to twice as many as it takes.
    let circle = 8.0 + 2.0 * std::f64::consts::TAU * (half / (2.0 * FLATTEN_TOL)).sqrt();
    let (mut points, mut turned) = (0.0, 0.0);
    for line in lines {
        points += line.points.len() as f64;
        if pen.join == Join::Round {
            let n = line.points.len();
            for i in 0..if line.closed { n } else { n.saturating_sub(2) } {
                let (a, b, c) = (line.points[i], line.points[(i + 1) % n], line.points[(i + 2) % n]);
                let (u, v) = ((b.0 - a.0, b.1 - a.1), (c.0 - b.0, c.1 - b.1));
                turned += (u.0 * v.1 - u.1 * v.0).atan2(u.0 * v.0 + u.1 * v.1).abs() / std::f64::consts::TAU;
            }
        }
    }
    let cut = dashes(lines, pen);
    let cap = match pen.cap {
        Cap::Butt => 4.0,
        Cap::Square => 8.0,
        Cap::Round => 4.0 + circle,
    };
    // Each subpath begins the pattern anew, and walks to where that is.
    let walk = if pen.offset > 0.0 { (lines.len() * pen.dashes.len()) as f64 } else { 0.0 };
    let edges = 6.0 * points + turned * circle + (cut + lines.len() as f64) * cap;
    // Whatever is no number is too much.
    let all = crate::svg::work::EDGE as f64 * edges + 4.0 * cut + walk;
    if all.is_nan() { u64::MAX } else { all as u64 }
}

/// The pieces of `lines` that `pen` draws. Each subpath begins the pattern
/// anew. On a loop that is whole, a dash that goes on past its start is one
/// piece with the one there, not two that meet.
fn dash(lines: Vec<Polyline>, pen: &Pen) -> Vec<Polyline> {
    if pen.dashes.is_empty() {
        return lines;
    }
    let mut out = Vec::new();
    for line in lines {
        if line.dot.is_some() {
            out.push(line);
            continue;
        }
        // Where in the pattern it begins.
        let (mut at, mut left) = (0, pen.offset);
        while at + 1 < pen.dashes.len() && left > 0.0 && left >= pen.dashes[at] {
            left -= pen.dashes[at];
            at += 1;
        }
        let mut left = (pen.dashes[at] - left).max(0.0);
        let on = |at: usize| at % 2 == 0;
        let mut points = line.points;
        if line.closed {
            points.push(points[0]);
        }
        let begun = out.len();
        let starts_on = on(at) && left > 0.0;
        let mut piece = if on(at) { vec![points[0]] } else { Vec::new() };
        let mut faces = (1.0, 0.0);
        let last = points.len() - 2;
        // Whether a dash comes to the very end.
        let mut whole = false;
        let mut done = |piece: Vec<(f64, f64)>, faces: (f64, f64)| {
            let dot = (piece.len() == 1).then_some(faces);
            if !piece.is_empty() {
                out.push(Polyline { points: piece, closed: false, dot });
            }
        };
        for (i, pair) in points.windows(2).enumerate() {
            let (a, b) = (pair[0], pair[1]);
            let long = distance(a, b);
            faces = ((b.0 - a.0) / long, (b.1 - a.1) / long);
            let mut gone = 0.0;
            // A dash that ends where the segment does ends with it.
            while left <= long - gone {
                gone += left;
                let p = if gone >= long { b } else { (a.0 + (b.0 - a.0) * (gone / long), a.1 + (b.1 - a.1) * (gone / long)) };
                if on(at) {
                    if piece.last() != Some(&p) {
                        piece.push(p);
                    }
                    whole = i == last && p == b && piece.len() > 1;
                    done(std::mem::take(&mut piece), faces);
                }
                at = (at + 1) % pen.dashes.len();
                left = pen.dashes[at];
                if on(at) {
                    piece = vec![p];
                }
            }
            left -= long - gone;
            if on(at) && piece.last() != Some(&b) {
                piece.push(b);
            }
        }
        // One that would only begin where the line ends is none.
        if piece.len() > 1 {
            whole = true;
            done(piece, faces);
        }
        if line.closed && whole && starts_on {
            if out.len() - begun > 1 {
                let last = out.pop().expect("two pieces");
                let first = std::mem::replace(&mut out[begun].points, last.points);
                out[begun].points.extend(first.into_iter().skip(1));
                out[begun].dot = None;
            } else {
                // One dash all the way round.
                let whole = &mut out[begun];
                whole.points.pop();
                whole.closed = true;
            }
        }
    }
    out
}

struct Segment {
    /// Unit direction and the unit normal to its left: `(-dy, dx)`.
    d: (f64, f64),
    n: (f64, f64),
    len: f64,
}

/// The points one side of the outline passes through at the corner `v`
/// between segment `a` (arriving) and segment `b` (leaving). `s` is +1 for
/// the left side and -1 for the right; `h` is half the stroke width.
fn corner(out: &mut Vec<(f64, f64)>, v: (f64, f64), a: &Segment, b: &Segment, s: f64, h: f64, join: Join) {
    let from = (v.0 + s * h * a.n.0, v.1 + s * h * a.n.1);
    let to = (v.0 + s * h * b.n.0, v.1 + s * h * b.n.1);
    let cross = a.d.0 * b.d.1 - a.d.1 * b.d.0;
    let dot = a.d.0 * b.d.0 + a.d.1 * b.d.1;
    if cross == 0.0 && dot > 0.0 {
        out.push(from);
        return;
    }
    // How far past the end of `a` the two offset lines meet. Positive on the
    // outside of the turn, negative on the inside.
    let k = 1.0 + dot;
    let along = if k > 1.0e-12 { -s * h * cross / k } else { f64::INFINITY * if s * cross < 0.0 { 1.0 } else { -1.0 } };
    let meet = (v.0 + s * h * (a.n.0 + b.n.0) / k, v.1 + s * h * (a.n.1 + b.n.1) / k);
    // Straight back, both sides are inside; a round corner goes round on one of them.
    if join == Join::Round && (along > 0.0 || (cross == 0.0 && s > 0.0)) {
        out.push(from);
        let (u, w) = ((s * a.n.0, s * a.n.1), (s * b.n.0, s * b.n.1));
        if k > 1.0e-6 { arc(out, v, h, u, w) } else { half_round(out, v, h, u, a.d, w) }
        out.push(to);
    } else if along > 0.0 {
        // Outside: a mitre while it is no longer than the limit allows, else a bevel.
        if matches!(join, Join::Miter(limit) if along.is_finite() && 2.0 / k <= limit * limit) {
            out.push(meet);
        } else {
            out.push(from);
            out.push(to);
        }
    } else if -along <= a.len && -along <= b.len {
        // Inside, and the corner lies on both neighbours: the outline turns there.
        out.push(meet);
    } else {
        // Inside a turn tighter than the stroke is wide. Passing through the
        // corner itself keeps every part of the outline wound the same way.
        out.push(from);
        out.push(v);
        out.push(to);
    }
}

/// The points between `u` and `w` on the circle of radius `h` round `v`, the
/// short way, both unit vectors and themselves left out. Halved until no piece
/// is farther from the circle than curves are from theirs, with `sqrt` alone.
fn arc(out: &mut Vec<(f64, f64)>, v: (f64, f64), h: f64, u: (f64, f64), w: (f64, f64)) {
    let (x, y) = (u.0 + w.0, u.1 + w.1);
    let long = (x * x + y * y).sqrt();
    // Half of `long` is how near the middle of the piece comes to the circle.
    if !(h * (1.0 - long / 2.0) > FLATTEN_TOL) || long == 0.0 {
        return;
    }
    let mid = (x / long, y / long);
    arc(out, v, h, u, mid);
    out.push((v.0 + h * mid.0, v.1 + h * mid.1));
    arc(out, v, h, mid, w);
}

/// From `u` through `d` to `w`, which is as good as opposite.
fn half_round(out: &mut Vec<(f64, f64)>, v: (f64, f64), h: f64, u: (f64, f64), d: (f64, f64), w: (f64, f64)) {
    arc(out, v, h, u, d);
    out.push((v.0 + h * d.0, v.1 + h * d.1));
    arc(out, v, h, d, w);
}

/// What the cap at `p`, where a line that goes towards `d` ends, adds between
/// its left side and its right one.
fn end(out: &mut Vec<(f64, f64)>, p: (f64, f64), d: (f64, f64), h: f64, cap: Cap) {
    let n = (-d.1, d.0);
    match cap {
        Cap::Butt => {}
        Cap::Round => half_round(out, p, h, n, d, (-n.0, -n.1)),
        Cap::Square => out.extend([1.0, -1.0].map(|s| (p.0 + h * (d.0 + s * n.0), p.1 + h * (d.1 + s * n.1)))),
    }
}

fn ring(shape: &mut Shape, points: &[(f64, f64)], through: impl Fn((f64, f64)) -> (f64, f64)) {
    for i in 0..points.len() {
        shape.seg(through(points[i]), through(points[(i + 1) % points.len()]));
    }
}

/// The outline of the stroke of `lines`. Fill it with the non-zero rule.
pub fn outline(lines: Vec<Polyline>, pen: &Pen) -> Shape {
    outlined(&dash(lines, pen), pen, |p| p)
}

/// [`outline`] with every point of it carried through `m`.
pub fn outline_through(lines: Vec<Polyline>, pen: &Pen, m: Affine) -> Shape {
    outlined(&dash(lines, pen), pen, |(x, y)| point(m, x, y))
}

fn outlined(lines: &[Polyline], pen: &Pen, through: impl Fn((f64, f64)) -> (f64, f64) + Copy) -> Shape {
    let h = pen.width / 2.0;
    let mut shape = Shape::new();
    if !(h > 0.0) {
        return shape;
    }
    for line in lines {
        let p = &line.points;
        if let Some(d) = line.dot {
            let mut all = Vec::new();
            if pen.cap != Cap::Butt {
                let n = (-d.1, d.0);
                for (d, s) in [(d, 1.0), ((-d.0, -d.1), -1.0)] {
                    if pen.cap == Cap::Round {
                        all.push((p[0].0 + s * h * n.0, p[0].1 + s * h * n.1));
                    }
                    end(&mut all, p[0], d, h, pen.cap);
                }
            }
            ring(&mut shape, &all, through);
            continue;
        }
        let count = if line.closed { p.len() } else { p.len() - 1 };
        let segments: Vec<Segment> = (0..count)
            .map(|i| {
                let (a, b) = (p[i], p[(i + 1) % p.len()]);
                let len = distance(a, b);
                let d = ((b.0 - a.0) / len, (b.1 - a.1) / len);
                Segment { d, n: (-d.1, d.0), len }
            })
            .collect();
        if segments.is_empty() {
            continue;
        }
        let side = |s: f64| -> Vec<(f64, f64)> {
            let mut out = Vec::with_capacity(p.len() + 2);
            if line.closed {
                for i in 0..count {
                    corner(&mut out, p[i], &segments[(i + count - 1) % count], &segments[i], s, h, pen.join);
                }
            } else {
                let (first, last) = (&segments[0], &segments[count - 1]);
                out.push((p[0].0 + s * h * first.n.0, p[0].1 + s * h * first.n.1));
                for i in 1..count {
                    corner(&mut out, p[i], &segments[i - 1], &segments[i], s, h, pen.join);
                }
                out.push((p[count].0 + s * h * last.n.0, p[count].1 + s * h * last.n.1));
            }
            out
        };
        let (left, mut right) = (side(1.0), side(-1.0));
        right.reverse();
        if line.closed {
            ring(&mut shape, &left, through);
            ring(&mut shape, &right, through);
        } else {
            let mut all = left;
            end(&mut all, p[count], segments[count - 1].d, h, pen.cap);
            all.extend(right);
            let first = segments[0].d;
            end(&mut all, p[0], (-first.0, -first.1), h, pen.cap);
            ring(&mut shape, &all, through);
        }
    }
    shape
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::Rect;

    fn line(points: &[(f64, f64)], closed: bool) -> Polyline {
        Polyline { points: points.to_vec(), closed, dot: None }
    }

    fn pen(width: f64, miter_limit: f64) -> Pen {
        Pen { width, cap: Cap::Butt, join: Join::Miter(miter_limit), dashes: Vec::new(), offset: 0.0 }
    }

    /// Signed area of everything the outline encloses, by the shoelace sum over its segments.
    fn area(shape: &Shape) -> f64 {
        // Horizontal segments are dropped by `Shape`; they add nothing to this sum either.
        shape.segs.iter().map(|s| (s[0] + s[2]) * (s[3] - s[1]) / 2.0).sum::<f64>().abs()
    }

    #[test]
    fn curves_flatten_to_the_same_points_as_fills() {
        let cmds = [Cmd::Move(0.0, 0.0), Cmd::Quad(50.0, 80.0, 100.0, 0.0), Cmd::Cubic(120.0, 0.0, 140.0, 30.0, 150.0, 60.0), Cmd::Line(150.0, 60.0)];
        let lines = flatten(&cmds);
        assert_eq!(lines.len(), 1);
        assert!(!lines[0].closed);
        assert_eq!((lines[0].points[0], *lines[0].points.last().unwrap()), ((0.0, 0.0), (150.0, 60.0)));
        // Every point of the first curve is on the parabola y = 3.2x(1 - x/100)/... : check against its equation.
        for &(x, y) in lines[0].points.iter().take_while(|p| p.0 <= 100.0) {
            let t = x / 100.0;
            assert!((y - 160.0 * t * (1.0 - t)).abs() < 1.0e-9, "({x}, {y})");
        }
        // A subpath of one point has nothing to stroke; a closed one drops its repeated first point.
        assert!(flatten(&[Cmd::Move(1.0, 1.0)]).is_empty());
        let square = flatten(&[Cmd::Move(0.0, 0.0), Cmd::Line(10.0, 0.0), Cmd::Line(10.0, 10.0), Cmd::Line(0.0, 10.0), Cmd::Line(0.0, 0.0), Cmd::Close]);
        assert_eq!(square, [line(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)], true)]);
        assert_eq!(length(&square), 40.0);
    }

    #[test]
    fn a_trim_cuts_at_the_length_asked_for() {
        let lines = [line(&[(0.0, 0.0), (30.0, 0.0), (30.0, 40.0)], false), line(&[(100.0, 0.0), (110.0, 0.0), (110.0, 10.0), (100.0, 10.0)], true)];
        assert_eq!(length(&lines), 110.0);
        assert!(trim(&lines, 0.0).is_empty());
        assert!(trim(&lines, -1.0).is_empty());
        assert_eq!(trim(&lines, 12.5), [line(&[(0.0, 0.0), (12.5, 0.0)], false)]);
        assert_eq!(trim(&lines, 30.0), [line(&[(0.0, 0.0), (30.0, 0.0)], false)]);
        assert_eq!(trim(&lines, 50.0), [line(&[(0.0, 0.0), (30.0, 0.0), (30.0, 20.0)], false)]);
        // Into the loop: it is open until it is whole.
        assert_eq!(trim(&lines, 85.0), [lines[0].clone(), line(&[(100.0, 0.0), (110.0, 0.0), (110.0, 5.0)], false)]);
        assert_eq!(trim(&lines, 110.0), lines);
        assert_eq!(trim(&lines, 500.0), lines);
        for drawn in [1.0, 29.0, 31.0, 69.0, 71.0, 99.0, 109.0] {
            assert!((length(&trim(&lines, drawn)) - drawn).abs() < 1.0e-12, "{drawn}");
        }
    }

    #[test]
    fn a_straight_stroke_is_a_rectangle_with_butt_caps() {
        let s = outline(vec![line(&[(10.0, 20.0), (110.0, 20.0)], false)], &pen(12.0, 4.0));
        assert_eq!(s.bounds, Rect { x0: 10.0, y0: 14.0, x1: 110.0, y1: 26.0 });
        assert_eq!(area(&s), 1200.0);
        // Collinear points add nothing.
        let s = outline(vec![line(&[(10.0, 20.0), (40.0, 20.0), (110.0, 20.0)], false)], &pen(12.0, 4.0));
        assert_eq!((s.bounds, area(&s)), (Rect { x0: 10.0, y0: 14.0, x1: 110.0, y1: 26.0 }, 1200.0));
        assert!(outline(vec![line(&[(0.0, 0.0), (1.0, 0.0)], false)], &pen(0.0, 4.0)).is_empty());
    }

    #[test]
    fn corners_are_mitred_and_sharp_ones_bevelled() {
        // A right angle: the outer corner is a full mitre, the inner one a point.
        let corner = [line(&[(0.0, 0.0), (50.0, 0.0), (50.0, 50.0)], false)];
        let s = outline(corner.to_vec(), &pen(10.0, 4.0));
        assert_eq!(s.bounds, Rect { x0: 0.0, y0: -5.0, x1: 55.0, y1: 50.0 });
        // Two 50 by 10 arms that share the 10 by 10 corner square: 500 + 500, with the square counted once.
        assert!((area(&s) - 1000.0).abs() < 1.0e-9, "{}", area(&s));
        // A spike sharper than the limit is cut off: the tip does not run on.
        let spike = [line(&[(0.0, 0.0), (100.0, 0.0), (0.0, 10.0)], false)];
        let s = outline(spike.to_vec(), &pen(10.0, 4.0));
        assert!(s.bounds.x1 < 100.0 + 5.1, "bevelled: {:?}", s.bounds);
        assert!(outline(spike.to_vec(), &pen(10.0, 1000.0)).bounds.x1 > 150.0, "a long mitre when the limit allows it");
    }

    #[test]
    fn a_closed_loop_is_a_frame_with_a_hole() {
        let square = [line(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)], true)];
        let s = outline(square.to_vec(), &pen(10.0, 4.0));
        assert_eq!(s.bounds, Rect { x0: -5.0, y0: -5.0, x1: 105.0, y1: 105.0 });
        // The two contours wind opposite ways, so the shoelace sum is outer minus inner.
        assert!((area(&s) - (110.0 * 110.0 - 90.0 * 90.0)).abs() < 1.0e-9, "{}", area(&s));
    }

    #[test]
    fn a_gentle_curve_keeps_its_width() {
        // The stroke of a flattened arc of radius 500 covers what the ring between radius 494 and 506 does.
        let n = 400;
        let arc: Vec<(f64, f64)> = (0..=n).map(|i| {
            let a = std::f64::consts::FRAC_PI_2 * i as f64 / n as f64;
            (500.0 * a.cos(), 500.0 * a.sin())
        }).collect();
        let s = outline(vec![line(&arc, false)], &pen(12.0, 4.0));
        let ring = std::f64::consts::FRAC_PI_4 * (506.0 * 506.0 - 494.0 * 494.0);
        assert!((area(&s) - ring).abs() / ring < 1.0e-4, "{} against {ring}", area(&s));
    }

    #[test]
    fn caps_add_half_a_circle_or_half_a_square_at_each_end() {
        let of = |cap, points: &[(f64, f64)]| outline(vec![line(points, false)], &Pen { cap, ..pen(12.0, 4.0) });
        let along = [(10.0, 20.0), (110.0, 20.0)];
        let circle = std::f64::consts::PI * 36.0;
        let round = of(Cap::Round, &along);
        assert_eq!(round.bounds, Rect { x0: 4.0, y0: 14.0, x1: 116.0, y1: 26.0 });
        assert!((area(&round) - 1200.0 - circle).abs() < 0.4, "{}", area(&round));
        let square = of(Cap::Square, &along);
        assert_eq!((square.bounds, area(&square)), (Rect { x0: 4.0, y0: 14.0, x1: 116.0, y1: 26.0 }, 1344.0));
        // Aslant they are as large.
        let aslant = [(0.0, 0.0), (60.0, 80.0)];
        assert!((area(&of(Cap::Square, &aslant)) - 1344.0).abs() < 1.0e-9);
        assert!((area(&of(Cap::Round, &aslant)) - 1200.0 - circle).abs() < 0.4);
    }

    #[test]
    fn a_line_of_no_length_is_a_dot_with_caps_and_nothing_without() {
        let nowhere = flatten(&[Cmd::Move(5.0, 5.0), Cmd::Line(5.0, 5.0)]);
        assert_eq!(nowhere, flatten(&[Cmd::Move(5.0, 5.0), Cmd::Close]));
        assert_eq!((nowhere.len(), length(&nowhere)), (1, 0.0));
        let of = |cap| outline(nowhere.clone(), &Pen { cap, ..pen(10.0, 4.0) });
        assert!(of(Cap::Butt).is_empty());
        assert_eq!((of(Cap::Square).bounds, area(&of(Cap::Square))), (Rect { x0: 0.0, y0: 0.0, x1: 10.0, y1: 10.0 }, 100.0));
        assert!((area(&of(Cap::Round)) - std::f64::consts::PI * 25.0).abs() < 0.4);
        // A trim draws it when the pen comes by.
        assert!(trim(&nowhere, 0.0).is_empty());
        assert_eq!(trim(&nowhere, 1.0), nowhere);
    }

    #[test]
    fn corners_are_round_or_cut_off_when_asked() {
        let of = |join, points: &[(f64, f64)], closed| outline(vec![line(points, closed)], &Pen { join, ..pen(10.0, 4.0) });
        let corner = [(0.0, 0.0), (50.0, 0.0), (50.0, 50.0)];
        // The mitre's outer square of 5 by 5, less what each leaves of it.
        assert!((area(&of(Join::Bevel, &corner, false)) - 987.5).abs() < 1.0e-9);
        assert!((area(&of(Join::Round, &corner, false)) - (975.0 + std::f64::consts::PI * 25.0 / 4.0)).abs() < 0.1);
        let square = [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)];
        assert_eq!(of(Join::Round, &square, true).bounds, Rect { x0: -5.0, y0: -5.0, x1: 105.0, y1: 105.0 });
        assert!((area(&of(Join::Round, &square, true)) - (4000.0 - 100.0 + std::f64::consts::PI * 25.0)).abs() < 0.4);
        // There and back on one line: half a circle at the turn.
        let back = of(Join::Round, &[(0.0, 0.0), (50.0, 0.0), (20.0, 0.0)], false);
        assert!((back.bounds.x1 - 55.0).abs() < 1.0e-9, "{:?}", back.bounds);
        assert_eq!(of(Join::Bevel, &[(0.0, 0.0), (50.0, 0.0), (20.0, 0.0)], false).bounds.x1, 50.0);
    }

    #[test]
    fn dashes_go_on_round_corners_and_begin_anew_on_each_line() {
        let cut = |lines: &[Polyline], dashes: &[f64], offset: f64| dash(lines.to_vec(), &Pen { dashes: dashes.to_vec(), offset, ..pen(2.0, 4.0) });
        let bent = line(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)], false);
        assert_eq!(cut(&[bent.clone()], &[6.0, 2.0], 0.0), [line(&[(0.0, 0.0), (6.0, 0.0)], false), line(&[(8.0, 0.0), (10.0, 0.0), (10.0, 4.0)], false), line(&[(10.0, 6.0), (10.0, 10.0)], false)]);
        assert_eq!(cut(&[bent.clone()], &[6.0, 2.0], 7.0)[0], line(&[(1.0, 0.0), (7.0, 0.0)], false));
        assert_eq!(cut(&[bent.clone(), bent.clone()], &[15.0, 30.0], 0.0).len(), 2);
        // No length on: dots, which face along the line.
        let dots = cut(&[bent.clone()], &[0.0, 8.0], 0.0);
        assert_eq!(dots.iter().map(|d| (d.points.clone(), d.dot)).collect::<Vec<_>>(), [(vec![(0.0, 0.0)], Some((1.0, 0.0))), (vec![(8.0, 0.0)], Some((1.0, 0.0))), (vec![(10.0, 6.0)], Some((0.0, 1.0)))]);
        // No length off: nothing is missing.
        let all: f64 = length(&cut(&[bent], &[3.0, 0.0], 0.0));
        assert!((all - 20.0).abs() < 1.0e-9, "{all}");
        // Round a loop the last dash is one with the first, corner and all.
        let square = line(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)], true);
        let round = cut(&[square.clone()], &[8.0, 4.0], 4.0);
        assert_eq!(round, [line(&[(0.0, 8.0), (0.0, 0.0), (4.0, 0.0)], false), line(&[(8.0, 0.0), (10.0, 0.0), (10.0, 6.0)], false), line(&[(10.0, 10.0), (2.0, 10.0)], false)]);
        assert_eq!(cut(&[square.clone()], &[50.0, 5.0], 0.0), [square]);
        assert_eq!(dashes(&[line(&[(0.0, 0.0), (100.0, 0.0)], false)], &Pen { dashes: vec![6.0, 4.0], ..pen(2.0, 4.0) }), 10.0);
    }
}
