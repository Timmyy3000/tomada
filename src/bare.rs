//! A clip that fills the frame and, while its keys move it, no longer does, so
//! that black shows beside it: told by the edit that brings it about.
//!
//! Worked out from where the pictures lie, without drawing anything. What the
//! other clips and the drawings cover is taken off, so two that share the frame
//! leave nothing bare.

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

use crate::contract::{Animated, Clip, Keyframes, Layer, Result, State, Stream, Time, Timeline, Transform};
use crate::groups::LayerGroup;
use crate::pose::{self, Poser};
use crate::state::AssetCheck;
use crate::timeline::grid;
use crate::zoom::{framed, lies, moved, turned};
use crate::{footage, groups, shutter, svg, whole};

/// Most frames of one clip that are looked at while it moves. A longer move is looked at in steps.
const FRAMES: i64 = 2000;
/// The same where drawings lie beside it, which take longer to take off.
const FEWER: i64 = 200;
/// Most corners a shape of a drawing is taken off with: a curve has many, and these are within a hundredth of its area.
const CORNERS: usize = 32;
/// What is less opaque than this hides nothing: it is nearly as dark there as with nothing.
const HIDES: f64 = 0.5;
/// Of a drawing, as many of its shapes are looked at, the largest.
const SHAPES: usize = 8;

type Polygon = Vec<(f64, f64)>;

/// Twice the area is what the cross products add up to.
fn area(p: &[(f64, f64)]) -> f64 {
    (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()])).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum::<f64>().abs() / 2.0
}

/// What of `p` lies on the inner side of the line from `a` to `b`, or on the outer.
fn side(p: &[(f64, f64)], a: (f64, f64), b: (f64, f64), inner: bool) -> Polygon {
    let sign = if inner { 1.0 } else { -1.0 };
    let off = |q: (f64, f64)| sign * ((b.0 - a.0) * (q.1 - a.1) - (b.1 - a.1) * (q.0 - a.0));
    let mut out = Vec::with_capacity(p.len() + 1);
    for i in 0..p.len() {
        let (q, r) = (p[i], p[(i + 1) % p.len()]);
        let (dq, dr) = (off(q), off(r));
        if dq >= 0.0 {
            out.push(q);
        }
        if (dq > 0.0 && dr < 0.0) || (dq < 0.0 && dr > 0.0) {
            let w = dq / (dq - dr);
            out.push((q.0 + (r.0 - q.0) * w, q.1 + (r.1 - q.1) * w));
        }
    }
    out
}

/// The box round it: from x and y, to x and y.
fn around(p: &[(f64, f64)]) -> (f64, f64, f64, f64) {
    p.iter().fold((f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY), |b, q| (b.0.min(q.0), b.1.min(q.1), b.2.max(q.0), b.3.max(q.1)))
}

/// Whether two shapes that bulge everywhere have an area in common.
fn meet(p: &[(f64, f64)], shape: &[(f64, f64)]) -> bool {
    let mut rest = p.to_vec();
    for i in 0..shape.len() {
        rest = side(&rest, shape[i], shape[(i + 1) % shape.len()], true);
        if rest.len() < 3 {
            return false;
        }
    }
    area(&rest) > 1e-9
}

/// What is left of `pieces` outside of a shape that bulges everywhere, whose corners go clockwise.
fn without(pieces: Vec<Polygon>, shape: &[(f64, f64)]) -> Vec<Polygon> {
    let mut out = Vec::new();
    let (x0, y0, x1, y1) = around(shape);
    for mut rest in pieces {
        // One that the shape does not reach stays whole, or a curve would leave a piece for each of its corners.
        let (a0, b0, a1, b1) = around(&rest);
        let apart = a0 >= x1 || a1 <= x0 || b0 >= y1 || b1 <= y0;
        if apart || !meet(&rest, shape) {
            out.push(rest);
            continue;
        }
        for i in 0..shape.len() {
            let (a, b) = (shape[i], shape[(i + 1) % shape.len()]);
            let outside = side(&rest, a, b, false);
            if outside.len() > 2 {
                out.push(outside);
            }
            rest = side(&rest, a, b, true);
            if rest.len() < 3 {
                break;
            }
        }
    }
    out
}

/// The corners of a filled shape, clockwise, when it bulges everywhere and has no hole. `None`: it does not, or is empty.
fn bulging(segs: &[[f64; 4]]) -> Option<Polygon> {
    let mut points: Polygon = segs.iter().flat_map(|s| [(s[0], s[1]), (s[2], s[3])]).collect();
    points.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    points.dedup();
    let mut round: Polygon = Vec::new();
    // Along one side from left to right, and along the other back.
    for back in [false, true] {
        let from = round.len();
        for i in 0..points.len() {
            let p = points[if back { points.len() - 1 - i } else { i }];
            while round.len() >= from + 2 {
                let (a, b) = (round[round.len() - 2], round[round.len() - 1]);
                if (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0) > 0.0 {
                    break;
                }
                round.pop();
            }
            round.push(p);
        }
        round.pop();
    }
    let (all, filled) = (area(&round), segs.iter().map(|s| (s[0] + s[2]) / 2.0 * (s[3] - s[1])).sum::<f64>().abs());
    (all > 0.0 && (filled / all - 1.0).abs() < 1e-3).then_some(round)
}

/// The same shape with no more than [`CORNERS`], the ones left out that change it least. It never gets larger.
fn plain(mut p: Polygon) -> Polygon {
    while p.len() > CORNERS {
        let n = p.len();
        let ear = |i: usize| area(&[p[(i + n - 1) % n], p[i], p[(i + 1) % n]]);
        let least = (0..n).min_by(|a, b| ear(*a).total_cmp(&ear(*b))).unwrap_or(0);
        p.remove(least);
    }
    p
}

/// Whether a picture lies over the whole canvas: its four corners are in it. Most often they are, and nothing has to be cut.
fn covers((w, h): (f64, f64), size: (f64, f64), t: &Transform) -> bool {
    let (x, y) = (size.0 * t.scale / 2.0, size.1 * t.scale / 2.0);
    let inside = |p: (f64, f64)| p.0.abs() <= x && p.1.abs() <= y;
    [(-w, -h), (w, -h), (w, h), (-w, h)].into_iter().all(|(cx, cy)| inside(turned((cx / 2.0 - t.x, cy / 2.0 - t.y), -t.rotation)))
}

fn corners((w, h): (f64, f64), t: &Transform) -> [(f64, f64); 4] {
    let (x, y) = (w * t.scale / 2.0, h * t.scale / 2.0);
    [(-x, -y), (x, -y), (x, y), (-x, y)].map(|p| turned(p, t.rotation)).map(|(x, y)| (x + t.x, y + t.y))
}

/// Whether keys of a property decide where something lies or how strongly it shows.
fn tells(l: &Keyframes) -> bool {
    shutter::moves(l.property) || l.property == Animated::Opacity
}

/// A clip and the frames it is drawn in, `first .. end`, with those of a transition past its own edges.
struct Shown<'a> {
    clip: &'a Clip,
    drawn: bool,
    first: i64,
    end: i64,
    /// Its size as it is framed. `None`: it is see-through, as a picture's file can say. Asked for when needed.
    size: OnceCell<Option<(f64, f64)>>,
}

/// A drawing, and where its shapes are that hide what is behind them.
struct Drawing<'a> {
    layer: &'a Layer,
    first: i64,
    end: i64,
    made: OnceCell<(Poser, Vec<(Polygon, f64)>)>,
}

/// What one clip leaves bare.
struct Bare {
    /// Frames from the clip's first.
    first: i64,
    worst: i64,
    /// Of a hundred parts of the frame.
    most: f64,
}

struct Film<'a> {
    state: &'a State,
    tl: &'a Timeline,
    check: &'a dyn AssetCheck,
    clips: Vec<Shown<'a>>,
    drawings: Vec<Drawing<'a>>,
}

/// Whether a clip hides all that is behind it where it lies.
fn solid(c: &Clip) -> bool {
    c.stream == Stream::Video && !c.clear && c.mask.is_none()
}

impl<'a> Film<'a> {
    fn of(state: &'a State, check: &'a dyn AssetCheck) -> Result<Option<Film<'a>>> {
        // The background still is behind everything, and fills the canvas.
        let Some(tl) = state.timeline.as_ref().filter(|_| state.background.is_none()) else { return Ok(None) };
        let (mut before, mut after) = (HashMap::new(), HashMap::new());
        for t in &tl.transitions {
            before.insert(t.to.as_str(), t.before);
            after.insert(t.from.as_str(), t.after);
        }
        let off: HashSet<u32> = tl.video_tracks.iter().filter(|t| t.hidden).map(|t| t.track).collect();
        let mut clips = Vec::new();
        for clip in tl.clips.iter().filter(|c| solid(c)) {
            let from = before.get(clip.id.as_str()).map_or(Ok(clip.start), |by| clip.start.minus(*by))?;
            let end = clip.start.plus(clip.duration)?;
            let until = after.get(clip.id.as_str()).map_or(Ok(end), |by| end.plus(*by))?;
            let drawn = !off.contains(&clip.track) && !footage::hidden(state, &clip.group);
            clips.push(Shown { clip, drawn, first: grid(from, tl.frame_rate)?, end: grid(until, tl.frame_rate)?, size: OnceCell::new() });
        }
        let mut drawings = Vec::new();
        // One that goes with the camera of a 3D scene covers nothing for sure.
        let held = |l: &Layer| crate::hold::of_layer(l).is_some() || groups::around(state, groups::of(l)).any(|g| crate::hold::of_group(g).is_some());
        for layer in state.layers.iter().filter(|l| matches!(l, Layer::Vector(v) if v.staging.blend.is_normal()) && !groups::hidden(state, l) && !held(l)) {
            let span = pose::span(layer, tl.frame_rate)?;
            drawings.push(Drawing { layer, first: span.map_or(0, |s| s.first), end: span.and_then(|s| s.end).unwrap_or(i64::MAX), made: OnceCell::new() });
        }
        Ok(Some(Film { state, tl, check, clips, drawings }))
    }

    /// The timeline seconds of the keys that move a clip or, with `all`, fade it.
    fn keys(&self, c: &'a Clip, all: bool) -> impl Iterator<Item = Time> + use<'a, '_> {
        let wanted = move |l: &&Keyframes| if all { tells(l) } else { shutter::moves(l.property) };
        let own = c.keyframes.iter().filter(wanted).flat_map(|l| &l.keys).filter_map(|k| c.start.plus(k.at).ok());
        own.chain(whole::round(self.tl, c).flat_map(|g| &g.keyframes).filter(wanted).flat_map(|l| &l.keys).map(|k| k.at))
    }

    fn moves(&self, c: &'a Clip) -> bool {
        self.keys(c, false).next().is_some()
    }

    fn size(&self, s: &Shown<'a>) -> Result<Option<(f64, f64)>> {
        if let Some(size) = s.size.get() {
            return Ok(*size);
        }
        let c = s.clip;
        let clear = c.still && self.check.media(&c.media)?.and_then(|m| m.video).and_then(|v| v.still).is_some_and(|s| s.clear);
        let size = if clear { None } else { Some(framed(c, self.state.canvas, self.check)?) };
        Ok(*s.size.get_or_init(|| size))
    }

    /// The shapes of a drawing that hide what is behind them, on the canvas as it rests, and how opaque each is.
    fn shapes<'d>(&self, d: &'d Drawing<'a>) -> Result<&'d (Poser, Vec<(Polygon, f64)>)> {
        if let Some(made) = d.made.get() {
            return Ok(made);
        }
        let Layer::Vector(v) = d.layer else { unreachable!("only drawings are kept") };
        let doc = svg::parse(&self.check.svg(&v.svg)?)?;
        let mut shapes = Vec::new();
        for p in svg::place(&doc, v)? {
            let (Some(ink), Some(shape)) = (&p.fill, bulging(&p.shape.segs)) else { continue };
            let ink = match ink {
                svg::Painted::Color(_) => 1.0,
                svg::Painted::Gradient(g) => shape.iter().chain([&middle(&shape)]).map(|(x, y)| g.opacity(*x, *y)).fold(1.0, f64::min),
            };
            shapes.push((shape, p.folds.iter().fold(ink * p.opacity, |o, f| o * f64::from(f.1))));
        }
        shapes.sort_by(|a: &(Polygon, f64), b| area(&b.0).total_cmp(&area(&a.0)));
        shapes.truncate(SHAPES);
        let shapes = shapes.into_iter().map(|(shape, o)| (plain(shape), o)).collect();
        let poser = Poser::new(d.layer, svg::view_rect(&doc, v.x, v.y, v.scale), self.tl.frame_rate).grouped(self.state, d.layer);
        Ok(d.made.get_or_init(|| (poser, shapes)))
    }

    /// The timeline seconds of the keys that move or fade a drawing.
    fn keys_of(&self, l: &'a Layer) -> impl Iterator<Item = Time> + use<'a, '_> {
        let start = l.time().map_or(Time::ZERO, |t| t.0);
        let own = l.staging().into_iter().flat_map(|s| &s.keyframes).filter(|l| tells(l)).flat_map(|l| &l.keys).filter_map(move |k| start.plus(k.at).ok());
        own.chain(groups::around(self.state, groups::of(l)).flat_map(|g| &g.keyframes).filter(|l| tells(l)).flat_map(|l| &l.keys).map(|k| k.at))
    }

    fn look(&self, s: &Shown<'a>) -> Result<Option<Look<'_, 'a>>> {
        let rate = self.tl.frame_rate;
        let c = s.clip;
        let (first, end) = (grid(c.start, rate)?, grid(c.start.plus(c.duration)?, rate)?);
        if first >= end || !s.drawn || !self.moves(c) {
            return Ok(None);
        }
        let Some(size) = self.size(s)? else { return Ok(None) };
        let canvas = (self.state.canvas.width as f64, self.state.canvas.height as f64);
        // Less than half a pixel along an edge is what rounding leaves.
        let mut look = Look { film: self, clip: c, size, canvas, speck: canvas.0.min(canvas.1) / 2.0, first, end, clips: Vec::new(), drawings: Vec::new(), found: None, holes: Vec::new() };
        look.search()?;
        Ok(Some(look))
    }
}

fn middle(p: &[(f64, f64)]) -> (f64, f64) {
    let sum = p.iter().fold((0.0, 0.0), |s, q| (s.0 + q.0, s.1 + q.1));
    (sum.0 / p.len() as f64, sum.1 / p.len() as f64)
}

fn left(pieces: &[Polygon]) -> f64 {
    pieces.iter().map(|p| area(p)).sum()
}

/// A clip that moves, looked at on the frames `first .. end`.
struct Look<'f, 'a> {
    film: &'f Film<'a>,
    clip: &'a Clip,
    size: (f64, f64),
    canvas: (f64, f64),
    speck: f64,
    first: i64,
    end: i64,
    /// What may hide what is behind it. Looked for when it does leave something bare by itself.
    clips: Vec<(&'f Shown<'a>, (f64, f64))>,
    drawings: Vec<&'f Drawing<'a>>,
    found: Option<Bare>,
    /// The frames that were looked at on which something is bare, and how much, of a hundred parts.
    holes: Vec<(i64, f64)>,
}

impl<'f, 'a> Look<'f, 'a> {
    fn at(&self, k: i64) -> Result<Time> {
        Time::int(k).over(self.film.tl.frame_rate)
    }

    /// What it leaves of the frame by itself. `None`: it is see-through then.
    fn alone(&self, k: i64) -> Result<Option<Vec<Polygon>>> {
        let (t, faded) = lies(self.film.tl, self.clip, self.at(k)?)?;
        let (x, y) = (self.canvas.0 / 2.0, self.canvas.1 / 2.0);
        Ok((t.opacity * faded >= 1.0).then(|| match covers(self.canvas, self.size, &t) {
            true => Vec::new(),
            false => without(vec![vec![(-x, -y), (x, -y), (x, y), (-x, y)]], &corners(self.size, &t)),
        }))
    }

    /// How much of the frame nothing covers.
    fn bare(&self, k: i64) -> Result<f64> {
        let Some(mut rest) = self.alone(k)?.filter(|rest| left(rest) > self.speck) else { return Ok(0.0) };
        for (o, size) in self.clips.iter().filter(|(o, _)| o.first <= k && k < o.end) {
            let (t, faded) = lies(self.film.tl, o.clip, self.at(k)?)?;
            if t.opacity * faded >= HIDES {
                rest = without(rest, &corners(*size, &t));
            }
        }
        for d in self.drawings.iter().filter(|d| d.first <= k && k < d.end) {
            if left(&rest) <= self.speck {
                break;
            }
            let (poser, shapes) = self.film.shapes(d)?;
            let pose = poser.at(k)?;
            if pose.flat() {
                continue;
            }
            let map = pose.map();
            for (shape, _) in shapes.iter().filter(|(_, o)| o * pose.opacity >= HIDES) {
                let there: Polygon = shape.iter().map(|(x, y)| svg::point(map, *x, *y)).map(|(x, y)| (x - self.canvas.0 / 2.0, y - self.canvas.1 / 2.0)).collect();
                rest = without(rest, &there);
            }
        }
        Ok(left(&rest))
    }

    /// The frames to look at for keys at some times: each key's own and the one before it, and those between the first and the last.
    fn frames(&self, keys: impl Iterator<Item = Time>, most: i64) -> Result<Vec<i64>> {
        let mut out = Vec::new();
        for at in keys {
            let k = grid(at, self.film.tl.frame_rate)?;
            out.extend([k - 1, k].map(|k| k.clamp(self.first, self.end - 1)));
        }
        if let (Some(a), Some(b)) = (out.iter().min().copied(), out.iter().max().copied()) {
            out.extend((a..=b).step_by(((b - a) / most + 1) as usize));
        }
        Ok(out)
    }

    fn search(&mut self) -> Result<()> {
        let film = self.film;
        let mut frames = self.frames(film.keys(self.clip, true), FRAMES)?;
        frames.extend([self.first, self.end - 1]);
        // Nothing to look for where it always fills the frame, which is most often so.
        let (mut full, mut open) = (false, false);
        for k in &frames {
            match self.alone(*k)? {
                Some(rest) if left(&rest) <= self.speck => full = true,
                Some(_) => open = true,
                None => {}
            }
        }
        if !(full && open) {
            return Ok(());
        }
        for o in film.clips.iter().filter(|o| o.drawn && o.first < self.end && o.end > self.first && o.clip.id != self.clip.id) {
            if let Some(size) = film.size(o)? {
                self.clips.push((o, size));
            }
        }
        self.drawings = film.drawings.iter().filter(|d| d.first < self.end && d.end > self.first).collect();
        let most = if self.drawings.is_empty() { FRAMES } else { FEWER };
        if most != FRAMES {
            frames = self.frames(film.keys(self.clip, true), most)?;
            frames.extend([self.first, self.end - 1]);
        }
        let edges = self.clips.iter().map(|(o, _)| (o.first, o.end)).chain(self.drawings.iter().map(|d| (d.first, d.end)));
        frames.extend(edges.flat_map(|(a, b)| [a, b]).filter(|k| (self.first..self.end).contains(k)));
        let others = self.clips.iter().flat_map(|(o, _)| film.keys(o.clip, true)).chain(self.drawings.iter().flat_map(|d| film.keys_of(d.layer)));
        frames.extend(self.frames(others, most)?);
        frames.sort_unstable();
        frames.dedup();
        // One that comes in from outside, or grows, has not filled the frame yet.
        let mut filled = false;
        let mut before = self.first;
        for k in frames {
            filled = filled || self.alone(k)?.is_some_and(|rest| left(&rest) <= self.speck);
            let much = if filled { self.bare(k)? } else { 0.0 };
            if much > self.speck {
                let most = much / (self.canvas.0 * self.canvas.1) * 100.0;
                self.holes.push((k, most));
                match &mut self.found {
                    None => {
                        // It may have begun between two frames that were looked at.
                        let mut begins = k;
                        for j in before + 1..k {
                            if self.bare(j)? > self.speck {
                                begins = j;
                                break;
                            }
                        }
                        self.found = Some(Bare { first: begins - self.first, worst: k - self.first, most });
                    }
                    Some(b) if most > b.most + 1e-9 => (b.worst, b.most) = (k - self.first, most),
                    Some(_) => {}
                }
            }
            before = k;
        }
        Ok(())
    }

    /// Of a hundred parts of the frame, what was bare and counted.
    fn told(&self, k: i64) -> Result<f64> {
        let from = self.found.as_ref().map_or(i64::MAX, |b| self.first + b.first);
        if k < from || k >= self.end {
            return Ok(0.0);
        }
        let much = self.bare(k)?;
        Ok(if much > self.speck { much / (self.canvas.0 * self.canvas.1) * 100.0 } else { 0.0 })
    }

    /// What of the holes in `now` is news after this: all of it, or where nothing or less was bare, when the worst was so already.
    /// They are compared at the same frames of the film, or as far from the clip's start or end.
    fn news(&self, now: &Look, bare: Bare) -> Result<Option<Bare>> {
        const SAME: f64 = 1e-6;
        let mut news = Some(bare);
        for by in [0, self.first - now.first, self.end - now.end] {
            let Some(b) = &now.found else { break };
            if (self.told(now.first + b.worst + by)? - b.most).abs() > SAME {
                continue;
            }
            let mut fresh: Option<Bare> = None;
            for (k, most) in &now.holes {
                if *most > self.told(k + by)? + SAME {
                    let k = k - now.first;
                    let f = fresh.get_or_insert(Bare { first: k, worst: k, most: *most });
                    if *most > f.most + 1e-9 {
                        (f.worst, f.most) = (k, *most);
                    }
                }
            }
            match fresh {
                None => return Ok(None),
                Some(_) => news = fresh,
            }
        }
        Ok(news)
    }
}

/// All that decides where something lies and when: itself, whether it is drawn, on which frames, and the groups round it.
type Lying<'a, T> = (&'a T, bool, i64, i64, Vec<&'a LayerGroup>);

/// The frames of what is in one of the two and not the same in the other.
fn differ<'a, T: PartialEq>(before: Vec<(&'a str, Lying<'a, T>)>, after: Vec<(&'a str, Lying<'a, T>)>) -> Vec<(i64, i64)> {
    let (was, now): (HashMap<_, _>, HashMap<_, _>) = (before.into_iter().collect(), after.into_iter().collect());
    let only = |a: &HashMap<&str, Lying<'a, T>>, b: &HashMap<&str, Lying<'a, T>>| a.iter().filter(|(id, t)| b.get(*id) != Some(t)).map(|(_, t)| (t.2, t.3)).collect::<Vec<_>>();
    let mut out = only(&was, &now);
    out.extend(only(&now, &was));
    out
}

/// Where in the film an edit changed what may cover the frame, as stretches of frames one after the other.
fn touched(before: &Film, after: &Film) -> Vec<(i64, i64)> {
    fn clips<'a>(f: &'a Film) -> Vec<(&'a str, Lying<'a, Clip>)> {
        f.clips.iter().map(|s| (s.clip.id.as_str(), (s.clip, s.drawn, s.first, s.end, whole::round(f.tl, s.clip).collect()))).collect()
    }
    fn drawings<'a>(f: &'a Film) -> Vec<(&'a str, Lying<'a, Layer>)> {
        f.drawings.iter().map(|d| (d.layer.id(), (d.layer, true, d.first, d.end, groups::around(f.state, groups::of(d.layer)).collect()))).collect()
    }
    let mut all = differ(clips(before), clips(after));
    all.extend(differ(drawings(before), drawings(after)));
    all.sort_unstable();
    let mut out: Vec<(i64, i64)> = Vec::new();
    for (a, b) in all {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

fn all(before: &State, after: &State, check: &dyn AssetCheck) -> Result<Vec<String>> {
    let Some(film) = Film::of(after, check)? else { return Ok(Vec::new()) };
    let earlier = Film::of(before, check)?;
    let touched = earlier.as_ref().filter(|_| before.canvas == after.canvas).map(|was| touched(was, &film));
    // The first stretch that is not over yet has to have begun.
    let meets = |s: &Shown| touched.as_ref().is_none_or(|all| all.get(all.partition_point(|t| t.1 <= s.first)).is_some_and(|t| t.0 < s.end));
    let known: HashMap<&str, &Shown> = earlier.iter().flat_map(|f| &f.clips).map(|s| (s.clip.id.as_str(), s)).collect();
    let mut out = Vec::new();
    for s in film.clips.iter().filter(|s| meets(s)) {
        let Some(look) = film.look(s)? else { continue };
        let Some(Bare { first, worst, most }) = look.found else { continue };
        let mut now = Bare { first, worst, most };
        // Said before, wherever the clip has gone since and whatever was cut off it.
        if let Some(film) = &earlier {
            let c = s.clip;
            let worst = look.first + now.worst;
            // One that is new may have been cut from another.
            let from = known.get(c.id.as_str()).copied().or_else(|| film.clips.iter().find(|o| o.clip.track == c.track && o.clip.media == c.media && o.first <= worst && worst < o.end));
            if let Some(was) = from.map(|o| film.look(o)).transpose()?.flatten() {
                match was.news(&look, now)? {
                    Some(news) => now = news,
                    None => continue,
                }
            }
        }
        let at = |k: i64| -> Result<String> { Ok(format!("{:.2} s (frame {})", look.at(look.first + k)?.as_f64(), look.first + k)) };
        let most = if now.most < 1.0 { "less than 1%".to_string() } else { format!("{:.0}%", now.most) };
        out.push(format!("clip {:?} does not fill the frame all the while it moves: from {} on some of it is bare, at most {most}, at {}. Make it larger there or move it less, unless that is meant", s.clip.id, at(now.first)?, at(now.worst)?));
    }
    Ok(out)
}

/// The notes on an edit that made `after` of `before`. What cannot be worked out is not told, and refuses no edit.
pub(crate) fn notes(before: &State, after: &State, check: &dyn AssetCheck) -> Vec<String> {
    let moves = |l: &Keyframes| shutter::moves(l.property);
    let clips = || after.timeline.iter().flat_map(|tl| &tl.clips);
    if !clips().any(|c| c.keyframes.iter().any(moves)) && !after.layer_groups.iter().any(|g| g.keyframes.iter().any(moves)) {
        return Vec::new();
    }
    crate::notes::few(all(&moved(before), &moved(after), check).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: [(f64, f64); 4] = [(0.0, 0.0), (100.0, 0.0), (100.0, 50.0), (0.0, 50.0)];

    fn left(pictures: &[[(f64, f64); 4]]) -> f64 {
        pictures.iter().fold(vec![FRAME.to_vec()], |rest, p| without(rest, p)).iter().map(|p| area(p)).sum()
    }

    #[test]
    fn what_pictures_leave_is_counted_once() {
        let all = |x: f64, y: f64| FRAME.map(|(a, b)| (a + x, b + y));
        assert_eq!(left(&[]), 5000.0);
        assert_eq!(left(&[all(0.0, 0.0)]), 0.0);
        assert_eq!(left(&[all(10.0, 0.0)]), 500.0);
        assert_eq!(left(&[all(10.0, 5.0)]), 500.0 + 90.0 * 5.0);
        assert_eq!(left(&[all(200.0, 0.0)]), 5000.0);
        // One goes out as the other comes in.
        assert_eq!(left(&[all(-30.0, 0.0), all(70.0, 0.0)]), 0.0);
        // Two over each other cover no more than one.
        assert_eq!(left(&[all(10.0, 0.0), all(10.0, 0.0)]), 500.0);
        // Turned by 45 degrees about the middle: a square of 50 has corners 35.36 from there.
        let square = corners((50.0, 50.0), &Transform { x: 50.0, y: 25.0, rotation: 45.0, ..Transform::NONE });
        let cut = 2.0 * (50f64.hypot(50.0) / 2.0 - 25.0).powi(2);
        assert!((left(&[square]) - (5000.0 - (2500.0 - cut))).abs() < 1e-6);
        // Any shape that bulges, and nothing else, can be taken off.
        let shape = |d: &str| bulging(&svg::shape(&svg::parse_path(d).unwrap(), svg::IDENTITY).unwrap().segs);
        for d in ["M10 0H60V50H10Z", "M10 0V50H60V0Z", "M10 0H60V50H10"] {
            let p = shape(d).unwrap();
            assert_eq!(without(vec![FRAME.to_vec()], &p).iter().map(|p| area(p)).sum::<f64>(), 2500.0, "{d}");
        }
        let round = shape("M20 25A20 20 0 0 1 60 25A20 20 0 0 1 20 25Z").unwrap();
        assert!((area(&round) - 400.0 * std::f64::consts::PI).abs() < 5.0);
        let few = plain(round.clone());
        assert!(round.len() > CORNERS && few.len() == CORNERS && (0.99..1.0).contains(&(area(&few) / area(&round))));
        // A frame round the picture, a corner, two apart, and a line.
        for d in ["M0 0H100V50H0ZM10 10V40H90V10Z", "M0 0H100V10H10V50H0Z", "M0 0H10V10H0ZM50 0H60V10H50Z", "M0 0H100"] {
            assert!(shape(d).is_none(), "{d}");
        }
        // The short way says the same as the cutting.
        for i in 0..4000 {
            let f = |by: i32, n: i32| f64::from(i * by % n) / f64::from(n);
            let t = Transform { x: 40.0 * f(7, 101) - 20.0, y: 40.0 * f(13, 97) - 20.0, scale: 0.8 + 1.5 * f(29, 89), rotation: 360.0 * f(31, 83) * f64::from(i % 3), ..Transform::NONE };
            let canvas = vec![vec![(-50.0, -25.0), (50.0, -25.0), (50.0, 25.0), (-50.0, 25.0)]];
            let bare: f64 = without(canvas, &corners((100.0, 50.0), &t)).iter().map(|p| area(p)).sum();
            assert_eq!(covers((100.0, 50.0), (100.0, 50.0), &t), bare < 1e-9, "{t:?} leaves {bare}");
        }
    }
}
