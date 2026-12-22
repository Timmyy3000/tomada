//! Strokes: a path's centre line, cut to a length and widened into an outline
//! the renderer fills like any other shape.
//!
//! A stroke is butt-capped and mitre-joined, the SVG defaults. Its outline is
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
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    (dx * dx + dy * dy).sqrt()
}

/// Path commands, already in canvas pixels, as polylines: one per subpath.
/// Curves are split by the same rule the fill flattener uses. Points that
/// repeat the one before are dropped, so every segment has a length.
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
            }
        }
    }
    let finish = |line: &mut Option<Polyline>, out: &mut Vec<Polyline>, closed: bool| {
        if let Some(mut line) = line.take() {
            if closed && line.points.len() > 1 && line.points.first() == line.points.last() {
                line.points.pop();
            }
            line.closed = closed;
            if line.points.len() >= 2 {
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
                open = Some(Polyline { points: vec![cur], closed: false });
            }
            Cmd::Line(x, y) => {
                if open.is_none() {
                    open = Some(Polyline { points: vec![cur], closed: false });
                }
                cur = (x, y);
                push(&mut open, cur);
            }
            Cmd::Quad(x1, y1, x, y) => {
                if open.is_none() {
                    open = Some(Polyline { points: vec![cur], closed: false });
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
                    open = Some(Polyline { points: vec![cur], closed: false });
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
            out.push(Polyline { points: kept, closed: false });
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
fn join(out: &mut Vec<(f64, f64)>, v: (f64, f64), a: &Segment, b: &Segment, s: f64, h: f64, miter_limit: f64) {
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
    if along > 0.0 {
        // Outside: a mitre while it is no longer than the limit allows, else a bevel.
        if along.is_finite() && 2.0 / k <= miter_limit * miter_limit {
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

fn ring(shape: &mut Shape, points: &[(f64, f64)], through: impl Fn((f64, f64)) -> (f64, f64)) {
    for i in 0..points.len() {
        shape.seg(through(points[i]), through(points[(i + 1) % points.len()]));
    }
}

/// The outline of the stroke of `lines`, `width` pixels wide. Fill it with
/// the non-zero rule.
pub fn outline(lines: &[Polyline], width: f64, miter_limit: f64) -> Shape {
    outlined(lines, width, miter_limit, |p| p)
}

/// [`outline`] with every point of it carried through `m`.
pub fn outline_through(lines: &[Polyline], width: f64, miter_limit: f64, m: Affine) -> Shape {
    outlined(lines, width, miter_limit, |(x, y)| point(m, x, y))
}

fn outlined(lines: &[Polyline], width: f64, miter_limit: f64, through: impl Fn((f64, f64)) -> (f64, f64) + Copy) -> Shape {
    let h = width / 2.0;
    let mut shape = Shape::new();
    if !(h > 0.0) {
        return shape;
    }
    for line in lines {
        let p = &line.points;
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
                    join(&mut out, p[i], &segments[(i + count - 1) % count], &segments[i], s, h, miter_limit);
                }
            } else {
                let (first, last) = (&segments[0], &segments[count - 1]);
                out.push((p[0].0 + s * h * first.n.0, p[0].1 + s * h * first.n.1));
                for i in 1..count {
                    join(&mut out, p[i], &segments[i - 1], &segments[i], s, h, miter_limit);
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
            all.extend(right);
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
        Polyline { points: points.to_vec(), closed }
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
        let s = outline(&[line(&[(10.0, 20.0), (110.0, 20.0)], false)], 12.0, 4.0);
        assert_eq!(s.bounds, Rect { x0: 10.0, y0: 14.0, x1: 110.0, y1: 26.0 });
        assert_eq!(area(&s), 1200.0);
        // Collinear points add nothing.
        let s = outline(&[line(&[(10.0, 20.0), (40.0, 20.0), (110.0, 20.0)], false)], 12.0, 4.0);
        assert_eq!((s.bounds, area(&s)), (Rect { x0: 10.0, y0: 14.0, x1: 110.0, y1: 26.0 }, 1200.0));
        assert!(outline(&[line(&[(0.0, 0.0), (1.0, 0.0)], false)], 0.0, 4.0).is_empty());
    }

    #[test]
    fn corners_are_mitred_and_sharp_ones_bevelled() {
        // A right angle: the outer corner is a full mitre, the inner one a point.
        let corner = [line(&[(0.0, 0.0), (50.0, 0.0), (50.0, 50.0)], false)];
        let s = outline(&corner, 10.0, 4.0);
        assert_eq!(s.bounds, Rect { x0: 0.0, y0: -5.0, x1: 55.0, y1: 50.0 });
        // Two 50 by 10 arms that share the 10 by 10 corner square: 500 + 500, with the square counted once.
        assert!((area(&s) - 1000.0).abs() < 1.0e-9, "{}", area(&s));
        // A spike sharper than the limit is cut off: the tip does not run on.
        let spike = [line(&[(0.0, 0.0), (100.0, 0.0), (0.0, 10.0)], false)];
        let s = outline(&spike, 10.0, 4.0);
        assert!(s.bounds.x1 < 100.0 + 5.1, "bevelled: {:?}", s.bounds);
        assert!(outline(&spike, 10.0, 1000.0).bounds.x1 > 150.0, "a long mitre when the limit allows it");
    }

    #[test]
    fn a_closed_loop_is_a_frame_with_a_hole() {
        let square = [line(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)], true)];
        let s = outline(&square, 10.0, 4.0);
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
        let s = outline(&[line(&arc, false)], 12.0, 4.0);
        let ring = std::f64::consts::FRAC_PI_4 * (506.0 * 506.0 - 494.0 * 494.0);
        assert!((area(&s) - ring).abs() / ring < 1.0e-4, "{} against {ring}", area(&s));
    }
}
