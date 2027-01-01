//! Groups of layers. A text or vector layer names the group it is in as a
//! path, `card/heading`; a group is there because layers name it, so making,
//! nesting and leaving one are edits of the layers. What a group has of its
//! own, hide, lock and keyframes, is stored once, whatever is in it.

use serde::{Deserialize, Serialize};

use crate::contract::{Animated, Clip, Code, Cue, Edge, Effect, Error, GroupState, Keyframes, Layer, LayerPlace, Op, Result, State, Time, MAX_KEYS, MAX_SCALE, Timeline};
use crate::effects::stored;
use crate::footage::{self, Who};
use crate::links::{partners, source_ends};
use crate::staging::{self, Anchor, Follow, Times};
use crate::state::{place_of, put_layer, AssetCheck};

/// What is set on a group. One with nothing set has no entry.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct LayerGroup {
    /// Its path: names from the outermost in, with a slash between.
    pub group: String,
    /// Everything in it is left out of every picture.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Everything in it refuses edits, and nothing enters or leaves it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// The point it scales and turns about, in canvas pixels from the middle
    /// of the canvas. Absent: that middle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
    /// Keys that move, scale, turn and fade everything in it as one, on top of
    /// what each layer does. `at` is in timeline seconds. `position` is how
    /// far it is moved, in canvas pixels; at rest that is 0, 0, the scale 1,
    /// the rotation 0 and the opacity 1. The opacity multiplies each layer's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keyframes: Vec<Keyframes>,
    /// Effects on the finished picture of the group, in order: everything in
    /// it as the frame has it, but for captions. Its opacity comes after them.
    /// What keys set of them is among `keyframes`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Effect>,
    /// How long the shutter is open, in degrees of a frame: for the whole
    /// picture of the group as its keys move it, and for what moves by keys of
    /// its own in it and says nothing itself. See [`Op::SetShutter`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shutter: Option<u32>,
    /// What its position keys were measured from, to do it again, or the point of a 3D scene all of it holds on to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<Follow>,
}

/// A layer and its place in the paint order.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LayerAt {
    pub index: usize,
    pub layer: Layer,
}

/// What was otherwise of a layer that a group op moved: all that undoing the
/// op needs, where a whole copy of hundreds of layers would be read again
/// with the history each time.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LayerWas {
    pub layer: String,
    /// Where it was, with its position keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<LayerPlace>,
    /// When it was on screen: its start and duration, and those of its motion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub times: Option<Times>,
    /// The group it was in. `null`: none.
    #[serde(default, deserialize_with = "crate::contract::present", skip_serializing_if = "Option::is_none")]
    pub group: Option<Option<String>>,
}

impl LayerWas {
    /// What takes `now` back to `was`, when these few things can.
    fn of(was: &Layer, now: &Layer) -> Option<LayerWas> {
        let group = |l: &Layer| of(l).map(str::to_string);
        let (place, times) = (place_of(was), staging::times(was));
        let out = LayerWas {
            layer: was.id().to_string(),
            times: times.filter(|t| staging::times(now) != Some(*t)),
            group: (group(was) != group(now)).then(|| group(was)),
            place: (place != place_of(now)).then_some(place),
        };
        let mut back = now.clone();
        out.put(&mut back);
        (back == *was).then_some(out)
    }

    fn put(&self, layer: &mut Layer) {
        if let Some(place) = &self.place {
            put_layer(layer, place);
        }
        if let Some(times) = self.times {
            staging::put_times(layer, times);
        }
        if let (Some(group), Some(s)) = (&self.group, layer.staging_mut()) {
            s.group = group.clone();
        }
    }
}

/// Most names in a path, and most characters in one.
const MAX_DEPTH: usize = 8;
const MAX_NAME: usize = 64;
/// Most groups with something set on them.
const MAX_GROUPS: usize = 1000;

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

fn valid(path: &str) -> Result<()> {
    let names: Vec<&str> = path.split('/').collect();
    let fine = |n: &&str| !n.is_empty() && n.chars().count() <= MAX_NAME && n.trim() == *n && !n.chars().any(char::is_control);
    if names.len() > MAX_DEPTH || !names.iter().all(fine) {
        return Err(invalid(format!("{path:?} is not a group: it is 1 to {MAX_DEPTH} names of 1 to {MAX_NAME} characters with a slash between, such as \"card\" or \"card/heading\", and no space before or after a name")));
    }
    Ok(())
}

/// Whether `path` is `group` or inside it.
pub fn within(path: &str, group: &str) -> bool {
    path.strip_prefix(group).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

pub fn of(layer: &Layer) -> Option<&str> {
    layer.staging()?.group.as_deref()
}

fn holds(group: &str) -> impl Fn(&&Layer) -> bool + '_ {
    move |l| of(l).is_some_and(|path| within(path, group))
}

/// What is set on the groups `path` is in, the outermost first.
pub fn around<'a>(state: &'a State, path: Option<&'a str>) -> impl Iterator<Item = &'a LayerGroup> + 'a {
    // Kept in order of path, so an outer group comes before those in it.
    state.layer_groups.iter().filter(move |g| path.is_some_and(|p| within(p, &g.group)))
}

pub fn hidden(state: &State, layer: &Layer) -> bool {
    layer.staging().is_some_and(|s| s.hidden) || around(state, of(layer)).any(|g| g.hidden)
}

pub fn locked(state: &State, layer: &Layer) -> bool {
    layer.staging().is_some_and(|s| s.locked) || around(state, of(layer)).any(|g| g.locked)
}

/// Every group there is, outer ones too, in order: those layers name and those with something set.
pub fn all(state: &State) -> Vec<String> {
    let named = state.layers.iter().filter_map(of).chain(footage::named(state)).chain(state.layer_groups.iter().map(|g| g.group.as_str()));
    let mut out: Vec<String> = named
        .flat_map(|p| p.match_indices('/').map(|(i, _)| p[..i].to_string()).chain([p.to_string()]).collect::<Vec<_>>())
        .collect();
    out.sort_by(|a, b| a.split('/').cmp(b.split('/')));
    out.dedup();
    out
}

fn there(state: &State, group: &str) -> bool {
    state.layers.iter().any(|l| holds(group)(&l)) || footage::any(state, group) || state.layer_groups.iter().any(|g| within(&g.group, group))
}

fn known(state: &State, group: &str) -> Result<()> {
    if there(state, group) {
        return Ok(());
    }
    Err(invalid(format!(
        "nothing is in a group {group:?}; the groups are {:?}. Put a layer in one with group in set_layer, add_text or add_vector, and clips and captions with group_range",
        all(state)
    )))
}

/// Store what is set on a group, in order of path.
fn put(groups: &mut Vec<LayerGroup>, after: LayerGroup) {
    groups.retain(|g| g.group != after.group);
    if after
        != (LayerGroup {
            group: after.group.clone(),
            ..Default::default()
        })
    {
        groups.push(after);
        groups.sort_by(|a, b| a.group.split('/').cmp(b.group.split('/')));
    }
}

/// Open the shutter so long for what is in a group, and say how long it was.
pub(crate) fn set_shutter(state: &mut State, group: &str, shutter: Option<u32>) -> Result<Option<u32>> {
    known(state, group)?;
    let old = state.layer_groups.iter().find(|g| g.group == group).cloned().unwrap_or(LayerGroup { group: group.to_string(), ..Default::default() });
    put(&mut state.layer_groups, LayerGroup { shutter, ..old.clone() });
    few(&state.layer_groups)?;
    Ok(old.shutter)
}

/// How long the shutter is open for a layer: as it says itself, or the innermost group round it that does.
pub(crate) fn shutter(state: &State, layer: &Layer) -> Option<u32> {
    layer.staging().and_then(|s| s.shutter).or_else(|| around(state, of(layer)).filter_map(|g| g.shutter).last())
}

fn few(groups: &[LayerGroup]) -> Result<()> {
    if groups.len() > MAX_GROUPS {
        return Err(invalid(format!("at most {MAX_GROUPS} groups can have something set on them")));
    }
    Ok(())
}

/// The rules of what is set on a group, whatever made it.
fn check(g: &LayerGroup) -> Result<()> {
    valid(&g.group)?;
    crate::shutter::valid(g.shutter)?;
    if g.anchor
        .is_some_and(|a| ![a.x, a.y].iter().all(|v| v.is_finite() && v.abs() <= staging::MAX_COORDINATE))
    {
        return Err(invalid("a group's anchor is x and y in canvas pixels from the middle of the canvas"));
    }
    stored::valid(&format!("group {:?}", g.group), &g.effects, &g.keyframes)?;
    let mut sorted = g.keyframes.clone();
    stored::sort_lanes(&g.effects, &mut sorted);
    let lane = |l: &Keyframes| (l.property, l.effect.clone(), l.param);
    if sorted != g.keyframes || g.keyframes.windows(2).any(|w| lane(&w[0]) == lane(&w[1])) || g.keyframes.iter().map(|l| l.keys.len()).sum::<usize>() > MAX_KEYS {
        return Err(invalid(format!("a group has one lane of keys for a property and at most {MAX_KEYS} keys")));
    }
    for lane in &g.keyframes {
        let known = match (lane.property, &lane.effect, lane.param) {
            (Animated::Effect, Some(e), Some(_)) => g.effects.iter().any(|o| o.id == *e),
            (Animated::Position | Animated::Scale | Animated::Rotation | Animated::Opacity, None, None) => true,
            _ => false,
        };
        if lane.keys.is_empty() || !known || lane.keys.windows(2).any(|w| w[0].at >= w[1].at) {
            return Err(invalid(
                "a group's keys are in order of time, never two at one time, and set position, scale, rotation, opacity and what its effects take",
            ));
        }
        for k in &lane.keys {
            if lane.property != Animated::Effect && staging::valid_value(lane.property, k.value)? != k.value {
                return Err(invalid("a key's value has a negative zero; write it as zero"));
            }
            crate::easing::valid_ease(k.ease)?;
        }
    }
    Ok(())
}

/// What is set on all groups of a state that was put together.
pub(crate) fn check_all(groups: &[LayerGroup]) -> Result<()> {
    groups.iter().try_for_each(check)?;
    few(groups)
}

/// Put `layers` and `groups` in place of what the state has: the op that takes it back.
fn swap(state: &mut State, layers: Vec<Layer>, groups: Vec<LayerGroup>) -> Op {
    let (was, had) = (std::mem::replace(&mut state.layers, layers), std::mem::replace(&mut state.layer_groups, groups));
    let now: std::collections::HashMap<&str, &Layer> = state.layers.iter().map(|l| (l.id(), l)).collect();
    let before: std::collections::HashSet<String> = was.iter().map(|l| l.id().to_string()).collect();
    let gone = state.layers.iter().map(|l| l.id().to_string()).filter(|id| !before.contains(id)).collect();
    let (mut layers, mut changed) = (Vec::new(), Vec::new());
    for (index, layer) in was.into_iter().enumerate() {
        match now.get(layer.id()) {
            Some(same) if **same == layer => {}
            Some(moved) => match LayerWas::of(&layer, moved) {
                Some(was) => changed.push(was),
                None => layers.push(LayerAt { index, layer }),
            },
            None => layers.push(LayerAt { index, layer }),
        }
    }
    Op::RestoreLayers { layers, gone, changed, groups: had, footage: None }
}

/// [`swap`], and another timeline when clips or captions changed too.
fn settle(state: &mut State, layers: Vec<Layer>, groups: Vec<LayerGroup>, tl: Option<Timeline>) -> Op {
    let mut undo = swap(state, layers, groups);
    if let (Some(now), Op::RestoreLayers { footage, .. }) = (tl, &mut undo) {
        if let Some(was) = state.timeline.replace(now) {
            *footage = footage::undo(&was, state.timeline.as_ref().expect("just put there"));
        }
    }
    undo
}

/// Give every layer of `groups` what `change` makes of it.
fn each(state: &State, groups: &[&str], mut change: impl FnMut(&mut Layer) -> Result<()>) -> Result<Vec<Layer>> {
    let mut layers = state.layers.clone();
    for layer in layers.iter_mut().filter(|l| groups.iter().any(|g| holds(g)(&&**l))) {
        change(layer)?;
        staging::check(layer)?;
    }
    Ok(layers)
}

/// Move a layer in time.
fn later(layer: &mut Layer, by: Time) -> Result<()> {
    let (start, duration) = layer.time().unwrap_or((Time::ZERO, None));
    let start = start.plus(by)?;
    if start.is_negative() {
        return Err(invalid(format!("layer {:?} would appear at {start} s, before the timeline starts", layer.id())));
    }
    staging::retime(layer, start, duration);
    Ok(())
}

/// Seconds from `by` or `frames`, one of the two.
pub(crate) fn step(state: &State, by: Option<Time>, frames: Option<i64>) -> Result<Option<Time>> {
    let need = || invalid("a group's layers are placed in time on a timeline, and this project has none. Create the project with frame_rate");
    match (by, frames) {
        (Some(_), Some(_)) => Err(invalid("give the time in seconds or in delta_frames, not both")),
        (None, None) => Ok(None),
        (by, frames) => {
            let rate = state.timeline.as_ref().ok_or_else(need)?.frame_rate;
            by.map_or_else(|| Time::int(frames.unwrap_or(0)).over(rate), Ok).map(Some)
        }
    }
}

/// When a layer is on screen: from, and until, if it ends.
pub(crate) fn times(layer: &Layer) -> Result<(Time, Option<Time>)> {
    let (start, duration) = layer.time().unwrap_or((Time::ZERO, None));
    Ok((start, duration.map(|d| start.plus(d)).transpose()?))
}

/// From when to when anything of a group is on screen, if it ends.
pub fn span(state: &State, group: &str) -> Result<Option<(Time, Option<Time>)>> {
    let mut out: Option<(Time, Option<Time>)> = None;
    for layer in state.layers.iter().filter(holds(group)) {
        let (start, end) = times(layer)?;
        out = Some(out.map_or((start, end), |(s, e)| (s.min(start), e.zip(end).map(|(a, b)| a.max(b)))));
    }
    let footage = footage::clips_in(state, group).map(|c| Ok((c.start, footage::end(c)?))).chain(footage::cues_in(state, group).map(|c| Ok((c.start, c.end))));
    for span in footage {
        let (start, end) = span?;
        out = Some(out.map_or((start, Some(end)), |(s, e)| (s.min(start), e.map(|e| e.max(end)))));
    }
    Ok(out)
}

/// One end of a group on its way to `to`, from where it was, if it was anywhere.
struct Trim {
    edge: Edge,
    to: Time,
    was: Option<Time>,
}

impl Trim {
    /// The new start and end of something in the group. `None`: it stays.
    fn of(&self, what: &str, start: Time, end: Option<Time>) -> Result<Option<(Time, Option<Time>)>> {
        let (to, was) = (self.to, self.was);
        let grows = was.is_some_and(|was| if self.edge == Edge::Start { to < was } else { to > was });
        let gone = || invalid(format!("{what} from {start} s{} and would be gone; remove it or move it first", end.map(|e| format!(" to {e} s")).unwrap_or_default()));
        Ok(Some(match self.edge {
            Edge::Start if to < start && !(grows && Some(start) == was) => return Ok(None),
            Edge::Start if end.is_some_and(|e| e <= to) => return Err(gone()),
            Edge::Start => (to, end),
            Edge::End if start >= to => return Err(gone()),
            // What ended before the edge goes on ending there.
            Edge::End if end.is_some_and(|e| if grows { Some(e) != was } else { e <= to }) => return Ok(None),
            Edge::End => (start, Some(to)),
        }))
    }
}

/// Where `trim_group` takes the edge that is at `was`.
fn trim_to(state: &State, group: &str, was: Option<Time>, to: Option<Time>, delta_frames: Option<i64>) -> Result<Time> {
    let to = match (to, step(state, None, delta_frames)?) {
        (Some(_), Some(_)) => return Err(invalid("give to or delta_frames, not both")),
        (Some(to), None) => to,
        (None, Some(by)) => was.ok_or_else(|| invalid(format!("group {group:?} has a layer that stays to the end of the timeline, so it has no end to move: give to")))?.plus(by)?,
        (None, None) => return Err(invalid("trim_group needs to or delta_frames")),
    };
    step(state, Some(to), None)?;
    if was == Some(to) {
        return Err(invalid("trim_group changes nothing"));
    }
    Ok(to)
}

/// The edits of its clips that a `trim_group` comes to, after its own of the
/// layers and captions.
pub(crate) fn trims(state: &State, group: &str, edge: Edge, to: Option<Time>, delta_frames: Option<i64>, check: &dyn AssetCheck) -> Result<Vec<Op>> {
    let Some((from, until)) = span(state, group)? else { return Ok(Vec::new()) };
    let was = if edge == Edge::Start { Some(from) } else { until };
    let trim = Trim { edge, to: trim_to(state, group, was, to, delta_frames)?, was };
    let mut out = Vec::new();
    for c in footage::clips_in(state, group) {
        if trim.of(&format!("clip {:?} plays", c.id), c.start, Some(footage::end(c)?))?.is_some() {
            let mut to = trim.to;
            // As a linked clip does, a sound that is over sooner in its file than its picture ends there.
            let over = |c: &Clip| -> Result<Option<Time>> { source_ends(c, check)?.map(|e| c.shows_at(e)).transpose() };
            if let (Edge::End, Some(last)) = (edge, over(c)?.filter(|last| *last < to)) {
                let tl = state.timeline.as_ref().expect("it has a clip");
                let mut others = partners(tl, c);
                if others.try_fold(false, |any, p| Ok::<_, Error>(any || over(p)?.is_none_or(|e| e > last)))? {
                    to = last;
                }
                if to == footage::end(c)? {
                    continue;
                }
            }
            out.push(Op::TrimClip { id: c.id.clone(), edge, to: Some(to), delta_frames: None, restore: None, shortens: false, source_in: None, alone: false });
        }
    }
    Ok(out)
}

/// Apply `op` when it is one of a group's: its stored form and its inverse.
pub(crate) fn apply(state: &mut State, op: &Op, new_id: String, check_assets: Option<&dyn AssetCheck>) -> Result<Option<(Op, Op)>> {
    let live = check_assets.is_some();
    let mut worked_out = None;
    let undo = match op {
        Op::SetGroup {
            group,
            hidden,
            locked,
            anchor,
            keyframes,
            follow,
        } => {
            known(state, group)?;
            if hidden.is_none() && locked.is_none() && anchor.is_none() && keyframes.is_empty() && follow.is_none() {
                return Err(invalid("set_group needs hidden, locked, anchor or keyframes, or follow"));
            }
            if (anchor.is_some() || !keyframes.is_empty()) && state.timeline.is_none() {
                return Err(invalid(
                    "a group's keyframes and the anchor they turn about need a timeline, and this project has none. Create the project with frame_rate",
                ));
            }
            let old = state.layer_groups.iter().find(|g| g.group == *group).cloned().unwrap_or(LayerGroup {
                group: group.clone(),
                ..Default::default()
            });
            let mut new = old.clone();
            (new.hidden, new.locked) = (hidden.unwrap_or(old.hidden), locked.unwrap_or(old.locked));
            if let Some(anchor) = anchor {
                new.anchor = anchor.map(|a| Anchor { x: a.x + 0.0, y: a.y + 0.0 }).filter(|a| (a.x, a.y) != (0.0, 0.0));
            }
            if let Some(asked) = follow {
                new.follow = asked.clone();
                if let (Some(check), Some(point)) = (check_assets, crate::hold::of_group(&new)) {
                    let first = span(state, group)?.ok_or_else(|| invalid(format!("group {group:?} has nothing in it that could hold on")))?.0;
                    let outer = group.rsplit_once('/').map(|(outer, _)| outer);
                    new.follow = Some(crate::staging::Follow::Scene(crate::hold::with_unit(state, point, &format!("group {group:?}"), outer, first, |s, t| check.camera(s, t))?));
                    let mut whole = op.clone();
                    if let Op::SetGroup { follow, .. } = &mut whole {
                        *follow = Some(new.follow.clone());
                    }
                    worked_out = Some(whole);
                }
            }
            for lane in keyframes {
                let of_effect = lane.property == Animated::Effect;
                if matches!(lane.property, Animated::Mask | Animated::Number | Animated::Gain | Animated::Scene) || crate::ink::colours(lane.property) || of_effect != (lane.effect.is_some() && lane.param.is_some()) {
                    return Err(invalid("a group's keyframes set position, scale, rotation and opacity, or property effect with effect, the id of one of its effects, and param"));
                }
                if let Some(id) = lane.effect.as_ref().filter(|id| !new.effects.iter().any(|e| e.id == **id)) {
                    return Err(invalid(format!("group {group:?} has no effect {id:?}")));
                }
                let mut keys = lane.keys.clone();
                for k in &mut keys {
                    if live {
                        crate::state::valid_key_time(k.at)?;
                    }
                    k.value = if of_effect { crate::state::valid_key_value(lane.property, lane.param, k.value)? } else { staging::valid_value(lane.property, k.value)? };
                }
                keys.sort_by(|a, b| a.at.cmp(&b.at));
                staging::apart(lane.property, &keys)?;
                new.keyframes.retain(|l| (l.property, &l.effect, l.param) != (lane.property, &lane.effect, lane.param));
                if !keys.is_empty() {
                    new.keyframes.push(Keyframes { keys, ..lane.clone() });
                }
            }
            if live && follow.is_some() {
                crate::hold::unmeasured(&format!("group {group:?}"), &old.follow, &new.follow, &new.keyframes)?;
            }
            stored::sort_lanes(&new.effects, &mut new.keyframes);
            if let Some(check) = check_assets {
                stored::checked(&new.effects, &new.keyframes, check)?;
            }
            if new == old {
                return Err(invalid("set_group changes nothing"));
            }
            check(&new)?;
            let had = state.layer_groups.clone();
            put(&mut state.layer_groups, new);
            few(&state.layer_groups)?;
            Op::RestoreLayers {
                layers: Vec::new(),
                gone: Vec::new(),
                changed: Vec::new(),
                groups: had,
                footage: None,
            }
        }
        Op::AddEffect { group: Some(group), clip, layer, .. } | Op::UpdateEffect { group: Some(group), clip, layer, .. } | Op::RemoveEffect { group: Some(group), clip, layer, .. } => {
            if clip.is_some() || layer.is_some() {
                return Err(invalid("an effect op is for a clip, a layer or a group, one of them"));
            }
            known(state, group)?;
            if state.timeline.is_none() {
                return Err(invalid("a group's effects need a timeline, and this project has none. Create the project with frame_rate"));
            }
            let mut new = state.layer_groups.iter().find(|g| g.group == *group).cloned().unwrap_or(LayerGroup { group: group.clone(), ..Default::default() });
            let mut stored = stored::apply(&format!("group {group:?}"), &mut new.effects, &mut new.keyframes, op, new_id, check_assets)?;
            if let Op::AddEffect { group: of, .. } | Op::UpdateEffect { group: of, .. } = &mut stored {
                *of = Some(group.clone());
            }
            stored::sort_lanes(&new.effects, &mut new.keyframes);
            check(&new)?;
            if let Some(assets) = check_assets {
                stored::checked(&new.effects, &new.keyframes, assets)?;
            }
            let had = state.layer_groups.clone();
            put(&mut state.layer_groups, new);
            few(&state.layer_groups)?;
            return Ok(Some((stored, Op::RestoreLayers { layers: Vec::new(), gone: Vec::new(), changed: Vec::new(), groups: had, footage: None })));
        }
        Op::GroupRange { group, start, end, split, clips, cues, layers } => {
            if start.is_some() || end.is_some() || *split {
                return Err(invalid("a stretch comes to other edits; it is not one itself"));
            }
            check_path(group.as_deref())?;
            let names = [("clips", clips), ("cues", cues), ("layers", layers)];
            if names.iter().all(|(_, ids)| ids.is_empty()) {
                return Err(invalid("group_range needs clips, cues or layers, by their ids"));
            }
            if let Some((what, id)) = names.iter().find_map(|(what, ids)| ids.iter().enumerate().find(|(i, id)| ids[..*i].contains(id)).map(|(_, id)| (what, id))) {
                return Err(invalid(format!("group_range names {id:?} twice in {what}")));
            }
            let mut now = state.layers.clone();
            for id in layers {
                let layer = now.iter_mut().find(|l| l.id() == id).ok_or_else(|| invalid(format!("no layer with id {id:?}")))?;
                let s = layer.staging_mut().ok_or_else(|| invalid(format!("layer {id:?} is a title, and titles cannot be in a group; use add_text")))?;
                s.group.clone_from(group);
            }
            let tl = footage::put_in(state, group.as_deref(), clips, cues, live)?;
            if now == state.layers && tl.as_ref().is_none_or(|tl| Some(tl) == state.timeline.as_ref()) {
                return Err(invalid("group_range changes nothing"));
            }
            let groups = state.layer_groups.clone();
            settle(state, now, groups, tl)
        }
        Op::MoveGroup {
            group,
            dx,
            dy,
            by,
            delta_frames,
            push,
            along,
        } => {
            known(state, group)?;
            if *push {
                return Err(invalid("push comes to what moves along; it is not stored itself"));
            }
            let by = step(state, *by, *delta_frames)?.filter(|t| !t.is_zero());
            let (dx, dy) = (dx.unwrap_or(0.0), dy.unwrap_or(0.0));
            if !(dx.is_finite() && dy.is_finite() && dx.abs() <= staging::MAX_COORDINATE && dy.abs() <= staging::MAX_COORDINATE) {
                return Err(invalid("dx and dy are canvas pixels"));
            }
            if (dx, dy) == (0.0, 0.0) && by.is_none() {
                return Err(invalid("move_group changes nothing"));
            }
            if (dx, dy) != (0.0, 0.0) && footage::any(state, group) {
                return Err(invalid(format!("group {group:?} has clips or captions in it, which dx and dy do not move: it moves in time, by by or delta_frames. Move a clip on the canvas with set_transform, and layers by a group of their own")));
            }
            let holds = state.layer_groups.iter().any(|g| g.group == *group && crate::hold::of_group(g).is_some());
            if live && holds && (dx, dy) != (0.0, 0.0) {
                return Err(invalid(format!("group {group:?} holds on to a point of a 3D scene, and dx and dy do not move it from there: give follow another at with set_group, or the group position keys")));
            }
            let tl = by.map_or(Ok(None), |by| footage::moved(state, group, along.as_deref(), by, live))?;
            let all: Vec<&str> = std::iter::once(group.as_str()).chain(along.iter().flat_map(|a| a.groups.iter().map(String::as_str))).collect();
            let layers = each(state, &all, |layer| {
                if (dx, dy) != (0.0, 0.0) {
                    crate::state::shift_layer(layer, dx, dy);
                }
                by.map_or(Ok(()), |by| later(layer, by))
            })?;
            let mut groups = state.layer_groups.clone();
            for g in groups.iter_mut().filter(|g| all.iter().any(|a| within(&g.group, a))) {
                for k in g.keyframes.iter_mut().flat_map(|l| &mut l.keys) {
                    k.at = by.map_or(Ok(k.at), |by| k.at.plus(by))?;
                }
                // It goes on turning about the same point of what is in it.
                if (dx, dy) != (0.0, 0.0) && (g.anchor.is_some() || !g.keyframes.is_empty()) {
                    let a = g.anchor.unwrap_or(Anchor { x: 0.0, y: 0.0 });
                    g.anchor = Some(Anchor { x: a.x + dx, y: a.y + dy }).filter(|a| (a.x, a.y) != (0.0, 0.0));
                }
                check(g)?;
            }
            // An anchor moved back to the middle leaves nothing set, and so no entry.
            groups.retain(|g| {
                *g != LayerGroup {
                    group: g.group.clone(),
                    ..Default::default()
                }
            });
            settle(state, layers, groups, tl)
        }
        Op::ShiftBeside { by, cues, layers, groups } => {
            if by.is_zero() || cues.is_empty() && layers.is_empty() && groups.is_empty() {
                return Err(invalid("shift_beside changes nothing"));
            }
            let mut now = state.layers.clone();
            for layer in now.iter_mut().filter(|l| layers.iter().any(|id| id == l.id()) || of(l).is_some_and(|p| groups.iter().any(|g| within(p, g)))) {
                later(layer, *by)?;
                staging::check(layer)?;
            }
            let mut keyed = state.layer_groups.clone();
            for g in keyed.iter_mut().filter(|g| groups.iter().any(|a| within(&g.group, a))) {
                for k in g.keyframes.iter_mut().flat_map(|l| &mut l.keys) {
                    k.at = k.at.plus(*by)?;
                }
                check(g)?;
            }
            let tl = footage::cues_moved(state, cues, groups, *by, live)?;
            settle(state, now, keyed, tl)
        }
        Op::TrimGroup { group, edge, to, delta_frames } => {
            known(state, group)?;
            let (from, until) = span(state, group)?.ok_or_else(|| invalid(format!("group {group:?} has no layers to trim")))?;
            let was = if *edge == Edge::Start { Some(from) } else { until };
            let to = trim_to(state, group, was, *to, *delta_frames)?;
            let trim = Trim { edge: *edge, to, was };
            let layers = each(state, &[group.as_str()], |layer| {
                let (start, end) = times(layer)?;
                let Some((start, end)) = trim.of(&format!("layer {:?} is on screen", layer.id()), start, end)? else { return Ok(()) };
                let duration = end.map(|e| e.minus(start)).transpose()?;
                staging::retime(layer, start, duration);
                Ok(())
            })?;
            // Its clips are trimmed by ops of their own, which come after: see `trims`.
            let cue = |c: &Cue| -> Result<Option<Cue>> {
                let new = trim.of(&format!("caption {:?} is on screen", c.id), c.start, Some(c.end))?;
                let mut c = c.clone();
                if let Some((start, end)) = new {
                    let end = end.unwrap_or(c.end);
                    crate::spoken::retimed(&mut c, start, end)?;
                }
                Ok(Some(c))
            };
            let some = footage::cues_in(state, group).next().is_some();
            let tl = if some { footage::each(state, &Who::group(group), live, |c| Ok(Some(c.clone())), cue)? } else { None };
            let groups = state.layer_groups.clone();
            settle(state, layers, groups, tl)
        }
        Op::RenameGroup { group, to } => {
            known(state, group)?;
            let outer = group.rsplit_once('/').map(|(outer, _)| outer);
            if let Some(to) = to {
                valid(to)?;
                if to == group {
                    return Err(invalid("rename_group changes nothing"));
                }
                if there(state, to) || within(to, group) {
                    return Err(invalid(format!(
                        "group {to:?} is there already or inside {group:?}; choose another name, or move layers one by one with group in set_layer"
                    )));
                }
            } else if let Some(g) = state
                .layer_groups
                .iter()
                .find(|g| g.group == *group && (g.hidden || g.locked || live && (g.shutter.is_some() || crate::hold::of_group(g).is_some()) || !g.keyframes.is_empty() || !g.effects.is_empty()))
            {
                // An anchor alone does nothing, and goes with the name. A shutter once went with it too:
                // only a new edit is refused, so that films with an old one still open.
                if crate::hold::of_group(g).is_some() {
                    return Err(invalid(format!("group {group:?} holds on to a point of a 3D scene as one, and without it its layers would lie elsewhere; let go first with set_group and follow null")));
                }
                let set = if !g.effects.is_empty() {
                    "drawn with effects"
                } else if !g.keyframes.is_empty() {
                    "moved by keyframes of its own"
                } else if g.hidden || g.locked {
                    "hidden or locked"
                } else {
                    "drawn with a shutter of its own"
                };
                return Err(invalid(format!(
                    "group {group:?} is {set}, and without it its layers would look or act otherwise; clear that first with set_group, its effects with remove_effect, or its shutter with set_shutter 0"
                )));
            }
            // What is left of a path below the group, on its new place.
            let place = |path: &str| -> Option<String> {
                let rest = path[group.len()..].trim_start_matches('/');
                let head = to.as_deref().or(outer);
                match (head, rest) {
                    (None, "") => None,
                    (None, rest) => Some(rest.to_string()),
                    (Some(head), "") => Some(head.to_string()),
                    (Some(head), rest) => Some(format!("{head}/{rest}")),
                }
            };
            // Every path that comes out, before anything is moved: one that is there already would be
            // joined, and its layers hidden, moved or locked by what is set on it.
            let named = state.layers.iter().filter_map(of).chain(footage::named(state)).chain(state.layer_groups.iter().map(|g| g.group.as_str()));
            let (inside, elsewhere): (Vec<&str>, Vec<&str>) = named.partition(|path| within(path, group));
            for path in inside.iter().filter_map(|path| place(path)) {
                valid(&path)?;
                // The groups on the way to it, but for the one the layers are meant to join and those around it.
                let mut ways = path.match_indices('/').map(|(i, _)| &path[..i]).chain([path.as_str()]);
                let joins = |p: &str| {
                    to.as_deref()
                        .and_then(|to| to.rsplit_once('/').map(|(outer, _)| outer))
                        .or(outer)
                        .is_some_and(|outer| within(outer, p))
                };
                if let Some(taken) = ways.find(|p| !joins(p) && elsewhere.iter().any(|e| within(e, p))) {
                    return Err(invalid(format!(
                        "a group {taken:?} is there already, and the two would become one; rename one of them first"
                    )));
                }
            }
            let layers = each(state, &[group.as_str()], |layer| {
                let s = layer.staging_mut().expect("only these are in a group");
                s.group = s.group.as_deref().and_then(place);
                Ok(())
            })?;
            let mut groups: Vec<LayerGroup> = state.layer_groups.iter().filter(|g| !within(&g.group, group)).cloned().collect();
            for g in state.layer_groups.iter().filter(|g| within(&g.group, group)) {
                match place(&g.group) {
                    // The group itself, when it is taken away: there is nothing set on it but an anchor.
                    Some(path) if to.is_some() || g.group != *group => put(&mut groups, LayerGroup { group: path, ..g.clone() }),
                    _ => {}
                }
            }
            let path = |g: &Option<String>| g.as_deref().and_then(place);
            let tl = footage::each(state, &Who::group(group), live, |c| Ok(Some(Clip { group: path(&c.group), ..c.clone() })), |c| Ok(Some(Cue { group: path(&c.group), ..c.clone() })))?;
            settle(state, layers, groups, tl)
        }
        Op::RemoveGroup { group } => {
            known(state, group)?;
            let layers = state.layers.iter().filter(|l| !holds(group)(l)).cloned().collect();
            let groups = state.layer_groups.iter().filter(|g| !within(&g.group, group)).cloned().collect();
            let tl = footage::each(state, &Who::group(group), live, |_| Ok(None), |_| Ok(None))?;
            settle(state, layers, groups, tl)
        }
        Op::RestoreLayers { layers, gone, changed, groups, footage } => {
            if live {
                return Err(invalid(
                    "restore_layers is what the engine stores to undo an edit of a group; use the group ops",
                ));
            }
            groups.iter().try_for_each(check)?;
            if groups.iter().any(|g| {
                *g == LayerGroup {
                    group: g.group.clone(),
                    ..Default::default()
                }
            }) {
                return Err(invalid("a group with nothing set on it has no entry"));
            }
            if groups.windows(2).any(|w| w[0].group.split('/').ge(w[1].group.split('/'))) {
                return Err(invalid("what is set on groups is stored in order of path, once for each"));
            }
            few(groups)?;
            let mut now = state.layers.clone();
            now.retain(|l| !gone.iter().any(|id| id == l.id()));
            for LayerAt { index, layer } in layers {
                staging::check(layer)?;
                match now.iter().position(|l| l.id() == layer.id()) {
                    Some(held) => now[held] = layer.clone(),
                    None if *index <= now.len() => now.insert(*index, layer.clone()),
                    None => return Err(invalid(format!("index {index} is past the top of {} layers", now.len()))),
                }
            }
            for was in changed {
                let layer = now.iter_mut().find(|l| l.id() == was.layer).ok_or_else(|| invalid(format!("no layer {:?} to put back", was.layer)))?;
                was.put(layer);
                staging::check(layer)?;
            }
            let tl = match (footage, &state.timeline) {
                (Some(footage), Some(tl)) => Some(footage.put(tl)?),
                (Some(_), None) => return Err(invalid("this project has no timeline to put clips back on")),
                (None, _) => None,
            };
            settle(state, now, groups.clone(), tl)
        }
        _ => return Ok(None),
    };
    Ok(Some((worked_out.unwrap_or_else(|| op.clone()), undo)))
}

/// Every group with what is in it and set on it.
pub fn listed(state: &State) -> Result<Vec<GroupState>> {
    all(state)
        .into_iter()
        .map(|path| {
            let span = span(state, &path)?;
            Ok(GroupState {
                layers: state.layers.iter().filter(holds(&path)).map(|l| l.id().to_string()).collect(),
                clips: footage::clips_in(state, &path).map(|c| c.id.clone()).collect(),
                cues: footage::cues_in(state, &path).map(|c| c.id.clone()).collect(),
                start: span.map(|s| s.0),
                end: span.and_then(|s| s.1),
                set: state.layer_groups.iter().find(|g| g.group == path).cloned().unwrap_or(LayerGroup {
                    group: path,
                    ..Default::default()
                }),
            })
        })
        .collect()
}

/// Refuse a path no layer may name.
pub(crate) fn check_path(path: Option<&str>) -> Result<()> {
    path.map_or(Ok(()), valid)
}

/// How much larger the groups `path` is in ever make what is in them.
pub(crate) fn largest(state: &State, path: Option<&str>) -> f64 {
    around(state, path).map(|g| staging::largest_of(&g.keyframes)).product()
}

/// Put `groups`, which somebody else made, on a state that has none.
pub(crate) fn anew(state: &mut State, groups: &[LayerGroup], assets: &dyn AssetCheck) -> Result<()> {
    for g in groups {
        check(g)?;
        stored::checked(&g.effects, &g.keyframes, assets)?;
        put(&mut state.layer_groups, g.clone());
    }
    if state.layer_groups != groups {
        return Err(invalid("its groups have to be in order, each once and with something set on it"));
    }
    few(&state.layer_groups)
}

/// Whether what a new edit made of a layer can still be drawn when its groups
/// are at their largest: `op` is the edit as stored, and done.
pub(crate) fn judge(state: &State, op: &Op, check: &dyn AssetCheck) -> Result<()> {
    let one = |id: &str| state.layers.iter().filter(|l| l.id() == id).collect::<Vec<_>>();
    let layers: Vec<&Layer> = match op {
        Op::SetGroup { group, keyframes, .. } if keyframes.iter().any(|l| l.property == Animated::Scale) => state.layers.iter().filter(holds(group)).collect(),
        Op::RenameGroup { to: Some(to), .. } => state.layers.iter().filter(holds(to)).collect(),
        Op::RenameGroup { group, to: None } => {
            let outer = group.rsplit_once('/').map_or("", |(outer, _)| outer);
            state.layers.iter().filter(holds(outer)).collect()
        }
        Op::GroupRange { group: Some(_), layers, .. } => state.layers.iter().filter(|l| layers.iter().any(|id| id == l.id())).collect(),
        Op::SetLayer {
            layer, group: Some(Some(_)), ..
        }
        | Op::UpdatePath { layer, .. }
        | Op::SetFigure { layer, .. }
        | Op::SetKeyframes { layer: Some(layer), part: Some(_), .. }
        | Op::SetKeyframes { layer: Some(layer), property: Animated::Pose, .. } => one(layer),
        Op::SetKeyframe {
            layer: Some(layer),
            property: Animated::Scale,
            ..
        }
        | Op::SetKeyframes {
            layer: Some(layer),
            property: Animated::Scale,
            ..
        } => one(layer),
        Op::AddVector { id: Some(id), .. } | Op::AddText { id: Some(id), .. } | Op::UpdateVector { id, .. } => one(id),
        _ => return Ok(()),
    };
    judge_layers(state, layers.into_iter(), check)
}

/// Whether these layers can still be drawn when the groups they are in are at their largest.
pub(crate) fn judge_layers<'a>(state: &State, layers: impl Iterator<Item = &'a Layer>, check: &dyn AssetCheck) -> Result<()> {
    // Layers often share a drawing and a size: each is judged once.
    let mut judged = std::collections::HashSet::new();
    for layer in layers {
        let (Some(s), outer) = (layer.staging(), largest(state, of(layer))) else {
            continue;
        };
        if outer <= 1.0 {
            continue;
        }
        let own = staging::largest_scale(s);
        if own * outer > MAX_SCALE {
            return Err(invalid(format!(
                "layer {:?} would be drawn {} times its size, by its own keys and those of the groups it is in together; the most is {MAX_SCALE}",
                layer.id(),
                own * outer
            )));
        }
        if let Layer::Vector(v) = layer {
            let same = serde_json::to_string(&(&v.svg, v.scale, &v.paths, own * outer, &v.figure)).expect("it serialises");
            if judged.insert(same) {
                check
                    .place_vector(v, outer)
                    .map_err(|e| invalid(format!("layer {:?}, as large as its groups make it: {}", v.id, e.message)))?;
            }
        }
    }
    Ok(())
}

/// The group an op puts a layer in.
pub(crate) fn enters(op: &Op) -> Option<&str> {
    match op {
        Op::AddText { group, .. } | Op::AddVector { group, .. } => group.as_deref(),
        Op::SetLayer { group: Some(group), .. } => group.as_deref(),
        Op::RenameGroup { to, .. } => to.as_deref(),
        Op::GroupRange { group, .. } => group.as_deref(),
        _ => None,
    }
}

/// The group an op edits as a whole. Its hide and lock can always be changed.
pub(crate) fn edits(op: &Op) -> Option<&str> {
    match op {
        Op::SetGroup { group, anchor, keyframes, follow, .. } if anchor.is_some() || !keyframes.is_empty() || follow.is_some() => Some(group),
        Op::MoveGroup { group, .. } | Op::TrimGroup { group, .. } | Op::RenameGroup { group, .. } | Op::RemoveGroup { group } => Some(group),
        Op::AddEffect { group, .. } | Op::UpdateEffect { group, .. } | Op::RemoveEffect { group, .. } => group.as_deref(),
        Op::SetShutter { group, .. } => group.as_deref(),
        _ => None,
    }
}
