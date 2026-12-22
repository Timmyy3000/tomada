//! Person cutouts: a matte for a stretch of a video, everyone in it or one
//! person of several.
//!
//! Two models share the work (see [`models`]). On every few frames, the key
//! frames, one finds each person as a mask of their own and follows them
//! from key to key. On every frame the other draws a soft edge round
//! whoever is there. The masks say whose edge it is, fill what the edge
//! model leaves out of a dark sleeve, and drop what it adds from the wall.
//!
//! Frames pass through one at a time, so memory does not grow with the size
//! of the picture times the length: what is kept for the whole stretch is
//! some 65 KB per person and 260 KB for each key frame.

pub mod grid;
pub mod kept;
pub mod models;
mod sheet;

use std::path::Path;
use std::sync::mpsc::sync_channel;

use crate::contract::{Code, Error, MatteDoubt, MattePerson, Result};
use crate::media::{FrameReader, Index};
use grid::{blur, bounds, box_means, deep, dilate, erode, in_bands, pieces, ramp, resize, Held, Rect, Resized, Shrink, CELLS, G};
pub use sheet::Sheet;

/// Goes into the key a finished matte is found by. Change it when the same
/// request gives a different matte.
pub const VERSION: u32 = 6;
/// Most frames one matte covers: two minutes at 30 frames a second.
pub const MAX_FRAMES: i64 = 3600;
/// Share of a person that points against something may take before it is said.
pub const MUCH: f32 = 0.005;
/// Side of the square picture the person model sees.
pub const SEE: usize = 1024;
/// Most people followed at once.
const MOST: usize = 8;
/// Key frames on each side among which a cell's background is looked for.
const NEAR: usize = 6;
/// Key frames a correction is kept up for after the one it was made on.
const HOLD: usize = 6;

/// What a model is asked: points on the grid that are the person and that
/// are not, and a box they lie within.
#[derive(Default, Debug)]
pub struct Prompt {
    pub yes: Vec<(f32, f32)>,
    pub no: Vec<(f32, f32)>,
    pub within: Option<(f32, f32, f32, f32)>,
}

/// One answer: how sure the model is of it, and for each cell a number that
/// is above 0 where the person is.
pub struct Candidate {
    pub score: f32,
    pub mask: Vec<f32>,
}

/// The models, or a stand-in for a test. Pictures are planes from 0 to 255.
pub trait Models {
    /// Where they run, for the reply.
    fn device(&self) -> String;
    /// What is about to be looked at: a video, by its content, from one frame
    /// to another. What was found out about the same frames may be used again.
    fn begin(&mut self, _video: &str, _first: i64, _last: i64) {}
    /// Source frame `at` will be asked about: start looking at it, given at
    /// [`SEE`] by [`SEE`] and at the size [`LOW`].
    fn ahead(&mut self, at: i64, picture: Vec<f32>, low: Vec<f32>) -> Result<()>;
    /// Go on to the next of the frames given to [`Models::ahead`], in order:
    /// how much of each pixel of its small picture is a person.
    fn see(&mut self) -> Result<Vec<f32>>;
    /// Masks in the picture gone on to last: a part, a larger part, the whole, in any order.
    fn pick(&mut self, prompt: &Prompt) -> Result<Vec<Candidate>>;
    /// How much of each pixel is a person, 0 to 1, in part of source frame
    /// `at`, given at the size `w` by `h`.
    fn edges(&mut self, at: i64, part: Rect, picture: Vec<f32>, w: usize, h: usize) -> Result<Vec<f32>>;
    /// The part and size edges were last drawn at in this video, if they are kept.
    fn drawn(&self) -> Option<(Rect, (usize, usize))> {
        None
    }
    /// Sizes it is ready to draw edges at, the best first.
    fn sizes(&self) -> Vec<(usize, usize)> {
        Vec::new()
    }
    /// Pictures of this size will be asked about: get ready.
    fn edges_soon(&mut self, _w: usize, _h: usize) {}
}

/// A point someone gave: a source frame, and where on its picture, 0 to 1.
#[derive(Clone, Copy, Debug)]
pub struct Touch {
    pub frame: i64,
    pub x: f32,
    pub y: f32,
    pub belongs: bool,
}

impl Touch {
    fn cell(&self) -> usize {
        let at = |v: f32| ((v * G as f32) as usize).min(G - 1);
        at(self.y) * G + at(self.x)
    }
    fn point(&self) -> (f32, f32) {
        (self.x * G as f32, self.y * G as f32)
    }
    fn covers(&self, i: usize) -> bool {
        let (dx, dy) = ((i % G) as f32 + 0.5 - self.point().0, (i / G) as f32 + 0.5 - self.point().1);
        dx * dx + dy * dy < 7.0 * 7.0
    }
}

/// Cells from the edge a point against something may reach into what is
/// surely the person.
const BOTH: usize = 3;

/// The cells of someone's body: the largest piece of them, without what
/// hangs on it by a neck of a few cells.
fn body(on: &[f32]) -> Vec<bool> {
    let largest = |v: &[f32]| pieces(|i| v[i] > 0.5).into_iter().max_by_key(Vec::len);
    let mut out = vec![false; CELLS];
    largest(&erode(on, BOTH))
        .or_else(|| largest(on))
        .into_iter()
        .flatten()
        .for_each(|i| out[i] = true);
    out
}

/// The piece of `on` that `touch` is on, when it is no part of the bodies:
/// it stands apart from them, or hangs on them by a neck. 1 in each of its cells.
fn foreign(on: &[f32], bodies: &[bool], touch: &Touch) -> Vec<f32> {
    let mut out = vec![0f32; CELLS];
    // Between a key frame with it and one without, it is there in part.
    let there = on[touch.cell()];
    if there <= 0.05 || !bodies.contains(&true) {
        return out;
    }
    let apart = |piece: &Vec<usize>| !piece.iter().any(|i| bodies[*i]);
    if let Some(piece) = pieces(|i| on[i] > 0.05).into_iter().filter(apart).find(|p| p.contains(&touch.cell())) {
        piece.iter().for_each(|i| out[*i] = 1.0);
        return out;
    }
    let inner = erode(on, BOTH);
    for piece in pieces(|i| inner[i] > 0.5 * there).into_iter().filter(apart) {
        let mut core = vec![0f32; CELLS];
        piece.iter().for_each(|i| core[*i] = 1.0);
        let whole = dilate(&core, BOTH);
        if whole[touch.cell()] > 0.5 {
            return whole;
        }
    }
    out
}

/// Something that does not belong, by a point on it and its colour there.
#[derive(Clone)]
struct Unlike {
    touch: Touch,
    colour: [f32; 3],
}

impl Unlike {
    /// The middle colour of a little of the picture round the point, so a
    /// stroke of a pen beside it does not count.
    fn new(touch: Touch, rgb: &[u8], width: usize) -> Unlike {
        let height = rgb.len() / 3 / width;
        let r = (width / 180).max(3);
        let (x, y) = (
            ((touch.x * width as f32) as usize).min(width - 1),
            ((touch.y * height as f32) as usize).min(height - 1),
        );
        let colour = [0, 1, 2].map(|c| {
            let mut near: Vec<u8> = (y.saturating_sub(r)..(y + r + 1).min(height))
                .flat_map(|y| (x.saturating_sub(r)..(x + r + 1).min(width)).map(move |x| rgb[(y * width + x) * 3 + c]))
                .collect();
            near.sort_unstable();
            near[near.len() / 2] as f32
        });
        Unlike { touch, colour }
    }

    fn off(&self, c: [f32; 3]) -> f32 {
        (0..3).map(|i| (c[i] - self.colour[i]).abs()).fold(0.0, f32::max)
    }

    /// Take what looks like it out of a matte, near the point and near the
    /// edge, and with it anything as thin as handwriting. What looks
    /// different, such as hair in front of it, stays. Nothing is taken from
    /// the cells to `keep`, 0 to 1. Gives how many cells were taken of what
    /// is surely the `person`.
    fn erase(&self, alpha: &mut [f32], rgb: &[u8], part: Rect, (width, height): (usize, usize), keep: &[f32], person: &[f32]) -> f32 {
        // `alpha` and `rgb` are of the part; places are in the whole picture.
        let (left, top, across) = (part.0, part.1, part.2 - part.0);
        let reach = width as f32 / 16.0;
        let (cx, cy) = (self.touch.x * width as f32, self.touch.y * height as f32);
        let side = |c: f32, lo: usize, hi: usize| (((c - reach).max(0.0) as usize).clamp(lo, hi), ((c + reach).ceil() as usize + 1).clamp(lo, hi));
        let ((x0, x1), (y0, y1)) = (side(cx, part.0, part.2), side(cy, part.1, part.3));
        if x0 == x1 || y0 == y1 {
            return 0.0;
        }
        let place = |x: usize, y: usize| (y - top) * across + x - left;
        let (w, h) = (x1 - x0, y1 - y0);
        let differs: Vec<f32> = (0..w * h)
            .map(|i| {
                let p = &rgb[place(x0 + i % w, y0 + i / w) * 3..][..3];
                ramp(self.off([p[0] as f32, p[1] as f32, p[2] as f32]), 25.0, 70.0)
            })
            .collect();
        // Thin things go: only what holds a small square anywhere is kept.
        let r = (width / 360).max(1);
        let least = |v: &[f32], sign: f32| -> Vec<f32> {
            let pass = |v: &[f32], step: usize, along: &dyn Fn(usize) -> (usize, usize)| -> Vec<f32> {
                (0..w * h)
                    .map(|i| {
                        let (at, size) = along(i);
                        (at.saturating_sub(r)..(at + r + 1).min(size))
                            .map(|q| v[i + q * step - at * step] * sign)
                            .fold(f32::MAX, f32::min)
                            * sign
                    })
                    .collect()
            };
            pass(&pass(v, 1, &|i| (i % w, w)), w, &|i| (i / w, h))
        };
        let stays = least(&least(&differs, 1.0), -1.0);
        let stays: Vec<f32> = stays.iter().zip(&differs).map(|(s, d)| s.min(*d)).collect();
        // Only what is joined to the outside or to the point, through more of
        // the same: a forehead as bright as the wall has hair in between.
        let mut joined = vec![false; w * h];
        let mut next: Vec<usize> = (0..w * h)
            .filter(|i| {
                let (x, y) = (x0 + i % w, y0 + i / w);
                stays[*i] < 0.5 && (alpha[place(x, y)] < 0.3 || (x as f32 - cx).abs().max((y as f32 - cy).abs()) <= r as f32)
            })
            .collect();
        next.iter().for_each(|i| joined[*i] = true);
        while let Some(i) = next.pop() {
            for (step, ok) in [(1, i % w + 1 < w), (w, i / w + 1 < h)] {
                let on = ok.then(|| i + step);
                let back = (if step == 1 { i % w > 0 } else { i / w > 0 }).then(|| i - step);
                for q in on.into_iter().chain(back) {
                    if !joined[q] && stays[q] < 0.5 {
                        joined[q] = true;
                        next.push(q);
                    }
                }
            }
        }
        // And the soft border of it.
        let joined = box_means::<1>(w, h, 1, |y, out| out.iter_mut().zip(&joined[y * w..]).for_each(|(o, j)| *o = *j as u8 as f32));
        let cell = |v: usize, size: usize| v as f32 * G as f32 / size as f32;
        let here = (cell(x0, width), cell(y0, height), cell(x1, width), cell(y1, height));
        let (keep, person) = (resize(keep, (G, G), here, (w, h)), resize(person, (G, G), here, (w, h)));
        let mut taken = 0.0;
        for i in 0..w * h {
            let (x, y) = (x0 + i % w, y0 + i / w);
            let far = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt() / reach;
            let here = ramp(far, 1.0, 0.8) * (1.0 - keep[i]) * (joined[i] * 4.0).min(1.0);
            let a = &mut alpha[place(x, y)];
            let less = *a * here * (1.0 - stays[i]);
            taken += less * person[i];
            *a -= less;
        }
        taken * CELLS as f32 / (width * height) as f32
    }
}

/// What to make a matte of.
pub struct Order<'a> {
    /// The video's content, to know it by.
    pub video: &'a str,
    pub file: &'a Path,
    pub index: &'a Index,
    pub width: usize,
    pub height: usize,
    /// Source frames, both included.
    pub first: i64,
    pub last: i64,
    /// Frames from one key frame to the next.
    pub step: i64,
    /// The one person wanted; everyone when absent.
    pub person: Option<Touch>,
    pub touches: Vec<Touch>,
}

pub struct Made {
    pub people: Vec<MattePerson>,
    pub doubts: Vec<MatteDoubt>,
    pub sheet: Sheet,
    /// Stretches of source frames in which the person asked for was not found.
    pub lost: Vec<(i64, i64)>,
    /// Where points against something took most of the person: the frame, and the share.
    pub taken: Option<(i64, f32)>,
}

/// A mask as it is kept: eighths, so -16 to 16.
type Mask = Vec<i8>;

fn keep(m: &[f32]) -> Mask {
    m.iter().map(|v| (v * 8.0).clamp(-127.0, 127.0) as i8).collect()
}

/// A mask as a share of each cell, 0 to 1: solid from just above the middle.
fn solid(m: &Mask) -> Vec<f32> {
    m.iter().map(|v| (*v as f32 / 8.0 + 0.25).clamp(0.0, 1.0)).collect()
}

fn overlap(a: &[f32], b: &Mask) -> f32 {
    let (mut both, mut any) = (0u32, 0u32);
    for (a, b) in a.iter().zip(b) {
        both += (*a > 0.0 && *b > 0) as u32;
        any += (*a > 0.0 || *b > 0) as u32;
    }
    both as f32 / any.max(1) as f32
}

/// The large pieces of a mask in which the edge model has `seen` nobody: a
/// cushion taken along, not a sleeve it misses. A piece with a point in it
/// that someone said belongs is not one.
fn taken_along(m: &Mask, seen: impl Fn(usize) -> bool, asked: &[Touch]) -> Vec<bool> {
    let mut out = vec![false; CELLS];
    for piece in pieces(|i| m[i] > -8 && !seen(i)) {
        if piece.len() * 130 > CELLS && !asked.iter().any(|t| t.belongs && piece.contains(&t.cell())) {
            piece.into_iter().for_each(|i| out[i] = true);
        }
    }
    out
}

fn area(m: &Mask) -> usize {
    m.iter().filter(|v| **v > 0).count()
}

/// A key frame as the background is looked for in it: colour, and what the
/// cell was: 0 for perhaps somebody, or [`NOBODY`] or [`FURNITURE`].
type Small = Vec<[u8; 4]>;
const NOBODY: u8 = 1;
/// Nobody, though the person model takes it for part of someone. What moves
/// in front of it is that someone.
const FURNITURE: u8 = 2;

/// Colours no cell has, where a frame was not read.
const UNREAD: [f32; 3] = [1e6; 3];

/// A frame, or the part of it that was read, on the grid.
struct Grid {
    shrink: Shrink,
    /// The cells that lie wholly inside what was read.
    read: Vec<bool>,
}

impl Grid {
    fn new(part: Rect, width: usize, height: usize) -> Grid {
        let (x0, y0, x1, y1) = part;
        let at = |v: usize, from: usize| v as f32 - from as f32;
        let shrink = Shrink::new((x1 - x0, y1 - y0), (at(0, x0), at(0, y0), at(width, x0), at(height, y0)), (G, G));
        // A cell is mixed from up to one more cell each way.
        let inside = |i: usize, size: usize, from: usize, upto: usize| {
            let cell = (size as f32 / G as f32).max(1.0);
            let middle = (i as f32 + 0.5) * size as f32 / G as f32;
            (from == 0 || middle - cell >= from as f32) && (upto == size || middle + cell <= upto as f32)
        };
        let read = (0..CELLS).map(|i| inside(i % G, width, x0, x1) && inside(i / G, height, y0, y1)).collect();
        Grid { shrink, read }
    }

    fn small(&self, rgb: &[u8]) -> Vec<[f32; 3]> {
        let p = self.shrink.run(rgb);
        let p: Vec<Vec<f32>> = p.chunks_exact(CELLS).map(|c| blur(c, 1.0)).collect();
        (0..CELLS).map(|i| if self.read[i] { [p[0][i], p[1][i], p[2][i]] } else { UNREAD }).collect()
    }
}

/// A key frame ready for the models.
struct Key {
    at: usize,
    see: Vec<f32>,
    low: Vec<f32>,
    small: Vec<[f32; 3]>,
    /// The colours at the points on it that do not belong.
    unlike: Vec<Unlike>,
}

/// Follows people from key frame to key frame.
struct Tracker<'a> {
    models: &'a mut dyn Models,
    one: bool,
    /// Whether each person found is in the matte.
    chosen: Vec<bool>,
    /// For each key frame, each person's mask, where they are in sight.
    masks: Vec<Vec<Option<Mask>>>,
    /// For each key frame, where the edge model saw anyone, to 255.
    seen: Vec<Vec<u8>>,
    /// Points that were against a whole person: there is nothing else to take away.
    against: Vec<Touch>,
}

/// Points kept up over the next key frames: whose, where, and for how long.
type Kept = Vec<(usize, Touch, usize)>;

impl Tracker<'_> {
    /// Someone new, from one point on them. `fg` is where anyone is; without
    /// it, whatever is at the point.
    fn pick_new(&mut self, point: (f32, f32), fg: Option<&[f32]>, others: &[Option<Mask>]) -> Result<Vec<f32>> {
        let no: Vec<_> = others.iter().flatten().flat_map(|o| deep(|i| o[i] > 0, 2)).collect();
        let first = self.models.pick(&Prompt {
            yes: vec![point],
            no: no.clone(),
            within: None,
        })?;
        // The largest that is all person: someone rather than their glasses,
        // which is what a model asked about a face is surest of. Failing
        // that, the largest that is mostly person.
        let whole = |c: &&Candidate, least: f32| {
            let cells = c.mask.iter().filter(|v| **v > 0.0).count();
            let people = fg.map_or(cells, |fg| c.mask.iter().zip(fg).filter(|(v, f)| **v > 0.0 && **f > 0.5).count());
            (cells >= 60 && people as f32 > least * cells as f32).then_some(cells)
        };
        let sure = |a: &&Candidate, b: &&Candidate| a.score.total_cmp(&b.score);
        let best = match fg {
            Some(_) => [0.8, 0.5]
                .iter()
                .find_map(|least| first.iter().filter(|c| whole(c, *least).is_some()).max_by_key(|c| whole(c, *least)))
                .or_else(|| first.iter().max_by(sure)),
            None => first.iter().max_by(sure),
        };
        let Some(best) = best else { return Ok(vec![-16.0; CELLS]) };
        let Some(b) = bounds(|i| best.mask[i] > 0.0) else {
            return Ok(best.mask.clone());
        };
        let mut yes = vec![point];
        yes.extend(deep(|i| best.mask[i] > 0.0, 3));
        let was = keep(&best.mask);
        let again = self.models.pick(&Prompt {
            yes,
            no,
            within: Some((b.0 as f32, b.1 as f32, b.2 as f32, b.3 as f32)),
        })?;
        let fit = |c: &Candidate| c.score + 2.0 * overlap(&c.mask, &was);
        Ok(again
            .into_iter()
            .max_by(|a, b| fit(a).total_cmp(&fit(b)))
            .map_or_else(|| best.mask.clone(), |c| c.mask))
    }

    /// Where a person nobody accounts for stands, if there is one.
    fn unexplained(fg: &[f32], people: &[Option<Mask>]) -> Option<(f32, f32)> {
        let mut taken = vec![0f32; CELLS];
        for m in people.iter().flatten() {
            taken.iter_mut().zip(m).for_each(|(t, v)| *t = t.max((*v > 0) as u8 as f32));
        }
        let taken = dilate(&taken, 4);
        let piece = pieces(|i| fg[i] > 0.6 && taken[i] == 0.0).into_iter().max_by_key(Vec::len)?;
        // Smaller than this is a hand, or a face on a poster.
        if piece.len() * 80 < CELLS {
            return None;
        }
        let mut inside = vec![false; CELLS];
        piece.iter().for_each(|i| inside[*i] = true);
        deep(|i| inside[i], 1).first().copied()
    }

    /// Everyone at key frame `key`, from where they were on the one before.
    fn step(&mut self, key: Key, was: &[Option<Mask>], touches: &[Touch], held: &mut Kept, lately: &mut [f32], begin: Option<Touch>) -> Result<()> {
        let clock = crate::timing::start();
        let low = self.models.see()?;
        let clock = crate::timing::add("cutout: see", clock);
        let mut now: Vec<Option<Vec<f32>>> = vec![None; self.chosen.len()];
        let (w, h) = LOW;
        let fg = resize(&low, LOW, (0.0, 0.0, w as f32, h as f32), (G, G));
        lately.iter_mut().zip(&fg).for_each(|(l, f)| *l = (*l * 0.9).max(*f));
        self.seen[key.at] = fg.iter().map(|f| (f * 255.0) as u8).collect();
        if let Some(p) = begin {
            self.chosen.push(true);
            now.push(Some(self.pick_new(p.point(), Some(&fg), &[])?));
        }

        // Whose each new point is: the person it is on, or the nearest to it.
        let mut fresh = Vec::new();
        for t in touches {
            let on = (0..was.len()).find(|p| self.chosen[*p] && was[*p].as_ref().is_some_and(|m| m[t.cell()] > 0));
            let whose = if self.one {
                Some(0)
            } else if t.belongs && on.is_none() {
                (0..was.len()).find(|p| self.chosen[*p] && was[*p].as_ref().is_some_and(|m| dilate(&solid(m), 10)[t.cell()] > 0.5))
            } else {
                on
            };
            match whose {
                Some(p) => fresh.push((p, *t, HOLD)),
                None if t.belongs && self.chosen.len() < MOST => {
                    let m = self.pick_new(t.point(), None, was)?;
                    self.chosen.push(true);
                    now.resize(self.chosen.len(), None);
                    *now.last_mut().expect("just added") = Some(m);
                }
                // On someone who is left out already: it says no more than that.
                None if !t.belongs && was.iter().flatten().any(|m| m[t.cell()] > 0) => self.against.push(*t),
                None => {}
            }
        }
        // A point holds while the person stays on it, or off it.
        held.retain(|(p, t, left)| *left > 0 && was.get(*p).and_then(Option::as_ref).is_some_and(|m| (m[t.cell()] > 0) == t.belongs));
        held.iter_mut().for_each(|h| h.2 -= 1);
        held.extend(fresh.iter().copied());

        let mut dropped = Vec::new();
        for p in 0..was.len().min(now.len()) {
            if now[p].is_some() {
                continue;
            }
            let mine: Vec<Touch> = held.iter().filter(|h| h.0 == p).map(|h| h.1).collect();
            let old = was[p].as_ref().filter(|m| area(m) >= 40);
            if old.is_none() && !mine.iter().any(|t| t.belongs) {
                continue;
            }
            let ask = ask_for(p, was, &mine, lately);
            // A point corrects a person; it does not make a scrap of them. When
            // the model has nothing else to offer, they stay as they were.
            // Unless there is nobody where they stood: then they have left.
            let there = old.is_some_and(|o| (0..CELLS).filter(|i| o[*i] > 0).map(|i| fg[i]).sum::<f32>() > 0.3 * area(o) as f32);
            let against = self.one && there && mine.iter().any(|t| !t.belongs);
            let scrap = |c: &Candidate| old.is_some_and(|o| (c.mask.iter().filter(|v| **v > 0.0).count() as f32) < 0.3 * area(o) as f32);
            let fit = |c: &Candidate| {
                c.score + old.map_or(0.0, |o| 2.0 * overlap(&c.mask, o)) + mine.iter().filter(|t| (c.mask[t.cell()] > 0.0) == t.belongs).count() as f32 * 4.0
            };
            let answers = self.models.pick(&ask)?;
            let best = answers.iter().filter(|c| !(against && scrap(c))).max_by(|a, b| fit(a).total_cmp(&fit(b)));
            now[p] = match (best, old) {
                (Some(c), _) => Some(c.mask.clone()),
                (None, Some(old)) => Some(old.iter().map(|v| *v as f32 / 8.0).collect()),
                (None, None) => None,
            };
            // Of everyone, a point against someone the model cannot take a
            // piece from is against them altogether.
            if let Some(old) = old.filter(|_| !self.one && fresh.iter().any(|(q, t, _)| *q == p && !t.belongs)) {
                let m = now[p].as_ref().expect("the model answered");
                if (m.iter().filter(|v| **v > 0.0).count() as f32) < 0.6 * area(old) as f32 || mine.iter().any(|t| !t.belongs && m[t.cell()] > 0.0) {
                    self.chosen[p] = false;
                    now[p] = answers
                        .into_iter()
                        .max_by(|a, b| overlap(&a.mask, old).total_cmp(&overlap(&b.mask, old)))
                        .map(|c| c.mask);
                    dropped.push(p);
                    self.against.extend(fresh.iter().filter(|(q, t, _)| *q == p && !t.belongs).map(|f| f.1));
                }
            }
        }
        held.retain(|h| !dropped.contains(&h.0));
        // A point the model would not follow is followed here: against
        // something, for what looks like it. Not where the edge model sees
        // the person too: what may go there is decided on every frame.
        let alike = |t: &Touch, i: usize| key.unlike.iter().any(|u| u.touch.x == t.x && u.touch.y == t.y && u.off(key.small[i]) < 45.0);
        for (p, t, _) in fresh.iter().filter(|f| !dropped.contains(&f.0)) {
            let Some(m) = now[*p].as_mut().filter(|m| (m[t.cell()] > 0.0) != t.belongs) else {
                continue;
            };
            let on: Vec<f32> = m.iter().map(|v| (*v > 0.0) as u8 as f32).collect();
            let other = foreign(&on, &body(&on), t);
            m.iter_mut()
                .enumerate()
                .filter(|(i, _)| t.covers(*i) && (t.belongs || alike(t, *i) && (fg[*i] < 0.5 || other[*i] > 0.5)))
                .for_each(|(_, v)| *v = if t.belongs { 4.0 } else { -4.0 });
        }

        let mut kept = settle(&now);
        if begin.is_some() || was.is_empty() || !self.one {
            while self.chosen.len() < MOST {
                let Some(point) = Self::unexplained(&fg, &kept) else { break };
                let m = self.pick_new(point, Some(&fg), &kept)?;
                let new = keep(&m);
                // The model sees nobody there: do not ask again.
                if area(&new) < 60 || kept.iter().flatten().any(|k| overlap(&m, k) > 0.5) {
                    break;
                }
                self.chosen.push(!self.one);
                now.push(Some(m));
                kept = settle(&now);
            }
            // The first was found before the others were known. Now each is
            // asked about again, as on every key frame to come.
            if was.is_empty() && self.chosen.len() > 1 {
                for p in 0..now.len() {
                    if let Some(m) = kept[p].as_ref() {
                        let fit = |c: &Candidate| c.score + 2.0 * overlap(&c.mask, m);
                        now[p] = self
                            .models
                            .pick(&ask_for(p, &kept, &[], lately))?
                            .into_iter()
                            .max_by(|a, b| fit(a).total_cmp(&fit(b)))
                            .map(|c| c.mask);
                    }
                }
                kept = settle(&now);
            }
        }
        self.masks[key.at] = kept;
        crate::timing::add("cutout: pick", clock);
        Ok(())
    }
}

/// What to ask the person model about person `p`, from the masks of the key
/// frame before and the corrections that hold for them.
fn ask_for(p: usize, was: &[Option<Mask>], mine: &[Touch], lately: &[f32]) -> Prompt {
    let mut ask = Prompt::default();
    for t in mine {
        if t.belongs { &mut ask.yes } else { &mut ask.no }.push(t.point());
    }
    for m in was.iter().enumerate().filter(|(q, _)| *q != p).filter_map(|(_, m)| m.as_ref()) {
        ask.no.extend(deep(|i| m[i] > 0, 2));
    }
    if let Some(m) = was[p].as_ref().filter(|m| area(m) >= 40) {
        // Six well apart: with fewer the model is unsure of faces and
        // hands. None on what only this model took for the person, or
        // a cushion once taken along would be asked for ever after.
        let mut extra = taken_along(m, |i| lately[i] >= 0.3, mine);
        let no = deep(|i| m[i] > 0 && extra[i], 1);
        // Nor on what someone said does not belong: near the point, and the
        // whole of a piece that stands apart.
        for t in mine.iter().filter(|t| !t.belongs) {
            for piece in pieces(|i| m[i] > 0) {
                if piece.len() * 2 < area(m) && piece.iter().any(|i| t.covers(*i)) {
                    piece.iter().for_each(|i| extra[*i] = true);
                }
            }
            (0..CELLS).filter(|i| t.covers(*i)).for_each(|i| extra[i] = true);
        }
        ask.yes.extend(deep(|i| m[i] > 0 && !extra[i], 6 - no.len()));
        ask.no.extend(no);
        let on = |i: usize| m[i] > 0 || mine.iter().any(|t| t.belongs && t.covers(i));
        ask.within = bounds(on).map(|(x0, y0, x1, y1)| {
            let (x, y) = ((x1 - x0) as f32 * 0.06 + 2.0, (y1 - y0) as f32 * 0.06 + 2.0);
            (
                (x0 as f32 - x).max(0.0),
                (y0 as f32 - y).max(0.0),
                (x1 as f32 + x).min(G as f32),
                (y1 as f32 + y).min(G as f32),
            )
        });
    }
    ask
}

/// Give each cell to whoever has the best claim to it. The masks come with a
/// fine checkered noise, which would stripe the line between two people.
fn settle(now: &[Option<Vec<f32>>]) -> Vec<Option<Mask>> {
    let now: Vec<Option<Vec<f32>>> = now
        .iter()
        .map(|m| m.as_ref().map(|m| blur(&m.iter().map(|v| v.clamp(-16.0, 16.0)).collect::<Vec<_>>(), 1.0)))
        .collect();
    let mut top = vec![(f32::MIN, usize::MAX, f32::MIN); CELLS];
    for (p, m) in now.iter().enumerate() {
        for (t, v) in top.iter_mut().zip(m.iter().flatten()) {
            if *v > t.0 {
                *t = (*v, p, t.0);
            } else if *v > t.2 {
                t.2 = *v;
            }
        }
    }
    now.iter()
        .enumerate()
        .map(|(p, m)| {
            m.as_ref()
                .map(|m| keep(&m.iter().zip(&top).map(|(v, t)| v.min(v - if t.1 == p { t.2 } else { t.0 })).collect::<Vec<_>>()))
        })
        .collect()
}

/// Size of the small picture people are first looked for in.
pub const LOW: (usize, usize) = (512, 288);

/// Key frames to visit in order, from the masks of another.
struct Pass {
    from: Option<usize>,
    keys: Vec<usize>,
}

/// The order to visit key frames in: from the frame the person was pointed
/// out on to the end, then back to the start; then back from each
/// correction, half way to the point before it, so it reaches both ways.
/// A first key frame with corrections is visited twice: to find everyone,
/// and then to correct that.
fn passes(count: usize, anchor: usize, corrected: &[usize]) -> Vec<Pass> {
    let twice = corrected.contains(&anchor).then_some(anchor);
    let mut out = vec![
        Pass {
            from: None,
            keys: twice.into_iter().chain(anchor..count).collect(),
        },
        Pass {
            from: Some(anchor),
            keys: (0..anchor).rev().collect(),
        },
    ];
    for (i, c) in corrected.iter().enumerate() {
        let keys: Vec<usize> = if *c > anchor {
            let before = corrected[..i].iter().copied().filter(|b| b > &anchor).max().unwrap_or(anchor);
            (before + (c - before) / 2 + 1..*c).rev().collect()
        } else {
            let after = corrected[i + 1..].iter().copied().filter(|b| b < &anchor).min().unwrap_or(anchor);
            (c + 1..after - (after - c) / 2).collect()
        };
        if *c != anchor {
            out.push(Pass { from: Some(*c), keys });
        }
    }
    out.retain(|p| !p.keys.is_empty());
    out
}

/// Read and prepare the key frames of `order`, in that order, a few at a
/// time: a file is only read forward, so a way back is read in short runs.
fn read_keys(o: &Order, keys: &[i64], order: &[usize], send: impl Fn(Result<Key>) -> bool) {
    /// Key frames asked of one decoder.
    const RUN: usize = 64;
    let (w, h) = (o.width, o.height);
    let most_back = depth(w * h * 3, 200_000_000, 8).max(1);
    let whole = (0.0, 0.0, w as f32, h as f32);
    let (see, low) = (Shrink::new((w, h), whole, (SEE, SEE)), Shrink::new((w, h), whole, LOW));
    let grid = Grid::new((0, 0, w, h), w, h);
    let ready = |at: usize, rgb: &[u8]| Key {
        at,
        see: see.run(rgb),
        low: low.run(rgb),
        small: grid.small(rgb),
        unlike: o
            .touches
            .iter()
            .filter(|t| !t.belongs && t.frame == keys[at])
            .map(|t| Unlike::new(*t, rgb, w))
            .collect(),
    };
    let pick = |at: &[usize], each: &mut dyn FnMut(usize, &[u8]) -> bool| {
        let wanted: Vec<i64> = at.iter().map(|k| keys[*k]).collect();
        crate::media::picked_frames(o.file, w as u32, h as u32, o.index, &wanted, |i, rgb| each(at[i], rgb))
    };
    let mut rest = order;
    while !rest.is_empty() {
        let forward = (1 + rest.windows(2).take_while(|w| w[1] == w[0] + 1).count()).min(RUN);
        let mut going = true;
        let run = if forward > 1 || rest.len() == 1 {
            let read = pick(&rest[..forward], &mut |at, rgb| {
                going = send(Ok(ready(at, rgb)));
                going
            });
            read.map(|_| forward)
        } else {
            let back = (1 + rest.windows(2).take_while(|w| w[1] + 1 == w[0]).count()).min(most_back);
            let mut at = rest[..back].to_vec();
            at.sort_unstable();
            let mut held = Vec::new();
            let read = pick(&at, &mut |at, rgb| {
                held.push((at, rgb.to_vec()));
                true
            });
            going = read.is_err() || held.into_iter().rev().all(|(at, rgb)| send(Ok(ready(at, &rgb))));
            read.map(|_| back)
        };
        match run {
            Ok(run) if going => rest = &rest[run..],
            Ok(_) => return,
            Err(e) => {
                send(Err(e));
                return;
            }
        }
    }
}

/// Farther than any two colours are.
const NEVER: f32 = 1e4;

/// How much a cell changed, from how far it is from the background known
/// there. Nothing where none is known.
fn moving(d: f32, from: f32, upto: f32) -> f32 {
    if d >= NEVER {
        0.0
    } else {
        ramp(d, from, upto)
    }
}

/// How far each cell's colour is from any key frame near `at` in which the
/// cell was clearly nobody: small for background that was seen before, even
/// if somebody has stood there since. [`NEVER`] where it never was nobody.
fn away(now: &[[f32; 3]], keys: &[Small], at: usize) -> Vec<f32> {
    let mut out = vec![NEVER; CELLS];
    for key in keys[at.saturating_sub(NEAR)..(at + NEAR + 1).min(keys.len())].iter() {
        for ((o, k), n) in out.iter_mut().zip(key).zip(now) {
            let far = |c: usize| (n[c] - k[c] as f32).abs();
            let d = far(0).max(far(1)).max(far(2)) + if k[3] != 0 { 0.0 } else { NEVER };
            *o = o.min(d);
        }
    }
    out
}

/// A source frame on its way through.
struct Frame {
    at: i64,
    rgb: Vec<u8>,
    small: Vec<[f32; 3]>,
    /// The part of it the edge model sees, and its brightness, to 1.
    net: Vec<f32>,
    guide: Vec<f32>,
}

/// What the key frames say of a frame, before the edge model does. Shares
/// of each cell, 0 to 1.
struct Known {
    /// Inside the person on both key frames, and how much of it by now.
    both: Vec<f32>,
    mid: Vec<f32>,
    /// What the person model made of it at most, above 0 for the person.
    either: Vec<f32>,
    /// Not the background seen there before.
    moved: Vec<f32>,
    /// Just the background seen there before, and not what the key frames show.
    bare: Vec<bool>,
    /// Whose it is, if somebody's.
    share: Vec<f32>,
    /// Where the edge model is listened to.
    allow: Vec<f32>,
    /// Perhaps the person on a key frame, and not the background: a quick hand.
    loose: Vec<f32>,
    /// How much the outline changes between the key frames.
    change: f32,
}

/// What is known once every key frame is done.
struct Plan<'a> {
    order: &'a Order<'a>,
    keys: Vec<i64>,
    small: Vec<Small>,
    /// Those in the matte, and everyone else, on each key frame.
    mine: Vec<Mask>,
    rest: Option<Vec<Mask>>,
    /// The part of the picture the edge model sees, and at what size.
    part: Rect,
    net: (usize, usize),
    unlike: Vec<Unlike>,
    /// The bodies of those in the matte on each key frame, when there are
    /// points against something.
    bodies: Vec<Vec<bool>>,
}

/// One frame's matte, and how doubtful it is.
struct Drawn {
    alpha: Vec<u8>,
    doubt: f32,
    why: &'static str,
    /// Share of the person that points against something took away.
    taken: f32,
}

const BITTEN: &str = "a point against something took part of the person with it";

/// What the next frame's matte is steadied against.
struct Last {
    /// From before points took anything away, so that what they take is
    /// counted in full on every frame.
    alpha: Vec<f32>,
    small: Vec<[f32; 3]>,
    cells: Vec<f32>,
}

impl Plan<'_> {
    /// The key frames before and after a frame.
    fn beside(&self, frame: i64) -> (usize, usize) {
        let a = self.keys.partition_point(|k| *k <= frame).max(1) - 1;
        (a, (a + 1).min(self.keys.len() - 1))
    }

    fn known(&self, frame: i64, small: &[[f32; 3]]) -> Known {
        let (a, b) = self.beside(frame);
        let t = if a == b {
            0.0
        } else {
            (frame - self.keys[a]) as f32 / (self.keys[b] - self.keys[a]) as f32
        };
        let between = |x: &[f32], y: &[f32]| -> Vec<f32> { x.iter().zip(y).map(|(x, y)| x * (1.0 - t) + y * t).collect() };
        let (la, lb) = (&self.mine[a], &self.mine[b]);
        let (ma, mb) = (solid(la), solid(lb));
        let either: Vec<f32> = la.iter().zip(lb).map(|(a, b)| *a.max(b) as f32 / 8.0).collect();
        let d = away(small, &self.small, if t < 0.5 { a } else { b });
        let moved: Vec<f32> = d.iter().map(|d| moving(*d, 12.0, 26.0)).collect();
        // Closed over: where a hand has the colour of what is behind it, it is still a hand.
        let before = |i: usize| self.small[a][i][3] == FURNITURE || self.small[b][i][3] == FURNITURE;
        let loose: Vec<f32> = (0..CELLS)
            .map(|i| moved[i] * if before(i) { 1.0 } else { ramp(either[i], -2.0, 0.0) })
            .collect();
        let mut whole = erode(&dilate(&loose, 4), 4);
        // Not at the picture's edge, where closing has nothing to close against.
        for i in (0..CELLS).filter(|i| i % G < 5 || i % G >= G - 5 || i / G < 5) {
            whole[i] = loose[i];
        }
        let loose = blur(&erode(&whole, 1), 0.8);
        // Gone, and not just of the colour of what is behind: it looked
        // different on both key frames that say it was there.
        let gone = |i: usize, k: usize| (0..3).any(|c| (small[i][c] - self.small[k][i][c] as f32).abs() > 10.0);
        let bare = (0..CELLS).map(|i| d[i] < 6.0 && gone(i, a) && gone(i, b)).collect();
        let mid = between(&ma, &mb);

        // Whose it is, where the edge model sees somebody: the nearest person's.
        let far = |v: &[f32]| -> Vec<f32> {
            let (p, q, r) = (blur(v, 4.0), blur(v, 12.0), blur(v, 40.0));
            (0..CELLS).map(|i| v[i] + 1e-2 * p[i] + 1e-4 * q[i] + 1e-6 * r[i]).collect()
        };
        let share: Vec<f32> = match &self.rest {
            None => vec![1.0; CELLS],
            Some(rest) => {
                let (m, n) = (far(&mid), far(&between(&solid(&rest[a]), &solid(&rest[b]))));
                m.iter()
                    .zip(&n)
                    .map(|(m, n)| ((m / (m + n + 1e-12) - 0.5) * 3.0 + 0.5).clamp(0.0, 1.0))
                    .collect()
            }
        };
        // And whether it is anyone: near a mask, or close by and moving. Only
        // a clear no overrules the edge model: half a no is said of faces too.
        let maybe: Vec<f32> = either.iter().map(|e| ramp(*e, -2.5, -1.0)).collect();
        let widest: Vec<f32> = ma.iter().zip(&mb).map(|(a, b)| a.max(*b)).collect();
        let (near, reach) = (blur(&dilate(&widest, 2), 1.5), blur(&widest, 10.0));
        let allow = (0..CELLS)
            .map(|i| {
                let near = (near[i] * 2.0).min(1.0).max(maybe[i]);
                let known = if either[i] < -2.0 { ramp(d[i], 2.0, 8.0) } else { 1.0 };
                (near + (1.0 - near) * moved[i] * (reach[i] * 8.0).min(1.0)) * known * share[i]
            })
            .collect();
        let size = mid.iter().sum::<f32>().max(CELLS as f32 / 200.0);
        let change = if a == b {
            0.0
        } else {
            ma.iter().zip(&mb).map(|(a, b)| (a - b).abs()).sum::<f32>() / size
        };
        Known {
            both: ma.iter().zip(&mb).map(|(a, b)| a.min(*b)).collect(),
            mid,
            either,
            moved,
            bare,
            share,
            allow,
            loose,
            change,
        }
    }

    /// Where points against something take nothing: well inside the person
    /// and round every point that belongs; and just inside what both models
    /// call the person, unless the point is on something else.
    fn protected(&self, t: &Together) -> (Vec<f32>, Vec<f32>) {
        /// Cells from the edge a point may reach into what one model calls the person.
        const ONE: usize = 9;
        // The picture's border is an edge here: a thing may come in from it.
        let inside = |i: usize| i % G > 0 && i % G < G - 1 && i / G > 0 && i / G < G - 1;
        let any: Vec<f32> = (0..CELLS).map(|i| if inside(i) { t.cells[i] } else { 0.0 }).collect();
        let (one, both) = (blur(&erode(&any, ONE), 1.5), blur(&erode(&t.agreed, BOTH), 1.0));
        let asked: Vec<&Touch> = self.order.touches.iter().chain(&self.order.person).filter(|t| t.belongs).collect();
        let round = blur(&(0..CELLS).map(|i| asked.iter().any(|t| t.covers(i)) as u8 as f32).collect::<Vec<_>>(), 0.8);
        (one.iter().zip(&round).map(|(a, b)| a.max(*b)).collect(), both)
    }

    /// What both models say of a frame, brought together on the grid.
    fn together(&self, known: Known, net: &[f32]) -> Together {
        let o = self.order;
        let (w, h) = (o.width, o.height);
        let Known {
            mut both,
            mid,
            either,
            moved,
            bare,
            share,
            mut allow,
            loose,
            change,
        } = known;

        // The edge model's answer, on the grid.
        let (x0, y0, x1, y1) = self.part;
        let (nw, nh) = self.net;
        let mut seen = vec![0f32; CELLS];
        {
            // Each grid cell inside the part, as a place in the model's picture.
            let to = |c: f32, size: usize, from: usize, upto: usize, n: usize| (c * size as f32 / G as f32 - from as f32) / (upto - from) as f32 * n as f32;
            let whole = resize(
                net,
                self.net,
                (
                    to(0.0, w, x0, x1, nw),
                    to(0.0, h, y0, y1, nh),
                    to(G as f32, w, x0, x1, nw),
                    to(G as f32, h, y0, y1, nh),
                ),
                (G, G),
            );
            for (i, s) in seen.iter_mut().enumerate() {
                let (x, y) = (((i % G) as f32 + 0.5) * w as f32 / G as f32, ((i / G) as f32 + 0.5) * h as f32 / G as f32);
                if x >= x0 as f32 && x < x1 as f32 && y >= y0 as f32 && y < y1 as f32 {
                    *s = whole[i];
                }
            }
        }

        let wanted = |piece: &[usize]| o.touches.iter().any(|t| t.belongs && piece.iter().any(|i| t.covers(*i)));
        // What was there on both key frames may have been away in between.
        for piece in pieces(|i| both[i] > 0.05).iter().filter(|p| !wanted(p)) {
            piece.iter().filter(|i| bare[**i] && seen[**i] < 0.3).for_each(|i| both[*i] = 0.0);
        }
        // And what moved past where it was on either is still theirs, when
        // the edge model sees it joined to them.
        for piece in pieces(|i| seen[i] > 0.4 && (moved[i] > 0.5 || allow[i] > 0.5)) {
            if piece.iter().any(|i| either[*i] > 0.0) {
                piece.iter().for_each(|i| allow[*i] = allow[*i].max(share[*i]));
            }
        }
        // Solid: well inside on both key frames. A solid piece the edge
        // model sees nobody in, and that does not move, is furniture,
        // unless someone said it belongs.
        let mut asked = vec![0f32; CELLS];
        for piece in pieces(|i| both[i] > 0.05) {
            let mean = |v: &[f32]| piece.iter().map(|i| v[*i]).sum::<f32>() / piece.len() as f32;
            if mean(&seen) < 0.3 && mean(&moved) < 0.3 {
                if wanted(&piece) {
                    piece.iter().for_each(|i| asked[*i] = both[*i]);
                }
                piece.iter().for_each(|i| both[*i] = 0.0);
            }
        }
        // Nobody else will draw the edge of what was asked for, so it keeps its own.
        let core = blur(&erode(&both, 2).iter().zip(&asked).map(|(c, a)| c.max(*a)).collect::<Vec<_>>(), 0.8);
        // Scraps on no mask that do not move belong to nobody.
        for piece in pieces(|i| seen[i] * allow[i] > 0.08) {
            if !piece.iter().any(|i| either[*i] > -0.5) && piece.iter().map(|i| moved[*i]).sum::<f32>() < 0.3 * piece.len() as f32 {
                for i in piece {
                    for y in (i / G).saturating_sub(1)..(i / G + 2).min(G) {
                        for x in (i % G).saturating_sub(1)..(i % G + 2).min(G) {
                            allow[y * G + x] = 0.0;
                        }
                    }
                }
            }
        }
        let mut fill: Vec<f32> = (0..CELLS).map(|i| core[i].max(loose[i] * share[i])).collect();
        // A small gap closed in all round is a lens in its rim, not a way
        // through. The rim is thin, so it is looked at a cell wider.
        let rim = dilate(&(0..CELLS).map(|i| fill[i].max(seen[i] * allow[i])).collect::<Vec<_>>(), 1);
        for piece in pieces(|i| rim[i] < 0.4) {
            if piece.len() * 330 < CELLS && !piece.iter().any(|i| i % G == 0 || i % G == G - 1 || i / G == 0 || i / G == G - 1) {
                for i in piece {
                    for y in i / G - 1..=i / G + 1 {
                        for x in i % G - 1..=i % G + 1 {
                            fill[y * G + x] = 1.0;
                        }
                    }
                }
            }
        }
        let cells: Vec<f32> = (0..CELLS).map(|i| fill[i].max(seen[i] * allow[i])).collect();
        // How sure: where the two models disagree away from the edge, and
        // where it is half there.
        let (inner, outer) = (erode(&mid, 3), dilate(&mid, 3));
        let size = mid.iter().sum::<f32>().max(CELLS as f32 / 200.0);
        let (mut split, mut half) = (0.0, 0.0);
        for i in 0..CELLS {
            if inner[i] > 0.9 {
                split += 1.0 - seen[i].min(1.0);
            } else if outer[i] < 0.1 {
                split += cells[i];
            }
            if inner[i] > 0.9 || outer[i] < 0.1 {
                half += 4.0 * cells[i] * (1.0 - cells[i]);
            }
        }
        let doubts = [split / size, half / size, 0.25 * change];
        let agreed = mid.iter().zip(&seen).map(|(m, s)| m.min(*s)).collect();
        Together {
            agreed,
            fill,
            allow,
            cells,
            mid,
            size,
            doubts,
        }
    }

    /// The matte of a frame at the picture's own size, in the part.
    fn draw(&self, f: &Frame, t: &Together, refined: &Refined, last: &mut Option<Last>) -> Drawn {
        let Together { fill, allow, cells, mid, .. } = t;
        let small = &f.small;
        let rgb = &f.rgb[..];
        // Steady: where the picture has not changed, neither does the edge.
        let steady: Option<Vec<f32>> = last.as_ref().map(|l| {
            let d: Vec<f32> = small
                .iter()
                .zip(&l.small)
                .map(|(a, b)| (0..3).map(|c| (a[c] - b[c]).abs()).fold(0.0, f32::max))
                .collect();
            blur(&d, 1.0).into_iter().map(|d| (1.0 - d / 12.0).clamp(0.0, 1.0) * 0.75).collect()
        });

        // A few rows on each thread.
        let (x0, y0, x1, y1) = self.part;
        let (w, h) = (x1 - x0, y1 - y0);
        let cell = |v: usize, size: usize| v as f32 * G as f32 / size as f32;
        let here = (
            cell(x0, self.order.width),
            cell(y0, self.order.height),
            cell(x1, self.order.width),
            cell(y1, self.order.height),
        );
        let on_grid = |v| Resized::new(v, (G, G), here, (w, h));
        let (allow_up, fill_up) = (on_grid(allow), on_grid(fill));
        let steady_up = last.as_ref().zip(steady.as_ref()).map(|(l, s)| (&l.alpha, on_grid(s)));
        let sharp = refined.rows();
        let mut alpha = vec![0f32; w * h];
        in_bands(&mut alpha, w, w * h * 4, |top, rows| {
            let (mut held, mut line, mut edge) = ([Held::new(), Held::new(), Held::new()], vec![0f32; w], vec![0f32; w]);
            let mut held_edge = RefinedHeld::default();
            for (y, out) in rows.chunks_exact_mut(w).enumerate().map(|(i, r)| (top + i, r)) {
                fill_up.row(y, out, &mut held[0]);
                allow_up.row(y, &mut line, &mut held[1]);
                sharp.row(y, &rgb[y * w * 3..][..w * 3], &mut edge, &mut held_edge);
                for ((o, k), v) in out.iter_mut().zip(&line).zip(&edge) {
                    *o = o.max(v * k);
                }
                if let Some((was, steady)) = &steady_up {
                    steady.row(y, &mut line, &mut held[2]);
                    for ((o, p), k) in out.iter_mut().zip(&was[y * w..]).zip(&line) {
                        *o = *o * (1.0 - k) + p * k;
                    }
                }
            }
        });

        // What someone said does not belong, for as long as it is there: its
        // place looks as it did, or the person is in front of it.
        let whole = (!self.unlike.is_empty()).then(|| alpha.clone());
        let mut keep = None;
        let mut taken = 0.0;
        for u in &self.unlike {
            let i = u.touch.cell();
            if u.off(small[i]) < 45.0 || mid[i] > 0.5 {
                let (always, both, bodies) = keep.get_or_insert_with(|| {
                    let (always, both) = self.protected(t);
                    let (a, b) = self.beside(f.at);
                    let bodies: Vec<bool> = self.bodies[a].iter().zip(&self.bodies[b]).map(|(a, b)| *a || *b).collect();
                    (always, both, bodies)
                });
                // Where both models still take what the point is on for the
                // person, it says that they are wrong: about that thing, not
                // about the body beside it.
                let other = foreign(&t.agreed, bodies, &u.touch);
                let keep: Vec<f32> = (0..CELLS).map(|i| always[i].max(both[i] * (1.0 - other[i]))).collect();
                let person: Vec<f32> = t.agreed.iter().zip(&other).map(|(a, o)| a * (1.0 - o)).collect();
                taken += u.erase(&mut alpha, rgb, self.part, (self.order.width, self.order.height), &keep, &person);
            }
        }
        let taken = taken / t.size;
        // And where it changed though the picture did not.
        let moves = last.as_ref().zip(steady.as_ref()).map_or(0.0, |(l, s)| {
            2.0 / t.size * (0..CELLS).filter(|i| s[*i] > 0.6).map(|i| (cells[i] - l.cells[i]).abs()).sum::<f32>()
        });
        let parts = [
            (t.doubts[0], "the two models disagree about part of the person"),
            (t.doubts[1], "a part away from the edge is half transparent"),
            (moves, "the edge moves while the picture does not"),
            (t.doubts[2], "the outline changes quickly"),
            ((10.0 * taken).min(1.0), BITTEN),
        ];
        let why = parts.iter().max_by(|a, b| a.0.total_cmp(&b.0)).expect("some parts").1;
        let drawn = Drawn {
            alpha: alpha.iter().map(|v| (v * 255.0 + 0.5) as u8).collect(),
            doubt: parts.iter().map(|p| p.0).sum(),
            why,
            taken,
        };
        *last = Some(Last {
            alpha: whole.unwrap_or(alpha),
            small: small.clone(),
            cells: cells.clone(),
        });
        drawn
    }
}

/// What the two models say of a frame, on the grid.
struct Together {
    /// What both models call the person.
    agreed: Vec<f32>,
    /// Solid whatever the edge model says, and where it is listened to.
    fill: Vec<f32>,
    allow: Vec<f32>,
    cells: Vec<f32>,
    mid: Vec<f32>,
    /// Cells the person takes.
    size: f32,
    doubts: [f32; 3],
}

/// The edge model's answer at the picture's own size. Where that is larger
/// than what the model saw, stretching alone would leave steps and mush: the
/// edge is drawn again along the picture's own detail. That is a guided
/// filter: near each edge, how the answer goes with brightness is worked out
/// at the model's size and applied to the full-size picture.
struct Refined {
    answer: Vec<f32>,
    /// How the answer goes with brightness and what it is without, a row of
    /// each in turn; and as the last of five rows, where there is an edge: 1
    /// there, falling to 0 a little way off.
    along: Option<(Vec<f32>, Vec<f32>)>,
    from: (usize, usize),
    to: (usize, usize),
}

/// `N` rows `w` wide that lie one after another.
fn lines_of<const N: usize>(rows: &mut [f32], w: usize) -> [&mut [f32]; N] {
    let mut lines = rows.chunks_exact_mut(w);
    std::array::from_fn(|_| lines.next().expect("as many rows as asked for"))
}

/// Rows kept by [`Refined::row`] from one to the next.
type RefinedHeld = ([Held; 4], [Vec<f32>; 3]);

impl Refined {
    fn new(net: &[f32], guide: &[f32], (nw, nh): (usize, usize), part: Rect) -> Refined {
        /// Pixels of the model's picture looked at each way, and the least
        /// change in brightness that counts as detail, of 1, squared.
        const REACH: usize = 2;
        const DETAIL: f32 = 0.0004;
        let to = (part.2 - part.0, part.3 - part.1);
        let along = (to.0 as f32 > nw as f32 * 1.15).then(|| {
            // Means of brightness, its square, the answer, the two together, and edges.
            let first = box_means::<5>(nw, nh, REACH, |y, out| {
                let (g, n) = (&guide[y * nw..][..nw], &net[y * nw..][..nw]);
                let [a, b, c, d, e] = lines_of(out, nw);
                for x in 0..nw {
                    let (g, n) = (g[x], n[x]);
                    (a[x], b[x], c[x], d[x], e[x]) = (g, g * g, n, n * g, (n * (1.0 - n) * 8.0).min(1.0));
                }
            });
            let line = box_means::<2>(nw, nh, REACH, |y, out| {
                let row = &first[y * nw * 5..][..nw * 5];
                let (i, ii, p, ip) = (&row[..nw], &row[nw..2 * nw], &row[2 * nw..3 * nw], &row[3 * nw..4 * nw]);
                let [slope, base] = lines_of(out, nw);
                for x in 0..nw {
                    slope[x] = (ip[x] - i[x] * p[x]) / (ii[x] - i[x] * i[x] + DETAIL);
                    base[x] = p[x] - slope[x] * i[x];
                }
            });
            (line, first)
        });
        Refined {
            answer: net.to_vec(),
            along,
            from: (nw, nh),
            to,
        }
    }

    fn rows(&self) -> RefinedRows<'_> {
        let up = |v| Resized::new(v, self.from, (0.0, 0.0, self.from.0 as f32, self.from.1 as f32), self.to);
        RefinedRows {
            answer: up(&self.answer),
            along: self.along.as_ref().map(|(line, first)| {
                let w = self.from.0;
                [up(line).every(2 * w), up(&line[w..]).every(2 * w), up(&first[4 * w..]).every(5 * w)]
            }),
        }
    }
}

struct RefinedRows<'a> {
    answer: Resized<'a>,
    along: Option<[Resized<'a>; 3]>,
}

impl RefinedRows<'_> {
    /// Row `y`, whose pixels in the full-size picture are `rgb`.
    fn row(&self, y: usize, rgb: &[u8], out: &mut [f32], (held, lines): &mut RefinedHeld) {
        self.answer.row(y, out, &mut held[3]);
        let Some(along) = &self.along else { return };
        for ((plane, line), held) in along.iter().zip(lines.iter_mut()).zip(held.iter_mut()) {
            line.resize(out.len(), 0.0);
            plane.row(y, line, held);
        }
        let [slope, base, edge] = lines;
        for (x, (o, c)) in out.iter_mut().zip(rgb.chunks_exact(3)).enumerate() {
            let e = (edge[x] * 4.0).min(1.0);
            if e > 0.0 {
                *o = *o * (1.0 - e) + (slope[x] * luma(c[0] as f32, c[1] as f32, c[2] as f32) + base[x]).clamp(0.0, 1.0) * e;
            }
        }
    }
}

/// Brightness of a colour given to 255, 0 to 1.
fn luma(r: f32, g: f32, b: f32) -> f32 {
    (0.299 * r + 0.587 * g + 0.114 * b) / 255.0
}

/// How many things of `bytes` each may wait in `room` bytes: at most `most`,
/// and none when one alone is too large.
fn depth(bytes: usize, room: usize, most: usize) -> usize {
    (room / bytes.max(1)).min(most)
}

/// The part of the picture to look at for edges: round `on`, with room, and
/// the size to look at it: sides of whole 32s, and few enough pixels to be
/// quick. With fewer still, the rims of glasses go first. `ready` is used when it is about right; the part grows to its shape.
///
/// Its corners are even, or the picture's own edge: colour is stored for two
/// pixels at a time.
fn part_of(on: Rect, width: usize, height: usize, ready: &[(usize, usize)]) -> (Rect, (usize, usize)) {
    let ((x0, y0, x1, y1), net) = part_near(on, width, height, ready);
    // Where the picture itself has an odd side, its last row or column is alone.
    let even = |lo: usize, hi: usize, size: usize| (lo & !1, ((hi + 1) & !1).min(size).max((lo & !1) + 1));
    let ((x0, x1), (y0, y1)) = (even(x0, x1, width), even(y0, y1, height));
    ((x0, y0, x1, y1), net)
}

/// Whether a part looked at before does in place of a `fresh` one: it holds
/// all of it, the room round the person too, and shows it with about as much
/// detail.
fn does_for(kept: &(Rect, (usize, usize)), fresh: &(Rect, (usize, usize))) -> bool {
    let (p, f) = (kept.0, fresh.0);
    let holds = p.0 <= f.0 && p.1 <= f.1 && p.2 >= f.2 && p.3 >= f.3;
    let detail = |(p, net): &(Rect, (usize, usize))| net.0 as f32 / (p.2 - p.0) as f32;
    holds && detail(kept) > 0.94 * detail(fresh)
}

fn part_near(on: Rect, width: usize, height: usize, ready: &[(usize, usize)]) -> (Rect, (usize, usize)) {
    let side = |lo: usize, hi: usize, size: usize| {
        let scale = size as f32 / G as f32;
        let (lo, hi) = (lo as f32 * scale - 0.08 * size as f32, hi as f32 * scale + 0.08 * size as f32);
        (lo.max(0.0) as usize, (hi.ceil() as usize).min(size))
    };
    let ((x0, x1), (y0, y1)) = (side(on.0, on.2, width), side(on.1, on.3, height));
    let (w, h) = ((x1 - x0) as f32, (y1 - y0) as f32);
    const PIXELS: f32 = 320_000.0;
    let scale = (512.0 / w.min(h)).min((PIXELS / (w * h)).sqrt());
    for (nw, nh) in ready.iter().copied() {
        let shape = nw as f32 / nh as f32;
        let grow = |lo: usize, hi: usize, want: f32, size: usize| {
            let want = (want as usize).clamp(hi - lo, size);
            let lo = (lo.saturating_sub((want - (hi - lo)) / 2)).min(size - want);
            (lo, lo + want)
        };
        let ((x0, x1), (y0, y1)) = if w / h < shape {
            (grow(x0, x1, h * shape, width), (y0, y1))
        } else {
            ((x0, x1), grow(y0, y1, w / shape, height))
        };
        let (gw, gh) = ((x1 - x0) as f32, (y1 - y0) as f32);
        // Close to its true shape, and as much detail as it would get.
        if (0.85..1.18).contains(&(gw / gh / shape)) && nw as f32 / gw > 0.94 * scale {
            return ((x0, y0, x1, y1), (nw, nh));
        }
    }
    let whole = |v: f32| ((v * scale / 32.0).round() as usize).max(2) * 32;
    ((x0, y0, x1, y1), (whole(w), whole(h)))
}

/// Make the matte of `order`: `write` is given each frame's grey pixels in
/// turn. `progress` is told how far it is, 0 to 1.
pub fn make(
    order: &Order,
    models: &mut dyn Models,
    write: &mut (dyn FnMut(i64, &[u8]) -> Result<()> + Send),
    progress: &dyn Fn(f64, &str),
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<Made> {
    let stop = || Error::new(Code::Cancelled, "cancelled: the matte was stopped before it finished, and nothing was kept");
    let clock = crate::timing::start();
    let mut keys: Vec<i64> = (order.first..=order.last)
        .step_by(order.step.max(1) as usize)
        .chain([order.last])
        .chain(order.person.iter().chain(&order.touches).map(|t| t.frame))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    let key_of = |t: &Touch| keys.binary_search(&t.frame).expect("every point is on a key frame");
    let anchor = order.person.as_ref().or(order.touches.iter().find(|t| t.belongs)).map_or(0, key_of);
    let mut corrected: Vec<usize> = order.touches.iter().map(key_of).collect();
    corrected.sort_unstable();
    corrected.dedup();
    let todo = passes(keys.len(), anchor, &corrected);
    let visits: Vec<usize> = todo.iter().flat_map(|p| p.keys.iter().copied()).collect();

    let mut smalls: Vec<Small> = vec![Vec::new(); keys.len()];
    let mut guess = None;
    models.begin(order.video, order.first, order.last);
    let mut unlike: Vec<Unlike> = Vec::new();
    let mut track = Tracker {
        models,
        one: order.person.is_some(),
        chosen: Vec::new(),
        masks: vec![Vec::new(); keys.len()],
        seen: vec![Vec::new(); keys.len()],
        against: Vec::new(),
    };
    std::thread::scope(|scope| -> Result<()> {
        // Several, so that they are ready while the models are still being loaded.
        let (send, receive) = sync_channel(4);
        let (keys, visits) = (&keys, &visits);
        scope.spawn(move || read_keys(order, keys, visits, |k| !cancelled() && send.send(k).is_ok()));
        let mut done = 0;
        let mut coming = std::collections::VecDeque::new();
        for pass in &todo {
            let mut held = Kept::new();
            let mut lately = pass
                .from
                .map_or(vec![0.0; CELLS], |f| track.seen[f].iter().map(|v| *v as f32 / 255.0).collect());
            let mut was = pass.from.map_or(Vec::new(), |f| track.masks[f].clone());
            if let Some(from) = pass.from {
                let on = |t: &&Touch| keys[from] == t.frame;
                for t in order.touches.iter().filter(on) {
                    held.extend(
                        (0..was.len())
                            .find(|p| track.one || (track.chosen[*p] && was[*p].as_ref().is_some_and(|m| m[t.cell()] > 0)))
                            .map(|p| (p, *t, HOLD)),
                    );
                }
            }
            for (nth, at) in pass.keys.iter().enumerate() {
                let clock = crate::timing::start();
                while coming.len() < 2 && done + coming.len() < visits.len() {
                    let mut key = receive.recv().map_err(|_| stop())??;
                    track.models.ahead(keys[key.at], std::mem::take(&mut key.see), std::mem::take(&mut key.low))?;
                    coming.push_back(key);
                }
                let key = coming.pop_front().expect("a key frame for every visit");
                crate::timing::add("cutout: wait for a key", clock);
                if smalls[*at].is_empty() {
                    smalls[*at] = key.small.iter().map(|c| [c[0] as u8, c[1] as u8, c[2] as u8, 0]).collect();
                }
                // Once for each, though a key frame may be visited again.
                unlike.extend(
                    key.unlike
                        .iter()
                        .filter(|k| {
                            !unlike
                                .iter()
                                .any(|u| u.touch.frame == k.touch.frame && u.touch.x == k.touch.x && u.touch.y == k.touch.y)
                        })
                        .cloned()
                        .collect::<Vec<_>>(),
                );
                let first = pass.from.is_none() && nth == 0;
                let touches: Vec<Touch> = order.touches.iter().filter(|t| !first && t.frame == keys[*at]).copied().collect();
                let begin = order.person.filter(|_| first);
                track.step(key, &was, &touches, &mut held, &mut lately, begin)?;
                was = track.masks[*at].clone();
                if done == 0 {
                    // Where they stand now is a good guess at the size edges will be drawn at.
                    let chosen = &track.chosen;
                    if let Some(on) = bounds(|i| was.iter().zip(chosen).any(|(m, c)| *c && m.as_ref().is_some_and(|m| m[i] > 0))) {
                        let size = part_of(on, order.width, order.height, &track.models.sizes()).1;
                        track.models.edges_soon(size.0, size.1);
                        guess = Some(size);
                    }
                }
                done += 1;
                progress(0.45 * done as f64 / visits.len() as f64, "finding people");
            }
        }
        Ok(())
    })?;
    let Tracker {
        models,
        chosen,
        masks,
        seen,
        against,
        ..
    } = track;
    let same = |t: &Touch, u: &Unlike| (t.frame, t.x, t.y) == (u.touch.frame, u.touch.x, u.touch.y);
    unlike.retain(|u| !against.iter().any(|t| same(t, u)));
    let clock = crate::timing::add("cutout: people", clock);

    let people: Vec<MattePerson> = chosen
        .iter()
        .enumerate()
        .filter_map(|(p, chosen)| {
            let at = std::iter::once(anchor)
                .chain(0..keys.len())
                .find(|k| masks[*k].get(p).and_then(Option::as_ref).is_some_and(|m| area(m) >= 40))?;
            let m = masks[at][p].as_ref()?;
            let (x, y) = *deep(|i| m[i] > 0, 1).first()?;
            let size = |v: f32, size: usize| (v / G as f32 * size as f32).round() as f64;
            Some((
                keys[at],
                MattePerson {
                    at: crate::contract::Time::ZERO,
                    x: size(x, order.width),
                    y: size(y, order.height),
                    chosen: *chosen,
                },
            ))
        })
        .map(|(frame, mut p)| {
            p.at = order.index.time_of(frame)?;
            Ok(p)
        })
        .collect::<Result<_>>()?;

    // Everyone in the matte as one mask, and everyone else as another. What
    // the model half believed is the person counts when it moved.
    let union = |masks: &[Option<Mask>], want: bool| {
        let mut out: Mask = vec![-127; CELLS];
        for (m, _) in masks.iter().zip(&chosen).filter(|(_, c)| **c == want) {
            out.iter_mut().zip(m.iter().flatten()).for_each(|(o, v)| *o = (*o).max(*v));
        }
        out
    };
    let mut mine: Vec<Mask> = masks.iter().map(|m| union(m, true)).collect();
    let mut rest: Option<Vec<Mask>> = chosen.contains(&false).then(|| masks.iter().map(|m| union(m, false)).collect());
    let bodies: Vec<Vec<bool>> = if unlike.is_empty() {
        Vec::new()
    } else {
        let of = |m: &Vec<Option<Mask>>| {
            let mut all = vec![false; CELLS];
            for m in m.iter().zip(&chosen).filter(|(_, c)| **c).filter_map(|(m, _)| m.as_ref()) {
                all.iter_mut().zip(body(&solid(m))).for_each(|(a, b)| *a |= b);
            }
            all
        };
        masks.iter().map(of).collect()
    };
    drop(masks);
    // What the edge model saw nobody in for a while on either side is not
    // filled on the other's word alone, unless someone said it belongs.
    for k in 0..keys.len() {
        let near = &seen[k.saturating_sub(2 * NEAR)..(k + 2 * NEAR + 1).min(keys.len())];
        let extra = taken_along(&mine[k], |i| near.iter().any(|s| s[i] >= 77), &order.touches);
        // It looks the same on most key frames near; a hand over it does not.
        let around = k.saturating_sub(NEAR)..(k + NEAR + 1).min(keys.len());
        let stays = |i: usize| {
            around
                .clone()
                .filter(|q| (0..3).all(|c| smalls[*q][i][c].abs_diff(smalls[k][i][c]) < 14))
                .count()
                * 2
                >= around.len()
        };
        let still: Vec<usize> = (0..CELLS).filter(|i| extra[*i] && stays(*i)).collect();
        for i in still {
            mine[k][i] = -32;
            smalls[k][i][3] = FURNITURE;
        }
    }
    drop(seen);
    for (k, s) in smalls.iter_mut().enumerate() {
        let all: Vec<f32> = (0..CELLS)
            .map(|i| mine[k][i].max(rest.as_ref().map_or(-127, |r| r[k][i])) as f32 / 8.0)
            .collect();
        for (c, v) in s.iter_mut().zip(dilate(&all, 1)) {
            if v < -3.0 && c[3] == 0 {
                c[3] = NOBODY;
            }
        }
    }
    for k in 0..keys.len() {
        if cancelled() {
            return Err(stop());
        }
        let now: Vec<[f32; 3]> = smalls[k].iter().map(|c| [c[0] as f32, c[1] as f32, c[2] as f32]).collect();
        for (i, d) in away(&now, &smalls, k).into_iter().enumerate() {
            let up = (moving(d, 14.0, 28.0) * 20.0) as i8;
            mine[k][i] = if smalls[k][i][3] == FURNITURE && up > 10 {
                up
            } else {
                mine[k][i].saturating_add(up)
            };
            if let Some(r) = rest.as_mut() {
                r[k][i] = r[k][i].saturating_add(up);
            }
        }
    }
    let on = bounds(|i| mine.iter().any(|m| m[i] > 0)).ok_or_else(|| {
        Error::new(
            Code::NotFound,
            match order.person {
                Some(_) => "there is no person at that point; look at the frame and give a point on their face or chest",
                None => "no person was found in this range; if there is one, give a point on them with person",
            },
        )
    })?;
    let mut lost: Vec<(i64, i64)> = Vec::new();
    for k in (0..mine.len()).filter(|k| area(&mine[*k]) < 40) {
        let (from, to) = (keys[k], keys.get(k + 1).map_or(order.last, |n| n - 1));
        match lost.last_mut() {
            Some(l) if l.1 + 1 == from => l.1 = to,
            _ => lost.push((from, to)),
        }
    }
    // A correction seldom needs another part than the first look did, and
    // the edges drawn then are good for the same part only.
    let ready: Vec<(usize, usize)> = guess.into_iter().chain(models.sizes()).collect();
    let fresh = part_of(on, order.width, order.height, &ready);
    let (part, net) = models.drawn().filter(|k| does_for(k, &fresh)).unwrap_or(fresh);
    let plan = Plan {
        order,
        keys,
        small: smalls,
        mine,
        rest,
        part,
        net,
        unlike,
        bodies,
    };
    let clock = crate::timing::add("cutout: plan", clock);

    let count = order.last - order.first + 1;
    let mut sheet = Sheet::new(part, count);
    let (w, h) = (part.2 - part.0, part.3 - part.1);
    // Frames waiting between two steps. A frame carries its picture along.
    let waiting = depth(w * h * 3, 60_000_000, 3);
    let result = std::thread::scope(|scope| -> Result<Option<(i64, f32)>> {
        let plan = &plan;
        // Each step on a thread of its own, a few frames apart: read, look
        // at what is known, ask the edge model (here), bring together, draw,
        // write. The slowest sets the pace.
        let (send, read) = sync_channel::<Result<(i64, Vec<u8>)>>(waiting);
        scope.spawn(move || {
            let cut = (part.0 as u32, part.1 as u32, w as u32, h as u32);
            let seek = order.index.seek(order.first, order.last);
            let mut reader = match FrameReader::open_part(order.file, cut, order.height as u32, order.first, order.last, seek.as_ref(), order.index.matrix.as_deref()) {
                Ok(r) => r,
                Err(e) => return drop(send.send(Err(e))),
            };
            for at in order.first..=order.last {
                let clock = crate::timing::start();
                let frame = reader.frame(at).map(|rgb| (at, rgb.to_vec()));
                crate::timing::add("cutout: read", clock);
                if frame.is_err() | send.send(frame).is_err() {
                    return;
                }
            }
        });
        let (send, looked) = sync_channel::<Result<(Frame, Known)>>(waiting);
        scope.spawn(move || {
            let shrink = Shrink::new((w, h), (0.0, 0.0, w as f32, h as f32), plan.net);
            let grid = Grid::new(part, order.width, order.height);
            let n = plan.net.0 * plan.net.1;
            for frame in read {
                let clock = crate::timing::start();
                let frame = frame.map(|(at, rgb)| {
                    let ((small, known), (net, guide)) = std::thread::scope(|s| {
                        let grid = s.spawn(|| {
                            let small = grid.small(&rgb);
                            let known = plan.known(at, &small);
                            (small, known)
                        });
                        let net = shrink.run(&rgb);
                        let guide = net[..n].iter().zip(&net[n..]).zip(&net[2 * n..]).map(|((r, g), b)| luma(*r, *g, *b)).collect();
                        (grid.join().expect("resizing does not fail"), (net, guide))
                    });
                    (Frame { at, rgb, small, net, guide }, known)
                });
                crate::timing::add("cutout: know", clock);
                if frame.is_err() | send.send(frame).is_err() {
                    return;
                }
            }
        });
        let (hand, answered) = sync_channel::<(Frame, Known, Vec<f32>)>(waiting);
        let (send, together) = sync_channel::<(Frame, Together, Refined)>(waiting);
        scope.spawn(move || {
            for (frame, known, net) in answered {
                let clock = crate::timing::start();
                let (together, refined) = std::thread::scope(|s| {
                    let refined = s.spawn(|| Refined::new(&net, &frame.guide, plan.net, plan.part));
                    (plan.together(known, &net), refined.join().expect("a filter does not fail"))
                });
                crate::timing::add("cutout: together", clock);
                if send.send((frame, together, refined)).is_err() {
                    return;
                }
            }
        });
        let (send, drawn) = sync_channel::<(Frame, Drawn)>(waiting);
        scope.spawn(move || {
            let mut last = None;
            for (frame, t, refined) in together {
                let clock = crate::timing::start();
                let drawn = plan.draw(&frame, &t, &refined, &mut last);
                crate::timing::add("cutout: draw", clock);
                if send.send((frame, drawn)).is_err() {
                    return;
                }
            }
        });
        let sheet = &mut sheet;
        let writing = scope.spawn(move || -> Result<Option<(i64, f32)>> {
            let mut taken: Option<(i64, f32)> = None;
            let mut whole = vec![0u8; order.width * order.height];
            for (frame, drawn) in drawn {
                let clock = crate::timing::start();
                for (y, row) in drawn.alpha.chunks_exact(w).enumerate() {
                    whole[(part.1 + y) * order.width + part.0..][..w].copy_from_slice(row);
                }
                write(frame.at, &whole)?;
                if drawn.taken > taken.map_or(0.0, |t| t.1) {
                    taken = Some((frame.at, drawn.taken));
                }
                sheet.offer(frame.at, frame.at - order.first, drawn.doubt, drawn.why, &frame.rgb, &drawn.alpha);
                crate::timing::add("cutout: write", clock);
            }
            Ok(taken)
        });
        let mut run = || -> Result<()> {
            for done in 0..count {
                if cancelled() {
                    return Err(stop());
                }
                let (mut frame, known) = looked.recv().map_err(|_| Error::new(Code::Media, "reading the video stopped"))??;
                let clock = crate::timing::start();
                let edges = models.edges(frame.at, part, std::mem::take(&mut frame.net), net.0, net.1)?;
                crate::timing::add("cutout: edges", clock);
                if hand.send((frame, known, edges)).is_err() {
                    break; // a later step failed, and says why below
                }
                progress(0.45 + 0.54 * (done + 1) as f64 / count as f64, "drawing the matte");
            }
            Ok(())
        };
        let ran = run();
        drop((hand, looked));
        let wrote = writing.join().unwrap_or_else(|_| Err(Error::new(Code::Io, "drawing the matte failed")));
        ran.and(wrote)
    });
    let taken = result?;
    crate::timing::add("cutout: matte", clock);
    crate::timing::report("cutout", count);
    let doubts = sheet.doubts(order.index)?;
    Ok(Made {
        people,
        doubts,
        sheet,
        lost,
        taken,
    })
}

#[cfg(test)]
mod tests;
