//! OpenType outlines (CFF): each letter is a small program that moves a pen,
//! and can call others.

use super::{Done, Pen, Read, Stop};

/// How deep calls may lie within calls.
const DEEPEST: usize = 10;
/// Most numbers that wait for an operator.
const WAITING: usize = 48;

/// A list of pieces of data.
#[derive(Clone, Copy, Default)]
struct Index<'a> {
    data: &'a [u8],
    offsets: &'a [u8],
    size: usize,
}

impl<'a> Index<'a> {
    fn read(r: &mut Read<'a>) -> Option<Index<'a>> {
        let count = r.u16()? as usize;
        if count == 0 {
            return Some(Index::default());
        }
        let size = r.u8()? as usize;
        if !(1..=4).contains(&size) {
            return None;
        }
        let offsets = r.bytes((count + 1) * size)?;
        // They count from 1.
        match Read::nth(offsets, count, size)?.checked_sub(1) {
            Some(end) => Some(Index { data: r.bytes(end as usize)?, offsets, size }),
            None => Some(Index::default()),
        }
    }

    fn len(&self) -> usize {
        self.offsets.len().checked_div(self.size).map_or(0, |n| n.saturating_sub(1))
    }

    fn get(&self, i: usize) -> Option<&'a [u8]> {
        if i >= self.len() {
            return None;
        }
        let at = |i: usize| Read::nth(self.offsets, i, self.size)?.checked_sub(1).map(|v| v as usize);
        self.data.get(at(i)?..at(i + 1)?)
    }
}

/// The operators of a dictionary, each with the bytes its numbers begin in, until `each` says so.
/// It is read again for each letter, so its bytes are steps too.
fn dictionary<'a>(data: &'a [u8], steps: &mut u64, mut each: impl FnMut(u16, &'a [u8]) -> bool) {
    *steps += data.len() as u64;
    let mut r = Read::new(data, 0);
    let mut from = 0;
    while let Some(b) = r.u8() {
        match b {
            0..=27 | 31 | 255 => {
                let mut op = b as u16;
                if b == 12 {
                    let Some(second) = r.u8() else { return };
                    op = 1200 + second as u16;
                }
                if !each(op, &data[from..]) {
                    return;
                }
                from = r.at;
            }
            28 => r.at += 2,
            29 => r.at += 4,
            30 => while r.u8().is_some_and(|b| b >> 4 != 15 && b & 15 != 15) {},
            32..=246 => {}
            247..=254 => r.at += 1,
        }
    }
}

/// The numbers before the next operator. `None`: one cannot be read.
fn numbers(data: &[u8]) -> Option<Vec<f64>> {
    let mut r = Read::new(data, 0);
    let mut out = Vec::new();
    while let Some(b) = r.u8() {
        let b0 = b as i32;
        out.push(match b {
            0..=27 | 31 | 255 => break,
            28 => r.i16()? as f64,
            29 => r.i32()? as f64,
            30 => real(&mut r)?,
            32..=246 => (b0 - 139) as f64,
            247..=250 => ((b0 - 247) * 256 + r.u8()? as i32 + 108) as f64,
            251..=254 => (-(b0 - 251) * 256 - r.u8()? as i32 - 108) as f64,
        });
        if out.len() >= WAITING {
            break;
        }
    }
    Some(out)
}

/// A number written in digits, two to a byte.
fn real(r: &mut Read) -> Option<f64> {
    let mut text = String::new();
    'all: loop {
        let b = r.u8()?;
        for digit in [b >> 4, b & 15] {
            match digit {
                0..=9 => text.push((b'0' + digit) as char),
                10 => text.push('.'),
                11 => text.push('E'),
                12 => text.push_str("E-"),
                14 => text.push('-'),
                15 => break 'all,
                _ => return None,
            }
            if text.len() > 64 {
                return None;
            }
        }
    }
    text.parse().ok()
}

fn place(data: &[u8]) -> Option<usize> {
    match numbers(data)?[..] {
        [one] => usize::try_from(one as i32).ok(),
        _ => None,
    }
}

/// Where a private dictionary lies: from, to.
fn stretch(data: &[u8]) -> Option<(usize, usize)> {
    match numbers(data)?[..] {
        [long, from] => {
            let (long, from) = (usize::try_from(long as i32).ok()?, usize::try_from(from as i32).ok()?);
            Some((from, from.checked_add(long)?))
        }
        _ => None,
    }
}

/// The subroutines a private dictionary names.
fn own_calls<'a>(all: &'a [u8], (from, to): (usize, usize), steps: &mut u64) -> Option<Index<'a>> {
    let mut at = None;
    dictionary(all.get(from..to)?, steps, |op, data| {
        if op == 19 {
            at = place(data);
        }
        true
    });
    Index::read(&mut Read::new(all.get(from.checked_add(at?)?..)?, 0))
}

/// Which letters have the names of the standard, for accents.
const STANDARD: [(u8, u8, u8); 14] = [
    // From this code on, from this name on, so many.
    (32, 1, 95), (161, 96, 15), (177, 111, 4), (182, 115, 8), (191, 123, 1), (193, 124, 8), (202, 132, 2), (205, 134, 4), (225, 138, 1), (227, 139, 1), (232, 140, 4), (241, 144, 1), (245, 145, 1), (248, 146, 4),
];

struct Cff<'a> {
    all: &'a [u8],
    shared: Index<'a>,
    letters: Index<'a>,
    names_at: Option<usize>,
    /// Of a font without parts, its subroutines.
    own: Option<Index<'a>>,
    /// Of one with parts: them, and where it says which part a letter is of.
    parts: Option<(Index<'a>, usize)>,
}

impl<'a> Cff<'a> {
    fn of(all: &'a [u8], steps: &mut u64) -> Option<Cff<'a>> {
        let mut r = Read::new(all, *all.get(2)?.max(&4) as usize);
        Index::read(&mut r)?;
        let top = Index::read(&mut r)?.get(0)?;
        Index::read(&mut r)?;
        let shared = Index::read(&mut r)?;
        let (mut letters_at, mut names_at, mut own_at, mut of_parts, mut parts_at, mut which_at) = (None, None, None, false, None, None);
        dictionary(top, steps, |op, data| {
            match op {
                15 => names_at = place(data),
                17 => letters_at = place(data),
                18 => own_at = stretch(data),
                1230 => of_parts = true,
                1236 => parts_at = place(data),
                1237 => which_at = place(data),
                _ => {}
            }
            true
        });
        let index = |at: usize| Index::read(&mut Read::new(all.get(at..)?, 0));
        let parts = if of_parts { Some((index(parts_at?)?, which_at?)) } else { None };
        let own = if of_parts { None } else { Some(own_at.and_then(|at| own_calls(all, at, steps)).unwrap_or_default()) };
        Some(Cff { all, shared, letters: index(letters_at?)?, names_at, own, parts })
    }

    /// The subroutines of the part a letter is of.
    fn of_part(&self, glyph: u16, steps: &mut u64) -> Option<Index<'a>> {
        let (parts, which_at) = self.parts?;
        let mut r = Read::new(self.all, which_at);
        let part = match r.u8()? {
            0 => *self.all.get(r.at.checked_add(glyph as usize)?).filter(|_| (glyph as usize) < self.letters.len())?,
            3 => {
                let ranges = r.u16()?;
                let (mut from, mut part) = (r.u16()?, r.u8()?);
                let mut found = None;
                for _ in 0..ranges {
                    *steps += 1;
                    let next = r.u16()?;
                    if (from..next).contains(&glyph) {
                        found = Some(part);
                        break;
                    }
                    part = r.u8()?;
                    from = next;
                }
                found?
            }
            _ => return None,
        };
        let mut at = None;
        dictionary(parts.get(part as usize)?, steps, |op, data| {
            if op == 18 {
                at = stretch(data);
            }
            op != 18
        });
        own_calls(self.all, at?, steps)
    }

    /// The letter of a code of the standard, and how many steps it took to find.
    fn standard(&self, code: f32) -> (Option<u16>, u64) {
        let Some(code) = whole(code).and_then(|c| u8::try_from(c).ok()) else { return (None, 1) };
        let name = STANDARD.iter().find(|(from, _, n)| code >= *from && code - from < *n).map_or(0, |(from, name, _)| name + (code - from)) as u16;
        let Some(at) = self.names_at.filter(|at| *at != 0) else {
            // The names of the standard are the letters, in order.
            return ((code <= 228).then_some(name), 1);
        };
        if at <= 2 {
            return (None, 1);
        }
        if name == 0 {
            return (Some(0), 1);
        }
        let mut r = Read::new(self.all, at);
        let Some(kind) = r.u8() else { return (None, 1) };
        let (mut letter, mut left, mut steps) = (1u16, self.letters.len().saturating_sub(1), 1);
        while left > 0 {
            steps += 1;
            let Some(first) = r.u16() else { return (None, steps) };
            let more = match kind {
                0 => Some(0),
                1 => r.u8().map(u16::from),
                _ => r.u16(),
            };
            let Some(more) = more else { return (None, steps) };
            if name >= first && name as u32 <= first as u32 + more as u32 {
                return (Some(letter.wrapping_add(name - first)), steps);
            }
            letter = letter.wrapping_add(more).wrapping_add(1);
            left = left.saturating_sub(more as usize + 1);
        }
        (None, steps)
    }
}

fn whole(v: f32) -> Option<i32> {
    (v >= i32::MIN as f32 && v < i32::MAX as f32).then_some(v as i32)
}

struct Program<'p, 'a, 'f> {
    font: &'p Cff<'f>,
    pen: &'p mut Pen<'a>,
    glyph: u16,
    own: Option<Index<'f>>,
    waiting: [f32; WAITING],
    n: usize,
    x: f32,
    y: f32,
    moved: bool,
    open: bool,
    /// The letter's width was given.
    width: bool,
    stems: u32,
    ended: bool,
    accented: bool,
}

pub(super) fn draw(all: &[u8], glyph: u16, pen: &mut Pen) -> Done {
    let mut steps = 0;
    let font = Cff::of(all, &mut steps);
    pen.steps(steps)?;
    let font = font.ok_or(Stop::Broken)?;
    let code = font.letters.get(glyph as usize).ok_or(Stop::Broken)?;
    let mut p = Program { own: font.own, font: &font, pen, glyph, waiting: [0.0; WAITING], n: 0, x: 0.0, y: 0.0, moved: false, open: false, width: false, stems: 0, ended: false, accented: false };
    p.run(code, 0)
}

impl<'f> Program<'_, '_, 'f> {
    fn push(&mut self, v: f32) -> Done {
        *self.waiting.get_mut(self.n).ok_or(Stop::Broken)? = v;
        self.n += 1;
        Ok(())
    }
    fn pop(&mut self) -> f32 {
        self.n -= 1;
        self.waiting[self.n]
    }
    fn check(&self, fits: bool) -> Done {
        if fits { Ok(()) } else { Err(Stop::Broken) }
    }

    fn line(&mut self) -> Done {
        self.pen.line_to(self.x, self.y)
    }
    /// A curve whose points are each so far from the one before.
    fn curve(&mut self, d: [f32; 6]) -> Done {
        let (x1, y1) = (self.x + d[0], self.y + d[1]);
        let (x2, y2) = (x1 + d[2], y1 + d[3]);
        (self.x, self.y) = (x2 + d[4], y2 + d[5]);
        self.pen.curve_to([x1, y1, x2, y2, self.x, self.y])
    }
    /// One that begins level, or upright, and ends the other way, with `extra` the way it began.
    fn bow(&mut self, level: bool, d: [f32; 4], extra: Option<f32>) -> Done {
        let (x1, y1) = if level { (self.x + d[0], self.y) } else { (self.x, self.y + d[0]) };
        let (x2, y2) = (x1 + d[1], y1 + d[2]);
        let mut to = if level { (x2, y2 + d[3]) } else { (x2 + d[3], y2) };
        if let Some(extra) = extra {
            if level { to.0 += extra } else { to.1 += extra }
        }
        (self.x, self.y) = to;
        self.pen.curve_to([x1, y1, x2, y2, to.0, to.1])
    }
    /// The six numbers from `i` on.
    fn six(&self, i: usize) -> [f32; 6] {
        std::array::from_fn(|k| self.waiting[i + k])
    }

    fn move_by(&mut self, across: bool, up: bool) -> Done {
        let takes = across as usize + up as usize;
        // One more is the width, which only the first of all may have.
        let i = (self.n == takes + 1) as usize;
        self.width |= i == 1;
        self.check(self.n == i + takes)?;
        if self.open {
            self.pen.close()?;
        }
        (self.open, self.moved) = (true, true);
        if across {
            self.x += self.waiting[i];
        }
        if up {
            self.y += self.waiting[i + takes - 1];
        }
        self.n = 0;
        self.pen.move_to(self.x, self.y)
    }

    /// What `code` says. A program that calls this one goes on after it.
    fn run(&mut self, code: &[u8], depth: usize) -> Done {
        let mut r = Read::new(code, 0);
        while let Some(op) = r.u8() {
            self.pen.steps(1)?;
            match op {
                1 | 3 | 18 | 23 => {
                    self.width |= self.n % 2 == 1;
                    self.stems = self.stems.wrapping_add(self.n as u32 / 2);
                    self.n = 0;
                }
                19 | 20 => {
                    self.width |= self.n % 2 == 1;
                    self.stems = self.stems.wrapping_add(self.n as u32 / 2);
                    self.n = 0;
                    r.at += (self.stems.wrapping_add(7) / 8) as usize;
                }
                21 => self.move_by(true, true)?,
                22 => self.move_by(true, false)?,
                4 => self.move_by(false, true)?,
                10 | 29 => {
                    self.check(self.n > 0 && depth < DEEPEST)?;
                    if op == 10 && self.own.is_none() {
                        let mut steps = 0;
                        self.own = self.font.of_part(self.glyph, &mut steps);
                        self.pen.steps(steps)?;
                    }
                    let list = if op == 29 { self.font.shared } else { self.own.ok_or(Stop::Broken)? };
                    let bias = match list.len() {
                        0..1240 => 107,
                        1240..33900 => 1131,
                        _ => 32768,
                    };
                    let i = whole(self.pop()).and_then(|i| i.checked_add(bias)).and_then(|i| usize::try_from(i).ok());
                    let code = i.and_then(|i| list.get(i)).ok_or(Stop::Broken)?;
                    self.run(code, depth + 1)?;
                    if self.ended && !self.accented {
                        return self.check(r.ends());
                    }
                }
                11 => return Ok(()),
                14 => {
                    if self.n == 4 || (!self.width && self.n == 5) {
                        self.accent(depth)?;
                    } else if self.n == 1 && !self.width {
                        self.width = true;
                        self.n = 0;
                    }
                    if self.open {
                        self.open = false;
                        self.pen.close()?;
                    }
                    self.check(r.ends())?;
                    self.ended = true;
                    return Ok(());
                }
                28 => {
                    let v = r.i16().ok_or(Stop::Broken)?;
                    self.push(v as f32)?;
                }
                32..=246 => self.push((op as i16 - 139) as f32)?,
                247..=254 => {
                    let low = r.u8().ok_or(Stop::Broken)? as i16;
                    let v = if op < 251 { (op as i16 - 247) * 256 + low + 108 } else { -(op as i16 - 251) * 256 - low - 108 };
                    self.push(v as f32)?;
                }
                255 => {
                    let v = r.i32().ok_or(Stop::Broken)?;
                    self.push(v as f32 / 65536.0)?;
                }
                12 => {
                    let second = r.u8().ok_or(Stop::Broken)?;
                    self.flex(second)?;
                }
                5..=8 | 24..=27 | 30 | 31 => {
                    self.check(self.moved)?;
                    self.lines_and_curves(op)?;
                    self.n = 0;
                }
                0 | 2 | 9 | 13 | 15..=17 => return Err(Stop::Broken),
            }
        }
        Ok(())
    }

    fn lines_and_curves(&mut self, op: u8) -> Done {
        let n = self.n;
        match op {
            5 => {
                self.check(n % 2 == 0)?;
                for i in (0..n).step_by(2) {
                    (self.x, self.y) = (self.x + self.waiting[i], self.y + self.waiting[i + 1]);
                    self.line()?;
                }
            }
            6 | 7 => {
                self.check(n > 0)?;
                for i in 0..n {
                    if (i % 2 == 0) == (op == 6) { self.x += self.waiting[i] } else { self.y += self.waiting[i] }
                    self.line()?;
                }
            }
            8 => {
                self.check(n % 6 == 0)?;
                (0..n).step_by(6).try_for_each(|i| self.curve(self.six(i)))?;
            }
            24 => {
                self.check(n >= 8 && (n - 2) % 6 == 0)?;
                (0..n - 2).step_by(6).try_for_each(|i| self.curve(self.six(i)))?;
                (self.x, self.y) = (self.x + self.waiting[n - 2], self.y + self.waiting[n - 1]);
                self.line()?;
            }
            25 => {
                self.check(n >= 8 && n % 2 == 0)?;
                for i in (0..n - 6).step_by(2) {
                    (self.x, self.y) = (self.x + self.waiting[i], self.y + self.waiting[i + 1]);
                    self.line()?;
                }
                self.curve(self.six(n - 6))?;
            }
            26 | 27 => {
                let odd = n % 2;
                if odd == 1 {
                    if op == 26 { self.x += self.waiting[0] } else { self.y += self.waiting[0] }
                }
                self.check((n - odd) % 4 == 0)?;
                for i in (odd..n).step_by(4) {
                    let [a, b, c, d]: [f32; 4] = std::array::from_fn(|k| self.waiting[i + k]);
                    let (x1, y1) = if op == 27 { (self.x + a, self.y) } else { (self.x, self.y + a) };
                    let (x2, y2) = (x1 + b, y1 + c);
                    (self.x, self.y) = if op == 27 { (x2 + d, y2) } else { (x2, y2 + d) };
                    self.pen.curve_to([x1, y1, x2, y2, self.x, self.y])?;
                }
            }
            _ => {
                self.check(n >= 4)?;
                let mut level = op == 31;
                let mut i = 0;
                while i < n {
                    self.check(n - i >= 4)?;
                    let extra = (n - i == 5).then(|| self.waiting[i + 4]);
                    self.bow(level, std::array::from_fn(|k| self.waiting[i + k]), extra)?;
                    i += if extra.is_some() { 5 } else { 4 };
                    level = !level;
                }
            }
        }
        Ok(())
    }

    /// Two curves that are nearly a line.
    fn flex(&mut self, second: u8) -> Done {
        let takes = match second {
            34 => 7,
            35 => 13,
            36 => 9,
            37 => 11,
            _ => return Err(Stop::Broken),
        };
        self.check(self.moved && self.n == takes)?;
        let w = self.waiting;
        let (x, y) = (self.x, self.y);
        let (x1, y1) = (x + w[0], if second == 34 { y } else { y + w[1] });
        let (x2, y2, x3, y3, x4, y4, x5, y5);
        let to;
        match second {
            34 => {
                (x2, y2) = (x1 + w[1], y1 + w[2]);
                (x3, y3) = (x2 + w[3], y2);
                (x4, y4) = (x3 + w[4], y2);
                (x5, y5) = (x4 + w[5], y);
                to = (x5 + w[6], y);
            }
            36 => {
                (x2, y2) = (x1 + w[2], y1 + w[3]);
                (x3, y3) = (x2 + w[4], y2);
                (x4, y4) = (x3 + w[5], y2);
                (x5, y5) = (x4 + w[6], y4 + w[7]);
                to = (x5 + w[8], y);
            }
            _ => {
                (x2, y2) = (x1 + w[2], y1 + w[3]);
                (x3, y3) = (x2 + w[4], y2 + w[5]);
                (x4, y4) = (x3 + w[6], y3 + w[7]);
                (x5, y5) = (x4 + w[8], y4 + w[9]);
                to = match second {
                    35 => (x5 + w[10], y5 + w[11]),
                    // The last number is for the way it goes farther.
                    _ if (x5 - x).abs() > (y5 - y).abs() => (x5 + w[10], y),
                    _ => (x, y5 + w[10]),
                };
            }
        }
        (self.x, self.y) = to;
        self.pen.curve_to([x1, y1, x2, y2, x3, y3])?;
        self.pen.curve_to([x4, y4, x5, y5, to.0, to.1])?;
        self.n = 0;
        Ok(())
    }

    /// A letter and an accent on it, each a letter of the font.
    fn accent(&mut self, depth: usize) -> Done {
        let mut of_code = || {
            let code = self.pop();
            let (letter, steps) = self.font.standard(code);
            self.pen.steps(steps)?;
            letter.ok_or(Stop::Broken)
        };
        let (accent, base) = (of_code()?, of_code()?);
        let (y, x) = (self.pop(), self.pop());
        if !self.width && self.n > 0 {
            self.pop();
            self.width = true;
        }
        self.accented = true;
        self.check(depth < DEEPEST)?;
        let code = |g: u16| self.font.letters.get(g as usize).ok_or(Stop::Broken);
        let (base, accent) = (code(base)?, code(accent));
        self.run(base, depth + 1)?;
        (self.x, self.y) = (x, y);
        self.run(accent?, depth + 1)
    }
}
