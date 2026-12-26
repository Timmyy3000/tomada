//! A strict SVG subset: what a logo is made of. Everything the renderer
//! cannot draw exactly is refused by name, so an imported file never looks
//! different from what it says.
//!
//! [`parse`](read::parse) reads a file into paths, each with its fill and its
//! stroke, a colour or a [gradient]; shapes become paths, and what `<use>`
//! draws again is a path of its own. [`place`] puts them on the canvas with a
//! layer's edits, [cut] by their clip paths.

mod css;
mod cut;
pub mod work;
pub mod gradient;
mod read;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cut::{Clip, Left};
use work::{Work, EDGE};
pub use gradient::Brush;
use gradient::Gradient;
pub use read::{parse, weight as reading};
use crate::contract::{Code, Error, Rect, Result, Vector};
use crate::pose::Pose;
use crate::stroke::{self, Cap, Join, Pen, Polyline};
use crate::text::{Cmd, Shape, Xf, FLATTEN_TOL};

pub const MAX_SVG_BYTES: usize = 1024 * 1024;
pub const MAX_PATHS: usize = 1000;
/// Longest path data accepted in an edit.
pub const MAX_PATH_DATA: usize = 64 * 1024;
/// Most commands in one path's data.
const MAX_COMMANDS: usize = 100_000;
/// Most line segments one path may flatten to at the scale it is placed at.
pub const MAX_SEGMENTS: usize = 1_000_000;

/// `[a, b, c, d, e, f]`: x' = a·x + c·y + e, y' = b·x + d·y + f.
pub type Affine = [f64; 6];
pub const IDENTITY: Affine = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `outer ∘ inner`: apply `inner` first.
pub fn compose(outer: Affine, inner: Affine) -> Affine {
    let (o, i) = (outer, inner);
    [
        o[0] * i[0] + o[2] * i[1],
        o[1] * i[0] + o[3] * i[1],
        o[0] * i[2] + o[2] * i[3],
        o[1] * i[2] + o[3] * i[3],
        o[0] * i[4] + o[2] * i[5] + o[4],
        o[1] * i[4] + o[3] * i[5] + o[5],
    ]
}

pub(crate) fn point(m: Affine, x: f64, y: f64) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// What a fill or a stroke is painted with.
#[derive(Clone, Debug, PartialEq)]
pub enum Ink {
    Color([u8; 3]),
    Gradient(Arc<Gradient>),
}

/// The same on the canvas.
#[derive(Clone, Debug, PartialEq)]
pub enum Painted {
    Color([u8; 3]),
    Gradient(Brush),
}

impl Ink {
    /// `None`: it paints nothing there.
    fn on(&self, bounds: Rect, m: Affine) -> Option<Painted> {
        match self {
            Ink::Color(c) => Some(Painted::Color(*c)),
            Ink::Gradient(g) => g.on(bounds, m).map(Painted::Gradient),
        }
    }
}

impl Painted {
    /// `#rrggbb`, or `url(#id)` with the gradient's id in the file.
    pub fn text(&self) -> String {
        match self {
            Painted::Color(c) => fill_text(Some(*c)),
            Painted::Gradient(b) => format!("url(#{})", b.gradient.id),
        }
    }
}

/// The shapes of a `<clipPath>`: each as commands, with what puts it in the
/// units of the clip path, and its rule.
pub type ClipParts = Vec<(Vec<Cmd>, Affine, bool)>;

/// What of a path shows: the inside of any of some shapes. However many paths
/// it is for, the shapes are there once.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipPath {
    pub parts: Arc<ClipParts>,
    /// To viewBox units, from the box round the path when it counts in that and
    /// from the path's own otherwise.
    pub to: Affine,
    pub of_box: bool,
}

/// Groups of a drawing that are faded as one picture, the outermost first:
/// which one, in this drawing, and its opacity.
pub type Folds = Vec<(u32, f32)>;

#[derive(Clone, Debug, PartialEq)]
pub struct SvgPath {
    /// The selector: the element's `id`, or `path-N` (1-based, document order).
    pub id: String,
    pub d: String,
    /// The path's own coordinates to viewBox units.
    pub transform: Affine,
    /// `None` is `fill="none"`.
    pub fill: Option<Ink>,
    /// `fill-opacity` times the path's `opacity`.
    pub opacity: f64,
    pub even_odd: bool,
    /// `None` is `stroke="none"`, the default.
    pub stroke: Option<Stroke>,
    /// It shows only inside all of them.
    pub clips: Arc<Vec<ClipPath>>,
    pub folds: Folds,
    /// The part it is, or the innermost it is in, by its place in [`Doc::parts`].
    pub part: Option<usize>,
}

/// An element with an id: it and all in it can move as one.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: String,
    pub inside: Option<usize>,
    /// It is a path or a shape itself, and no group or copy.
    pub path: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub ink: Ink,
    /// In the path's own units.
    pub width: f64,
    /// `stroke-opacity` times the path's `opacity`.
    pub opacity: f64,
    pub cap: Cap,
    pub join: Join,
    /// On and off in turn, an even number, in the path's own units or, with
    /// `path_length`, in parts of that. Empty: no dashes.
    pub dashes: Arc<Vec<f64>>,
    pub dash_offset: f64,
    /// How long the path says it is, for its dashes.
    pub path_length: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    /// min x, min y, width, height in user units.
    pub view: [f64; 4],
    /// In paint order.
    pub paths: Vec<SvgPath>,
    /// What is round a part comes before it.
    pub parts: Vec<Node>,
}

fn unsupported(msg: impl Into<String>) -> Error {
    Error::new(Code::Unsupported, msg)
}

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidRequest, msg)
}

// ------------------------------------------------------------------ numbers and lists

struct Scan<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Scan<'a> {
    fn new(s: &'a str) -> Scan<'a> {
        Scan { s: s.as_bytes(), i: 0 }
    }
    fn skip(&mut self) {
        while self.i < self.s.len() && (self.s[self.i].is_ascii_whitespace() || self.s[self.i] == b',') {
            self.i += 1;
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.skip();
        self.s.get(self.i).copied()
    }
    fn done(&mut self) -> bool {
        self.peek().is_none()
    }
    /// An SVG number: sign, digits, fraction, exponent. Stops at the first byte that cannot continue it.
    fn number(&mut self) -> Option<f64> {
        self.skip();
        let start = self.i;
        let digits = |s: &[u8], mut i: usize| {
            while i < s.len() && s[i].is_ascii_digit() {
                i += 1;
            }
            i
        };
        let mut i = start;
        if i < self.s.len() && (self.s[i] == b'+' || self.s[i] == b'-') {
            i += 1;
        }
        let int_end = digits(self.s, i);
        let mut end = int_end;
        if end < self.s.len() && self.s[end] == b'.' {
            end = digits(self.s, end + 1);
            if end == int_end + 1 && int_end == i {
                return None; // a lone "."
            }
        } else if int_end == i {
            return None;
        }
        if end < self.s.len() && (self.s[end] == b'e' || self.s[end] == b'E') {
            let mut j = end + 1;
            if j < self.s.len() && (self.s[j] == b'+' || self.s[j] == b'-') {
                j += 1;
            }
            let exp_end = digits(self.s, j);
            if exp_end > j {
                end = exp_end;
            }
        }
        let v: f64 = std::str::from_utf8(&self.s[start..end]).ok()?.parse().ok()?;
        if !v.is_finite() {
            return None;
        }
        self.i = end;
        Some(v)
    }
    /// An arc flag: a single `0` or `1`, which may touch the next number.
    fn flag(&mut self) -> Option<bool> {
        match self.peek()? {
            b'0' => {
                self.i += 1;
                Some(false)
            }
            b'1' => {
                self.i += 1;
                Some(true)
            }
            _ => None,
        }
    }
}

// ------------------------------------------------------------------ path data

/// Parse SVG path data into absolute move, line, quadratic, cubic and close
/// commands. Arcs become cubics. Every SVG path command is accepted.
pub(crate) fn parse_path(d: &str) -> Result<Vec<Cmd>> {
    let bad = |at: usize, why: &str| invalid(format!("path data is not valid at byte {at}: {why}"));
    let mut sc = Scan::new(d);
    let mut out: Vec<Cmd> = Vec::new();
    let (mut cur, mut start) = ((0.0f64, 0.0f64), (0.0f64, 0.0f64));
    // The control point to reflect for S/T, valid only right after a curve of the same family.
    let (mut last_cubic, mut last_quad): (Option<(f64, f64)>, Option<(f64, f64)>) = (None, None);
    let mut command: Option<u8> = None;
    while let Some(byte) = sc.peek() {
        let at = sc.i;
        let c = if byte.is_ascii_alphabetic() {
            sc.i += 1;
            byte
        } else {
            match command {
                // After a move, further coordinate pairs are lines.
                Some(b'M') => b'L',
                Some(b'm') => b'l',
                Some(b'Z') | Some(b'z') | None => return Err(bad(at, "expected a command letter")),
                Some(c) => c,
            }
        };
        if out.is_empty() && !matches!(c, b'M' | b'm') {
            return Err(bad(at, "path data must start with M or m"));
        }
        command = Some(c);
        let rel = c.is_ascii_lowercase();
        let num = |sc: &mut Scan| sc.number().ok_or_else(|| bad(sc.i, "expected a number"));
        let abs = |cur: (f64, f64), x: f64, y: f64| if rel { (cur.0 + x, cur.1 + y) } else { (x, y) };
        let (mut cubic, mut quad) = (None, None);
        match c.to_ascii_uppercase() {
            b'M' => {
                let p = abs(cur, num(&mut sc)?, num(&mut sc)?);
                out.push(Cmd::Move(p.0, p.1));
                cur = p;
                start = p;
            }
            b'L' => {
                cur = abs(cur, num(&mut sc)?, num(&mut sc)?);
                out.push(Cmd::Line(cur.0, cur.1));
            }
            b'H' => {
                let x = num(&mut sc)?;
                cur = (if rel { cur.0 + x } else { x }, cur.1);
                out.push(Cmd::Line(cur.0, cur.1));
            }
            b'V' => {
                let y = num(&mut sc)?;
                cur = (cur.0, if rel { cur.1 + y } else { y });
                out.push(Cmd::Line(cur.0, cur.1));
            }
            b'C' | b'S' => {
                let c1 = if c.eq_ignore_ascii_case(&b'C') {
                    abs(cur, num(&mut sc)?, num(&mut sc)?)
                } else {
                    last_cubic.map_or(cur, |l| (2.0 * cur.0 - l.0, 2.0 * cur.1 - l.1))
                };
                let c2 = abs(cur, num(&mut sc)?, num(&mut sc)?);
                let p = abs(cur, num(&mut sc)?, num(&mut sc)?);
                out.push(Cmd::Cubic(c1.0, c1.1, c2.0, c2.1, p.0, p.1));
                cubic = Some(c2);
                cur = p;
            }
            b'Q' | b'T' => {
                let c1 = if c.eq_ignore_ascii_case(&b'Q') {
                    abs(cur, num(&mut sc)?, num(&mut sc)?)
                } else {
                    last_quad.map_or(cur, |l| (2.0 * cur.0 - l.0, 2.0 * cur.1 - l.1))
                };
                let p = abs(cur, num(&mut sc)?, num(&mut sc)?);
                out.push(Cmd::Quad(c1.0, c1.1, p.0, p.1));
                quad = Some(c1);
                cur = p;
            }
            b'A' => {
                let (rx, ry, rotation) = (num(&mut sc)?, num(&mut sc)?, num(&mut sc)?);
                let large = sc.flag().ok_or_else(|| bad(sc.i, "expected an arc flag (0 or 1)"))?;
                let sweep = sc.flag().ok_or_else(|| bad(sc.i, "expected an arc flag (0 or 1)"))?;
                let p = abs(cur, num(&mut sc)?, num(&mut sc)?);
                arc(&mut out, cur, p, rx, ry, rotation, large, sweep);
                cur = p;
            }
            b'Z' => {
                out.push(Cmd::Close);
                cur = start;
            }
            _ => return Err(bad(at, &format!("unknown command {:?}", c as char))),
        }
        (last_cubic, last_quad) = (cubic, quad);
        if out.len() > MAX_COMMANDS {
            return Err(invalid(format!("path data has more than {MAX_COMMANDS} commands")));
        }
    }
    if out.is_empty() {
        return Err(invalid("path data is empty"));
    }
    Ok(out)
}

/// An elliptical arc as cubics, by the endpoint-to-centre conversion of the SVG specification (appendix B.2.4).
#[allow(clippy::too_many_arguments)]
fn arc(out: &mut Vec<Cmd>, from: (f64, f64), to: (f64, f64), rx: f64, ry: f64, rotation_deg: f64, large: bool, sweep: bool) {
    if from == to {
        return;
    }
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx == 0.0 || ry == 0.0 {
        out.push(Cmd::Line(to.0, to.1));
        return;
    }
    let (sin, cos) = rotation_deg.to_radians().sin_cos();
    let (dx, dy) = ((from.0 - to.0) / 2.0, (from.1 - to.1) / 2.0);
    let (x1, y1) = (cos * dx + sin * dy, -sin * dx + cos * dy);
    let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lambda > 1.0 {
        rx *= lambda.sqrt();
        ry *= lambda.sqrt();
    }
    let num = (rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1).max(0.0);
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let k = if large == sweep { -1.0 } else { 1.0 } * (num / den).sqrt();
    let (cx1, cy1) = (k * rx * y1 / ry, -k * ry * x1 / rx);
    let (cx, cy) = (cos * cx1 - sin * cy1 + (from.0 + to.0) / 2.0, sin * cx1 + cos * cy1 + (from.1 + to.1) / 2.0);
    let angle = |ux: f64, uy: f64, vx: f64, vy: f64| (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
    let (ux, uy) = ((x1 - cx1) / rx, (y1 - cy1) / ry);
    let theta = angle(1.0, 0.0, ux, uy);
    let mut delta = angle(ux, uy, (-x1 - cx1) / rx, (-y1 - cy1) / ry);
    if !sweep && delta > 0.0 {
        delta -= std::f64::consts::TAU;
    } else if sweep && delta < 0.0 {
        delta += std::f64::consts::TAU;
    }
    let pieces = (delta.abs() / std::f64::consts::FRAC_PI_2).ceil().max(1.0) as usize;
    let step = delta / pieces as f64;
    let handle = 4.0 / 3.0 * (step / 4.0).tan();
    let on = |t: f64| {
        let (s, c) = t.sin_cos();
        ((cx + cos * rx * c - sin * ry * s, cy + sin * rx * c + cos * ry * s), (-cos * rx * s - sin * ry * c, -sin * rx * s + cos * ry * c))
    };
    for i in 0..pieces {
        let (t0, t1) = (theta + step * i as f64, theta + step * (i + 1) as f64);
        let ((p0, d0), (p1, d1)) = (on(t0), on(t1));
        // The last piece ends on the given point exactly.
        let end = if i + 1 == pieces { to } else { p1 };
        out.push(Cmd::Cubic(p0.0 + handle * d0.0, p0.1 + handle * d0.1, p1.0 - handle * d1.0, p1.1 - handle * d1.1, end.0, end.1));
    }
}

/// Path commands carried through `m`.
pub(crate) fn moved(cmds: &[Cmd], m: Affine) -> Vec<Cmd> {
    cmds.iter()
        .map(|c| match *c {
            Cmd::Move(x, y) => {
                let p = point(m, x, y);
                Cmd::Move(p.0, p.1)
            }
            Cmd::Line(x, y) => {
                let p = point(m, x, y);
                Cmd::Line(p.0, p.1)
            }
            Cmd::Quad(x1, y1, x, y) => {
                let (c, p) = (point(m, x1, y1), point(m, x, y));
                Cmd::Quad(c.0, c.1, p.0, p.1)
            }
            Cmd::Cubic(x1, y1, x2, y2, x, y) => {
                let (c1, c2, p) = (point(m, x1, y1), point(m, x2, y2), point(m, x, y));
                Cmd::Cubic(c1.0, c1.1, c2.0, c2.1, p.0, p.1)
            }
            Cmd::Close => Cmd::Close,
        })
        .collect()
}

/// How many line segments path commands flatten to under `m`, for a picture that shows only `view`.
fn segments(cmds: &[Cmd], m: Affine, view: Option<Rect>) -> usize {
    // As [`Shape::add_outline_in`] has it.
    let aside = |points: &[(f64, f64)]| {
        view.is_some_and(|v| {
            let all = |f: &dyn Fn(&(f64, f64)) -> bool| points.iter().all(f);
            all(&|p| p.0 <= v.x0) || all(&|p| p.0 >= v.x1) || all(&|p| p.1 <= v.y0) || all(&|p| p.1 >= v.y1)
        })
    };
    // With the flattener's own step rule.
    let steps = |deviation: f64| ((deviation / (8.0 * FLATTEN_TOL)).sqrt().ceil() as usize).clamp(1, 8192);
    let bend = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| (a.0 - 2.0 * b.0 + c.0).hypot(a.1 - 2.0 * b.1 + c.1);
    let (mut cur, mut count) = ((0.0, 0.0), 0usize);
    for c in cmds {
        match *c {
            Cmd::Move(x, y) | Cmd::Line(x, y) => {
                count += 1;
                cur = point(m, x, y);
            }
            Cmd::Quad(x1, y1, x, y) => {
                let (c, p) = (point(m, x1, y1), point(m, x, y));
                count += if aside(&[cur, c, p]) { 1 } else { steps(2.0 * bend(cur, c, p)) };
                cur = p;
            }
            Cmd::Cubic(x1, y1, x2, y2, x, y) => {
                let (c1, c2, p) = (point(m, x1, y1), point(m, x2, y2), point(m, x, y));
                count += if aside(&[cur, c1, c2, p]) { 1 } else { steps(6.0 * bend(cur, c1, c2).max(bend(c1, c2, p))) };
                cur = p;
            }
            Cmd::Close => count += 1,
        }
    }
    count
}

/// Path commands moved into device space. Refuses more than [`MAX_SEGMENTS`].
fn device(cmds: &[Cmd], m: Affine) -> Result<Vec<Cmd>> {
    let segments = segments(cmds, m, None);
    if segments > MAX_SEGMENTS {
        return Err(unsupported(format!("the path would need {segments} line segments at this size; the limit is {MAX_SEGMENTS}. Use a smaller scale or a simpler path")));
    }
    Ok(moved(cmds, m))
}

/// Path commands as one device-space shape. Open subpaths are closed, as fill
/// does. Refuses a path that would flatten to more than [`MAX_SEGMENTS`].
pub(crate) fn shape(cmds: &[Cmd], m: Affine) -> Result<Shape> {
    Ok(outline(&device(cmds, m)?))
}

fn outline(moved: &[Cmd]) -> Shape {
    let mut shape = Shape::new();
    shape.add_outline(moved, Xf { sx: 1.0, sy: 1.0, tx: 0.0, ty: 0.0 });
    shape
}

/// Outlines carried through any `m`, flattened there. With `view`, for a
/// picture that shows only that: nothing when it is all outside, and what is
/// outside is not worked out finely.
pub(crate) fn shape_through(cmds: &[Cmd], m: Affine, view: Option<Rect>) -> Shape {
    let moved = moved(cmds, m);
    let mut shape = Shape::new();
    if !view.is_some_and(|v| outside(hull(&moved), v)) {
        shape.add_outline_in(&moved, Xf { sx: 1.0, sy: 1.0, tx: 0.0, ty: 0.0 }, view);
    }
    shape
}

/// The box round every point of a path, those its curves bend towards too:
/// the path is inside it.
fn hull(cmds: &[Cmd]) -> Rect {
    let mut out = Rect { x0: f64::INFINITY, y0: f64::INFINITY, x1: f64::NEG_INFINITY, y1: f64::NEG_INFINITY };
    let mut add = |x: f64, y: f64| out = Rect { x0: out.x0.min(x), y0: out.y0.min(y), x1: out.x1.max(x), y1: out.y1.max(y) };
    for c in cmds {
        match *c {
            Cmd::Move(x, y) | Cmd::Line(x, y) => add(x, y),
            Cmd::Quad(x1, y1, x, y) => [(x1, y1), (x, y)].into_iter().for_each(|(x, y)| add(x, y)),
            Cmd::Cubic(x1, y1, x2, y2, x, y) => [(x1, y1), (x2, y2), (x, y)].into_iter().for_each(|(x, y)| add(x, y)),
            Cmd::Close => {}
        }
    }
    out
}

/// The box round a path itself, in its own units: what a gradient counts in.
fn bounds(cmds: &[Cmd]) -> Rect {
    let mut out = Rect { x0: f64::INFINITY, y0: f64::INFINITY, x1: f64::NEG_INFINITY, y1: f64::NEG_INFINITY };
    let (mut start, mut cur) = ((0.0, 0.0), (0.0, 0.0));
    let mut add = |x: f64, y: f64| out = Rect { x0: out.x0.min(x), y0: out.y0.min(y), x1: out.x1.max(x), y1: out.y1.max(y) };
    for (i, c) in cmds.iter().enumerate() {
        // A point moved to and left again is not of it.
        let (x, y) = match *c {
            Cmd::Move(x, y) => {
                (start, cur) = ((x, y), (x, y));
                if !matches!(cmds.get(i + 1), None | Some(Cmd::Move(..))) {
                    add(x, y);
                }
                continue;
            }
            Cmd::Close => {
                cur = start;
                continue;
            }
            Cmd::Line(x, y) => (x, y),
            Cmd::Quad(x1, y1, x, y) => {
                // Where it turns, in either direction.
                let turn = |a: f64, b: f64, c: f64| Some((a - b) / (a - 2.0 * b + c)).filter(|t| (0.0..1.0).contains(t));
                for t in [turn(cur.0, x1, x), turn(cur.1, y1, y)].into_iter().flatten() {
                    let on = |a: f64, b: f64, c: f64| (1.0 - t) * (1.0 - t) * a + 2.0 * t * (1.0 - t) * b + t * t * c;
                    add(on(cur.0, x1, x), on(cur.1, y1, y));
                }
                (x, y)
            }
            Cmd::Cubic(x1, y1, x2, y2, x, y) => {
                let turns = |p: [f64; 4]| {
                    let (a, b, c) = (p[3] - 3.0 * p[2] + 3.0 * p[1] - p[0], p[2] - 2.0 * p[1] + p[0], p[1] - p[0]);
                    let root = (b * b - a * c).sqrt();
                    // The second way of writing the same holds where `a` is next to nothing.
                    [(-b + root) / a, (-b - root) / a, c / (-b + root), c / (-b - root)]
                };
                let (px, py) = ([cur.0, x1, x2, x], [cur.1, y1, y2, y]);
                for t in turns(px).into_iter().chain(turns(py)).filter(|t| (0.0..1.0).contains(t)) {
                    let on = |p: [f64; 4]| {
                        let s = 1.0 - t;
                        s * s * s * p[0] + 3.0 * s * s * t * p[1] + 3.0 * s * t * t * p[2] + t * t * t * p[3]
                    };
                    add(on(px), on(py));
                }
                (x, y)
            }
        };
        add(x, y);
        cur = (x, y);
    }
    out
}

fn outside(r: Rect, view: Rect) -> bool {
    !(r.x1 > view.x0 && r.x0 < view.x1 && r.y1 > view.y0 && r.y0 < view.y1)
}

/// A path's stroke on the canvas: its centre line, ready to be cut to a
/// length, and the outline of all of it.
pub struct PlacedStroke {
    /// `None`: a gradient of a box without a width or a height, which paints nothing.
    pub ink: Option<Painted>,
    pub opacity: f64,
    /// In canvas pixels.
    pub pen: Pen,
    pub lines: Vec<Polyline>,
    /// Canvas pixels along `lines`.
    pub length: f64,
    /// The whole stroke.
    pub shape: Shape,
}

/// What one drawing is made with, once: how much work it may be, and its clip
/// paths, each worked out once for every size however many paths it cuts.
pub struct Making {
    pub work: Work,
    clips: HashMap<(*const ClipParts, [u64; 6]), Arc<Clip>>,
}

impl Making {
    fn of(work: Work) -> Making {
        Making { work, clips: HashMap::new() }
    }

    /// To pose a drawing for one frame: larger than it was placed at, by keys that were judged.
    pub fn frame() -> Making {
        Making::of(Work::placing(2))
    }

    /// Count path commands to be flattened under `m`.
    fn count(&self, cmds: &[Cmd], m: Affine, view: Option<Rect>) -> Result<()> {
        self.work.take(4 * cmds.len() as u64)?;
        self.work.take(EDGE * segments(cmds, m, view) as u64)
    }

    fn outline(&self, lines: Vec<Polyline>, pen: &Pen) -> Result<Shape> {
        self.work.take(stroke::work(&lines, pen))?;
        Ok(stroke::outline(lines, pen))
    }

    fn clip(&mut self, parts: &Arc<ClipParts>, m: Affine) -> Result<Arc<Clip>> {
        // The parts outlive this: whoever asks holds the drawing they are of.
        let key = (Arc::as_ptr(parts), m.map(f64::to_bits));
        if let Some(there) = self.clips.get(&key) {
            return Ok(there.clone());
        }
        for (cmds, own, _) in parts.iter() {
            self.count(cmds, compose(m, *own), None)?;
        }
        let made = Arc::new(Clip::new(parts.iter().map(|(cmds, own, even_odd)| (shape_through(cmds, compose(m, *own), None), *even_odd))));
        self.clips.insert(key, made.clone());
        Ok(made)
    }

    /// What some clip paths leave of a shape. `None`: all of it.
    fn cut(&mut self, shape: &Shape, clips: &[(Arc<ClipParts>, Affine)], grown: Affine) -> Result<Option<Shape>> {
        let mut left: Option<Shape> = None;
        for (parts, m) in clips {
            let clip = self.clip(parts, compose(grown, *m))?;
            if let Left::Part(part) = cut::cut(left.as_ref().unwrap_or(shape), &clip, &self.work)? {
                left = Some(part);
            }
        }
        Ok(left)
    }
}

/// Which shape of a path is cut: its fill, or so much of its stroke, and how much larger than at rest.
#[derive(Clone, Copy, PartialEq)]
struct Which {
    /// The bits of the part drawn, from 0 to 1.
    stroke: Option<u64>,
    size: f64,
}

/// What a clip path leaves of it, ready to be moved. `None`: all of it.
type Kept = Option<Vec<[f64; 4]>>;

/// Cutting takes long, and most drawings that move are only carried along: what
/// was cut last, for the next frame. The size goes up by doubling.
#[derive(Default)]
struct Cuts(Mutex<Vec<(Which, Arc<Kept>)>>);

impl Placed {
    /// The first `fraction` of its stroke, `size` times as large.
    fn stroked(&self, fraction: f64, size: f64, making: &Making) -> Result<Vec<Polyline>> {
        let m = compose([size, 0.0, 0.0, size, 0.0, 0.0], self.matrix);
        making.count(&self.cmds, m, None)?;
        let lines = stroke::flatten(&moved(&self.cmds, m));
        Ok(if fraction >= 1.0 { lines } else { stroke::trim(&lines, fraction * stroke::length(&lines)) })
    }

    /// What its clip paths leave of its fill, or of so much of its stroke,
    /// where `pose` has it. `None`: all of it, or nothing clips it.
    fn clipped(&self, stroke: Option<f64>, map: Affine, size: f64, making: &mut Making) -> Result<Option<Shape>> {
        if self.clips.is_empty() {
            return Ok(None);
        }
        // No smaller than it is drawn, so that curves stay curves.
        let size = 2f64.powi(size.max(1.0).log2().ceil().min(60.0) as i32);
        let which = Which { stroke: stroke.map(f64::to_bits), size };
        let known = self.cuts.0.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(w, _)| *w == which).map(|(_, k)| k.clone());
        let kept = match known {
            Some(kept) => kept,
            None => {
                let grown = [size, 0.0, 0.0, size, 0.0, 0.0];
                let shape = match (stroke, &self.stroke) {
                    (Some(fraction), Some(s)) => making.outline(self.stroked(fraction, size, making)?, &s.pen.sized(size))?,
                    _ => {
                        making.count(&self.cmds, compose(grown, self.matrix), None)?;
                        shape_through(&self.cmds, compose(grown, self.matrix), None)
                    }
                };
                let kept: Arc<Kept> = Arc::new(making.cut(&shape, &self.clips, grown)?.map(|part| cut::closed(&part)));
                let mut all = self.cuts.0.lock().unwrap_or_else(|e| e.into_inner());
                // One of its fill and one of its stroke.
                all.retain(|(w, _)| w.stroke.is_some() != which.stroke.is_some());
                all.push((which, kept.clone()));
                kept
            }
        };
        let Some(segs) = &*kept else { return Ok(None) };
        making.work.take(EDGE * segs.len() as u64)?;
        let to = compose(map, [1.0 / size, 0.0, 0.0, 1.0 / size, 0.0, 0.0]);
        let mut out = Shape::new();
        segs.iter().for_each(|s| out.seg(point(to, s[0], s[1]), point(to, s[2], s[3])));
        Ok(Some(out))
    }

    /// The first `drawn` pixels of its stroke, at rest.
    pub fn drawn(&self, drawn: f64, making: &mut Making) -> Result<Shape> {
        let Some(s) = &self.stroke else { return Ok(Shape::new()) };
        let fraction = if s.length > 0.0 { drawn / s.length } else { 1.0 };
        match self.clipped(Some(fraction), IDENTITY, 1.0, making)? {
            Some(part) => Ok(part),
            None => making.outline(stroke::trim(&s.lines, drawn), &s.pen),
        }
    }

    /// The path's fill as the layer's keys have it at a frame.
    pub fn fill_at(&self, pose: &Pose, view: Option<Rect>, making: &mut Making) -> Result<Shape> {
        let m = compose(pose.map(), self.matrix);
        making.work.take(4 * self.cmds.len() as u64)?;
        if view.is_some_and(|v| outside(hull(&moved(&self.cmds, m)), v)) {
            return Ok(Shape::new());
        }
        if let Some(part) = self.clipped(None, pose.map(), pose.size(), making)? {
            return Ok(part);
        }
        making.count(&self.cmds, m, view)?;
        Ok(shape_through(&self.cmds, m, view))
    }

    /// The first `fraction` of the path's stroke, cut and outlined at rest and
    /// then carried along, so an uneven scale stretches the stroke with it.
    /// With `view`, nothing when none of it can reach that.
    pub fn stroke_at(&self, pose: &Pose, fraction: f64, view: Option<Rect>, making: &mut Making) -> Result<Option<Shape>> {
        let Some(s) = self.stroke.as_ref() else { return Ok(None) };
        let size = pose.size();
        // A mitre reaches out by its limit times half the width.
        let limit = if let Join::Miter(limit) = s.pen.join { limit.max(1.0) } else { 1.0 };
        let reach = s.pen.width * size * limit;
        let wide = |v: Rect| Rect { x0: v.x0 - reach, y0: v.y0 - reach, x1: v.x1 + reach, y1: v.y1 + reach };
        making.work.take(4 * self.cmds.len() as u64)?;
        if view.is_some_and(|v| outside(hull(&moved(&self.cmds, compose(pose.map(), self.matrix))), wide(v))) {
            return Ok(Some(Shape::new()));
        }
        if let Some(part) = self.clipped(Some(fraction), pose.map(), size, making)? {
            return Ok(Some(part));
        }
        let (lines, pen) = (self.stroked(fraction, size, making)?, s.pen.sized(size));
        making.work.take(stroke::work(&lines, &pen))?;
        Ok(Some(stroke::outline_through(lines, &pen, pose.map_sized())))
    }

    /// The path, or `cmds` instead, filled where `map` carries it, `size` times as large at most.
    /// With `view`, what is outside that is left out or worked out roughly, as in [`Placed::fill_at`].
    pub fn fill_through(&self, cmds: Option<&[Cmd]>, map: Affine, size: f64, view: Option<Rect>, making: &mut Making) -> Result<Shape> {
        if let Some(part) = self.clipped(None, map, size, making)? {
            return Ok(part);
        }
        let (cmds, m) = (cmds.unwrap_or(&self.cmds), compose(map, self.matrix));
        making.work.take(4 * cmds.len() as u64)?;
        if view.is_some_and(|v| outside(hull(&moved(cmds, m)), v)) {
            return Ok(Shape::new());
        }
        making.count(cmds, m, view)?;
        Ok(shape_through(cmds, m, view))
    }

    /// The first `fraction` of its stroke, the same way.
    pub fn stroke_through(&self, cmds: Option<&[Cmd]>, map: Affine, size: f64, fraction: f64, view: Option<Rect>, making: &mut Making) -> Result<Shape> {
        let Some(s) = self.stroke.as_ref().filter(|_| fraction > 0.0) else { return Ok(Shape::new()) };
        if let Some(part) = self.clipped(Some(fraction), map, size, making)? {
            return Ok(part);
        }
        let (cmds, m) = (cmds.unwrap_or(&self.cmds), compose([size, 0.0, 0.0, size, 0.0, 0.0], self.matrix));
        // A mitre reaches out by its limit times half the width.
        let limit = if let Join::Miter(limit) = s.pen.join { limit.max(1.0) } else { 1.0 };
        let far = s.pen.width * size * limit;
        making.work.take(4 * cmds.len() as u64)?;
        let wide = view.map(|v| Rect { x0: v.x0 - far, y0: v.y0 - far, x1: v.x1 + far, y1: v.y1 + far });
        if wide.is_some_and(|v| outside(hull(&moved(cmds, compose(map, self.matrix))), v)) {
            return Ok(Shape::new());
        }
        making.count(cmds, m, None)?;
        let lines = stroke::flatten(&moved(cmds, m));
        let lines = if fraction >= 1.0 { lines } else { stroke::trim(&lines, fraction * stroke::length(&lines)) };
        let pen = s.pen.sized(size);
        making.work.take(stroke::work(&lines, &pen))?;
        Ok(stroke::outline_through(lines, &pen, compose(map, [1.0 / size, 0.0, 0.0, 1.0 / size, 0.0, 0.0])))
    }
}

/// One path of a vector layer with the layer's edits applied, on the canvas.
pub struct Placed {
    pub id: String,
    /// Path data in effect.
    pub d: String,
    /// The same as commands, and what puts them on the canvas.
    pub cmds: Vec<Cmd>,
    pub matrix: Affine,
    pub edited: bool,
    pub shape: Shape,
    pub fill: Option<Painted>,
    pub opacity: f64,
    pub even_odd: bool,
    /// Painted over the fill.
    pub stroke: Option<PlacedStroke>,
    /// With what puts them on the canvas.
    clips: Vec<(Arc<ClipParts>, Affine)>,
    cuts: Cuts,
    pub folds: Folds,
}

/// The stroke of `cmds` under `m`. A stroke keeps one width all the way
/// round, so `m` may move, turn, mirror and scale evenly, and nothing else.
fn place_stroke(cmds: &[Cmd], m: Affine, s: &Stroke, bounds: Rect, making: &Making) -> Result<PlacedStroke> {
    let (a, b, c, d) = (m[0], m[1], m[2], m[3]);
    let (len_x, len_y) = (a * a + b * b, c * c + d * d);
    let even = (len_x - len_y).abs() <= 1.0e-9 * len_x.max(len_y) && (a * c + b * d).abs() <= 1.0e-9 * len_x.max(len_y);
    if !even {
        return Err(unsupported("a stroke under a transform that skews or scales unevenly is not supported; its width would vary. Convert the stroke to a filled path"));
    }
    let size = len_x.sqrt();
    making.count(cmds, m, None)?;
    making.work.take(4 * s.dashes.len() as u64)?;
    let lines = stroke::flatten(&device(cmds, m)?);
    let length = stroke::length(&lines);
    // From the units of the dashes to canvas pixels.
    let unit = s.path_length.map_or(size, |says| length / says);
    let dashes: Vec<f64> = if unit > 0.0 { s.dashes.iter().map(|d| d * unit).collect() } else { Vec::new() };
    let offset = if dashes.is_empty() { 0.0 } else { (s.dash_offset * unit).rem_euclid(dashes.iter().sum()) };
    let pen = Pen { width: s.width * size, cap: s.cap, join: s.join, dashes, offset };
    // Not so many, and neither endlessly small nor large.
    if stroke::dashes(&lines, &pen).partial_cmp(&stroke::MAX_DASHES).is_none_or(|than| than.is_gt()) || !offset.is_finite() {
        return Err(unsupported(format!("stroke-dasharray would cut the path into more than {} dashes; make them longer", stroke::MAX_DASHES)));
    }
    let shape = making.outline(lines.clone(), &pen)?;
    Ok(PlacedStroke { ink: s.ink.on(bounds, m), opacity: s.opacity, pen, length, lines, shape })
}

/// Every path of `doc` as `v` places and edits it, in paint order.
pub fn place(doc: &Doc, v: &Vector) -> Result<Vec<Placed>> {
    let mut out = Vec::with_capacity(doc.paths.len());
    each(doc, v, &mut Making::of(Work::placing(1)), |p| out.push(p))?;
    Ok(out)
}

/// How much work of all there may be it is to place it.
pub fn weight(doc: &Doc, v: &Vector) -> Result<(u64, u64)> {
    let mut making = Making::of(Work::placing(1));
    each(doc, v, &mut making, drop)?;
    Ok(making.work.done())
}

/// The same of each path by itself, when it may be `times` as much as placing a drawing.
pub fn weights(doc: &Doc, v: &Vector, times: u64) -> Result<Vec<u64>> {
    let mut making = Making::of(Work::placing(times));
    let mut out = Vec::with_capacity(doc.paths.len());
    for p in &doc.paths {
        let before = making.work.done().0;
        each_of(doc, std::slice::from_ref(p), v, &mut making, drop)?;
        out.push(making.work.done().0 - before);
    }
    Ok(out)
}

/// Whether it can be drawn as large as `v` says, which keys will have it. Of a
/// file that cuts nothing and draws nothing twice a frame shows only a part
/// then, and what is outside that is not worked out finely.
pub fn judge(doc: &Doc, v: &Vector) -> Result<()> {
    let cuts = doc.paths.iter().any(|p| !p.clips.is_empty());
    each(doc, v, &mut Making::of(Work::placing(if cuts { 1 } else { 8 })), drop)
}

fn each(doc: &Doc, v: &Vector, making: &mut Making, then: impl FnMut(Placed)) -> Result<()> {
    each_of(doc, &doc.paths, v, making, then)
}

fn each_of(doc: &Doc, paths: &[SvgPath], v: &Vector, making: &mut Making, mut then: impl FnMut(Placed)) -> Result<()> {
    let to_canvas = placement(doc, v.x, v.y, v.scale);
    for p in paths {
        let edit = v.paths.iter().find(|e| e.path == p.id);
        let d = edit.and_then(|e| e.d.clone()).unwrap_or_else(|| p.d.clone());
        let named = |mut e: Error| {
            e.message = format!("path {:?}: {}", p.id, e.message);
            e
        };
        making.work.take(64 + d.len() as u64)?;
        let (cmds, m) = (parse_path(&d)?, compose(to_canvas, p.transform));
        let bounds = bounds(&cmds);
        let fill = match edit.and_then(|e| e.fill.as_deref()) {
            Some(fill) => parse_fill(fill)?.map(Painted::Color),
            None => p.fill.as_ref().and_then(|ink| ink.on(bounds, m)),
        };
        // One too large by itself says so first.
        let moved = device(&cmds, m).map_err(named)?;
        making.count(&cmds, m, None).map_err(named)?;
        let mut shape = outline(&moved);
        let mut stroke = match &p.stroke {
            Some(s) if s.width > 0.0 => Some(place_stroke(&cmds, m, s, bounds, making).map_err(named)?),
            _ => None,
        };
        let clips: Vec<(Arc<ClipParts>, Affine)> = p
            .clips
            .iter()
            .map(|clip| {
                let own = if clip.of_box { compose(clip.to, [bounds.x1 - bounds.x0, 0.0, 0.0, bounds.y1 - bounds.y0, bounds.x0, bounds.y0]) } else { clip.to };
                (clip.parts.clone(), compose(to_canvas, own))
            })
            .collect();
        for shape in std::iter::once(&mut shape).chain(stroke.as_mut().map(|s| &mut s.shape)) {
            if let Some(part) = making.cut(shape, &clips, IDENTITY).map_err(named)? {
                *shape = part;
            }
        }
        then(Placed { id: p.id.clone(), d, cmds, matrix: m, edited: edit.is_some(), shape, fill, opacity: edit.and_then(|e| e.opacity).unwrap_or(p.opacity), even_odd: p.even_odd, stroke, clips, cuts: Cuts::default(), folds: p.folds.clone() });
    }
    Ok(())
}

// ------------------------------------------------------------------ attributes

/// `#rgb`, `#rrggbb`, `rgb(r, g, b)` with whole numbers, `black`, `white`. `Ok(None)` is `none`.
pub fn parse_fill(value: &str) -> Result<Option<[u8; 3]>> {
    let v = value.trim();
    let hex = |s: &str| u8::from_str_radix(s, 16).ok();
    let color = match v.to_ascii_lowercase().as_str() {
        "none" => return Ok(None),
        "black" => Some([0, 0, 0]),
        "white" => Some([255, 255, 255]),
        s if s.starts_with('#') && s.len() == 7 && s.is_ascii() => hex(&s[1..3]).zip(hex(&s[3..5])).zip(hex(&s[5..7])).map(|((r, g), b)| [r, g, b]),
        s if s.starts_with('#') && s.len() == 4 && s.is_ascii() => hex(&s[1..2]).zip(hex(&s[2..3])).zip(hex(&s[3..4])).map(|((r, g), b)| [r * 17, g * 17, b * 17]),
        s if s.starts_with("rgb(") && s.ends_with(')') => {
            let parts: Vec<Option<u8>> = s[4..s.len() - 1].split(',').map(|p| p.trim().parse::<u8>().ok()).collect();
            match parts.as_slice() {
                [Some(r), Some(g), Some(b)] => Some([*r, *g, *b]),
                _ => None,
            }
        }
        _ => None,
    };
    color.map(Some).ok_or_else(|| unsupported(format!("fill {v:?} is not supported; use #rrggbb, #rgb, rgb(r, g, b), black, white or none")))
}

pub fn fill_text(fill: Option<[u8; 3]>) -> String {
    match fill {
        Some([r, g, b]) => format!("#{r:02x}{g:02x}{b:02x}"),
        None => "none".into(),
    }
}

/// The viewBox on the canvas for a layer at `(x, y)` with `scale`.
pub fn view_rect(doc: &Doc, x: f64, y: f64, scale: f64) -> Rect {
    Rect { x0: x, y0: y, x1: x + doc.view[2] * scale, y1: y + doc.view[3] * scale }
}

/// viewBox units to canvas pixels.
/// A shape as an SVG file of its own: `d` filled with `fill`, in a viewBox
/// that is its box. Returns the file and that box's corner.
pub fn file_of(d: &str, fill: &str) -> Result<(String, (f64, f64))> {
    let Some([r, g, b]) = parse_fill(fill)? else { return Err(invalid("a path with fill none draws nothing: give it a colour")) };
    let bounds = shape(&parse_path(d)?, IDENTITY)?.bounds;
    let (w, h) = (bounds.x1 - bounds.x0, bounds.y1 - bounds.y0);
    if !(w > 0.0 && h > 0.0) {
        return Err(invalid("the path encloses nothing: a fill needs an area, so give a thin shape instead of a line"));
    }
    // Checked above, `d` has nothing in it but commands and numbers.
    let file = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{} {} {w} {h}\"><path id=\"path\" d=\"{d}\" fill=\"#{r:02x}{g:02x}{b:02x}\"/></svg>\n", bounds.x0, bounds.y0);
    Ok((file, (bounds.x0, bounds.y0)))
}

pub fn placement(doc: &Doc, x: f64, y: f64, scale: f64) -> Affine {
    [scale, 0.0, 0.0, scale, x - doc.view[0] * scale, y - doc.view[1] * scale]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(d: &str) -> Rect {
        shape(&parse_path(d).unwrap(), IDENTITY).unwrap().bounds
    }

    #[test]
    fn path_data_grammar() {
        // Relative commands, implicit repeats, numbers that touch, and H/V.
        let a = parse_path("M10-20l5,5 5-5zm.5.5h1v1h-1z").unwrap();
        assert_eq!(a[..4], [Cmd::Move(10.0, -20.0), Cmd::Line(15.0, -15.0), Cmd::Line(20.0, -20.0), Cmd::Close]);
        assert_eq!(a[4..], [Cmd::Move(10.5, -19.5), Cmd::Line(11.5, -19.5), Cmd::Line(11.5, -18.5), Cmd::Line(10.5, -18.5), Cmd::Close]);
        // Smooth curves reflect the previous control point, and only of the same family.
        let s = parse_path("M0 0C0 10 10 10 10 0S20-10 20 0T30 0").unwrap();
        assert_eq!(s[2], Cmd::Cubic(10.0, -10.0, 20.0, -10.0, 20.0, 0.0));
        assert_eq!(s[3], Cmd::Quad(20.0, 0.0, 30.0, 0.0), "T after a cubic has nothing to reflect");
        for bad in ["", "L1 1", "M1", "M1 1 2", "M0 0 X", "M0 0 A1 1 0 2 0 1 1", "M0 0 L1e999 0", "Z"] {
            assert_eq!(parse_path(bad).unwrap_err().code, Code::InvalidRequest, "{bad:?}");
        }
    }

    #[test]
    fn arcs_trace_the_ellipse() {
        // Two half circles of radius 50 around (50, 50), with flags packed against the numbers.
        let b = bounds("M0 50A50 50 0 11100 50A50 50 0 110 50Z");
        for (got, want) in [(b.x0, 0.0), (b.y0, 0.0), (b.x1, 100.0), (b.y1, 100.0)] {
            assert!((got - want).abs() < 0.03, "{b:?}");
        }
        // Every flattened point is on the circle to well within the flattening tolerance.
        let s = shape(&parse_path("M0 50A50 50 0 1 1 100 50A50 50 0 1 1 0 50Z").unwrap(), IDENTITY).unwrap();
        for seg in &s.segs {
            let r = (seg[0] - 50.0).hypot(seg[1] - 50.0);
            assert!((r - 50.0).abs() < 0.03, "radius {r}");
        }
        // Radii too small to reach are scaled up, and a rotated ellipse keeps its end point.
        let small = parse_path("M0 0A1 1 30 0 1 10 0").unwrap();
        assert!(matches!(small.last(), Some(Cmd::Cubic(.., x, y)) if *x == 10.0 && *y == 0.0));
    }

    #[test]
    fn groups_pass_on_transform_fill_and_rule() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50">
            <title>mark</title>
            <g transform="translate(10 5) scale(2)" fill="#f00" fill-rule="evenodd">
                <path id="a" d="M0 0h10v10h-10z"/>
                <path d="M0 0h1v1z" style="fill: rgb(0, 128, 255); fill-opacity: 0.5" opacity="0.5"/>
                <g fill="none"><path id="c.1" d="M0 0h1v1z"/></g>
            </g>
        </svg>"##;
        let doc = parse(svg).unwrap();
        assert_eq!(doc.view, [0.0, 0.0, 100.0, 50.0]);
        assert_eq!(doc.paths.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["a", "path-2", "c.1"]);
        assert_eq!(doc.paths[0].transform, [2.0, 0.0, 0.0, 2.0, 10.0, 5.0]);
        assert_eq!((doc.paths[0].fill.clone(), doc.paths[0].even_odd), (Some(Ink::Color([255, 0, 0])), true));
        assert_eq!((doc.paths[1].fill.clone(), doc.paths[1].opacity), (Some(Ink::Color([0, 128, 255])), 0.25));
        assert_eq!(doc.paths[2].fill, None);
        let b = shape(&parse_path(&doc.paths[0].d).unwrap(), compose(placement(&doc, 100.0, 200.0, 3.0), doc.paths[0].transform)).unwrap().bounds;
        assert_eq!(b, Rect { x0: 130.0, y0: 215.0, x1: 190.0, y1: 275.0 });
    }

    #[test]
    fn caps_joins_and_dashes_are_read_and_passed_on() {
        let of = |inner: &str| parse(format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">{inner}</svg>"##).as_bytes()).unwrap().paths.into_iter().map(|p| p.stroke.unwrap()).collect::<Vec<_>>();
        let all = of(r##"<g stroke="#000" stroke-linecap="round" stroke-linejoin="round" stroke-dasharray="4, 2 1px" stroke-dashoffset="-3"><path d="M0 0h9"/><path d="M0 0h9" style="stroke-linecap:square;stroke-linejoin:bevel;stroke-dasharray:none"/></g><path d="M0 0h9" stroke="#000" stroke-miterlimit="7"/>"##);
        assert_eq!((all[0].cap, all[0].join, &all[0].dashes[..], all[0].dash_offset), (Cap::Round, Join::Round, &[4.0, 2.0, 1.0, 4.0, 2.0, 1.0][..], -3.0));
        assert_eq!((all[1].cap, all[1].join, all[1].dashes.len()), (Cap::Square, Join::Bevel, 0));
        assert_eq!((all[2].cap, all[2].join, all[2].dashes.len()), (Cap::Butt, Join::Miter(7.0), 0));
        // What an SVG was taken with before stays taken: without dashes nobody reads these.
        let old = of(r##"<path d="M0 0h9" stroke="#000" stroke-dasharray="none" stroke-dashoffset="1em" pathLength="x"/><path d="M0 0h9" stroke="#000" stroke-dasharray="0 0" stroke-dashoffset="5%"/>"##);
        assert!(old.iter().all(|s| s.dashes.is_empty() && s.dash_offset == 0.0 && s.path_length.is_none()));
    }

    /// Dashes are as long as the path's own units are large, begin where the offset says, and count in `pathLength`.
    #[test]
    fn dashes_are_placed_with_their_path() {
        let ink = |more: &str| {
            let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 10"><path d="M0 5h100" fill="none" stroke="#000" stroke-width="2" {more}/></svg>"##);
            let v = Vector { kind: crate::contract::VectorKind::Vector, id: "v".into(), svg: String::new(), x: 0.0, y: 0.0, scale: 2.0, opacity: 1.0, paths: Vec::new(), motion: None, figure: None, staging: Default::default() };
            place(&parse(svg.as_bytes()).unwrap(), &v).map(|p| {
                let s = p[0].stroke.as_ref().unwrap();
                let edges = |shape: &Shape| {
                    let mut xs: Vec<f64> = shape.segs.iter().map(|s| s[0]).collect();
                    xs.sort_by(f64::total_cmp);
                    xs.dedup();
                    xs
                };
                (edges(&s.shape), edges(&p[0].drawn(100.0, &mut Making::frame()).unwrap()))
            })
        };
        assert_eq!(ink(r##"stroke-dasharray="30 20""##).unwrap(), (vec![0.0, 60.0, 100.0, 160.0], vec![0.0, 60.0]));
        assert_eq!(ink(r##"stroke-dasharray="30 20" stroke-dashoffset="10""##).unwrap(), (vec![0.0, 40.0, 80.0, 140.0, 180.0, 200.0], vec![0.0, 40.0, 80.0, 100.0]));
        assert_eq!(ink(r##"stroke-dasharray="30 20" stroke-dashoffset="-10""##).unwrap().0, [20.0, 80.0, 120.0, 180.0]);
        assert_eq!(ink(r##"stroke-dasharray=".5 .25" pathLength="1""##).unwrap().0, [0.0, 100.0, 150.0, 200.0]);
        let e = ink(r##"stroke-dasharray=".0001""##).unwrap_err();
        assert!(e.code == Code::Unsupported && e.message.contains("path-1") && e.message.contains("more than 100000 dashes"), "{e}");
    }

    /// A drawing that moves is cut once for each doubling of its size, and one clip path is worked out
    /// once for all it cuts: after that a frame only carries what is left along.
    #[test]
    fn a_cut_is_made_once_while_a_layer_moves() {
        let rects: String = (0..200).map(|i| format!(r##"<rect x="{}" y="{}" width="9" height="9" stroke="red"/>"##, i % 20 * 10, i / 20 * 10)).collect();
        let curves: String = (0..300).map(|i| format!("M{} {}c9 -9 30 40 60 0z", i % 20 * 10, i / 20 * 7)).collect();
        let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100"><clipPath id="c"><path d="{curves}"/></clipPath><g clip-path="url(#c)">{rects}</g></svg>"##);
        let v = Vector { kind: crate::contract::VectorKind::Vector, id: "v".into(), svg: String::new(), x: 0.0, y: 0.0, scale: 1.0, opacity: 1.0, paths: Vec::new(), motion: None, figure: None, staging: Default::default() };
        let placed = place(&parse(svg.as_bytes()).unwrap(), &v).unwrap();
        let frame = |scale: f64, turned: f64| {
            let mut making = Making::frame();
            let pose = Pose::moved((0.0, 0.0), (100.0, 50.0), (5.0 * turned, 0.0), (scale, scale), turned);
            for p in &placed {
                p.fill_at(&pose, None, &mut making).unwrap();
                p.stroke_at(&pose, 1.0, None, &mut making).unwrap();
            }
            (making.clips.len(), making.work.done().0)
        };
        let first = frame(1.1, 0.0);
        assert_eq!(first.0, 1, "one clip path for 200 fills and 200 strokes");
        for i in 1..20 {
            let next = frame(1.1 + i as f64 * 0.04, i as f64);
            assert!(next.0 == 0 && next.1 * 4 < first.1, "{i}: {next:?} after {first:?}");
        }
        assert_eq!(frame(2.5, 0.0).0, 1, "twice as large it is cut again");
        assert_eq!(frame(3.9, 9.0).0, 0);
    }

    #[test]
    fn what_cannot_be_drawn_is_refused_by_name() {
        let wrap = |inner: &str| format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">{inner}</svg>"##);
        let ok = r##"<path d="M0 0h1v1z"/>"##;
        for (inner, needle) in [
            (r##"<text>hi</text>"##, "<text>"),
            (r##"<use href="#a"/>"##, "#a, which is not in the file"),
            (r##"<image href="a.png"/>"##, "<image>"),
            (r##"<path d="M0 0h1v1z" stroke="#000" stroke-dasharray="4 50%"/>"##, "stroke-dasharray"),
            (r##"<path d="M0 0h1v1z" stroke="#000" stroke-dasharray="4 -2"/>"##, "stroke-dasharray"),
            (r##"<path d="M0 0h1v1z" stroke="#000" stroke-dasharray="4" stroke-dashoffset="1em"/>"##, "stroke-dashoffset"),
            (r##"<path d="M0 0h1v1z" stroke="#000" stroke-dasharray="4" pathLength="0"/>"##, "pathLength"),
            (r##"<path d="M0 0h1v1z" style="stroke:#000;stroke-linejoin:arcs;fill:none"/>"##, "stroke-linejoin"),
            (r##"<path d="M0 0h1v1z" stroke="#000" stroke-linecap="triangle"/>"##, "stroke-linecap"),
            (r##"<path d="M0 0h1v1z" stroke="url(#g)"/>"##, "#g, which is not in the file"),
            (r##"<path d="M0 0h1v1z" stroke="#000" stroke-width="2em"/>"##, "stroke-width"),
            (r##"<path d="M0 0h1v1z" fill="url(#g)"/>"##, "#g, which is not in the file"),
            (r##"<path d="M0 0h1v1z" clip-path="url(#c)"/>"##, "clip-path"),
            (r##"<path d="M0 0h1v1z" filter="url(#f)"/>"##, "filter"),
            (r##"<path d="M0 0h1v1z"><animate attributeName="d"/></path>"##, "child elements"),
        ] {
            let e = parse(wrap(inner).as_bytes()).unwrap_err();
            assert_eq!(e.code, Code::Unsupported, "{inner}: {e}");
            assert!(e.message.contains(needle), "{inner}: {}", e.message);
            assert!(e.message.contains("line 1"), "the error says where: {}", e.message);
        }
        for (svg, needle) in [
            (wrap(""), "no <path>"),
            (wrap(r##"<path id="a" d="M0 0h1v1z"/><path id="a" d="M0 0h1v1z"/>"##), "share the id"),
            (wrap(r##"<path d="M0 0 L"/>"##), "path data is not valid"),
            (wrap(r##"<path/>"##), "no d attribute"),
            (wrap(r##"<path d="M0 0h1v1z" transform="spin(3)"/>"##), "transform"),
            (r##"<svg viewBox="0 0 0 10"><path d="M0 0h1v1z"/></svg>"##.to_string(), "viewBox"),
            ("<html/>".to_string(), "not <svg>"),
            ("<svg".to_string(), "well-formed"),
        ] {
            let e = parse(svg.as_bytes()).unwrap_err();
            assert_eq!(e.code, Code::InvalidRequest, "{svg}: {e}");
            assert!(e.message.contains(needle), "{svg}: {}", e.message);
        }
        // Harmless values and sizes are fine.
        parse(wrap(&format!(r##"<defs/><g stroke="none" display="inline">{ok}</g>"##)).as_bytes()).unwrap();
        assert_eq!(parse(format!(r##"<svg width="24px" height="12">{ok}</svg>"##).as_bytes()).unwrap().view, [0.0, 0.0, 24.0, 12.0]);
        assert_eq!(parse(format!(r##"<svg width="2cm" height="12">{ok}</svg>"##).as_bytes()).unwrap_err().code, Code::Unsupported);
        let many = wrap(&ok.repeat(MAX_PATHS + 1));
        assert!(parse(many.as_bytes()).unwrap_err().message.contains("more than 1000 paths"));
    }
}
