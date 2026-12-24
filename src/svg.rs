//! A strict SVG subset: filled and stroked paths. Everything the renderer
//! cannot draw exactly is refused by name, so an imported file never looks
//! different from what it says.
//!
//! Accepted: `<svg>` with a `viewBox` (or unitless/px `width` and `height`),
//! `<g>`, `<path>`, the attributes `id`, `d`, `transform`, `fill`,
//! `fill-rule`, `fill-opacity`, `opacity` (on paths), `stroke`,
//! `stroke-width`, `stroke-opacity`, `stroke-linecap`, `stroke-linejoin`,
//! `stroke-miterlimit`, `stroke-dasharray` and `stroke-dashoffset`, and the
//! same properties in a `style` attribute; `pathLength` where a path is
//! dashed. `<title>`,
//! `<desc>`, `<metadata>` and an empty `<defs>` are skipped.

use crate::contract::{Code, Error, Rect, Result, Vector};
use crate::pose::Pose;
use crate::stroke::{self, Cap, Join, Pen, Polyline};
use crate::text::{Cmd, Shape, Xf, FLATTEN_TOL};

pub const MAX_SVG_BYTES: usize = 1024 * 1024;
pub const MAX_PATHS: usize = 1000;
/// Longest path data accepted in an edit.
pub const MAX_PATH_DATA: usize = 64 * 1024;
const MAX_DEPTH: usize = 32;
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

#[derive(Clone, Debug, PartialEq)]
pub struct SvgPath {
    /// The selector: the element's `id`, or `path-N` (1-based, document order).
    pub id: String,
    pub d: String,
    /// The path's own coordinates to viewBox units.
    pub transform: Affine,
    /// `None` is `fill="none"`.
    pub fill: Option<[u8; 3]>,
    /// `fill-opacity` times the path's `opacity`.
    pub opacity: f64,
    pub even_odd: bool,
    /// `None` is `stroke="none"`, the default.
    pub stroke: Option<Stroke>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub color: [u8; 3],
    /// In the path's own units.
    pub width: f64,
    /// `stroke-opacity` times the path's `opacity`.
    pub opacity: f64,
    pub cap: Cap,
    pub join: Join,
    /// On and off in turn, an even number, in the path's own units or, with
    /// `path_length`, in parts of that. Empty: no dashes.
    pub dashes: Vec<f64>,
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

/// Path commands moved into device space, with the number of line segments
/// they flatten to. Refuses more than [`MAX_SEGMENTS`].
fn device(cmds: &[Cmd], m: Affine) -> Result<Vec<Cmd>> {
    let moved = moved(cmds, m);
    // Count before flattening, with the flattener's own step rule.
    let steps = |deviation: f64| ((deviation / (8.0 * FLATTEN_TOL)).sqrt().ceil() as usize).clamp(1, 8192);
    let bend = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| (a.0 - 2.0 * b.0 + c.0).hypot(a.1 - 2.0 * b.1 + c.1);
    let (mut cur, mut segments) = ((0.0, 0.0), 0usize);
    for c in &moved {
        match *c {
            Cmd::Move(x, y) | Cmd::Line(x, y) => {
                segments += 1;
                cur = (x, y);
            }
            Cmd::Quad(x1, y1, x, y) => {
                segments += steps(2.0 * bend(cur, (x1, y1), (x, y)));
                cur = (x, y);
            }
            Cmd::Cubic(x1, y1, x2, y2, x, y) => {
                segments += steps(6.0 * bend(cur, (x1, y1), (x2, y2)).max(bend((x1, y1), (x2, y2), (x, y))));
                cur = (x, y);
            }
            Cmd::Close => segments += 1,
        }
    }
    if segments > MAX_SEGMENTS {
        return Err(unsupported(format!("the path would need {segments} line segments at this size; the limit is {MAX_SEGMENTS}. Use a smaller scale or a simpler path")));
    }
    Ok(moved)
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

fn outside(r: Rect, view: Rect) -> bool {
    !(r.x1 > view.x0 && r.x0 < view.x1 && r.y1 > view.y0 && r.y0 < view.y1)
}

/// A path's stroke on the canvas: its centre line, ready to be cut to a
/// length, and the outline of all of it.
pub struct PlacedStroke {
    pub color: [u8; 3],
    pub opacity: f64,
    /// In canvas pixels.
    pub pen: Pen,
    pub lines: Vec<Polyline>,
    /// Canvas pixels along `lines`.
    pub length: f64,
    /// The whole stroke.
    pub shape: Shape,
}

impl PlacedStroke {
    /// The outline of the first `drawn` pixels of the stroke.
    pub fn drawn(&self, drawn: f64) -> Shape {
        stroke::outline(stroke::trim(&self.lines, drawn), &self.pen)
    }
}

impl Placed {
    /// The path's fill as the layer's keys have it at a frame.
    pub fn fill_at(&self, pose: &Pose, view: Option<Rect>) -> Shape {
        shape_through(&self.cmds, compose(pose.map(), self.matrix), view)
    }

    /// The first `fraction` of the path's stroke, cut and outlined at rest and
    /// then carried along, so an uneven scale stretches the stroke with it.
    /// With `view`, nothing when none of it can reach that.
    pub fn stroke_at(&self, pose: &Pose, fraction: f64, view: Option<Rect>) -> Option<Shape> {
        let s = self.stroke.as_ref()?;
        let size = pose.size();
        // A mitre reaches out by its limit times half the width.
        let limit = if let Join::Miter(limit) = s.pen.join { limit.max(1.0) } else { 1.0 };
        let reach = s.pen.width * size * limit;
        let wide = |v: Rect| Rect { x0: v.x0 - reach, y0: v.y0 - reach, x1: v.x1 + reach, y1: v.y1 + reach };
        if view.is_some_and(|v| outside(hull(&moved(&self.cmds, compose(pose.map(), self.matrix))), wide(v))) {
            return Some(Shape::new());
        }
        let lines = stroke::flatten(&moved(&self.cmds, compose([size, 0.0, 0.0, size, 0.0, 0.0], self.matrix)));
        let lines = if fraction >= 1.0 { lines } else { stroke::trim(&lines, fraction * stroke::length(&lines)) };
        Some(stroke::outline_through(lines, &s.pen.sized(size), pose.map_sized()))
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
    pub fill: Option<[u8; 3]>,
    pub opacity: f64,
    pub even_odd: bool,
    /// Painted over the fill.
    pub stroke: Option<PlacedStroke>,
}

/// The stroke of `cmds` under `m`. A stroke keeps one width all the way
/// round, so `m` may move, turn, mirror and scale evenly, and nothing else.
fn place_stroke(cmds: &[Cmd], m: Affine, s: &Stroke) -> Result<PlacedStroke> {
    let (a, b, c, d) = (m[0], m[1], m[2], m[3]);
    let (len_x, len_y) = (a * a + b * b, c * c + d * d);
    let even = (len_x - len_y).abs() <= 1.0e-9 * len_x.max(len_y) && (a * c + b * d).abs() <= 1.0e-9 * len_x.max(len_y);
    if !even {
        return Err(unsupported("a stroke under a transform that skews or scales unevenly is not supported; its width would vary. Convert the stroke to a filled path"));
    }
    let size = len_x.sqrt();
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
    let shape = stroke::outline(lines.clone(), &pen);
    Ok(PlacedStroke { color: s.color, opacity: s.opacity, pen, length, lines, shape })
}

/// Every path of `doc` as `v` places and edits it, in paint order.
pub fn place(doc: &Doc, v: &Vector) -> Result<Vec<Placed>> {
    let to_canvas = placement(doc, v.x, v.y, v.scale);
    let mut out = Vec::with_capacity(doc.paths.len());
    for p in &doc.paths {
        let edit = v.paths.iter().find(|e| e.path == p.id);
        let d = edit.and_then(|e| e.d.clone()).unwrap_or_else(|| p.d.clone());
        let fill = match edit.and_then(|e| e.fill.as_deref()) {
            Some(fill) => parse_fill(fill)?,
            None => p.fill,
        };
        let named = |mut e: Error| {
            e.message = format!("path {:?}: {}", p.id, e.message);
            e
        };
        let (cmds, m) = (parse_path(&d)?, compose(to_canvas, p.transform));
        let shape = shape(&cmds, m).map_err(named)?;
        let stroke = match &p.stroke {
            Some(s) if s.width > 0.0 => Some(place_stroke(&cmds, m, s).map_err(named)?),
            _ => None,
        };
        out.push(Placed { id: p.id.clone(), d, cmds, matrix: m, edited: edit.is_some(), shape, fill, opacity: edit.and_then(|e| e.opacity).unwrap_or(p.opacity), even_odd: p.even_odd, stroke });
    }
    Ok(out)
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

fn parse_transform(value: &str) -> Result<Affine> {
    let bad = || invalid(format!("transform {value:?} is not valid"));
    let mut m = IDENTITY;
    let mut rest = value.trim();
    while !rest.is_empty() {
        let open = rest.find('(').ok_or_else(bad)?;
        let close = rest.find(')').ok_or_else(bad)?;
        if close < open {
            return Err(bad());
        }
        let name = rest[..open].trim();
        let mut sc = Scan::new(&rest[open + 1..close]);
        let mut args = Vec::new();
        while !sc.done() {
            args.push(sc.number().ok_or_else(bad)?);
        }
        let t = match (name, args.as_slice()) {
            ("matrix", [a, b, c, d, e, f]) => [*a, *b, *c, *d, *e, *f],
            ("translate", [x]) => [1.0, 0.0, 0.0, 1.0, *x, 0.0],
            ("translate", [x, y]) => [1.0, 0.0, 0.0, 1.0, *x, *y],
            ("scale", [s]) => [*s, 0.0, 0.0, *s, 0.0, 0.0],
            ("scale", [x, y]) => [*x, 0.0, 0.0, *y, 0.0, 0.0],
            ("rotate", [a]) | ("rotate", [a, _, _]) => {
                let (s, c) = a.to_radians().sin_cos();
                let r = [c, s, -s, c, 0.0, 0.0];
                match args.as_slice() {
                    [_, cx, cy] => compose([1.0, 0.0, 0.0, 1.0, *cx, *cy], compose(r, [1.0, 0.0, 0.0, 1.0, -cx, -cy])),
                    _ => r,
                }
            }
            ("skewX", [a]) => [1.0, 0.0, a.to_radians().tan(), 1.0, 0.0, 0.0],
            ("skewY", [a]) => [1.0, a.to_radians().tan(), 0.0, 1.0, 0.0, 0.0],
            _ => return Err(bad()),
        };
        m = compose(m, t);
        rest = rest[close + 1..].trim_start_matches(|c: char| c.is_whitespace() || c == ',');
    }
    if m.iter().any(|v| !v.is_finite()) {
        return Err(bad());
    }
    Ok(m)
}

/// Properties that pass from a group to what it contains.
#[derive(Clone)]
struct Inherited {
    transform: Affine,
    fill: Option<[u8; 3]>,
    fill_opacity: f64,
    even_odd: bool,
    stroke: Option<[u8; 3]>,
    stroke_width: f64,
    stroke_opacity: f64,
    cap: Cap,
    corner: Corner,
    miter_limit: f64,
    dashes: Vec<f64>,
    /// As it is written: nothing reads it where there are no dashes.
    dash_offset: String,
}

#[derive(Clone, Copy)]
enum Corner {
    Miter,
    Round,
    Bevel,
}

/// A length in user units: a plain number or one of px.
fn user_units(value: &str) -> Option<f64> {
    let v = value.trim();
    v.strip_suffix("px").unwrap_or(v).trim_end().parse::<f64>().ok().filter(|v| v.is_finite() && v.abs() <= 1.0e6)
}

/// `stroke-dasharray`, an odd list twice over; none where nothing is off.
fn parse_dashes(value: &str) -> Option<Vec<f64>> {
    if value == "none" {
        return Some(Vec::new());
    }
    let mut dashes = value.split(',').flat_map(|part| if part.trim().is_empty() { vec![""] } else { part.split_whitespace().collect() }).map(|v| user_units(v).filter(|v| *v >= 0.0)).collect::<Option<Vec<f64>>>()?;
    if dashes.len() % 2 == 1 {
        dashes.extend(dashes.clone());
    }
    if dashes.iter().sum::<f64>() == 0.0 {
        dashes.clear();
    }
    Some(dashes)
}

/// Presentation attributes and `style` properties that would change the
/// picture and are not drawn. `(name, the one value that is harmless)`.
const REFUSED: &[(&str, &str)] = &[
    ("clip-path", "none"),
    ("mask", "none"),
    ("filter", "none"),
    ("marker", "none"),
    ("marker-start", "none"),
    ("marker-mid", "none"),
    ("marker-end", "none"),
    ("display", "inline"),
    ("visibility", "visible"),
    ("mix-blend-mode", "normal"),
    ("isolation", "auto"),
    ("vector-effect", "none"),
    ("paint-order", "normal"),
];

fn is_selector(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
}

pub fn parse(bytes: &[u8]) -> Result<Doc> {
    if bytes.len() > MAX_SVG_BYTES {
        return Err(invalid(format!("the SVG is {} bytes; the limit is {MAX_SVG_BYTES}", bytes.len())));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| invalid("the SVG is not UTF-8 text"))?;
    let doc = roxmltree::Document::parse(text).map_err(|e| invalid(format!("the SVG is not well-formed XML: {e}")))?;
    let root = doc.root_element();
    let place = |node: roxmltree::Node| {
        let p = doc.text_pos_at(node.range().start);
        format!("line {}, column {}", p.row, p.col)
    };
    if root.tag_name().name() != "svg" {
        return Err(invalid(format!("the root element is <{}>, not <svg>", root.tag_name().name())));
    }
    let view = match root.attribute("viewBox") {
        Some(vb) => {
            let mut sc = Scan::new(vb);
            let v: Vec<f64> = std::iter::from_fn(|| sc.number()).collect();
            match (v.as_slice(), sc.done()) {
                ([x, y, w, h], true) if *w > 0.0 && *h > 0.0 => [*x, *y, *w, *h],
                _ => return Err(invalid(format!("viewBox {vb:?} is not four numbers with a positive width and height"))),
            }
        }
        None => {
            let length = |name: &str| -> Result<f64> {
                let raw = root.attribute(name).ok_or_else(|| unsupported(format!("the <svg> has no viewBox and no {name}; add viewBox=\"0 0 W H\"")))?;
                let number = raw.trim().strip_suffix("px").unwrap_or(raw.trim());
                match number.parse::<f64>() {
                    Ok(v) if v.is_finite() && v > 0.0 => Ok(v),
                    _ => Err(unsupported(format!("{name}={raw:?} needs a viewBox: only plain numbers and px are read as a size"))),
                }
            };
            [0.0, 0.0, length("width")?, length("height")?]
        }
    };
    if let Some(par) = root.attribute("preserveAspectRatio") {
        if par.trim() != "xMidYMid meet" && par.trim() != "xMidYMid" {
            return Err(unsupported(format!("preserveAspectRatio={par:?} is not supported; the layer's scale is always uniform")));
        }
    }

    let mut paths: Vec<SvgPath> = Vec::new();
    let mut unnamed: Vec<usize> = Vec::new();
    let top = Inherited { transform: IDENTITY, fill: Some([0, 0, 0]), fill_opacity: 1.0, even_odd: false, stroke: None, stroke_width: 1.0, stroke_opacity: 1.0, cap: Cap::Butt, corner: Corner::Miter, miter_limit: 4.0, dashes: Vec::new(), dash_offset: "0".into() };
    // (node, what it inherits, depth); children are pushed in reverse to keep document order.
    let mut stack: Vec<(roxmltree::Node, Inherited, usize)> = vec![(root, top, 0)];
    while let Some((node, parent, depth)) = stack.pop() {
        let name = node.tag_name().name();
        let here = place(node);
        if depth > MAX_DEPTH {
            return Err(invalid(format!("elements are nested more than {MAX_DEPTH} deep at {here}")));
        }
        match name {
            "svg" if depth == 0 => {}
            "g" | "path" => {}
            "title" | "desc" | "metadata" => continue,
            "defs" if !node.children().any(|c| c.is_element()) => continue,
            other => {
                let hint = match other {
                    "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" => "; convert shapes to <path> before importing",
                    "text" | "tspan" => "; convert text to outlines, or use a text layer",
                    "defs" | "linearGradient" | "radialGradient" | "pattern" | "clipPath" | "mask" | "filter" | "use" | "symbol" | "style" | "image" => "; only plain filled paths are drawn",
                    _ => "",
                };
                return Err(unsupported(format!("<{other}> at {here} is not supported{hint}")));
            }
        }
        // Attributes first, then `style`, which wins as it does in a browser.
        let mut props: Vec<(String, String)> = node.attributes().filter(|a| a.namespace().is_none()).map(|a| (a.name().to_string(), a.value().to_string())).collect();
        if let Some(style) = node.attribute("style") {
            for declaration in style.split(';').filter(|d| !d.trim().is_empty()) {
                let (key, value) = declaration.split_once(':').ok_or_else(|| invalid(format!("style {style:?} at {here} is not valid")))?;
                props.push((key.trim().to_string(), value.trim().to_string()));
            }
        }
        let mut own = parent.clone();
        let (mut transform, mut opacity) = (IDENTITY, 1.0f64);
        let unit = |key: &str, value: &str| -> Result<f64> {
            match value.trim().parse::<f64>() {
                Ok(v) if (0.0..=1.0).contains(&v) => Ok(v),
                _ => Err(unsupported(format!("{key}={value:?} at {here} is not a number from 0 to 1"))),
            }
        };
        for (key, value) in &props {
            let value = value.trim();
            if let Some((_, harmless)) = REFUSED.iter().find(|(name, _)| name == key) {
                if value != *harmless {
                    return Err(unsupported(format!("{key}={value:?} on <{name}> at {here} is not supported; nothing is clipped, masked or filtered")));
                }
                continue;
            }
            match key.as_str() {
                "fill" => own.fill = parse_fill(value).map_err(|e| unsupported(format!("{} (on <{name}> at {here})", e.message)))?,
                "fill-opacity" => own.fill_opacity = unit(key, value)?,
                "stroke" => own.stroke = parse_fill(value).map_err(|e| unsupported(format!("{} (stroke on <{name}> at {here})", e.message.replacen("fill ", "", 1))))?,
                "stroke-opacity" => own.stroke_opacity = unit(key, value)?,
                "stroke-width" => {
                    own.stroke_width = match value.strip_suffix("px").unwrap_or(value).trim().parse::<f64>() {
                        Ok(v) if v.is_finite() && (0.0..=1.0e6).contains(&v) => v,
                        _ => return Err(unsupported(format!("stroke-width={value:?} at {here} is not a plain number of user units"))),
                    }
                }
                "stroke-miterlimit" => {
                    own.miter_limit = match value.parse::<f64>() {
                        Ok(v) if v.is_finite() && (1.0..=1.0e6).contains(&v) => v,
                        _ => return Err(unsupported(format!("stroke-miterlimit={value:?} at {here} is not a number of at least 1"))),
                    }
                }
                "stroke-linecap" => {
                    own.cap = match value {
                        "butt" => Cap::Butt,
                        "round" => Cap::Round,
                        "square" => Cap::Square,
                        _ => return Err(unsupported(format!("stroke-linecap={value:?} at {here} is not butt, round or square"))),
                    }
                }
                "stroke-linejoin" => {
                    own.corner = match value {
                        "miter" => Corner::Miter,
                        "round" => Corner::Round,
                        "bevel" => Corner::Bevel,
                        _ => return Err(unsupported(format!("stroke-linejoin={value:?} at {here} is not miter, round or bevel"))),
                    }
                }
                "stroke-dasharray" => own.dashes = parse_dashes(value).ok_or_else(|| unsupported(format!("stroke-dasharray={value:?} at {here} is not none or a list of plain numbers of user units, none below 0")))?,
                "stroke-dashoffset" => own.dash_offset = value.to_string(),
                "fill-rule" => {
                    own.even_odd = match value {
                        "evenodd" => true,
                        "nonzero" => false,
                        _ => return Err(unsupported(format!("fill-rule={value:?} at {here} is not nonzero or evenodd"))),
                    }
                }
                "opacity" => opacity = unit(key, value)?,
                "transform" => transform = parse_transform(value).map_err(|e| invalid(format!("{} (at {here})", e.message)))?,
                _ => {} // ids, classes, sizes on the root, editor metadata: nothing that changes a fill
            }
        }
        own.transform = compose(parent.transform, transform);
        if name == "path" {
            if node.children().any(|c| c.is_element()) {
                return Err(unsupported(format!("<path> at {here} has child elements (animation is not supported)")));
            }
            let d = node.attribute("d").ok_or_else(|| invalid(format!("<path> at {here} has no d attribute")))?;
            parse_path(d).map_err(|e| invalid(format!("<path> at {here}: {}", e.message)))?;
            if paths.len() == MAX_PATHS {
                return Err(invalid(format!("the SVG has more than {MAX_PATHS} paths")));
            }
            let id = node.attribute("id").filter(|id| is_selector(id)).map(str::to_string);
            if id.is_none() {
                unnamed.push(paths.len());
            }
            // Both were let pass before there were dashes, whatever they said.
            let (mut dash_offset, mut path_length) = (0.0, None);
            if own.stroke.is_some() && !own.dashes.is_empty() {
                dash_offset = user_units(&own.dash_offset).ok_or_else(|| unsupported(format!("stroke-dashoffset={:?} at {here} is not a plain number of user units", own.dash_offset)))?;
                path_length = match node.attribute("pathLength") {
                    Some(raw) => Some(raw.trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0).ok_or_else(|| unsupported(format!("pathLength={raw:?} at {here} is not a number above 0")))?),
                    None => None,
                };
            }
            let join = match own.corner {
                Corner::Miter => Join::Miter(own.miter_limit),
                Corner::Round => Join::Round,
                Corner::Bevel => Join::Bevel,
            };
            let stroke = own.stroke.map(|color| Stroke { color, width: own.stroke_width, opacity: own.stroke_opacity * opacity, cap: own.cap, join, dashes: own.dashes, dash_offset, path_length });
            paths.push(SvgPath { id: id.unwrap_or_default(), d: d.to_string(), transform: own.transform, fill: own.fill, opacity: own.fill_opacity * opacity, even_odd: own.even_odd, stroke });
        } else {
            if opacity != 1.0 {
                return Err(unsupported(format!("opacity={opacity} on <{name}> at {here} is not supported: group opacity needs its own compositing pass. Put opacity on the paths")));
            }
            let children: Vec<_> = node.children().filter(|c| c.is_element()).collect();
            if node.children().any(|c| c.is_text() && c.text().is_some_and(|t| !t.trim().is_empty())) {
                return Err(unsupported(format!("<{name}> at {here} contains text")));
            }
            stack.extend(children.into_iter().rev().map(|c| (c, own.clone(), depth + 1)));
        }
    }
    for index in unnamed {
        paths[index].id = format!("path-{}", index + 1);
    }
    let mut seen = std::collections::BTreeSet::new();
    for p in &paths {
        if !seen.insert(p.id.as_str()) {
            return Err(invalid(format!("two paths share the id {:?}; path ids must be unique to be selectable", p.id)));
        }
    }
    if paths.is_empty() {
        return Err(invalid("the SVG has no <path> to draw"));
    }
    Ok(Doc { view, paths })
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
        assert_eq!((doc.paths[0].fill, doc.paths[0].even_odd), (Some([255, 0, 0]), true));
        assert_eq!((doc.paths[1].fill, doc.paths[1].opacity), (Some([0, 128, 255]), 0.25));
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
            let v = Vector { kind: crate::contract::VectorKind::Vector, id: "v".into(), svg: String::new(), x: 0.0, y: 0.0, scale: 2.0, opacity: 1.0, paths: Vec::new(), motion: None, staging: Default::default() };
            place(&parse(svg.as_bytes()).unwrap(), &v).map(|p| {
                let s = p[0].stroke.as_ref().unwrap();
                let edges = |shape: &Shape| {
                    let mut xs: Vec<f64> = shape.segs.iter().map(|s| s[0]).collect();
                    xs.sort_by(f64::total_cmp);
                    xs.dedup();
                    xs
                };
                (edges(&s.shape), edges(&s.drawn(100.0)))
            })
        };
        assert_eq!(ink(r##"stroke-dasharray="30 20""##).unwrap(), (vec![0.0, 60.0, 100.0, 160.0], vec![0.0, 60.0]));
        assert_eq!(ink(r##"stroke-dasharray="30 20" stroke-dashoffset="10""##).unwrap(), (vec![0.0, 40.0, 80.0, 140.0, 180.0, 200.0], vec![0.0, 40.0, 80.0, 100.0]));
        assert_eq!(ink(r##"stroke-dasharray="30 20" stroke-dashoffset="-10""##).unwrap().0, [20.0, 80.0, 120.0, 180.0]);
        assert_eq!(ink(r##"stroke-dasharray=".5 .25" pathLength="1""##).unwrap().0, [0.0, 100.0, 150.0, 200.0]);
        let e = ink(r##"stroke-dasharray=".0001""##).unwrap_err();
        assert!(e.code == Code::Unsupported && e.message.contains("path-1") && e.message.contains("more than 100000 dashes"), "{e}");
    }

    #[test]
    fn what_cannot_be_drawn_is_refused_by_name() {
        let wrap = |inner: &str| format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">{inner}</svg>"##);
        let ok = r##"<path d="M0 0h1v1z"/>"##;
        for (inner, needle) in [
            (r##"<rect width="1" height="1"/>"##, "<rect>"),
            (r##"<circle r="1"/>"##, "<circle>"),
            (r##"<text>hi</text>"##, "<text>"),
            (r##"<use href="#a"/>"##, "<use>"),
            (r##"<style>path{fill:red}</style>"##, "<style>"),
            (r##"<defs><linearGradient id="g"/></defs>"##, "<defs>"),
            (r##"<image href="a.png"/>"##, "<image>"),
            (r##"<path d="M0 0h1v1z" stroke="#000" stroke-dasharray="4 50%"/>"##, "stroke-dasharray"),
            (r##"<path d="M0 0h1v1z" stroke="#000" stroke-dasharray="4 -2"/>"##, "stroke-dasharray"),
            (r##"<path d="M0 0h1v1z" stroke="#000" stroke-dasharray="4" stroke-dashoffset="1em"/>"##, "stroke-dashoffset"),
            (r##"<path d="M0 0h1v1z" stroke="#000" stroke-dasharray="4" pathLength="0"/>"##, "pathLength"),
            (r##"<path d="M0 0h1v1z" style="stroke:#000;stroke-linejoin:arcs;fill:none"/>"##, "stroke-linejoin"),
            (r##"<path d="M0 0h1v1z" stroke="#000" stroke-linecap="triangle"/>"##, "stroke-linecap"),
            (r##"<path d="M0 0h1v1z" stroke="url(#g)"/>"##, "url(#g)"),
            (r##"<path d="M0 0h1v1z" stroke="#000" stroke-width="2em"/>"##, "stroke-width"),
            (r##"<path d="M0 0h1v1z" fill="url(#g)"/>"##, "url(#g)"),
            (r##"<path d="M0 0h1v1z" fill="currentColor"/>"##, "currentColor"),
            (r##"<path d="M0 0h1v1z" clip-path="url(#c)"/>"##, "clip-path"),
            (r##"<path d="M0 0h1v1z" filter="url(#f)"/>"##, "filter"),
            (r##"<g opacity="0.5"><path d="M0 0h1v1z"/></g>"##, "group opacity"),
            (r##"<path d="M0 0h1v1z"><animate attributeName="d"/></path>"##, "child elements"),
            (r##"<g display="none"><path d="M0 0h1v1z"/></g>"##, "display"),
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
