//! A group drawn as one picture. A group's position, scale and rotation move
//! each thing in it. Its opacity and its effects are of all of it together:
//! what overlaps in it does not show through, and an effect sees what the
//! frame has of it.
//!
//! That needs the things of the group next to each other in the order in which
//! a frame is drawn. [`between`] says what is not; a new edit that brings it
//! about is refused. Before groups were drawn so, their opacity was that of
//! each layer, wherever it lay: a film from then that has something in between
//! is drawn as it was, and so is any frame in which nothing overlaps, to the bit.
//!
//! A group with a shutter that its own keys move is one picture too while it
//! moves, and is blurred as that. Where something lies between its things, each
//! stretch of them is one, so that is no reason to refuse anything.
//!
//! Captions lie over everything. A group's effects and its keys that move it
//! leave them alone; they fade with it, in one picture with the rest where
//! nothing else lies between, and by themselves otherwise.

use std::ops::Range;

use crate::contract::{Animated, Canvas, Clip, Code, Error, KeyValue, Keyframe, Keyframes, Layer, Rect, Result, State, Stream, Time, Timeline, Transform, TransitionKind, MAX_SCALE, MIN_SCALE};
use crate::effects::look::{self, Step};
use crate::footage;
use crate::groups::{self, within, LayerGroup};
use crate::pose::{Pose, Poser};
use crate::render::Scope;
use crate::shutter;
use crate::svg::{self, Affine};
use crate::hold::{self, Hold, Leads};
use crate::timeline::value_at;

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

fn opacity_lane(g: &LayerGroup) -> Option<&Keyframes> {
    g.keyframes.iter().find(|l| l.property == Animated::Opacity)
}

/// Whether a group is, in some frame, one picture: it has opacity keys or effects, or lies in a 3D scene.
pub fn as_one(g: &LayerGroup) -> bool {
    !g.effects.is_empty() || opacity_lane(g).is_some() || hold::lies(g)
}

fn drawn_with(g: &LayerGroup) -> bool {
    g.effects.iter().any(|e| !e.bypass)
}

/// A group that changes how the clips in it are drawn.
pub(crate) fn changes_clips(g: &LayerGroup) -> bool {
    !g.keyframes.is_empty() || drawn_with(g) || g.shutter.is_some()
}

fn opacity_at(g: &LayerGroup, at: Time) -> Result<f64> {
    match opacity_lane(g).map(|l| value_at(&l.keys, at)).transpose()? {
        None => Ok(1.0),
        Some(KeyValue::Number(v)) => Ok(v.clamp(0.0, 1.0)),
        Some(_) => Err(Error::new(Code::Corrupt, format!("group {:?} has an opacity key of the wrong form", g.group))),
    }
}

/// The groups round a clip, the innermost first.
pub(crate) fn round<'a>(tl: &'a Timeline, c: &'a Clip) -> impl Iterator<Item = &'a LayerGroup> + 'a {
    tl.around.iter().rev().filter(|g| c.group.as_deref().is_some_and(|p| within(p, &g.group)))
}

/// What the groups round a clip do to it at `at`, timeline seconds: where it
/// lies, how strongly they are drawn, and whether one has effects.
pub(crate) fn carry(tl: &Timeline, c: &Clip, at: Time, t: &mut Transform) -> Result<(f64, bool)> {
    let (mut faded, mut looked) = (1.0, false);
    for g in round(tl, c) {
        faded *= opacity_at(g, at)?;
        looked |= drawn_with(g);
        moved_by(g, |_| at, t)?;
    }
    Ok((faded, looked))
}

/// Move a clip as the keys of a group have it, each lane at the time `at` says.
pub(crate) fn moved_by(g: &LayerGroup, at: impl Fn(&[Keyframe]) -> Time, t: &mut Transform) -> Result<()> {
    let (by, scale, rotation) = geometry(g, at)?;
    if (by, scale, rotation) == ((0.0, 0.0), (1.0, 1.0), 0.0) {
        return Ok(());
    }
    // Even ones only are taken where there are clips.
    let scale = scale.0;
    // A clip's place is counted from the middle of the canvas, as the anchor is.
    let pivot = g.anchor.map_or((0.0, 0.0), |a| (a.x, a.y));
    let map = Pose::moved((0.0, 0.0), pivot, by, (scale, scale), rotation).map();
    (t.x, t.y) = svg::point(map, t.x, t.y);
    if scale <= 0.0 {
        t.opacity = 0.0;
    }
    t.scale = (t.scale * scale).clamp(MIN_SCALE, MAX_SCALE);
    t.rotation += rotation;
    Ok(())
}

/// How far a group's keys move, scale and turn it.
fn geometry(g: &LayerGroup, at: impl Fn(&[Keyframe]) -> Time) -> Result<((f64, f64), (f64, f64), f64)> {
    let (mut by, mut scale, mut rotation) = ((0.0, 0.0), (1.0, 1.0), 0.0);
    for lane in g.keyframes.iter().filter(|l| shutter::moves(l.property)) {
        match (lane.property, value_at(&lane.keys, at(&lane.keys))?) {
            (Animated::Position, KeyValue::Point { x, y }) => by = (x, y),
            (Animated::Scale, KeyValue::Number(v)) => scale = (v.clamp(0.0, MAX_SCALE), v.clamp(0.0, MAX_SCALE)),
            (Animated::Scale, KeyValue::Point { x, y }) => scale = (x.clamp(0.0, MAX_SCALE), y.clamp(0.0, MAX_SCALE)),
            (Animated::Rotation, KeyValue::Number(v)) => rotation = v,
            _ => {}
        }
    }
    Ok((by, scale, rotation))
}

/// A group whose own keys move it while its shutter is open, so that its
/// picture is blurred as a whole.
struct Sweep {
    shutter: u32,
    /// The groups round it and it itself, the outermost first, each with
    /// whether this blur is of its keys: its own, and those of the groups
    /// round it that have no shutter to blur them with.
    chain: Vec<(LayerGroup, bool)>,
    /// Beside each: the point of a 3D scene it holds on to.
    holds: Vec<Option<Hold>>,
    /// The group round it that lies in a 3D scene, if one does: that one and those round it move
    /// a flat picture with this one on it, and are not in the chain.
    on: Option<String>,
}

impl Sweep {
    /// `round`: a group and those it is in, the outermost first.
    fn of(round: &[&LayerGroup]) -> Option<Sweep> {
        let shutter = round.iter().rev().find_map(|g| g.shutter)?;
        let first = round.iter().position(|g| g.shutter.is_some())?;
        let last = round.len() - 1;
        let chain: Vec<(LayerGroup, bool)> = round.iter().enumerate().map(|(i, g)| ((*g).clone(), i == last || (first == last && i < last))).collect();
        let moved = chain.iter().any(|(g, its)| *its && hold::moves(g));
        let holds = vec![None; chain.len()];
        moved.then_some(Sweep { shutter, chain, holds, on: None })
    }

    fn held(mut self, canvas: Canvas, leads: &Leads) -> Result<Sweep> {
        for (i, (g, _)) in self.chain.iter().enumerate() {
            // One with nothing in it may be held to a scene that is gone.
            let Some(point) = hold::of_group(g).filter(|p| leads.contains_key(&p.scene)) else { continue };
            self.holds[i] = Some(Hold::new(point, self.chain[..i].iter().map(|(g, _)| g), canvas, leads)?);
        }
        if let Some(last) = self.chain.iter().rposition(|(g, _)| hold::lies(g)) {
            self.on = Some(self.chain[last].0.group.clone());
            self.chain.drain(..=last);
            self.holds.drain(..=last);
        }
        Ok(self)
    }

    /// The groups it blurs the keys of.
    fn carried(&self) -> impl Iterator<Item = &String> {
        self.chain.iter().filter(|(_, its)| *its).map(|(g, _)| &g.group)
    }

    /// Its picture at each moment of frame `k`: the maps from the canvas back to where it lies in the frame. Empty: it stands.
    /// `flat` is where the flat picture it is on has it, if it is on one.
    fn maps(&self, canvas: Canvas, rate: Time, k: i64, flat: Affine) -> Result<Vec<Affine>> {
        let (w, h) = (canvas.width as f64, canvas.height as f64);
        let (own, frame) = (Time::int(k).over(rate)?, Time::int(1).over(rate)?);
        let at = |t: Time| -> Result<Affine> {
            self.chain.iter().zip(&self.holds).try_fold(flat, |map, ((g, its), hold)| {
                let (by, scale, rotation) = geometry(g, |keys| if *its && t != own { shutter::this_side(keys, own, t, frame) } else { own })?;
                let pivot = g.anchor.map_or((w / 2.0, h / 2.0), |a| (w / 2.0 + a.x, h / 2.0 + a.y));
                let map = match hold {
                    // Behind the camera it is nowhere.
                    Some(hold) => svg::compose(map, hold.map(if *its { t } else { own }, own, pivot)?.map_or([0.0; 6], |(there, _)| there)),
                    None => map,
                };
                Ok(svg::compose(map, Pose::moved((0.0, 0.0), pivot, by, scale, rotation).map()))
            })
        };
        let there = at(own)?;
        if shutter::inverse(there).is_none() {
            return Ok(Vec::new());
        }
        shutter::maps(k, rate, self.shutter, [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)], there, |t| at(*t).unwrap_or(there))
    }
}

/// Whether the picture of a group a clip is in is blurred in frame `k`.
pub(crate) fn sweeps(tl: &Timeline, c: &Clip, canvas: Canvas, k: i64) -> Result<bool> {
    if c.group.is_none() || tl.around.iter().all(|g| g.shutter.is_none()) {
        return Ok(false);
    }
    let mut chain: Vec<&LayerGroup> = round(tl, c).collect();
    chain.reverse();
    for n in 1..=chain.len() {
        if let Some(sweep) = Sweep::of(&chain[..n]) {
            if !sweep.maps(canvas, tl.frame_rate, k, svg::IDENTITY)?.is_empty() {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// The largest the keys of the groups round a clip ever make it, times its own size.
pub(crate) fn largest(tl: &Timeline, c: &Clip) -> f64 {
    let of = |g: &LayerGroup| {
        let keys = g.keyframes.iter().filter(|l| l.property == Animated::Scale).flat_map(|l| &l.keys);
        let scale = |v: KeyValue| if let KeyValue::Number(v) | KeyValue::Point { x: v, .. } = v { v } else { 1.0 };
        keys.map(|k| scale(k.value)).reduce(f64::max).unwrap_or(1.0)
    };
    round(tl, c).map(of).product()
}

/// The groups of a state that can be one picture, the outer ones first, and
/// when each begins: its effects read the time from there.
pub(crate) struct Wholes {
    groups: Vec<(LayerGroup, Time)>,
    /// Beside each: how its picture is blurred as its keys move it.
    sweeps: Vec<Option<Sweep>>,
    /// Beside each: how it lies in a 3D scene as one flat picture, if it does.
    lying: Vec<Option<Lying>>,
    canvas: Canvas,
}

/// A group that lies in a 3D scene.
struct Lying {
    poser: Poser,
    shutter: Option<u32>,
    /// The groups round it whose own shutter blurs what their keys do.
    still: Vec<String>,
}

impl Lying {
    fn of(state: &State, g: &LayerGroup, leads: &Leads, sweep: Option<&Sweep>) -> Result<Option<Lying>> {
        // One with nothing in it may be held to a scene that is gone.
        let there = hold::of_group(g).is_some_and(|p| p.turn.is_some() && leads.contains_key(&p.scene));
        let Some(tl) = state.timeline.as_ref().filter(|_| there) else { return Ok(None) };
        let still = sweep.map_or(Vec::new(), |s| s.chain.iter().filter(|(_, its)| !its).map(|(g, _)| g.group.clone()).collect());
        Ok(Some(Lying { poser: Poser::group(state, &g.group, tl.frame_rate, leads)?, shutter: sweep.map(|s| s.shutter), still }))
    }
}

/// When a group begins, whatever of it is hidden.
fn began(state: &State, group: &str) -> Result<Time> {
    let noted = state.timeline.iter().flat_map(|tl| &tl.began).find(|(g, _)| g == group);
    Ok(match noted {
        Some((_, at)) => *at,
        None => groups::span(state, group)?.map_or(Time::ZERO, |s| s.0),
    })
}

/// [`Timeline::began`] of a state from which nothing hidden is left out yet.
pub(crate) fn beginnings(state: &State) -> Vec<(String, Time)> {
    let of = state.layer_groups.iter().filter(|g| drawn_with(g));
    of.filter_map(|g| Some((g.group.clone(), groups::span(state, &g.group).ok()??.0))).collect()
}

/// One thing in the order in which a frame is drawn.
pub(crate) struct Item<'a> {
    pub path: Option<&'a str>,
    /// Its place among the plates, or among the groups given to the renderer.
    pub place: Place,
    /// The box it can show in. `None`: it may be anywhere.
    pub bounds: &'a dyn Fn() -> Result<Option<Rect>>,
    /// It and the next plate are mixed, or made into one by a transition.
    pub tied: bool,
    /// How long the shutter is open for it, and whether keys of its own move it.
    pub shutter: (Option<u32>, bool),
    /// It is laid on what is below it in a way of its own. See [`crate::staging::Blend`].
    pub blends: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Place {
    Plate(usize),
    Group(usize),
    /// The caption the frame shows, over everything: its groups come after that many.
    Caption(usize),
}

/// How the groups of one frame are drawn.
#[derive(Default)]
pub(crate) struct Plan {
    pub scopes: Vec<Scope>,
    /// The groups whose opacity is that of a scope, and not of each thing in it.
    pub lifted: Vec<String>,
    /// Those of them that the caption is in one picture with.
    pub captioned: Vec<String>,
    /// The groups whose keys blur a whole picture, and not each thing in it.
    pub carried: Vec<String>,
    /// All that decides how the scopes are drawn, for a cache key.
    pub identity: Vec<u8>,
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
}

impl Wholes {
    pub fn of(state: &State, leads: &Leads) -> Result<Wholes> {
        let mut out = Wholes { groups: Vec::new(), sweeps: Vec::new(), lying: Vec::new(), canvas: state.canvas };
        for g in state.layer_groups.iter().filter(|g| !g.hidden) {
            let sweep = Sweep::of(&groups::around(state, Some(&g.group)).collect::<Vec<_>>());
            let lying = Lying::of(state, g, leads, sweep.as_ref())?;
            let sweep = sweep.map(|s| s.held(state.canvas, leads)).transpose()?;
            if as_one(g) || sweep.is_some() {
                out.groups.push((g.clone(), began(state, &g.group)?));
                out.sweeps.push(sweep);
                out.lying.push(lying);
            }
        }
        Ok(out)
    }

    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// The part of its groups' opacity a thing is drawn with itself.
    pub fn faded(&self, path: Option<&str>, at: Option<Time>, lifted: &[String]) -> Result<f64> {
        let (Some(path), Some(at)) = (path, at) else { return Ok(1.0) };
        let round = self.groups.iter().filter(|(g, _)| within(path, &g.group) && !lifted.contains(&g.group));
        round.map(|(g, _)| opacity_at(g, at)).product()
    }

    /// Where the flat picture of the group at `path`, which lies in a 3D scene, has what is in it.
    fn flat(&self, path: &str, frame: Option<(i64, Time)>) -> Result<Affine> {
        let at = self.groups.iter().position(|(g, _)| g.group == path).and_then(|i| self.lying[i].as_ref()).zip(frame);
        at.map_or(Ok(svg::IDENTITY), |(l, (k, _))| Ok(l.poser.flat_at(path, k)?.unwrap_or(svg::IDENTITY)))
    }

    /// How a frame with `items` that show, in their order, is drawn as frame `k` of so many a second, or at rest.
    pub fn plan(&self, items: &[Item], frame: Option<(i64, Time)>, files: &look::Files) -> Result<Plan> {
        let at = frame.map(|(k, rate)| Time::int(k).over(rate)).transpose()?;
        let mut out = Plan::default();
        for (((g, start), sweep), lying) in self.groups.iter().zip(&self.sweeps).zip(&self.lying) {
            let inside: Vec<usize> = (0..items.len()).filter(|i| items[*i].path.is_some_and(|p| within(p, &g.group))).collect();
            let spoken = inside.iter().copied().find(|i| matches!(items[*i].place, Place::Caption(_)));
            let mut inside: Vec<usize> = inside.into_iter().filter(|i| Some(*i) != spoken).collect();
            if inside.is_empty() {
                continue;
            }
            let fade = at.map_or(Ok(1.0), |at| opacity_at(g, at))?;
            if fade <= 0.0 {
                continue;
            }
            // Seconds since the group began: moving it in time changes no picture.
            let time = at.map_or(Ok(0.0), |at| at.minus(*start).map(|t| t.as_f64()))?;
            let steps = look::stack(&g.effects, &g.keyframes, at, time, files, at)?;
            // What lies in a scene is blurred as it is laid there.
            let sweep = sweep.as_ref().filter(|_| !hold::lies(g));
            let maps = sweep.zip(frame).map_or(Ok(Vec::new()), |(s, (k, rate))| s.maps(self.canvas, rate, k, s.on.as_ref().map_or(Ok(svg::IDENTITY), |on| self.flat(on, frame))?))?;
            let sheet = lying.as_ref().zip(frame).map_or(Ok(None), |(l, (k, _))| l.poser.sheet(Some(&g.group), k, l.shutter, &l.still))?;
            if steps.is_empty() && fade >= 1.0 && maps.is_empty() && sheet.is_none() {
                continue;
            }
            let plain = steps.is_empty() && fade >= 1.0;
            // The caption is the last there is. With a group round this one that is one picture without it, or
            // is blurred, it cannot be in this one.
            let without = out.lifted.iter().any(|o| within(&g.group, o) && !out.captioned.contains(o)) || out.carried.iter().any(|o| within(&g.group, o));
            let joins = !plain && steps.is_empty() && !without && spoken.is_some_and(|i| i > 0 && inside.last() == Some(&(i - 1)));
            let moving = runs_of(&inside);
            inside.extend(spoken.filter(|_| joins));
            let (first, last) = (inside[0], inside[inside.len() - 1]);
            let runs = runs_of(&inside);
            // Two that are drawn as one are both in it or both not.
            let torn = runs.iter().any(|(a, b)| (*a > 0 && items[a - 1].tied) || items[*b].tied);
            // One that adds light to the film does so as it fades too: alone on a canvas it would have nothing
            // to add to. Then each thing fades by itself.
            let blends = inside.iter().any(|i| items[*i].blends);
            let one = if steps.is_empty() { !blends && runs.len() == 1 && last > first && Self::meet(items, first, last)? } else { true };
            if torn {
                continue;
            }
            if one && !plain {
                out.lifted.push(g.group.clone());
                out.captioned.extend(joins.then(|| g.group.clone()));
            }
            // The canvas as an effect of a group on a flat picture sees it.
            let on = match self.groups.iter().rev().find(|(o, _)| o.group != g.group && within(&g.group, &o.group) && hold::lies(o)) {
                Some((o, _)) if !steps.is_empty() => self.flat(&o.group, frame)?,
                _ => svg::IDENTITY,
            };
            for (a, b) in runs.into_iter().filter(|_| one && !plain) {
                let (plates, mut groups) = spans(&items[a..=b]);
                if joins {
                    // However many it takes to draw the caption.
                    groups.end = usize::MAX;
                }
                out.identity.extend([a as u64, b as u64].iter().flat_map(|v| v.to_le_bytes()));
                out.identity.extend(fade.to_le_bytes());
                if on != svg::IDENTITY {
                    out.identity.extend(on.iter().flat_map(|v| v.to_le_bytes()));
                }
                for step in &steps {
                    let id = step.identity();
                    out.identity.push(matches!(step, Step::Blur(_)) as u8);
                    out.identity.extend((id.len() as u64).to_le_bytes());
                    out.identity.extend(id);
                }
                out.scopes.push(Scope { plates, groups, steps: steps.clone(), fade: fade as f32, smear: Vec::new(), sheet: None, on });
            }
            if let Some(sheet) = sheet {
                for (a, b) in moving {
                    let (plates, groups) = spans(&items[a..=b]);
                    out.identity.extend([a as u64, b as u64, sheet.back.len() as u64].iter().flat_map(|v| v.to_le_bytes()));
                    out.identity.extend(sheet.bits());
                    out.scopes.push(Scope { plates, groups, steps: Vec::new(), fade: 1.0, smear: Vec::new(), sheet: Some(sheet.clone()), on: svg::IDENTITY });
                }
                continue;
            }
            // Under its effects and its opacity: what its keys move goes by, and not what is done to the picture.
            let Some(sweep) = sweep.filter(|_| !maps.is_empty()) else { continue };
            if self.alone(items, &moving, &g.group, sweep.shutter) {
                continue;
            }
            out.carried.extend(sweep.carried().cloned());
            for (a, b) in moving {
                let (plates, groups) = spans(&items[a..=b]);
                out.identity.extend([a as u64, b as u64, maps.len() as u64].iter().flat_map(|v| v.to_le_bytes()));
                out.identity.extend(maps.iter().flatten().flat_map(|v| v.to_le_bytes()));
                out.scopes.push(Scope { plates, groups, steps: Vec::new(), fade: 1.0, smear: maps.clone(), sheet: None, on: svg::IDENTITY });
            }
        }
        Ok(out)
    }

    /// Whether all there is of a group is one thing that nothing else moves in it: its own blur is that of the group.
    fn alone(&self, items: &[Item], runs: &[(usize, usize)], group: &str, shutter: u32) -> bool {
        let [(a, b)] = runs else { return false };
        let item = &items[*a];
        let inner = |g: &LayerGroup| g.group != group && within(&g.group, group) && item.path.is_some_and(|p| within(p, &g.group));
        let still = |g: &LayerGroup| !hold::moves(g);
        a == b && item.shutter == (Some(shutter), false) && self.groups.iter().all(|(g, _)| !inner(g) || still(g))
    }

    /// Whether any two of a run can overlap.
    fn meet(items: &[Item], first: usize, last: usize) -> Result<bool> {
        let mut seen: Vec<Rect> = Vec::new();
        for item in &items[first..=last] {
            // Nothing of it, and it meets nothing.
            let Some(b) = (item.bounds)()? else { return Ok(true) };
            if b.x1 <= b.x0 || b.y1 <= b.y0 {
                continue;
            }
            if seen.iter().any(|s| overlaps(s, &b)) {
                return Ok(true);
            }
            seen.push(b);
        }
        Ok(false)
    }
}

/// The stretches of places next to each other among `inside`, each with its last.
fn runs_of(inside: &[usize]) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for i in inside {
        match runs.last_mut() {
            Some(run) if run.1 + 1 == *i => run.1 = *i,
            _ => runs.push((*i, *i)),
        }
    }
    runs
}

/// The plates and the groups a stretch of items has.
fn spans(items: &[Item]) -> (Range<usize>, Range<usize>) {
    let span = |of: fn(Place) -> Option<usize>| {
        let places = || items.iter().filter_map(|i| of(i.place));
        places().min().zip(places().max()).map_or(0..0, |(from, to)| from..to + 1)
    };
    (span(|p| if let Place::Plate(i) = p { Some(i) } else { None }), span(|p| if let Place::Group(i) | Place::Caption(i) = p { Some(i) } else { None }))
}

/// The box round a plate as it lies on the canvas, with its soft edge.
pub(crate) fn plate_box(width: f64, height: f64, t: &Transform, canvas: Canvas) -> Rect {
    let (sin, cos) = t.rotation.to_radians().sin_cos();
    let (w, h) = (width * t.scale / 2.0, height * t.scale / 2.0);
    let (across, down) = ((w * cos).abs() + (h * sin).abs() + 1.0, (w * sin).abs() + (h * cos).abs() + 1.0);
    let (x, y) = (canvas.width as f64 / 2.0 + t.x, canvas.height as f64 / 2.0 + t.y);
    Rect { x0: x - across, y0: y - down, x1: x + across, y1: y + down }
}

/// Where a thing is in the order of drawing, whatever the frame: clips by their
/// track, layers under the track they name or over all, in paint order.
type Order = (u32, bool, usize);

struct Thing<'a> {
    order: Order,
    path: Option<&'a str>,
    start: Time,
    end: Option<Time>,
    name: String,
}

fn things(state: &State) -> Result<Vec<Thing<'_>>> {
    let mut out = Vec::new();
    for c in state.timeline.iter().flat_map(|tl| &tl.clips).filter(|c| c.stream == Stream::Video) {
        // While a transition mixes it with another it is there before its start, or past its end.
        let (mut start, mut end) = (c.start, footage::end(c)?);
        for t in state.timeline.iter().flat_map(|tl| &tl.transitions) {
            if t.to == c.id {
                start = start.min(c.start.minus(t.before)?);
            } else if t.from == c.id {
                end = end.max(footage::end(c)?.plus(t.after)?);
            }
        }
        out.push(Thing { order: (c.track, true, 0), path: c.group.as_deref(), start, end: Some(end), name: format!("clip {:?}", c.id) });
    }
    for (i, l) in state.layers.iter().enumerate() {
        let (start, end) = groups::times(l)?;
        let under = l.staging().and_then(|s| s.below_track);
        out.push(Thing { order: (under.unwrap_or(u32::MAX), false, i), path: groups::of(l), start, end, name: format!("{} {:?}", if matches!(l, Layer::Title(_)) { "title" } else { "layer" }, l.id()) });
    }
    Ok(out)
}

/// When both are there, from when on.
fn both(a: (Time, Option<Time>), b: (Time, Option<Time>)) -> Option<(Time, Option<Time>)> {
    let start = a.0.max(b.0);
    let end = match (a.1, b.1) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    end.is_none_or(|e| start < e).then_some((start, end))
}

/// What keeps a group from being one picture: something drawn between two
/// things of it while all three are there, or a transition that makes one
/// picture of a clip in it and one outside. A hidden thing counts: showing it
/// again must not break the group.
fn between(state: &State, all: &[Thing], g: &LayerGroup) -> Option<String> {
    let inside = |t: &Thing| t.path.is_some_and(|p| within(p, &g.group));
    let ours: Vec<&Thing> = all.iter().filter(|t| inside(t)).collect();
    let (low, high) = (ours.iter().map(|t| t.order).min()?, ours.iter().map(|t| t.order).max()?);
    for f in all.iter().filter(|t| !inside(t) && t.order > low && t.order < high) {
        let with = |t: &&&Thing| both((t.start, t.end), (f.start, f.end)).is_some();
        let below: Vec<&&Thing> = ours.iter().filter(|t| t.order < f.order).filter(with).collect();
        let above: Vec<&&Thing> = ours.iter().filter(|t| t.order > f.order).filter(with).collect();
        for a in &below {
            let Some(there) = both((a.start, a.end), (f.start, f.end)) else { continue };
            if let Some((b, at)) = above.iter().find_map(|b| both(there, (b.start, b.end)).map(|t| (b, t.0))) {
                return Some(format!("{} is drawn between its {} and its {}, from {at} s on. Put it in the group too, or take it under or over all of the group: a clip to another track with move_clip, a layer with below_track or index in set_layer", f.name, a.name, b.name));
            }
        }
    }
    let tl = state.timeline.as_ref()?;
    let clip = |id: &str| tl.clips.iter().find(|c| c.id == id);
    for t in &tl.transitions {
        let (Some(from), Some(to)) = (clip(&t.from), clip(&t.to)) else { continue };
        let of = |c: &Clip| c.group.as_deref().is_some_and(|p| within(p, &g.group));
        // One video coming in over another needs nothing of it.
        let mixes = t.transition != TransitionKind::Dissolve || [from, to].iter().any(|c| c.still || c.clear);
        if of(from) != of(to) && mixes {
            return Some(format!("transition {:?} makes one picture of clip {:?} and clip {:?}, and only one of them is in the group. Remove the transition, or put both clips in the group", t.id, t.from, t.to));
        }
    }
    None
}

/// The names of all in a group, in order.
fn members<'a>(all: &'a [Thing], group: &str) -> Vec<&'a str> {
    let mut out: Vec<&str> = all.iter().filter(|t| t.path.is_some_and(|p| within(p, group))).map(|t| t.name.as_str()).collect();
    out.sort_unstable();
    out
}

/// Refuse an edit after which a group that is to be one picture cannot be. One
/// that could not be before, as in a film from when it did not matter, stays,
/// also under another name: it is known by what is in it.
pub fn judge(before: &State, after: &State) -> Result<()> {
    if !after.layer_groups.iter().any(as_one) {
        return Ok(());
    }
    let (now, mut was) = (things(after)?, None);
    for g in after.layer_groups.iter().filter(|g| as_one(g)) {
        let Some(why) = between(after, &now, g) else { continue };
        if was.is_none() {
            was = Some(things(before)?);
        }
        let old = before.layer_groups.iter().filter(|b| as_one(b) && b.effects.is_empty() == g.effects.is_empty() && hold::lies(b) == hold::lies(g));
        let same = |b: &&LayerGroup| b.group == g.group || members(was.as_deref().unwrap_or_default(), &b.group) == members(&now, &g.group);
        if old.filter(same).any(|b| between(before, was.as_deref().unwrap_or_default(), b).is_some()) {
            continue;
        }
        let what = if hold::lies(g) { "lies in a 3D scene" } else if g.effects.is_empty() { "has opacity keys" } else { "has effects" };
        return Err(invalid(format!("group {:?} {what}, so it is drawn as one picture, and nothing else can lie inside a picture: {why}", g.group)));
    }
    Ok(())
}

/// Groups that change what the frames of a state look like, for a comparison:
/// each with all that decides how, and when it is there.
pub(crate) type Changing = Vec<(String, Time, Option<Time>, Vec<String>)>;

pub(crate) fn changing(state: &State) -> Result<Changing> {
    let mut out = Vec::new();
    for g in state.layer_groups.iter().filter(|g| !g.hidden && changes_clips(g)) {
        let Some((start, end)) = groups::span(state, &g.group)? else { continue };
        let clips = footage::clips_in(state, &g.group).map(|c| c.id.clone());
        let cues = footage::cues_in(state, &g.group).map(|c| c.id.clone());
        let layers = state.layers.iter().filter(|l| groups::of(l).is_some_and(|p| within(p, &g.group))).map(|l| l.id().to_string());
        let how = serde_json::to_string(&(g.anchor, &g.keyframes, &g.effects, g.shutter)).expect("a group serialises");
        out.push((how, start, end, clips.chain(cues).chain(layers).collect()));
    }
    Ok(out)
}

/// Those of them that are there at `at`.
pub(crate) fn changing_at(all: &Changing, at: Time) -> Vec<&(String, Time, Option<Time>, Vec<String>)> {
    all.iter().filter(|(_, start, end, _)| *start <= at && end.is_none_or(|e| at < e)).collect()
}
