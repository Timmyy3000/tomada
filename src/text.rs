//! Single-line text layout: character map, advances and outlines. No shaping,
//! no kerning, no line breaking. Outlines are flattened in f64 device space.

use crate::contract::{Align, Code, Error, Rect, Result, Title};

/// Largest distance between a curve and its flattened polyline, in pixels.
pub(crate) const FLATTEN_TOL: f64 = 0.02;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    Move(f64, f64),
    Line(f64, f64),
    Quad(f64, f64, f64, f64),
    Cubic(f64, f64, f64, f64, f64, f64),
    Close,
}

pub(crate) struct Outline(pub(crate) Vec<Cmd>);

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push(Cmd::Move(x as f64, y as f64));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.push(Cmd::Line(x as f64, y as f64));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.push(Cmd::Quad(x1 as f64, y1 as f64, x as f64, y as f64));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.push(Cmd::Cubic(x1 as f64, y1 as f64, x2 as f64, y2 as f64, x as f64, y as f64));
    }
    fn close(&mut self) {
        self.0.push(Cmd::Close);
    }
}

/// X = sx·x + tx, Y = sy·y + ty.
#[derive(Clone, Copy)]
pub struct Xf {
    pub(crate) sx: f64,
    pub(crate) sy: f64,
    pub(crate) tx: f64,
    pub(crate) ty: f64,
}

impl Xf {
    fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (self.sx * x + self.tx, self.sy * y + self.ty)
    }
}

/// Closed outlines of one glyph as device-space line segments.
#[derive(Clone)]
pub struct Shape {
    /// `[x0, y0, x1, y1]`; horizontal segments are dropped (they add no coverage).
    pub segs: Vec<[f64; 4]>,
    pub bounds: Rect,
}

/// Pieces after which no curve of a shape is split any more. Level ones are among them, which are not kept.
const FINEST: usize = 4 * crate::svg::MAX_SEGMENTS;

impl Default for Shape {
    fn default() -> Shape {
        Shape::new()
    }
}

impl Shape {
    pub fn new() -> Shape {
        Shape { segs: Vec::new(), bounds: Rect { x0: f64::INFINITY, y0: f64::INFINITY, x1: f64::NEG_INFINITY, y1: f64::NEG_INFINITY } }
    }
    pub fn is_empty(&self) -> bool {
        !(self.bounds.x1 > self.bounds.x0 && self.bounds.y1 > self.bounds.y0)
    }
    /// How many pixels the card goes through to draw it on a canvas of `w` x `h`: for every
    /// edge all to its right as far as the shape goes, and then the box round it.
    pub fn pixels(&self, w: u32, h: u32) -> (u64, u64) {
        let Rect { x0, y0, x1, y1 } = self.bounds;
        let (left, right, top, bottom) = (x0.max(0.0), x1.min(w as f64), y0.max(0.0), y1.min(h as f64));
        if self.is_empty() || right <= left || bottom <= top {
            return (0, 0);
        }
        let one = |s: &[f64; 4]| {
            let tall = s[1].max(s[3]).min(bottom) - s[1].min(s[3]).max(top);
            let wide = right - s[0].min(s[2]).max(left);
            // It goes through whole pixels.
            if tall > 0.0 && wide > 0.0 { (tall + 1.0) * (wide + 1.0) } else { 0.0 }
        };
        (self.segs.iter().map(one).sum::<f64>() as u64, ((right - left + 1.0) * (bottom - top + 1.0)) as u64)
    }

    pub(crate) fn seg(&mut self, a: (f64, f64), b: (f64, f64)) {
        for p in [a, b] {
            self.bounds.x0 = self.bounds.x0.min(p.0);
            self.bounds.y0 = self.bounds.y0.min(p.1);
            self.bounds.x1 = self.bounds.x1.max(p.0);
            self.bounds.y1 = self.bounds.y1.max(p.1);
        }
        if a.1 != b.1 {
            self.segs.push([a.0, a.1, b.0, b.1]);
        }
    }
    fn curve(&mut self, cur: &mut (f64, f64), end: (f64, f64), n: usize, at: impl Fn(f64) -> (f64, f64)) -> usize {
        let n = if self.segs.len() + n > crate::svg::MAX_SEGMENTS { 1 } else { n };
        for i in 1..=n {
            let q = if i == n { end } else { at(i as f64 / n as f64) };
            self.seg(*cur, q);
            *cur = q;
        }
        n
    }
    /// Returns how many straight pieces it was split into, also those that are level and cover nothing.
    pub fn add_outline(&mut self, cmds: &[Cmd], xf: Xf) -> usize {
        self.add_outline_in(cmds, xf, None)
    }

    /// [`Shape::add_outline`] for a picture that shows only `view`. A curve
    /// that lies wholly to one side of it is one straight edge: above, below
    /// and to the right it covers nothing there, and to the left it covers by
    /// its height alone. A shape stops being split finely at
    /// [`MAX_SEGMENTS`](crate::svg::MAX_SEGMENTS), whatever a file asks for.
    pub(crate) fn add_outline_in(&mut self, cmds: &[Cmd], xf: Xf, view: Option<Rect>) -> usize {
        let mut split = 0;
        let aside = |points: &[(f64, f64)]| {
            view.is_some_and(|v| {
                let all = |f: &dyn Fn(&(f64, f64)) -> bool| points.iter().all(f);
                all(&|p| p.0 <= v.x0) || all(&|p| p.0 >= v.x1) || all(&|p| p.1 <= v.y0) || all(&|p| p.1 >= v.y1)
            })
        };
        let steps = |deviation: f64| ((deviation / (8.0 * FLATTEN_TOL)).sqrt().ceil() as usize).clamp(1, 8192);
        let (mut start, mut cur, mut open) = ((0.0, 0.0), (0.0, 0.0), false);
        for c in cmds {
            match *c {
                Cmd::Move(x, y) => {
                    if open && cur != start {
                        self.seg(cur, start);
                    }
                    cur = xf.apply(x, y);
                    start = cur;
                    open = true;
                }
                Cmd::Line(x, y) => {
                    let p = xf.apply(x, y);
                    self.seg(cur, p);
                    split += 1;
                    cur = p;
                }
                Cmd::Quad(x1, y1, x, y) => {
                    let (p0, c1, p) = (cur, xf.apply(x1, y1), xf.apply(x, y));
                    let m = (p0.0 - 2.0 * c1.0 + p.0).hypot(p0.1 - 2.0 * c1.1 + p.1);
                    let n = if split > FINEST || aside(&[p0, c1, p]) { 1 } else { steps(2.0 * m) };
                    split += self.curve(&mut cur, p, n, |t| {
                        let u = 1.0 - t;
                        (u * u * p0.0 + 2.0 * u * t * c1.0 + t * t * p.0, u * u * p0.1 + 2.0 * u * t * c1.1 + t * t * p.1)
                    });
                }
                Cmd::Cubic(x1, y1, x2, y2, x, y) => {
                    let (p0, c1, c2, p) = (cur, xf.apply(x1, y1), xf.apply(x2, y2), xf.apply(x, y));
                    let m1 = (p0.0 - 2.0 * c1.0 + c2.0).hypot(p0.1 - 2.0 * c1.1 + c2.1);
                    let m2 = (c1.0 - 2.0 * c2.0 + p.0).hypot(c1.1 - 2.0 * c2.1 + p.1);
                    let n = if split > FINEST || aside(&[p0, c1, c2, p]) { 1 } else { steps(6.0 * m1.max(m2)) };
                    split += self.curve(&mut cur, p, n, |t| {
                        let u = 1.0 - t;
                        let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                        (a * p0.0 + b * c1.0 + c * c2.0 + d * p.0, a * p0.1 + b * c1.1 + c * c2.1 + d * p.1)
                    });
                }
                Cmd::Close => {
                    if open && cur != start {
                        self.seg(cur, start);
                    }
                    cur = start;
                    open = false;
                }
            }
        }
        if open && cur != start {
            self.seg(cur, start);
        }
        split
    }
}

pub(crate) fn face(bytes: &[u8]) -> Result<ttf_parser::Face<'_>> {
    let face = ttf_parser::Face::parse(bytes, 0).map_err(|e| Error::new(Code::InvalidRequest, format!("not a usable OpenType font: {e}")))?;
    if !crate::letters::finds_quickly(&face) {
        return Err(Error::new(Code::InvalidRequest, "not a usable OpenType font: its character maps are far larger than any font needs"));
    }
    Ok(face)
}

pub fn validate_font(bytes: &[u8]) -> Result<()> {
    let f = face(bytes)?;
    // Any script will do: a font need not cover Latin.
    let mapped = f.tables().cmap.is_some_and(|cmap| cmap.subtables.into_iter().any(|t| t.is_unicode()));
    if f.units_per_em() == 0 || f.number_of_glyphs() < 2 || !mapped {
        return Err(Error::new(Code::InvalidRequest, "the font has no usable glyphs or no Unicode character map"));
    }
    Ok(())
}

pub fn missing_glyphs(font: &[u8], text: &str) -> Result<Vec<char>> {
    let f = face(font)?;
    // Each character once: a film's captions have millions, of a few hundred.
    let mut asked = std::collections::HashSet::new();
    Ok(text.chars().filter(|c| asked.insert(*c) && f.glyph_index(*c).is_none()).collect())
}

pub struct Layout {
    /// One shape per glyph that has ink, in text order.
    pub shapes: Vec<Shape>,
    /// Union of the glyph outline bounds. `None` when nothing has ink.
    pub outline_bounds: Option<Rect>,
    pub line_box: Rect,
}

pub fn layout(font: &[u8], title: &Title) -> Result<Layout> {
    let f = face(font)?;
    let s = title.size_px / f.units_per_em() as f64;
    let mut glyphs = Vec::new();
    for c in title.text.chars() {
        let id = f.glyph_index(c).ok_or_else(|| Error::new(Code::Render, format!("the font has no glyph for {c:?}")))?;
        glyphs.push((id, f.glyph_hor_advance(id).unwrap_or(0) as f64 * s));
    }
    let width: f64 = glyphs.iter().map(|g| g.1).sum::<f64>() + title.tracking_px * (glyphs.len().max(1) - 1) as f64;
    let left = match title.align {
        Align::Left => title.x,
        Align::Center => title.x - width / 2.0,
        Align::Right => title.x - width,
    };
    let mut pen = left;
    let mut letters = crate::letters::Letters::new();
    let mut shapes = Vec::new();
    let mut union: Option<Rect> = None;
    for (id, advance) in glyphs {
        let mut outline = Outline(Vec::new());
        letters.draw(&f, id, &mut outline)?;
        let mut shape = Shape::new();
        letters.split(shape.add_outline(&outline.0, Xf { sx: s, sy: -s, tx: pen, ty: title.y }))?;
        pen += advance + title.tracking_px;
        if shape.is_empty() {
            continue;
        }
        let b = shape.bounds;
        union = Some(match union {
            None => b,
            Some(u) => Rect { x0: u.x0.min(b.x0), y0: u.y0.min(b.y0), x1: u.x1.max(b.x1), y1: u.y1.max(b.y1) },
        });
        shapes.push(shape);
    }
    let line_box = Rect { x0: left, y0: title.y - f.ascender() as f64 * s, x1: left + width, y1: title.y - f.descender() as f64 * s };
    Ok(Layout { shapes, outline_bounds: union, line_box })
}
