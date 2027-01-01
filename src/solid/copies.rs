//! One part drawn at many places: listed one by one, or as a grid or a ring says. The card keeps the
//! part's triangles once and is told the places, so thousands of them are one thing to draw.
//!
//! A picture or video may be a sheet of cells of the same size, and each copy shows its own.

use serde::{Deserialize, Serialize};

use super::math::{self, add, dot, mul, point, sub, times, M4, V3};
use super::{invalid, light, within, FAR};
use crate::contract::Result;
use crate::effects::types::Rgb;

/// Most copies in a scene, those of all its parts together.
pub const MAX_COPIES: usize = 20_000;
/// Most places that are listed one by one, for one part.
pub const MAX_PLACES: usize = 5_000;
/// Most triangles that are drawn, each as often as it has copies.
pub const MAX_DRAWN: usize = 4_000_000;
const MAX_COLORS: usize = 256;
/// Most columns or rows of a sheet.
const MAX_CELLS: u32 = 512;

/// Where the copies are, within the part: its `at`, `turn` and `scale` move all of them together.
/// Exactly one of `places`, `grid` and `ring`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Copies {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub places: Option<Vec<Place>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grid: Option<Grid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ring: Option<Ring>,
    /// Taken in turn, one for each copy, and from the first again.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<Rgb>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Place {
    pub at: V3,
    #[serde(skip_serializing_if = "flat")]
    pub turn: V3,
    #[serde(skip_serializing_if = "whole")]
    pub scale: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Rgb>,
    /// The first cell of the sheet it shows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cell: Option<u32>,
}

fn flat(turn: &V3) -> bool {
    *turn == [0.0; 3]
}
fn whole(scale: &f64) -> bool {
    *scale == 1.0
}

impl Default for Place {
    fn default() -> Place {
        Place { at: [0.0; 3], turn: [0.0; 3], scale: 1.0, color: None, cell: None }
    }
}

/// From left to right, then the next row below, then the next layer behind. In the middle of `at` but
/// for its height: the lowest row stands there.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Grid {
    /// To the right, up and to the back.
    pub count: [u32; 3],
    /// From one to the next, middle to middle.
    pub step: V3,
}

impl Default for Grid {
    fn default() -> Grid {
        Grid { count: [1; 3], step: [1.0; 3] }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    /// To the right: a wheel that rolls towards the viewer, each of its rows level.
    X,
    /// Upright: a carousel.
    #[default]
    Y,
    /// To the viewer: a clock.
    Z,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Face {
    /// Away from the axis. Round `z` it is their top that points there.
    #[default]
    Out,
    In,
    /// All as the part itself.
    Same,
}

/// Copies round an axis through `at`, `rows` of them beside each other along it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Ring {
    pub count: u32,
    pub radius: f64,
    pub axis: Axis,
    /// How many along the axis at each place round it, and how far from one to the next.
    pub along: u32,
    pub step: f64,
    /// Degrees it goes round. Less than 360 has one at each end, and its middle in front.
    pub arc: f64,
    pub face: Face,
}

impl Default for Ring {
    fn default() -> Ring {
        Ring { count: 1, radius: 1.0, axis: Axis::Y, along: 1, step: 1.0, arc: 360.0, face: Face::Out }
    }
}

/// A `picture` or `video` of so many cells, counted from 0 at the top left, to the right and then down.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Sheet {
    pub columns: u32,
    pub rows: u32,
    /// How many cells one after the other belong to one copy, which shows them in turn. Left out, each
    /// copy has one and goes on through all of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frames: Option<u32>,
    /// How many cells all have gone on. Its whole part counts.
    pub cell: f64,
}

impl Default for Sheet {
    fn default() -> Sheet {
        Sheet { columns: 1, rows: 1, frames: None, cell: 0.0 }
    }
}

impl Sheet {
    pub fn valid(&self) -> Result<()> {
        if !(1..=MAX_CELLS).contains(&self.columns) || !(1..=MAX_CELLS).contains(&self.rows) {
            return Err(invalid(format!("sheet.columns and sheet.rows must be from 1 to {MAX_CELLS}")));
        }
        if self.frames.is_some_and(|n| !(1..=self.cells()).contains(&n)) {
            return Err(invalid(format!("sheet.frames must be from 1 to the {} cells of the sheet", self.cells())));
        }
        within("cell", self.cell, -1e6, 1e6)
    }
    pub fn cells(&self) -> u32 {
        self.columns * self.rows
    }
    /// Columns, rows and how far on it is, as the card takes them.
    pub fn numbers(&self) -> [f64; 3] {
        let round = self.frames.unwrap_or(self.cells()) as f64;
        [self.columns as f64, self.rows as f64, self.cell.floor().rem_euclid(round.max(1.0))]
    }
}

impl Copies {
    pub fn count(&self) -> usize {
        let many = |n: &[u32]| n.iter().fold(1usize, |all, n| all.saturating_mul(*n as usize));
        match (&self.places, &self.grid, &self.ring) {
            (Some(list), ..) => list.len(),
            (_, Some(g), _) => many(&g.count),
            (_, _, Some(r)) => many(&[r.count, r.along]),
            _ => 0,
        }
    }

    pub fn valid(&self) -> Result<()> {
        if [self.places.is_some(), self.grid.is_some(), self.ring.is_some()].iter().filter(|k| **k).count() != 1 {
            return Err(invalid("copies needs exactly one of places, grid and ring; null takes one away"));
        }
        if self.count() == 0 {
            return Err(invalid("copies has none: every count must be at least 1"));
        }
        if self.places.as_ref().is_some_and(|l| l.len() > MAX_PLACES) {
            return Err(invalid(format!("copies.places lists at most {MAX_PLACES}; a grid or ring takes more, and so does another part")));
        }
        if self.count() > MAX_COPIES {
            return Err(invalid(format!("copies makes {}, and a scene holds at most {MAX_COPIES}", self.count())));
        }
        if self.colors.len() > MAX_COLORS {
            return Err(invalid(format!("copies.colors holds at most {MAX_COLORS}: they are taken in turn")));
        }
        for p in self.places.iter().flatten() {
            p.at.iter().try_for_each(|v| within("copies.places at", *v, -FAR, FAR))?;
            p.turn.iter().try_for_each(|v| within("copies.places turn", *v, -36_000.0, 36_000.0))?;
            within("copies.places scale", p.scale, 0.0, FAR)?;
            within("copies.places cell", p.cell.unwrap_or(0) as f64, 0.0, 1e6)?;
        }
        if let Some(g) = &self.grid {
            g.step.iter().try_for_each(|v| within("copies.grid step", *v, 0.0, FAR))?;
            (0..3).try_for_each(|i| within("the width, height or depth of copies.grid", (g.count[i] - 1) as f64 * g.step[i], 0.0, 2.0 * FAR))?;
        }
        if let Some(r) = &self.ring {
            within("copies.ring radius", r.radius, 0.0, FAR)?;
            within("copies.ring step", r.step, 0.0, FAR)?;
            within("the length of copies.ring along its axis", (r.along - 1) as f64 * r.step, 0.0, 2.0 * FAR)?;
            within("copies.ring arc", r.arc, 0.0, 360.0)?;
        }
        Ok(())
    }

    /// The same number of parts, copies and all, without its long list: for what checks keys.
    pub fn light(&self) -> Copies {
        Copies { places: self.places.as_ref().map(|_| vec![Place::default()]), ..self.clone() }
    }

    /// Each of them: where, its colour and the cell it begins with. One is `high`; round a wheel or a clock
    /// its middle is on the rim, and elsewhere it stands.
    fn all(&self, high: f64) -> Vec<(M4, Option<Rgb>, Option<u32>)> {
        let mut out: Vec<(M4, Option<Rgb>, Option<u32>)> = match (&self.places, &self.grid, &self.ring) {
            (Some(list), ..) => list.iter().map(|p| (placed(p.at, p.turn, p.scale), p.color, p.cell)).collect(),
            (_, Some(g), _) => {
                let [w, h, d] = g.count;
                let off = |i: u32, n: u32, step: f64| (i as f64 - (n - 1) as f64 / 2.0) * step;
                let one = |x, y, z| math::moved(off(x, w, g.step[0]), (h - 1 - y) as f64 * g.step[1], -off(z, d, g.step[2]));
                (0..d).flat_map(|z| (0..h).flat_map(move |y| (0..w).map(move |x| (x, y, z)))).map(|(x, y, z)| (one(x, y, z), None, None)).collect()
            }
            (_, _, Some(r)) => {
                let angle = |k: u32| if r.arc >= 360.0 { k as f64 * 360.0 / r.count as f64 } else { (k as f64 / (r.count.max(2) - 1) as f64 - 0.5) * if r.count > 1 { r.arc } else { 0.0 } };
                // Read as they are seen from outside: round the upright axis to the right, round a wheel down.
                let (axis, rim, sign) = match r.axis {
                    Axis::X => (0, [0.0, 0.0, r.radius], 1.0),
                    Axis::Y => (1, [0.0, 0.0, r.radius], 1.0),
                    Axis::Z => (2, [0.0, r.radius, 0.0], -1.0),
                };
                let one = |round: u32, along: u32| {
                    let turned = math::turned(axis, sign * angle(round));
                    let mut at = point(turned, rim);
                    at[axis] += match r.axis {
                        Axis::X => (along as f64 - (r.along - 1) as f64 / 2.0) * r.step,
                        Axis::Y => (r.along - 1 - along) as f64 * r.step,
                        Axis::Z => -(along as f64) * r.step,
                    };
                    let half = if r.axis == Axis::Z { 2 } else { 1 };
                    let facing = match r.face {
                        Face::Out => turned,
                        Face::In => mul(turned, math::turned(half, 180.0)),
                        Face::Same => math::ONE,
                    };
                    let foot = if r.axis == Axis::Y { 0.0 } else { -high / 2.0 };
                    (mul(math::moved(at[0], at[1], at[2]), mul(facing, math::moved(0.0, foot, 0.0))), None, None)
                };
                match r.axis {
                    // Level by level from the top, as a picture is read.
                    Axis::Y => (0..r.along).flat_map(|a| (0..r.count).map(move |k| (k, a))).map(|(k, a)| one(k, a)).collect(),
                    _ => (0..r.count).flat_map(|k| (0..r.along).map(move |a| (k, a))).map(|(k, a)| one(k, a)).collect(),
                }
            }
            _ => Vec::new(),
        };
        if !self.colors.is_empty() {
            out.iter_mut().enumerate().for_each(|(i, c)| c.1 = c.1.or(Some(self.colors[i % self.colors.len()])));
        }
        out
    }

    /// How far each copy goes on in [`super::draw::ORDERS`] from the part's own, so that those beside, above and behind one
    /// another go by different ones, and so do those across a ring. `pieces`: how many each copy has that are clear, which
    /// take one after the other: up to three of them are kept apart from those of the next copy too.
    fn orders(&self, pieces: usize) -> Vec<usize> {
        const N: usize = super::draw::ORDERS;
        let step = if pieces > 1 { 7 } else { 1 };
        match (&self.grid, &self.ring) {
            (Some(g), _) => {
                let (w, h) = (g.count[0] as usize, g.count[1] as usize);
                (0..self.count()).map(|i| (i / w / h + 3 * (i / w % h) + 5 * (i % w)) * step % N).collect()
            }
            (_, Some(r)) => {
                let (n, along) = (r.count as usize, r.along as usize);
                let row = 5 * step % N;
                let off = |a: usize, b: usize| ((a + N - b) % N).min((b + N - a) % N);
                let mut round = vec![0usize];
                for k in 1..n {
                    // Nor may it be as far from the one beside it as a row is from the next.
                    let beside = |c: usize, at: usize, apart: usize| off(c, round[at]) >= apart && off(c, round[at]) != row;
                    // Of an odd number none is right across, but two nearly.
                    let across = |c: usize, apart: usize| k < n / 2 || ((k - n / 2).saturating_sub(1)..(k - n / 2 + 2).min(k)).all(|at| off(c, round[at]) >= if at + n / 2 == k || k + n / 2 == at + n { apart } else { 1 });
                    let fits = |c: usize, apart: usize| beside(c, k - 1, apart) && (k + 1 < n || beside(c, 0, apart)) && across(c, apart);
                    // Where there is none so far from all of these, one that is as far as can be.
                    let next = (1..=pieces.clamp(1, 3)).rev().find_map(|apart| (1..N).map(|s| (round[k - 1] + s * step) % N).find(|c| fits(*c, apart)));
                    round.push(next.expect("at most nine of sixteen are the same as another or a row from it"));
                }
                (0..self.count()).map(|i| if r.axis == Axis::Y { round[i % n] + row * (i / n) } else { round[i / along] + row * (i % along) } % N).collect()
            }
            _ => (0..self.count()).map(|i| i * step % N).collect(),
        }
    }

    /// `piece`: where a shape lies within one copy, which is `high`. `clear`: how many pieces of each are.
    pub fn laid(&self, sheet: Option<&Sheet>, piece: M4, high: f64, clear: usize) -> Crowd {
        let all = self.all(high);
        let orders = self.orders(clear);
        let (scale, off) = (piece[0][0].max(1e-30), [piece[3][0], piece[3][1], piece[3][2]]);
        let each = sheet.map_or(0, |s| s.frames.unwrap_or(1)) as usize;
        let cells = sheet.map_or(1, Sheet::cells) as usize;
        let rows = all.iter().enumerate().map(|(i, (place, color, cell))| {
            // The card puts a shape where the part has it and moves the copies within that:
            // the same place as if each copy had the shape in it.
            let by = times(sub(point(*place, off), off), 1.0 / scale);
            let c = color.map_or([0.0; 4], |c| { let c = light(c); [c[0], c[1], c[2], 1.0] });
            let first = cell.map_or(i.saturating_mul(each), |c| c as usize) % cells;
            let row = |r: usize| [place[0][r], place[1][r], place[2][r], by[r]];
            let mut out = [0.0f32; ROW];
            [row(0), row(1), row(2), c].iter().flatten().chain([&(first as f64), &(orders[i] as f64)]).zip(&mut out).for_each(|(v, o)| *o = *v as f32);
            out
        });
        Crowd { rows: rows.collect(), places: all.iter().map(|(place, ..)| *place).collect() }
    }
}

/// What the card is told of each copy: three rows of its place, its colour and whether it has one, its first
/// cell, and what tells it from the copies round it.
pub const ROW: usize = 18;

/// The place in such a row.
pub fn moved_by(r: &[f32; ROW]) -> M4 {
    let mut m = math::ONE;
    (0..3).for_each(|i| (0..4).for_each(|c| m[c][i] = r[4 * i + c] as f64));
    m
}

/// All copies of one shape.
pub struct Crowd {
    pub rows: Vec<[f32; ROW]>,
    /// Within the part.
    pub places: Vec<M4>,
}

/// One that is where its part is.
pub const ALONE: [f32; ROW] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];

impl Crowd {
    /// The box round copies of a thing that lies between `low` and `high`, within the part.
    pub fn bounds(&self, low: V3, high: V3) -> (V3, V3) {
        let (middle, half) = (times(add(low, high), 0.5), times(sub(high, low), 0.5));
        let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
        for m in &self.places {
            let c = point(*m, middle);
            for i in 0..3 {
                let reach = (0..3).map(|k| m[k][i].abs() * half[k]).sum::<f64>();
                (lo[i], hi[i]) = (lo[i].min(c[i] - reach), hi[i].max(c[i] + reach));
            }
        }
        (lo, hi)
    }
    /// How many times as large as the part the largest of them is.
    pub fn largest(&self) -> f64 {
        self.places.iter().map(|m| dot([m[0][0], m[0][1], m[0][2]], [m[0][0], m[0][1], m[0][2]]).sqrt()).fold(0.0, f64::max)
    }
    /// How far from the middle of the part any corner of them is at most.
    pub fn reach(&self, one: f64) -> f64 {
        self.places.iter().map(|m| dot([m[3][0], m[3][1], m[3][2]], [m[3][0], m[3][1], m[3][2]]).sqrt() + one * dot([m[0][0], m[0][1], m[0][2]], [m[0][0], m[0][1], m[0][2]]).sqrt()).fold(0.0, f64::max)
    }
}

pub fn placed(at: V3, turn: V3, scale: f64) -> M4 {
    let turned = mul(math::turned(1, turn[1]), mul(math::turned(0, turn[0]), math::turned(2, turn[2])));
    mul(math::moved(at[0], at[1], at[2]), mul(turned, math::scaled(scale, scale, scale)))
}
