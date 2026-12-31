//! Clips and captions in groups. They name the group they are in as layers
//! do, so a part of a film is moved, trimmed, hidden, locked and removed with
//! everything in it. What a group op changed of them is kept to undo it: a
//! few fields of one that was only moved, all of one that was cut or removed.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::contract::{Animated, AudioTrack, Clip, Code, Cue, Error, KeyValue, Layer, Op, Result, Role, State, Stream, Time, Timeline, VideoTrack};
use crate::groups::{self, within};
use crate::speed;
use crate::state::place_clip;
use crate::whole;

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

/// What was otherwise of the clips and cues a group op changed.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Footage {
    /// Clips to put back whole.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<Clip>,
    /// Clips that were only moved, or put in a group.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moved_clips: Vec<PlaceWas>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cues: Vec<Cue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moved_cues: Vec<PlaceWas>,
}

/// Where in time a clip or cue was, as long as it is now, and in which group.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PlaceWas {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Time>,
    /// `null`: none.
    #[serde(default, deserialize_with = "crate::contract::present", skip_serializing_if = "Option::is_none")]
    pub group: Option<Option<String>>,
}

/// What a clip and a cue have in common here.
trait Member: Clone + PartialEq {
    fn id(&self) -> &str;
    fn start(&self) -> Time;
    fn group_mut(&mut self) -> &mut Option<String>;
    fn to(&mut self, start: Time) -> Result<()>;

    /// What takes `now` back to `self`, when that is only a place and a group.
    fn place(&self, now: &Self) -> Option<PlaceWas> {
        let (mut was, mut back) = (self.clone(), now.clone());
        let (group, had) = (was.group_mut().clone(), back.group_mut().clone());
        let out = PlaceWas { id: self.id().to_string(), start: (self.start() != now.start()).then(|| self.start()), group: (group != had).then_some(group) };
        (back.put(&out).is_ok() && back == *self).then_some(out)
    }

    fn put(&mut self, was: &PlaceWas) -> Result<()> {
        if let Some(start) = was.start {
            self.to(start)?;
        }
        if let Some(group) = &was.group {
            *self.group_mut() = group.clone();
        }
        Ok(())
    }
}

impl Member for Clip {
    fn id(&self) -> &str {
        &self.id
    }
    fn start(&self) -> Time {
        self.start
    }
    fn group_mut(&mut self) -> &mut Option<String> {
        &mut self.group
    }
    fn to(&mut self, start: Time) -> Result<()> {
        self.start = start;
        Ok(())
    }
}

impl Member for Cue {
    fn id(&self) -> &str {
        &self.id
    }
    fn start(&self) -> Time {
        self.start
    }
    fn group_mut(&mut self) -> &mut Option<String> {
        &mut self.group
    }
    fn to(&mut self, start: Time) -> Result<()> {
        self.end = start.plus(self.end.minus(self.start)?)?;
        self.start = start;
        Ok(())
    }
}

/// What takes `now` back to `was`: those to put back whole, and those to move.
fn back<M: Member>(was: &[M], now: &[M]) -> (Vec<M>, Vec<PlaceWas>) {
    let now: HashMap<&str, &M> = now.iter().map(|m| (m.id(), m)).collect();
    let (mut whole, mut moved) = (Vec::new(), Vec::new());
    for m in was {
        match now.get(m.id()) {
            Some(same) if *same == m => {}
            Some(other) => match m.place(other) {
                Some(place) => moved.push(place),
                None => whole.push(m.clone()),
            },
            None => whole.push(m.clone()),
        }
    }
    (whole, moved)
}

/// Those of `now` with what `whole` and `moved` say in place of what they are.
fn restored<M: Member>(now: &[M], whole: &[M], moved: &[PlaceWas]) -> Result<Vec<M>> {
    let mut out: Vec<M> = now.iter().filter(|m| !whole.iter().any(|w| w.id() == m.id())).cloned().collect();
    for was in moved {
        out.iter_mut().find(|m| m.id() == was.id).ok_or_else(|| invalid(format!("no clip or caption {:?} to put back", was.id)))?.put(was)?;
    }
    out.extend(whole.iter().cloned());
    Ok(out)
}

fn cues(tl: &Timeline) -> &[Cue] {
    tl.captions.as_ref().map_or(&[], |c| &c.cues)
}

pub(crate) fn end(c: &Clip) -> Result<Time> {
    c.start.plus(c.duration)
}

/// Whether a path is `group` or inside it.
fn inside(path: &Option<String>, group: &str) -> bool {
    path.as_deref().is_some_and(|p| within(p, group))
}

pub(crate) fn clips_in<'t>(state: &'t State, group: &'t str) -> impl Iterator<Item = &'t Clip> + 't {
    state.timeline.iter().flat_map(|tl| &tl.clips).filter(move |c| inside(&c.group, group))
}

pub(crate) fn cues_in<'t>(state: &'t State, group: &'t str) -> impl Iterator<Item = &'t Cue> + 't {
    state.timeline.iter().flat_map(cues).filter(move |c| inside(&c.group, group))
}

/// Whether a group holds more than layers.
pub(crate) fn any(state: &State, group: &str) -> bool {
    clips_in(state, group).next().is_some() || cues_in(state, group).next().is_some()
}

/// The groups that clips and cues name.
pub(crate) fn named(state: &State) -> impl Iterator<Item = &str> {
    let tl = state.timeline.iter();
    tl.flat_map(|tl| tl.clips.iter().map(|c| &c.group).chain(cues(tl).iter().map(|c| &c.group))).filter_map(|g| g.as_deref())
}

/// The timeline with other clips and cues, all put down at once, so that they
/// can pass each other: only where they come to lie counts. `live`: the cues to
/// hold to the bounds a new edit has.
pub(crate) fn placed(tl: &Timeline, clips: Vec<Clip>, cues: Vec<Cue>, live: impl Fn(&Cue) -> bool) -> Result<Timeline> {
    let mut out = tl.clone();
    // Those that stay are in order already, and only the others are put in.
    let mut others = Vec::new();
    let was: HashMap<&str, &Clip> = tl.clips.iter().map(|c| (c.id.as_str(), c)).collect();
    out.clips.clear();
    for c in clips {
        match was.get(c.id.as_str()).is_some_and(|w| **w == c) {
            true => out.clips.push(c),
            false => others.push(c),
        }
    }
    for c in others {
        place_clip(&mut out, c)?;
    }
    if let Some(track) = out.captions.as_mut() {
        track.cues = cues;
        crate::captions::valid(track, crate::state::valid_id, live)?;
    } else if !cues.is_empty() {
        return Err(invalid("the timeline has no caption track"));
    }
    // Moved past others, transitions are in another order.
    crate::state::sort_transitions(&mut out);
    Ok(out)
}

/// What moves along with a group that is moved with `push`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Along {
    /// Clips and cues in none of `groups`, by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cues: Vec<String>,
    /// Groups, each with everything in it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<String>,
}

/// The clips and cues an op is about: those of groups, and single ones.
pub(crate) struct Who<'a> {
    groups: Vec<&'a str>,
    clips: HashSet<&'a str>,
    cues: HashSet<&'a str>,
}

impl<'a> Who<'a> {
    pub fn group(group: &'a str) -> Who<'a> {
        Who { groups: vec![group], clips: HashSet::new(), cues: HashSet::new() }
    }

    fn with(group: &'a str, along: Option<&'a Along>) -> Who<'a> {
        let mut out = Who::group(group);
        if let Some(a) = along {
            out.groups.extend(a.groups.iter().map(String::as_str));
            out.clips.extend(a.clips.iter().map(String::as_str));
            out.cues.extend(a.cues.iter().map(String::as_str));
        }
        out
    }

    fn clip(&self, c: &Clip) -> bool {
        self.clips.contains(c.id.as_str()) || self.groups.iter().any(|g| inside(&c.group, g))
    }

    fn cue(&self, c: &Cue) -> bool {
        self.cues.contains(c.id.as_str()) || self.groups.iter().any(|g| inside(&c.group, g))
    }
}

/// The timeline with some cues, and those of `groups`, `by` later.
pub(crate) fn cues_moved(state: &State, ids: &[String], groups: &[String], by: Time, live: bool) -> Result<Option<Timeline>> {
    let who = Who { groups: groups.iter().map(String::as_str).collect(), clips: HashSet::new(), cues: ids.iter().map(String::as_str).collect() };
    let tl = state.timeline.iter().flat_map(cues);
    if !tl.clone().any(|c| who.cue(c)) {
        return Ok(None);
    }
    each(state, &who, live, |c| Ok(Some(c.clone())), |c| later(c, by).map(Some))
}

/// A cue moved in time.
pub(crate) fn later(c: &Cue, by: Time) -> Result<Cue> {
    let mut now = c.clone();
    now.to(c.start.plus(by)?)?;
    if now.start.is_negative() {
        return Err(invalid(format!("caption {:?} would start at {} s, before the timeline", c.id, now.start)));
    }
    Ok(now)
}

/// Give everything `who` names what `clip` and `cue` make of it. `None`: it is to go.
pub(crate) fn each(state: &State, who: &Who, live: bool, clip: impl Fn(&Clip) -> Result<Option<Clip>>, cue: impl Fn(&Cue) -> Result<Option<Cue>>) -> Result<Option<Timeline>> {
    let Some(tl) = state.timeline.as_ref().filter(|tl| tl.clips.iter().any(|c| who.clip(c)) || cues(tl).iter().any(|c| who.cue(c))) else { return Ok(None) };
    if live && cues(tl).iter().any(|c| who.cue(c)) && tl.captions.as_ref().is_some_and(|c| c.locked) {
        return Err(invalid("captions have to move or change with this, and the caption track is locked; unlock it with set_caption_track first"));
    }
    let clips = tl.clips.iter().map(|c| if who.clip(c) { clip(c) } else { Ok(Some(c.clone())) });
    let clips = clips.filter_map(Result::transpose).collect::<Result<_>>()?;
    let all = cues(tl).iter().map(|c| if who.cue(c) { cue(c) } else { Ok(Some(c.clone())) });
    let all = all.filter_map(Result::transpose).collect::<Result<_>>()?;
    placed(tl, clips, all, |c| live && who.cue(c)).map(Some)
}

/// What takes the timeline back to `was`. `None`: its clips and cues are the same.
pub(crate) fn undo(was: &Timeline, now: &Timeline) -> Option<Box<Footage>> {
    let ((clips, moved_clips), (whole, moved_cues)) = (back(&was.clips, &now.clips), back(cues(was), cues(now)));
    let out = Footage { clips, moved_clips, cues: whole, moved_cues };
    (out != Footage::default()).then(|| Box::new(out))
}

impl Footage {
    /// The timeline with them put back.
    pub(crate) fn put(&self, tl: &Timeline) -> Result<Timeline> {
        placed(tl, restored(&tl.clips, &self.clips, &self.moved_clips)?, restored(cues(tl), &self.cues, &self.moved_cues)?, |_| false)
    }
}

fn kind(stream: Stream) -> &'static str {
    if stream == Stream::Video { "video" } else { "audio" }
}

/// The timeline with a group `by` later. A clip that stays and is in the way is named.
pub(crate) fn moved(state: &State, group: &str, along: Option<&Along>, by: Time, live: bool) -> Result<Option<Timeline>> {
    let who = Who::with(group, along);
    let of = |path: &Option<String>| if inside(path, group) { format!("of group {group:?}") } else { format!("which moves along with group {group:?},") };
    let there = |c: &Clip| -> Result<Option<Clip>> {
        let now = Clip { start: c.start.plus(by)?, ..c.clone() };
        if now.start.is_negative() {
            return Err(invalid(format!("clip {:?} {} would start at {} s, before the timeline", c.id, of(&c.group), now.start)));
        }
        let until = end(&now)?;
        let stays = state.timeline.iter().flat_map(|tl| &tl.clips).filter(|o| !who.clip(o) && (o.stream, o.track) == (c.stream, c.track));
        for o in stays {
            if o.start < until && now.start < end(o)? {
                let kind = kind(o.stream);
                return Err(invalid(format!("clip {:?} {} would be at {} .. {until} s on {kind} track {}, where clip {:?} is at {} .. {} s; nothing was moved. Move or trim that one first{}", c.id, of(&c.group), now.start, c.track, o.id, o.start, end(o)?, if along.is_none() && by.is_positive() { ", or give push true to move what comes later along" } else { "" })));
            }
        }
        Ok(Some(now))
    };
    let cue = |c: &Cue| -> Result<Option<Cue>> {
        let mut now = c.clone();
        now.to(c.start.plus(by)?)?;
        if now.start.is_negative() {
            return Err(invalid(format!("caption {:?} {} would start at {} s, before the timeline", c.id, of(&c.group), now.start)));
        }
        Ok(Some(now))
    };
    each(state, &who, live, there, cue)
}

/// What moves along when room is made on the timeline: the later clips with all
/// they are linked with, and every group that any of it is in, whole. Of the
/// group the edit is about, `own`, only what is named goes, and groups inside
/// it that any of that is in. When captions go with a group, so does every one
/// that begins with the first of them or later.
pub(crate) struct Behind<'a> {
    /// Each clip with the one it goes along with.
    pub with: Vec<(&'a Clip, &'a Clip)>,
    lines: Vec<&'a Cue>,
    /// Layers in none of `units`.
    layers: Vec<&'a Layer>,
    /// The groups that go whole.
    units: Vec<String>,
}

fn many(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

impl<'a> Behind<'a> {
    pub fn new(state: &'a State, own: &str, later: Vec<&'a Clip>, mut lines: Vec<&'a Cue>, mut layers: Vec<&'a Layer>) -> Behind<'a> {
        let Some(tl) = &state.timeline else { return Behind { with: Vec::new(), lines, layers, units: Vec::new() } };
        let mut with = speed::along(tl, later);
        let unit = |path: Option<&str>| crate::stretch::unit(path, own);
        // Of the group itself only what was named goes.
        let of_own = |c: &Cue| !own.is_empty() && inside(&c.group, own);
        let mut units: Vec<String> = Vec::new();
        // A caption that makes room may be in one more group, which goes whole as well.
        loop {
            let known = units.len();
            let paths = with.iter().map(|(c, _)| c.group.as_deref()).chain(lines.iter().map(|c| c.group.as_deref())).chain(layers.iter().map(|l| groups::of(l)));
            units = paths.filter_map(unit).collect();
            units.sort();
            units.dedup();
            let in_unit = |path: &Option<String>| units.iter().any(|u| inside(path, u));
            for c in tl.clips.iter().filter(|c| in_unit(&c.group)) {
                if !with.iter().any(|(w, _)| w.id == c.id) {
                    with.push((c, c));
                }
            }
            let first = cues(tl).iter().filter(|c| in_unit(&c.group)).map(|c| c.start).min();
            lines.extend(cues(tl).iter().filter(|c| in_unit(&c.group) || !of_own(c) && first.is_some_and(|f| c.start >= f)));
            if units.len() == known {
                break;
            }
        }
        lines.sort_by_key(|c| (c.start, &c.id));
        lines.dedup_by_key(|c| &c.id);
        layers.retain(|l| !groups::of(l).is_some_and(|p| units.iter().any(|u| within(p, u))));
        Behind { with, lines, layers, units }
    }

    /// What goes along when a clip in `own`, or in no group, lasts longer or
    /// shorter, from `from` on: `later` on its tracks, and in its own group all
    /// that begins there, captions and layers too. When captions of its group
    /// go, the other later ones make room.
    pub fn of_clip(state: &'a State, own: Option<&'a str>, mut later: Vec<&'a Clip>, from: Time, mine: impl Fn(&str) -> bool) -> Behind<'a> {
        let (mut lines, mut layers) = (Vec::new(), Vec::new());
        if let (Some(own), Some(tl)) = (own, &state.timeline) {
            for c in clips_in(state, own).filter(|c| c.start >= from && !mine(&c.id)) {
                if !later.iter().any(|l| l.id == c.id) {
                    later.push(c);
                }
            }
            if cues_in(state, own).any(|c| c.start >= from) {
                lines.extend(cues(tl).iter().filter(|c| c.start >= from));
            }
            layers.extend(state.layers.iter().filter(|l| groups::of(l).is_some_and(|p| within(p, own)) && l.time().is_some_and(|(start, _)| start >= from)));
        }
        Behind::new(state, own.unwrap_or_default(), later, lines, layers)
    }

    fn in_unit(&self, path: Option<&str>) -> bool {
        path.is_some_and(|p| self.units.iter().any(|u| within(p, u)))
    }

    fn ids(&self) -> (Vec<String>, Vec<String>) {
        let clips = self.with.iter().map(|(c, _)| c).filter(|c| !self.in_unit(c.group.as_deref())).map(|c| c.id.clone());
        let lines = self.lines.iter().filter(|c| !self.in_unit(c.group.as_deref())).map(|c| c.id.clone());
        (clips.collect(), lines.collect())
    }

    /// The op that moves what is no clip: captions, layers and the keys of groups. `None`: there is none.
    pub fn beside(&self, state: &State, by: Time) -> Option<Op> {
        let in_groups = state.layers.iter().any(|l| self.in_unit(groups::of(l))) || state.layer_groups.iter().any(|g| !g.keyframes.is_empty() && self.in_unit(Some(&g.group)));
        if self.lines.is_empty() && self.layers.is_empty() && !in_groups || by.is_zero() {
            return None;
        }
        let layers = self.layers.iter().map(|l| l.id().to_string()).collect();
        Some(Op::ShiftBeside { by, cues: self.ids().1, layers, groups: self.units.clone() })
    }

    /// What went along: clips, captions and whole groups. `None`: nothing did.
    fn told(&self, with: &str, by: Time) -> Option<String> {
        if self.with.is_empty() && self.lines.is_empty() && self.layers.is_empty() {
            return None;
        }
        let named: Vec<String> = self.units.iter().take(3).map(|u| format!("{u:?}")).collect();
        let more = self.units.len().saturating_sub(3);
        let of = if self.units.is_empty() { String::new() } else { format!(", among them all of {}{}", named.join(", "), if more > 0 { format!(" and {more} more groups") } else { String::new() }) };
        let layers = if self.layers.is_empty() { String::new() } else { format!(" and {}", many(self.layers.len(), "layer")) };
        Some(format!("moved along with {with} by {by} s: {} and {}{layers}{of}", many(self.with.len(), "clip"), many(self.lines.len(), "caption")))
    }

    /// The same when a clip changed its length, only where groups had a part in it.
    pub fn told_of_clip(&self, clip: &str, by: Time) -> Option<String> {
        let grouped = !self.units.is_empty() || !self.lines.is_empty() || !self.layers.is_empty();
        self.told(&format!("clip {clip:?}"), by).filter(|_| grouped)
    }
}

/// `move_group` with `push`: the same edit with what moves along, and what to
/// say of it. What comes later on a track of the group's clips goes along, and
/// on that of the captions when it has any, as with `set_speed`; and a group
/// goes whole, or its pictures would leave their captions and titles.
pub(crate) fn pushed(state: &State, op: &Op) -> Result<(Op, Vec<String>)> {
    let Op::MoveGroup { group, dx, dy, by, delta_frames, .. } = op else { return Err(invalid("not a move_group")) };
    let time = groups::step(state, *by, *delta_frames)?.filter(|t| !t.is_zero()).ok_or_else(|| invalid("push is for a move in time: give by or delta_frames"))?;
    let Some(tl) = &state.timeline else { return Err(invalid("this project has no timeline")) };
    let own: Vec<&Clip> = clips_in(state, group).collect();
    let mut last: std::collections::BTreeMap<(Stream, u32), Time> = Default::default();
    for c in &own {
        let e = last.entry((c.stream, c.track)).or_insert(Time::ZERO);
        *e = (*e).max(end(c)?);
    }
    let later = tl.clips.iter().filter(|c| !inside(&c.group, group) && last.get(&(c.stream, c.track)).is_some_and(|e| c.start >= *e)).collect();
    let spoken = cues_in(state, group).map(|c| c.end).max();
    let lines: Vec<&Cue> = cues(tl).iter().filter(|c| !inside(&c.group, group) && spoken.is_some_and(|e| c.start >= e)).collect();
    let behind = Behind::new(state, group, later, lines, Vec::new());
    let Behind { with, lines, units, .. } = &behind;
    let ours = own.iter().map(|c| Ok(Clip { start: c.start.plus(time)?, ..(*c).clone() })).collect::<Result<Vec<_>>>()?;
    let goes: HashSet<&str> = own.iter().map(|c| c.id.as_str()).chain(with.iter().map(|(c, _)| c.id.as_str())).collect();
    let stay: Vec<&Clip> = tl.clips.iter().filter(|c| !goes.contains(c.id.as_str())).chain(&ours).collect();
    speed::moved(with, time, &stay)?;

    let mut said: Vec<String> = behind.told(&format!("group {group:?}"), time).into_iter().collect();
    // What stays while the picture or sound under it goes.
    let singles: Vec<&Clip> = with.iter().map(|(c, _)| *c).filter(|c| !behind.in_unit(c.group.as_deref())).collect();
    let over = |start: Time, to: Option<Time>| singles.iter().any(|c| end(c).is_ok_and(|e| start >= c.start && start < e && to.is_none_or(|t| t > c.start)));
    let left = cues(tl).iter().filter(|c| !inside(&c.group, group) && !lines.iter().any(|l| l.id == c.id) && over(c.start, Some(c.end))).count();
    let titles = state.layers.iter().filter(|l| !groups::of(l).is_some_and(|p| within(p, group) || units.iter().any(|u| within(p, u))) && l.time().is_some_and(|(s, d)| d.is_some() && over(s, None))).count();
    if left + titles > 0 {
        said.push(format!("{} and {} stay where they were, though clips under them moved along: only what is in a group goes with its clips. Move them too, or put each part in a group first", many(left, "caption"), many(titles, "layer")));
    }
    let (clips, cues) = behind.ids();
    let along = Along { clips, cues, groups: units.clone() };
    let along = (along != Along::default()).then(|| Box::new(along));
    Ok((Op::MoveGroup { group: group.clone(), dx: *dx, dy: *dy, by: *by, delta_frames: *delta_frames, push: false, along }, said))
}

/// Held of a state once an edit is done: linked clips are in one group or in
/// none, and groups with clips in them scale evenly.
pub fn settled(state: &State) -> Result<()> {
    let Some(tl) = &state.timeline else { return Ok(()) };
    if named(state).next().is_none() {
        return Ok(());
    }
    let mut of: HashMap<&str, &Clip> = HashMap::new();
    for c in &tl.clips {
        let Some(link) = &c.link else { continue };
        let first = *of.entry(link).or_insert(c);
        if first.group != c.group {
            let place = |c: &Clip| c.group.as_ref().map_or("in no group".to_string(), |g| format!("in group {g:?}"));
            return Err(invalid(format!("clip {:?} would be {} and clip {:?}, which it is linked to, {}: linked clips are in one group or in none. Name both, or separate them with link_clips first", first.id, place(first), c.id, place(c))));
        }
    }
    let uneven = |g: &&groups::LayerGroup| g.keyframes.iter().filter(|l| l.property == Animated::Scale).flat_map(|l| &l.keys).any(|k| matches!(k.value, KeyValue::Point { .. }));
    if let Some(g) = state.layer_groups.iter().filter(uneven).find(|g| clips_in(state, &g.group).any(|c| c.stream == Stream::Video)) {
        return Err(invalid(format!("group {:?} has clips in it, and a clip is scaled the same across and down: give its scale keys one number, not x and y", g.group)));
    }
    Ok(())
}

/// Tracks from here on are none of the project's: they hold what is hidden with its group.
const ASIDE: u32 = 1000;

/// Whether a track is one the project knows.
pub(crate) fn known(track: u32) -> bool {
    track < ASIDE
}

pub(crate) fn hidden(state: &State, path: &Option<String>) -> bool {
    path.is_some() && groups::around(state, path.as_deref()).any(|g| g.hidden)
}

/// Whether anything of a hidden group is still where it is seen or heard.
fn shows(state: &State) -> bool {
    state.layer_groups.iter().filter(|g| g.hidden).any(|g| clips_in(state, &g.group).any(|c| known(c.track)) || cues_in(state, &g.group).next().is_some())
}

/// The state as it is seen and heard: the clips of hidden groups on tracks of
/// their own, hidden and muted, so that whatever leaves out such a track leaves
/// them out and the film keeps its length; their cues are not there at all.
/// Only for drawing, mixing and writing files, never to be stored.
/// What moves clips with their group or has effects is beside them as well.
pub fn shown(state: State) -> State {
    // Asked again of what is shown already, it is as it was the first time.
    let began = state.timeline.as_ref().filter(|tl| tl.began.is_empty()).map(|_| whole::beginnings(&state));
    let mut state = without_hidden(state);
    let moves = |g: &&groups::LayerGroup| whole::changes_clips(g) && clips_in(&state, &g.group).next().is_some();
    let around: Vec<groups::LayerGroup> = state.layer_groups.iter().filter(moves).cloned().collect();
    if let Some(tl) = &mut state.timeline {
        tl.around = around;
        tl.began = began.unwrap_or(std::mem::take(&mut tl.began));
    }
    state
}

fn without_hidden(state: State) -> State {
    if !shows(&state) {
        return state;
    }
    let mut out = state.clone();
    let Some(tl) = &mut out.timeline else { return state };
    for c in tl.clips.iter_mut().filter(|c| known(c.track) && hidden(&state, &c.group)) {
        c.track += ASIDE;
        match c.stream {
            Stream::Video if !tl.video_tracks.iter().any(|t| t.track == c.track) => tl.video_tracks.push(VideoTrack { track: c.track, hidden: true, locked: false }),
            Stream::Audio if !tl.audio_tracks.iter().any(|t| t.track == c.track) => {
                tl.audio_tracks.push(AudioTrack { track: c.track, role: Role::Audio, muted: true, solo: false, gain_db: 0.0, duck: None, locked: false })
            }
            _ => {}
        }
    }
    tl.clips.sort_by(|a, b| (a.stream, a.track, a.start, &a.id).cmp(&(b.stream, b.track, b.start, &b.id)));
    // A transition goes on between two that are both hidden or both not.
    let on: HashMap<&str, u32> = tl.clips.iter().map(|c| (c.id.as_str(), c.track)).collect();
    tl.transitions.retain(|t| on.get(t.from.as_str()) == on.get(t.to.as_str()));
    if let Some(track) = &mut tl.captions {
        track.cues.retain(|c| !hidden(&state, &c.group));
    }
    out
}

/// The state a file for another editor is written from: without the clips of
/// hidden groups, which it could not mute.
pub fn written(state: State) -> State {
    let mut out = shown(state);
    if let Some(tl) = &mut out.timeline {
        tl.clips.retain(|c| known(c.track));
        tl.video_tracks.retain(|t| known(t.track));
        tl.audio_tracks.retain(|t| known(t.track));
        let there = |id: &str| tl.clips.iter().any(|c| c.id == id);
        tl.transitions.retain(|t| there(&t.from) && there(&t.to));
    }
    out
}

/// How many captions of a group a new caption track no longer has.
pub(crate) fn cues_gone(before: &State, after: &State) -> Vec<String> {
    let there: HashSet<&str> = after.timeline.iter().flat_map(cues).map(|c| c.id.as_str()).collect();
    let mut left: std::collections::BTreeMap<&str, usize> = Default::default();
    for c in before.timeline.iter().flat_map(cues).filter(|c| !there.contains(c.id.as_str())) {
        if let Some(group) = &c.group {
            *left.entry(group).or_default() += 1;
        }
    }
    let one = |(group, n): (&str, usize)| format!("{n} caption{} left group {group:?}: the new caption track has none with {} id{}", if n == 1 { "" } else { "s" }, if n == 1 { "its" } else { "their" }, if n == 1 { "" } else { "s" });
    crate::notes::few(left.into_iter().map(one).collect())
}

/// Everything that is hidden with a group, by its kind and id, with its group.
fn dark(state: &State) -> HashMap<(&'static str, &str), &str> {
    let mut out = HashMap::new();
    if !state.layer_groups.iter().any(|g| g.hidden) {
        return out;
    }
    let tl = state.timeline.iter();
    let clips = tl.clone().flat_map(|tl| &tl.clips).map(|c| (if c.stream == Stream::Audio { "sound" } else { "picture" }, c.id.as_str(), &c.group));
    let all = clips.chain(tl.flat_map(cues).map(|c| ("caption", c.id.as_str(), &c.group)));
    out.extend(all.filter(|(_, _, g)| hidden(state, g)).filter_map(|(kind, id, g)| Some(((kind, id), g.as_deref()?))));
    let layers = state.layers.iter().filter_map(|l| Some((l.id(), groups::of(l)?)));
    out.extend(layers.filter(|(_, g)| groups::around(state, Some(g)).any(|g| g.hidden)).map(|(id, g)| (("layer", id), g)));
    out
}

/// What to say of what an edit hid with a group: by hiding the group, or by
/// putting it in one that is hidden. A sound goes silent with the picture.
pub(crate) fn darkened(before: &State, after: &State) -> Option<String> {
    let (was, now) = (dark(before), dark(after));
    let clips: HashSet<&str> = before.timeline.iter().flat_map(|tl| tl.clips.iter().map(|c| c.id.as_str())).collect();
    // A half of a clip that was hidden already is nothing new.
    let half = |kind: &str, id: &str| matches!(kind, "sound" | "picture") && !clips.contains(id);
    let new: Vec<(&str, &str)> = now.iter().filter(|(of, _)| !was.contains_key(of) && !half(of.0, of.1)).map(|((kind, _), group)| (*kind, *group)).collect();
    let shut = |path: &str, state: &State| groups::around(state, Some(path)).find(|g| g.hidden).map(|g| g.group.clone());
    let mut groups: Vec<String> = new.iter().filter_map(|(_, path)| shut(path, after)).collect();
    groups.sort();
    groups.dedup();
    let first = groups.first()?;
    let count = |kind: &str| new.iter().filter(|(k, _)| *k == kind).count();
    let entered = new.iter().any(|(_, path)| shut(path, after).is_some_and(|g| before.layer_groups.iter().any(|b| b.group == g && b.hidden)));
    // Layers that were hidden as asked need no word.
    if new.iter().all(|(k, _)| *k == "layer") && !entered {
        return None;
    }
    let listed: Vec<String> = ["picture", "sound", "caption", "layer"].iter().filter(|k| count(k) > 0).map(|k| format!("{} {k}{}", count(k), if count(k) == 1 { "" } else { "s" })).collect();
    let more = if groups.len() > 1 { format!(" and {} more", groups.len() - 1) } else { String::new() };
    let silent = if count("sound") > 0 { "; what is hidden with its group is silent too. To hide only the picture, leave the sound out of the group or hide its video track" } else { "" };
    Some(format!("group {first:?}{more} is hidden, and with it now {}{silent}", listed.join(", ")))
}

/// Put clips, cues and layers in a group, or with `None` in none, by their ids.
pub(crate) fn put_in(state: &State, group: Option<&str>, clips: &[String], cues: &[String], live: bool) -> Result<Option<Timeline>> {
    if clips.is_empty() && cues.is_empty() {
        return Ok(None);
    }
    let tl = state.timeline.as_ref().ok_or_else(|| invalid("this project has no timeline, and so no clips or captions"))?;
    let mut out = tl.clone();
    for id in clips {
        let c = out.clips.iter_mut().find(|c| c.id == *id).ok_or_else(|| invalid(format!("no clip with id {id:?}")))?;
        c.group = group.map(str::to_string);
    }
    if let (true, true, Some(true)) = (live, !cues.is_empty(), tl.captions.as_ref().map(|c| c.locked)) {
        return Err(invalid("the caption track is locked; unlock it with set_caption_track first"));
    }
    for id in cues {
        let c = out.captions.iter_mut().flat_map(|t| &mut t.cues).find(|c| c.id == *id).ok_or_else(|| invalid(format!("there is no cue {id:?}")))?;
        c.group = group.map(str::to_string);
    }
    groups::check_path(group)?;
    Ok(Some(out))
}
