//! TrueType outlines: points of quadratic curves, or parts that are other letters.

use ttf_parser::Face;

use super::{table, Done, Pen, Read, Stop};

/// How deep parts may lie within parts.
const DEEPEST: usize = 32;

struct Glyf<'a> {
    data: &'a [u8],
    loca: &'a [u8],
    /// How many places `loca` has, and of how many bytes each is.
    places: usize,
    long: bool,
}

impl<'a> Glyf<'a> {
    fn of(face: &Face<'a>) -> Option<Glyf<'a>> {
        let (data, loca) = (table(face, b"glyf")?, table(face, b"loca")?);
        let long = face.tables().head.index_to_location_format == ttf_parser::head::IndexToLocationFormat::Long;
        let places = (face.number_of_glyphs() as usize + 1).min(u16::MAX as usize).min(loca.len() / if long { 4 } else { 2 });
        Some(Glyf { data, loca, places, long })
    }

    /// The data of a letter. `None`: it has none.
    fn letter(&self, glyph: u16) -> Option<&'a [u8]> {
        let g = glyph as usize;
        if glyph == u16::MAX || g + 1 >= self.places {
            return None;
        }
        let at = |i: usize| if self.long { Read::nth(self.loca, i, 4).map(|v| v as usize) } else { Read::nth(self.loca, i, 2).map(|v| v as usize * 2) };
        let (from, to) = (at(g)?, at(g + 1)?);
        if from >= to { None } else { self.data.get(from..to) }
    }
}

/// `x' = a x + c y + e`, `y' = b x + d y + f`.
#[derive(Clone, Copy, PartialEq)]
struct Map {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

const SAME: Map = Map { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };

impl Map {
    fn then(self, o: Map) -> Map {
        Map {
            a: self.a * o.a + self.c * o.b,
            b: self.b * o.a + self.d * o.b,
            c: self.a * o.c + self.c * o.d,
            d: self.b * o.c + self.d * o.d,
            e: self.a * o.e + self.c * o.f + self.e,
            f: self.b * o.e + self.d * o.f + self.f,
        }
    }
    fn at(&self, (x, y): (f32, f32)) -> (f32, f32) {
        if *self == SAME { (x, y) } else { (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f) }
    }
}

type P = (f32, f32);

fn middle(a: P, b: P) -> P {
    (a.0 + 0.5 * (b.0 - a.0), a.1 + 0.5 * (b.1 - a.1))
}

/// Makes curves of points that are on the curve or beside it.
struct Contour<'p, 'a> {
    pen: &'p mut Pen<'a>,
    map: Map,
    first_on: Option<P>,
    first_off: Option<P>,
    last_off: Option<P>,
}

impl Contour<'_, '_> {
    fn start(&mut self, p: P) -> Done {
        let (x, y) = self.map.at(p);
        self.pen.move_to(x, y)
    }
    fn line(&mut self, p: P) -> Done {
        let (x, y) = self.map.at(p);
        self.pen.line_to(x, y)
    }
    fn quad(&mut self, by: P, p: P) -> Done {
        let ((x1, y1), (x, y)) = (self.map.at(by), self.map.at(p));
        self.pen.quad_to(x1, y1, x, y)
    }

    fn point(&mut self, p: P, on: bool, last: bool) -> Done {
        match (self.first_on, self.last_off, on) {
            (None, _, true) => {
                self.first_on = Some(p);
                self.start(p)?;
            }
            (None, _, false) => match self.first_off {
                Some(off) => {
                    let mid = middle(off, p);
                    (self.first_on, self.last_off) = (Some(mid), Some(p));
                    self.start(mid)?;
                }
                None => self.first_off = Some(p),
            },
            (Some(_), Some(off), true) => {
                self.last_off = None;
                self.quad(off, p)?;
            }
            (Some(_), Some(off), false) => {
                self.last_off = Some(p);
                self.quad(off, middle(off, p))?;
            }
            (Some(_), None, true) => self.line(p)?,
            (Some(_), None, false) => self.last_off = Some(p),
        }
        if last { self.finish() } else { Ok(()) }
    }

    fn finish(&mut self) -> Done {
        if let (Some(first), Some(last)) = (self.first_off, self.last_off) {
            self.last_off = None;
            self.quad(last, middle(last, first))?;
        }
        match (self.first_on, self.first_off, self.last_off) {
            (Some(p), Some(off), _) | (Some(p), None, Some(off)) => self.quad(off, p)?,
            (Some(p), None, None) => self.line(p)?,
            (None, ..) => {}
        }
        (self.first_on, self.first_off, self.last_off) = (None, None, None);
        self.pen.close()
    }
}

pub(super) fn draw(face: &Face, glyph: u16, pen: &mut Pen) -> Done {
    let glyf = Glyf::of(face).ok_or(Stop::Broken)?;
    match glyf.letter(glyph) {
        Some(data) => letter(&glyf, data, 0, SAME, pen),
        None => Ok(()),
    }
}

fn letter(glyf: &Glyf, data: &[u8], depth: usize, map: Map, pen: &mut Pen) -> Done {
    if depth >= DEEPEST {
        return Err(Stop::Broken);
    }
    pen.steps(1)?;
    let contours = Read::new(data, 0).i16().ok_or(Stop::Broken)?;
    if contours == 0 {
        return Ok(());
    }
    // The box of the letter comes next, which nobody needs here.
    let rest = data.get(10..).ok_or(Stop::Broken)?;
    match contours {
        1.. => simple(rest, contours as usize, map, pen),
        _ => {
            let mut r = Read::new(rest, 0);
            // A part that is cut off ends the letter, and is no fault.
            while let Some((part, moved, more)) = component(&mut r) {
                // Also one that names a letter that is empty or not there.
                pen.steps(1)?;
                if let Some(data) = glyf.letter(part) {
                    letter(glyf, data, depth + 1, map.then(moved), pen)?;
                }
                if !more {
                    break;
                }
            }
            Ok(())
        }
    }
}

/// A part of a letter: which one, how it lies, and whether one more follows.
fn component(r: &mut Read) -> Option<(u16, Map, bool)> {
    let (flags, part) = (r.u16()?, r.u16()?);
    let is = |bit: u16| flags & bit != 0;
    let mut map = SAME;
    // Parts that are placed by their points are not understood, and lie where they are.
    if is(0x02) {
        if is(0x01) {
            (map.e, map.f) = (r.i16()? as f32, r.i16()? as f32);
        } else {
            (map.e, map.f) = (r.u8()? as i8 as f32, r.u8()? as i8 as f32);
        }
    }
    let mut part_of_2 = || r.i16().map(|v| v as f32 / 16384.0);
    if is(0x80) {
        (map.a, map.b, map.c, map.d) = (part_of_2()?, part_of_2()?, part_of_2()?, part_of_2()?);
    } else if is(0x40) {
        (map.a, map.d) = (part_of_2()?, part_of_2()?);
    } else if is(0x08) {
        map.a = part_of_2()?;
        map.d = map.a;
    }
    Some((part, map, is(0x20)))
}

fn simple(data: &[u8], contours: usize, map: Map, pen: &mut Pen) -> Done {
    let mut r = Read::new(data, 0);
    let ends = r.bytes(contours * 2).ok_or(Stop::Broken)?;
    let end = |i: usize| Read::nth(ends, i, 2).map(|v| v as u16);
    let total = end(contours - 1).and_then(|last| last.checked_add(1)).ok_or(Stop::Broken)?;
    // One point is no outline.
    if total == 1 {
        return Ok(());
    }
    pen.steps(total as u64 + contours as u64)?;
    let hints = r.u16().ok_or(Stop::Broken)?;
    r.at += hints as usize;

    // How long the lists of flags, x and y are.
    let flags_at = r.at;
    let (mut left, mut wide, mut high) = (total as usize, 0, 0);
    while left > 0 {
        let flag = r.u8().ok_or(Stop::Broken)?;
        let times = if flag & 0x08 != 0 { r.u8().ok_or(Stop::Broken)? as usize + 1 } else { 1 };
        left = left.checked_sub(times).ok_or(Stop::Broken)?;
        let bytes = |short: u8, same: u8| if flag & short != 0 { times } else if flag & same != 0 { 0 } else { 2 * times };
        wide += bytes(0x02, 0x10);
        high += bytes(0x04, 0x20);
    }
    let mut flags = Read::new(data.get(flags_at..r.at).ok_or(Stop::Broken)?, 0);
    let mut xs = Read::new(r.bytes(wide).ok_or(Stop::Broken)?, 0);
    let mut ys = Read::new(r.bytes(high).ok_or(Stop::Broken)?, 0);

    let on_by = |list: &mut Read, short: bool, same: bool| match (short, same) {
        (true, true) => list.u8().unwrap_or(0) as i16,
        (true, false) => -(list.u8().unwrap_or(0) as i16),
        (false, true) => 0,
        (false, false) => list.i16().unwrap_or(0),
    };
    let mut contour = Contour { pen, map, first_on: None, first_off: None, last_off: None };
    let (mut x, mut y) = (0i16, 0i16);
    let (mut flag, mut again) = (0u8, 0u8);
    let (mut next, mut until) = (1usize, end(0).ok_or(Stop::Broken)?);
    for _ in 0..total {
        let last = until == 0;
        if last {
            // Where the ends do not rise, a contour is as short as can be.
            if let Some(e) = end(next) {
                until = e.saturating_sub(end(next - 1).unwrap_or(0)).saturating_sub(1);
            }
            next = (next + 1).min(u16::MAX as usize);
        } else {
            until -= 1;
        }
        if again == 0 {
            flag = flags.u8().unwrap_or(0);
            if flag & 0x08 != 0 {
                again = flags.u8().unwrap_or(0);
            }
        } else {
            again -= 1;
        }
        x = x.wrapping_add(on_by(&mut xs, flag & 0x02 != 0, flag & 0x10 != 0));
        y = y.wrapping_add(on_by(&mut ys, flag & 0x04 != 0, flag & 0x20 != 0));
        contour.point((x as f32, y as f32), flag & 0x01 != 0, last)?;
    }
    Ok(())
}
