//! Shapes made in place: outlines given depth with a round edge, and profiles turned about an axis.

use super::math::{cosine, sine, unit, V3};
use super::seen::Fine;
use crate::text::Cmd;

#[derive(Clone, Default)]
pub struct Mesh {
    /// Place, direction it faces, place in its pictures.
    pub verts: Vec<[f32; 8]>,
    pub index: Vec<u32>,
    /// Triangles an engine before 0.94.0 made of an outline: see [`super::Space::large`].
    pub before: usize,
    /// What it took to fill its outlines, of [`MAX_CROSSINGS`] each time.
    pub work: usize,
}

type P = [f64; 2];

impl Mesh {
    pub fn push(&mut self, p: V3, n: V3, uv: P) -> u32 {
        let n = unit(n);
        self.verts.push([p[0], p[1], p[2], n[0], n[1], n[2], uv[0], uv[1]].map(|v| v as f32));
        self.verts.len() as u32 - 1
    }
    /// How much memory it takes.
    pub fn bytes(&self) -> usize {
        self.verts.len() * 32 + self.index.len() * 4
    }
    /// Lowest and highest corner.
    pub fn bounds(&self) -> (V3, V3) {
        let all = |pick: fn(f64, f64) -> f64, from: f64| std::array::from_fn(|i| self.verts.iter().fold(from, |m, v| pick(m, v[i] as f64)));
        (all(f64::min, f64::MAX), all(f64::max, f64::MIN))
    }
}

/// Where a bend of `count` pieces is parted, from 0, which is left out, to 1. With fewer than `most` its first and last
/// piece are as short as they are then: what is flat beside a bend is shaded towards the piece it meets, and would
/// mirror something else all over with a longer one.
fn steps(count: usize, most: usize) -> Vec<f64> {
    if count >= most {
        return (1..=most).map(|k| k as f64 / most as f64).collect();
    }
    let (first, last) = (1.0 / most as f64, 1.0 - 1.0 / most as f64);
    let between = (1..count).map(|k| k as f64 / count as f64).filter(|t| *t > first && *t < last);
    [first].into_iter().chain(between).chain([last, 1.0]).collect()
}

pub fn rounded(hw: f64, hh: f64, r: f64, fine: Fine) -> Vec<P> {
    if r <= 0.0 {
        return vec![[hw, hh], [-hw, hh], [-hw, -hh], [hw, -hh]];
    }
    // Never so few that a bend would be taken for corners, where it can be seen.
    let corner = steps(if r <= fine.0 { 1 } else { fine.bend(r, 90.0, 3, 24) }, 24);
    let mut out = Vec::new();
    for (cx, cy, from) in [(hw - r, hh - r, 0.0), (r - hw, hh - r, 0.25), (r - hw, r - hh, 0.5), (hw - r, r - hh, 0.75)] {
        for k in [0.0].iter().chain(&corner) {
            let a = (from + 0.25 * k) * 360.0;
            out.push([cx + r * cosine(a), cy + r * sine(a)]);
        }
    }
    out
}

pub fn circle(r: f64) -> Vec<P> {
    (0..128).map(|k| k as f64 / 128.0 * 360.0).map(|a| [r * cosine(a), r * sine(a)]).collect()
}

fn area(c: &[P]) -> f64 {
    (0..c.len()).map(|i| (c[i], c[(i + 1) % c.len()])).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f64>() / 2.0
}

/// The two directions its edges face at each point, and how the point moves when all edges move in by one.
fn corners(c: &[P]) -> Vec<(P, P, P)> {
    let n = c.len();
    let out = |a: P, b: P| {
        let d = [b[1] - a[1], a[0] - b[0]];
        let l = d[0].hypot(d[1]).max(1e-12);
        [d[0] / l, d[1] / l]
    };
    (0..n)
        .map(|i| {
            let (a, b) = (out(c[(i + n - 1) % n], c[i]), out(c[i], c[(i + 1) % n]));
            let cos = a[0] * b[0] + a[1] * b[1];
            let s = -1.0 / (1.0 + cos).max(0.35);
            let way = [(a[0] + b[0]) * s, (a[1] + b[1]) * s];
            // A bend is one round side, a corner two that meet.
            if cos > 0.8 {
                let m = [a[0] + b[0], a[1] + b[1]];
                let l = m[0].hypot(m[1]);
                let m = [m[0] / l, m[1] / l];
                (m, m, way)
            } else {
                (a, b, way)
            }
        })
        .collect()
}

/// Longest work and most pieces of one outline's front.
const MAX_CROSSINGS: usize = 4_000_000;
const MAX_PIECES: usize = 100_000;

/// What lies to the left of more lines than to the right, in pieces with a level top and bottom:
/// bottom left, bottom right, top right, top left. Lines may cross and lie over each other as
/// they like. With it the share of the area that lies to the right of more lines: something is
/// turned inside out there. The work is counted, and `None` is too much of it.
fn filled(rings: &[Vec<P>]) -> Option<(Vec<[P; 4]>, f64, [usize; 2])> {
    struct Edge {
        low: P,
        high: P,
        /// 1 where the filled side begins on the way to the right, -1 where it ends.
        turns: i32,
    }
    impl Edge {
        fn x(&self, y: f64) -> f64 {
            let p = ((y - self.low[1]) / (self.high[1] - self.low[1])).clamp(0.0, 1.0);
            self.low[0] + (self.high[0] - self.low[0]) * p
        }
    }
    let mut edges: Vec<Edge> = rings
        .iter()
        .flat_map(|c| (0..c.len()).map(move |i| (c[i], c[(i + 1) % c.len()])))
        .filter(|(a, b)| a[1] != b[1])
        .map(|(a, b)| if a[1] > b[1] { Edge { low: b, high: a, turns: 1 } } else { Edge { low: a, high: b, turns: -1 } })
        .collect();
    edges.sort_by(|a, b| a.low[1].total_cmp(&b.low[1]));
    let mut levels: Vec<f64> = edges.iter().flat_map(|e| [e.low[1], e.high[1]]).collect();
    levels.sort_by(f64::total_cmp);
    levels.dedup();
    // Each piece reaches this far into the next, so that no light shows between them.
    let lap = levels.last().zip(levels.first()).map_or(0.0, |(a, b)| (a - b) * 1e-5);
    let (mut coming, mut open, mut work, mut out) = (edges.iter().peekable(), Vec::<&Edge>::new(), 0, Vec::<[P; 4]>::new());
    let (mut inside, mut inverted, mut single) = (0.0, 0.0, 0);
    // The pieces that end where the next band begins, by the lines on both sides: one that goes on between
    // the same lines is one piece.
    let mut below: std::collections::HashMap<(*const Edge, *const Edge), usize> = Default::default();
    for band in levels.windows(2) {
        let (low, high) = (band[0], band[1]);
        open.retain(|e| e.high[1] > low);
        while let Some(e) = coming.next_if(|e| e.low[1] <= low) {
            open.push(e);
        }
        // Where lines cross on the way up the band is cut, so that within a piece none do.
        let mut across: Vec<(f64, f64, &Edge)> = open.iter().map(|e| (e.x(low), e.x(high), *e)).collect();
        across.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let mut cuts = vec![low, high];
        if across.windows(2).any(|w| w[0].1 > w[1].1) {
            work += across.len() * across.len();
            if work > MAX_CROSSINGS {
                return None;
            }
            for (i, a) in across.iter().enumerate() {
                for b in across[i + 1..].iter().filter(|b| a.1 > b.1) {
                    let (before, after) = (b.0 - a.0, a.1 - b.1);
                    cuts.push(low + (high - low) * (before / (before + after)));
                }
            }
            cuts.sort_by(f64::total_cmp);
            cuts.dedup();
        }
        work += across.len() * (cuts.len() - 1);
        if work > MAX_CROSSINGS || single > MAX_PIECES {
            return None;
        }
        for cut in cuts.windows(2) {
            let (low, high) = (cut[0], cut[1]);
            let mut across: Vec<(f64, &Edge)> = across.iter().map(|(_, _, e)| (e.x((low + high) / 2.0), *e)).collect();
            across.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut depth = 0;
            let mut from: Option<&Edge> = None;
            let mut last = 0.0;
            let mut ending = std::collections::HashMap::new();
            for (x, e) in across {
                match depth {
                    0 => {}
                    1.. => inside += (x - last) * (high - low),
                    _ => inverted += (x - last) * (high - low),
                }
                last = x;
                depth += e.turns;
                match from {
                    None if depth > 0 => from = Some(e),
                    Some(left) if depth <= 0 => {
                        let (a, b) = (low - lap, high + lap);
                        single += 1;
                        let sides: (*const Edge, *const Edge) = (left, e);
                        let at = match below.get(&sides) {
                            Some(at) => {
                                (out[*at][2], out[*at][3]) = ([e.x(b), b], [left.x(b), b]);
                                *at
                            }
                            None => {
                                out.push([[left.x(a), a], [e.x(a), a], [e.x(b), b], [left.x(b), b]]);
                                out.len() - 1
                            }
                        };
                        ending.insert(sides, at);
                        from = None;
                    }
                    _ => {}
                }
            }
            below = ending;
        }
    }
    Some((out, inverted / (inside + inverted + 1e-300), [single, work]))
}

/// Outlines given `depth` about z = 0 and an edge of radius `bevel`. A hole is one that goes round the
/// other way, as in SVG and fonts. Empty: they enclose nothing. `None`: they are too detailed.
pub fn extrude(outlines: &[Vec<P>], depth: f64, wanted: f64, fine: Fine) -> Option<Mesh> {
    let wanted = if wanted <= fine.0 { 0.0 } else { wanted };
    let mut rings: Vec<Vec<P>> = outlines.iter().map(|c| {
        let mut c = c.clone();
        c.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-9);
        if c.len() > 1 && (c[0][0] - c[c.len() - 1][0]).hypot(c[0][1] - c[c.len() - 1][1]) < 1e-9 { c.pop(); }
        c
    }).filter(|c| c.len() > 2).collect();
    // Fonts wind what is filled one way and holes the other, and may lay filled parts over each other.
    // The largest outline is filled. Turned round where needed, what is filled lies to the left.
    let main = rings.iter().map(|c| area(c)).fold(0.0, |m: f64, a| if a.abs() > m.abs() { a } else { m });
    if main < 0.0 {
        rings.iter_mut().for_each(|c| c.reverse());
    }
    let round: Vec<_> = rings.iter().map(|c| corners(c)).collect();
    let moved_in = |r: usize, i: usize, by: f64| [rings[r][i][0] + round[r][i].2[0] * by, rings[r][i][1] + round[r][i].2[1] * by];
    let (lo, hi) = rings.iter().flatten().fold(([f64::MAX; 2], [f64::MIN; 2]), |(l, h), p| ([l[0].min(p[0]), l[1].min(p[1])], [h[0].max(p[0]), h[1].max(p[1])]));
    let uv = |p: P| [(p[0] - lo[0]) / (hi[0] - lo[0]), (hi[1] - p[1]) / (hi[1] - lo[1])];
    let mut m = Mesh::default();
    // Where a stroke is thinner than two edges it would turn inside out: then the edge is less round.
    let inner = |bevel: f64| filled(&(0..rings.len()).map(|r| (0..rings[r].len()).map(|i| moved_in(r, i, bevel)).collect()).collect::<Vec<Vec<P>>>());
    let (_, own, [_, mut work]) = inner(0.0)?;
    let mut bevel = wanted;
    let (front, single) = loop {
        let (front, inverted, [single, more]) = inner(bevel)?;
        work += more;
        if bevel == 0.0 || (inverted <= own + 1e-3 && !front.is_empty()) {
            break (front, single);
        }
        bevel = if bevel > wanted / 16.0 { bevel / 2.0 } else { 0.0 };
    };
    if front.is_empty() {
        return Some(m);
    }
    m.work = work;
    m.before = 4 * single + 26 * rings.iter().map(Vec::len).sum::<usize>();
    for side in [1.0, -1.0] {
        for piece in &front {
            let first = m.verts.len() as u32;
            for p in piece {
                m.push([p[0], p[1], side * depth / 2.0], [0.0, 0.0, side], uv(*p));
            }
            m.index.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
        }
    }
    let steps = fine.bend(bevel, 90.0, 1, 6);
    // Down the front edge, along the side and round to the back.
    let profile: Vec<(f64, f64, f64, f64)> = (0..=steps).map(|k| k as f64 / steps as f64 * 90.0).map(|a| (sine(a), cosine(a))).map(|(s, c)| (bevel * (1.0 - s), depth / 2.0 - bevel * (1.0 - c), s, c)).collect();
    // A sharp edge has no way round it: only the side.
    let round_edge = if bevel > 0.0 { &profile[..] } else { &profile[steps..] };
    let profile: Vec<_> = round_edge.iter().copied().chain(round_edge.iter().rev().map(|&(i, z, s, c)| (i, -z, s, -c))).collect();
    for (r, ring) in rings.iter().enumerate() {
        for i in 0..ring.len() {
            let j = (i + 1) % ring.len();
            let first = m.verts.len() as u32;
            for &(inset, z, s, c) in &profile {
                for (at, n) in [(i, round[r][i].1), (j, round[r][j].0)] {
                    let p = moved_in(r, at, inset);
                    m.push([p[0], p[1], z], [n[0] * s, n[1] * s, c], uv(p));
                }
            }
            for k in 0..profile.len() as u32 - 1 {
                let a = first + 2 * k;
                m.index.extend([a, a + 2, a + 1, a + 1, a + 2, a + 3]);
            }
        }
    }
    Some(m)
}

/// The place in its picture of what has none of it.
pub const BARE: P = [-10.0; 2];

/// A closed or open line of (radius, height) turned about y. Bends sharper than 37 degrees stay edges.
/// A picture lies on the outside: as it is seen from the front, as wide and high as the whole, or with
/// `wrap` all the way round, its middle in front and its ends meeting at the back.
pub fn lathe(line: &[P], wrap: bool, fine: Fine) -> Mesh {
    // As wide and as deep as it is, and one half like the other.
    let around = fine.bend(line.iter().map(|p| p[0]).fold(0.0, f64::max), 360.0, 12, 160).next_multiple_of(4);
    let mut m = Mesh::default();
    let facing = |a: P, b: P| { let d = [b[1] - a[1], a[0] - b[0]]; let l = d[0].hypot(d[1]).max(1e-12); [d[0] / l, d[1] / l] };
    let smooth = |own: P, other: Option<P>| other.filter(|o| own[0] * o[0] + own[1] * o[1] > 0.8).map_or(own, |o| [own[0] + o[0], own[1] + o[1]]);
    let faces: Vec<P> = line.windows(2).map(|w| facing(w[0], w[1])).collect();
    // Listed from the top down, a line faces the other way.
    let up = line.windows(2).map(|w| (w[0][0] + w[1][0]) * (w[1][1] - w[0][1])).sum::<f64>() >= 0.0;
    let outside: Vec<bool> = faces.iter().map(|n| if up { n[0] > 1e-3 } else { n[0] < -1e-3 }).collect();
    let most = |i: usize, sign: f64| line.iter().map(|p| p[i] * sign).fold(f64::MIN, f64::max) * sign;
    let (wide, high, tall) = (2.0 * most(0, 1.0).max(1e-9), most(1, 1.0), (most(1, 1.0) - most(1, -1.0)).max(1e-9));
    // How far along the outside each point is.
    let mut along = vec![0.0];
    for (w, out) in line.windows(2).zip(&outside) {
        along.push(along[along.len() - 1] + if *out { (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]) } else { 0.0 });
    }
    let whole = along[along.len() - 1].max(1e-9);
    for (k, w) in line.windows(2).enumerate() {
        let ends = [smooth(faces[k], k.checked_sub(1).map(|k| faces[k])), smooth(faces[k], faces.get(k + 1).copied())];
        // The front half and the back, each with corners of its own: a picture ends between them.
        for (from, front) in [(0, true), (around / 2, false)] {
            let first = m.verts.len() as u32;
            for a in from..=from + around / 2 {
                let turn = a as f64 / around as f64;
                let (s, c) = (sine(turn * 360.0), cosine(turn * 360.0));
                for (e, (p, n)) in w.iter().zip(ends).enumerate() {
                    let far = along[k + e] / whole;
                    let uv = match (outside[k], wrap) {
                        (true, true) => [0.75 - turn, if up { 1.0 - far } else { far }],
                        (true, false) if front => [0.5 + p[0] * c / wide, (high - p[1]) / tall],
                        _ => BARE,
                    };
                    m.push([p[0] * c, p[1], p[0] * s], [n[0] * c, n[1], n[0] * s], uv);
                }
            }
            for a in 0..(around / 2) as u32 {
                let i = first + 2 * a;
                m.index.extend([i, i + 1, i + 2, i + 2, i + 1, i + 3]);
            }
        }
    }
    m
}

/// A box with its picture on one side alone, the one across `axis` at that end of it. `along`: the axes the picture goes
/// along, to the right and down, and which way. Half of a round edge belongs to each of the sides that meet in it, and a
/// strip that lies across its middle goes with the picture as a whole: cut along its diagonal the border would run crooked.
/// `m` is one that [`extrude`] made, all of it in pairs of triangles.
pub fn on_side(m: Mesh, axis: (usize, f64), along: [(usize, f64); 2]) -> Mesh {
    let (lo, hi) = m.bounds();
    let mut out = Mesh { before: m.before, work: m.work, ..Default::default() };
    // Each corner may be there twice: with the picture and without.
    let mut there = vec![[u32::MAX; 2]; m.verts.len()];
    for t in m.index.chunks_exact(6) {
        // Each of its four corners once: two are in both triangles, and would lean it to one side.
        let faces: V3 = std::array::from_fn(|i| [t[0], t[1], t[2], t[5]].iter().map(|k| m.verts[*k as usize][3 + i] as f64).sum());
        let most = (0..3).fold(0.0, |most: f64, i| most.max(faces[i].abs()));
        let shown = faces[axis.0] * axis.1 >= most - 1e-3;
        for k in t {
            let at = &mut there[*k as usize][shown as usize];
            if *at == u32::MAX {
                let mut v = m.verts[*k as usize];
                for (i, (a, way)) in along.into_iter().enumerate() {
                    let share = (v[a] as f64 - lo[a]) / (hi[a] - lo[a]).max(1e-12);
                    v[6 + i] = if !shown { BARE[i] } else if way > 0.0 { share } else { 1.0 - share } as f32;
                }
                *at = out.verts.len() as u32;
                out.verts.push(v);
            }
            out.index.push(*at);
        }
    }
    out
}

/// The same, so many times as wide, high and deep.
pub fn stretched(mut m: Mesh, by: V3) -> Mesh {
    for v in &mut m.verts {
        let n = unit(std::array::from_fn(|i| v[3 + i] as f64 / by[i]));
        for i in 0..3 {
            v[i] = (v[i] as f64 * by[i]) as f32;
            v[3 + i] = n[i] as f32;
        }
    }
    m
}

/// SVG path data as closed outlines, curves in short straight pieces.
pub fn outline(cmds: &[Cmd], fine: Fine) -> Vec<Vec<P>> {
    let mut pen = Pen { out: Vec::new(), at: [0.0; 2], x: 0.0, s: 1.0, steps: OUTLINE_STEPS, fine, count: 0 };
    for c in cmds {
        match *c {
            Cmd::Move(x, y) => pen.start([x, y]),
            Cmd::Line(x, y) => pen.line([x, y]),
            Cmd::Quad(a, b, x, y) => pen.quad([a, b], [x, y]),
            Cmd::Cubic(a, b, c, d, x, y) => pen.cubic([a, b], [c, d], [x, y]),
            Cmd::Close => {
                // What follows without a move goes on from where the outline began.
                if let Some(first) = pen.out.last().and_then(|c| c.first().copied()) {
                    pen.start(first);
                }
            }
        }
    }
    pen.out
}

/// The outlines of a word, one em high, in the middle of x with its line at y = 0.
pub fn word(font: &[u8], text: &str, fine: Fine) -> crate::contract::Result<Vec<Vec<P>>> {
    let face = crate::text::face(font)?;
    let mut letters = crate::letters::Letters::new();
    let mut pen = Pen { out: Vec::new(), at: [0.0; 2], x: 0.0, s: 1.0 / face.units_per_em() as f64, steps: 10, fine, count: 0 };
    for g in text.chars().filter_map(|c| face.glyph_index(c)) {
        letters.draw(&face, g, &mut pen)?;
        pen.x += face.glyph_hor_advance(g).unwrap_or(0) as f64 * pen.s;
    }
    let half = pen.x / 2.0;
    pen.out.iter_mut().flatten().for_each(|p| p[0] -= half);
    Ok(pen.out)
}

/// Most points an outline is taken up to: one more says that there are more.
pub const MAX_POINTS: usize = 20_000;

/// A letter is of many short curves, an outline by hand often of a few long ones.
pub const OUTLINE_STEPS: usize = 24;

/// Draws outlines: `x` to the right of where they are, `s` times as large.
struct Pen {
    out: Vec<Vec<P>>,
    at: P,
    x: f64,
    s: f64,
    /// Straight pieces of a curve, at most.
    steps: usize,
    fine: Fine,
    count: usize,
}

/// How far the way from `a` to `b` is from that from `b` to `c`.
fn turned(a: P, b: P, c: P) -> f64 {
    (a[0] - 2.0 * b[0] + c[0]).hypot(a[1] - 2.0 * b[1] + c[1])
}

impl Pen {
    fn start(&mut self, p: P) {
        if self.count > MAX_POINTS {
            return;
        }
        self.out.push(Vec::new());
        self.line(p);
    }
    fn line(&mut self, p: P) {
        self.at = p;
        self.count += 1;
        if self.count > MAX_POINTS + 1 {
            return;
        }
        let there = [self.x + p[0] * self.s, p[1] * self.s];
        match self.out.last_mut() {
            Some(c) => c.push(there),
            None => self.out.push(vec![there]),
        }
    }
    /// `bends`: the length of its second derivative at most.
    fn curve(&mut self, bends: f64, f: impl Fn(f64) -> P) {
        for t in steps(self.fine.curve(bends * self.s, self.steps), self.steps) {
            self.line(f(t));
        }
    }
    fn quad(&mut self, q: P, r: P) {
        let p = self.at;
        self.curve(2.0 * turned(p, q, r), |t| std::array::from_fn(|i| (1.0 - t) * (1.0 - t) * p[i] + 2.0 * t * (1.0 - t) * q[i] + t * t * r[i]));
    }
    fn cubic(&mut self, q: P, r: P, e: P) {
        let p = self.at;
        self.curve(6.0 * turned(p, q, r).max(turned(q, r, e)), |t| {
            let u = 1.0 - t;
            std::array::from_fn(|i| u * u * u * p[i] + 3.0 * u * u * t * q[i] + 3.0 * u * t * t * r[i] + t * t * t * e[i])
        });
    }
}

impl ttf_parser::OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start([x as f64, y as f64]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.line([x as f64, y as f64]);
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.quad([a as f64, b as f64], [x as f64, y as f64]);
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.cubic([a as f64, b as f64], [c as f64, d as f64], [x as f64, y as f64]);
    }
    fn close(&mut self) {}
}
