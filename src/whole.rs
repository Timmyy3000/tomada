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
//! Captions lie over everything. A group's effects and its keys that move it
//! leave them alone; they fade with it, in one picture with the rest where
//! nothing else lies between, and by themselves otherwise.

use crate::contract::{Animated, Canvas, Clip, Code, Error, Keyframes, KeyValue, Layer, Rect, Result, State, Stream, Time, Timeline, Transform, TransitionKind, MAX_SCALE, MIN_SCALE};
use crate::effects::look::{self, Step};
use crate::footage;
use crate::groups::{self, within, LayerGroup};
use crate::pose::Pose;
use crate::render::Scope;
use crate::svg;
use crate::timeline::value_at;

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

fn opacity_lane(g: &LayerGroup) -> Option<&Keyframes> {
    g.keyframes.iter().find(|l| l.property == Animated::Opacity)
}

/// Whether a group is, in some frame, one picture: it has opacity keys or effects.
pub fn as_one(g: &LayerGroup) -> bool {
    !g.effects.is_empty() || opacity_lane(g).is_some()
}

fn drawn_with(g: &LayerGroup) -> bool {
    g.effects.iter().any(|e| !e.bypass)
}

/// A group that changes how the clips in it are drawn.
pub(crate) fn changes_clips(g: &LayerGroup) -> bool {
    !g.keyframes.is_empty() || drawn_with(g)
}

fn opacity_at(g: &LayerGroup, at: Time) -> Result<f64> {
    match opacity_lane(g).map(|l| value_at(&l.keys, at)).transpose()? {
        None => Ok(1.0),
        Some(KeyValue::Number(v)) => Ok(v.clamp(0.0, 1.0)),
        Some(_) => Err(Error::new(Code::Corrupt, format!("group {:?} has an opacity key of the wrong form", g.group))),
    }
}

/// What the groups round a clip do to it at `at`, timeline seconds: where it
/// lies, how strongly they are drawn, and whether one has effects.
pub(crate) fn carry(tl: &Timeline, c: &Clip, at: Time, t: &mut Transform) -> Result<(f64, bool)> {
    let (mut faded, mut looked) = (1.0, false);
    // From the innermost out.
    for g in tl.around.iter().rev().filter(|g| c.group.as_deref().is_some_and(|p| within(p, &g.group))) {
        faded *= opacity_at(g, at)?;
        looked |= drawn_with(g);
        let (mut by, mut scale, mut rotation) = ((0.0, 0.0), 1.0, 0.0);
        for lane in &g.keyframes {
            match (lane.property, value_at(&lane.keys, at)?) {
                (Animated::Position, KeyValue::Point { x, y }) => by = (x, y),
                (Animated::Scale, KeyValue::Number(v)) => scale = v.clamp(0.0, MAX_SCALE),
                // Even ones only are taken where there are clips.
                (Animated::Scale, KeyValue::Point { x, .. }) => scale = x.clamp(0.0, MAX_SCALE),
                (Animated::Rotation, KeyValue::Number(v)) => rotation = v,
                _ => {}
            }
        }
        if (by, scale, rotation) == ((0.0, 0.0), 1.0, 0.0) {
            continue;
        }
        // A clip's place is counted from the middle of the canvas, as the anchor is.
        let pivot = g.anchor.map_or((0.0, 0.0), |a| (a.x, a.y));
        let map = Pose::moved((0.0, 0.0), pivot, by, (scale, scale), rotation).map();
        (t.x, t.y) = svg::point(map, t.x, t.y);
        if scale <= 0.0 {
            t.opacity = 0.0;
        }
        t.scale = (t.scale * scale).clamp(MIN_SCALE, MAX_SCALE);
        t.rotation += rotation;
    }
    Ok((faded, looked))
}

/// The largest the keys of the groups round a clip ever make it, times its own size.
pub(crate) fn largest(tl: &Timeline, c: &Clip) -> f64 {
    let of = |g: &LayerGroup| {
        let keys = g.keyframes.iter().filter(|l| l.property == Animated::Scale).flat_map(|l| &l.keys);
        let scale = |v: KeyValue| if let KeyValue::Number(v) | KeyValue::Point { x: v, .. } = v { v } else { 1.0 };
        keys.map(|k| scale(k.value)).reduce(f64::max).unwrap_or(1.0)
    };
    tl.around.iter().filter(|g| c.group.as_deref().is_some_and(|p| within(p, &g.group))).map(of).product()
}

/// The groups of a state that can be one picture, the outer ones first, and
/// when each begins: its effects read the time from there.
#[derive(Default)]
pub(crate) struct Wholes {
    groups: Vec<(LayerGroup, Time)>,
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
    /// All that decides how the scopes are drawn, for a cache key.
    pub identity: Vec<u8>,
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
}

impl Wholes {
    pub fn of(state: &State) -> Result<Wholes> {
        let groups = state.layer_groups.iter().filter(|g| !g.hidden && as_one(g));
        let of = groups.map(|g| Ok((g.clone(), began(state, &g.group)?)));
        Ok(Wholes { groups: of.collect::<Result<_>>()? })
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

    /// How a frame with `items` that show, in their order, is drawn at `at`, or at rest.
    pub fn plan(&self, items: &[Item], at: Option<Time>, files: &look::Files) -> Result<Plan> {
        let mut out = Plan::default();
        for (g, start) in &self.groups {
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
            let steps = look::stack(&g.effects, &g.keyframes, at, time, files)?;
            if steps.is_empty() && fade >= 1.0 {
                continue;
            }
            // The caption is the last there is.
            // With a group round this one that is one picture without it, it cannot be in this one.
            let without = out.lifted.iter().any(|o| within(&g.group, o) && !out.captioned.contains(o));
            let joins = steps.is_empty() && !without && spoken.is_some_and(|i| i > 0 && inside.last() == Some(&(i - 1)));
            inside.extend(spoken.filter(|_| joins));
            let (first, last) = (inside[0], inside[inside.len() - 1]);
            let mut runs: Vec<(usize, usize)> = Vec::new();
            for i in &inside {
                match runs.last_mut() {
                    Some(run) if run.1 + 1 == *i => run.1 = *i,
                    _ => runs.push((*i, *i)),
                }
            }
            // Two that are drawn as one are both in it or both not.
            let torn = runs.iter().any(|(a, b)| (*a > 0 && items[a - 1].tied) || items[*b].tied);
            let one = if steps.is_empty() { runs.len() == 1 && last > first && Self::meet(items, first, last)? } else { true };
            if torn || !one {
                continue;
            }
            out.lifted.push(g.group.clone());
            out.captioned.extend(joins.then(|| g.group.clone()));
            for (a, b) in runs {
                let span = |of: fn(Place) -> Option<usize>| {
                    let places = || items[a..=b].iter().filter_map(|i| of(i.place));
                    places().min().zip(places().max()).map_or(0..0, |(from, to)| from..to + 1)
                };
                let plates = span(|p| if let Place::Plate(i) = p { Some(i) } else { None });
                let mut groups = span(|p| if let Place::Group(i) | Place::Caption(i) = p { Some(i) } else { None });
                if joins {
                    // However many it takes to draw the caption.
                    groups.end = usize::MAX;
                }
                out.identity.extend([a as u64, b as u64].iter().flat_map(|v| v.to_le_bytes()));
                out.identity.extend(fade.to_le_bytes());
                for step in &steps {
                    let id = step.identity();
                    out.identity.push(matches!(step, Step::Blur(_)) as u8);
                    out.identity.extend((id.len() as u64).to_le_bytes());
                    out.identity.extend(id);
                }
                out.scopes.push(Scope { plates, groups, steps: steps.clone(), fade: fade as f32 });
            }
        }
        Ok(out)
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
                return Some(format!("{} is drawn between its {} and its {}, from {at} s on. Put it in the group too, or take it under or over all of the group: a clip to another track with move_clip, a layer with below_track in set_layer, or added again with another index", f.name, a.name, b.name));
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
        let old = before.layer_groups.iter().filter(|b| as_one(b) && b.effects.is_empty() == g.effects.is_empty());
        let same = |b: &&LayerGroup| b.group == g.group || members(was.as_deref().unwrap_or_default(), &b.group) == members(&now, &g.group);
        if old.filter(same).any(|b| between(before, was.as_deref().unwrap_or_default(), b).is_some()) {
            continue;
        }
        let what = if g.effects.is_empty() { "opacity keys" } else { "effects" };
        return Err(invalid(format!("group {:?} has {what}, so it is drawn as one picture, and nothing else can lie inside a picture: {why}", g.group)));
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
        let how = serde_json::to_string(&(g.anchor, &g.keyframes, &g.effects)).expect("a group serialises");
        out.push((how, start, end, clips.chain(cues).chain(layers).collect()));
    }
    Ok(out)
}

/// Those of them that are there at `at`.
pub(crate) fn changing_at(all: &Changing, at: Time) -> Vec<&(String, Time, Option<Time>, Vec<String>)> {
    all.iter().filter(|(_, start, end, _)| *start <= at && end.is_none_or(|e| at < e)).collect()
}
