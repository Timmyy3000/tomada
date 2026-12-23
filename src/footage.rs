//! Clips and captions in groups. They name the group they are in as layers
//! do, so a part of a film is moved, trimmed, hidden, locked and removed with
//! everything in it. What a group op changed of them is kept to undo it: a
//! few fields of one that was only moved, all of one that was cut or removed.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::contract::{Clip, Code, Cue, Error, Result, State, Stream, Time, Timeline};
use crate::groups::{self, within};
use crate::state::place_clip;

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

/// Give everything of a group what `clip` and `cue` make of it. `None`: it is to go.
pub(crate) fn each(state: &State, group: &str, live: bool, clip: impl Fn(&Clip) -> Result<Option<Clip>>, cue: impl Fn(&Cue) -> Result<Option<Cue>>) -> Result<Option<Timeline>> {
    let Some(tl) = state.timeline.as_ref().filter(|_| any(state, group)) else { return Ok(None) };
    if live && cues_in(state, group).next().is_some() && tl.captions.as_ref().is_some_and(|c| c.locked) {
        return Err(invalid(format!("group {group:?} has captions in it, and the caption track is locked; unlock it with set_caption_track first")));
    }
    let clips = tl.clips.iter().map(|c| if inside(&c.group, group) { clip(c) } else { Ok(Some(c.clone())) });
    let clips = clips.filter_map(Result::transpose).collect::<Result<_>>()?;
    let all = cues(tl).iter().map(|c| if inside(&c.group, group) { cue(c) } else { Ok(Some(c.clone())) });
    let all = all.filter_map(Result::transpose).collect::<Result<_>>()?;
    placed(tl, clips, all, |c| live && inside(&c.group, group)).map(Some)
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
pub(crate) fn moved(state: &State, group: &str, by: Time, live: bool) -> Result<Option<Timeline>> {
    let there = |c: &Clip| -> Result<Option<Clip>> {
        let now = Clip { start: c.start.plus(by)?, ..c.clone() };
        if now.start.is_negative() {
            return Err(invalid(format!("clip {:?} of group {group:?} would start at {} s, before the timeline", c.id, now.start)));
        }
        let until = end(&now)?;
        let stays = state.timeline.iter().flat_map(|tl| &tl.clips).filter(|o| !inside(&o.group, group) && (o.stream, o.track) == (c.stream, c.track));
        for o in stays {
            if o.start < until && now.start < end(o)? {
                let kind = kind(o.stream);
                return Err(invalid(format!("clip {:?} of group {group:?} would be at {} .. {until} s on {kind} track {}, where clip {:?} is at {} .. {} s; nothing was moved. Move or trim that one first, or go another way", c.id, now.start, c.track, o.id, o.start, end(o)?)));
            }
        }
        Ok(Some(now))
    };
    let cue = |c: &Cue| -> Result<Option<Cue>> {
        let mut now = c.clone();
        now.to(c.start.plus(by)?)?;
        if now.start.is_negative() {
            return Err(invalid(format!("caption {:?} of group {group:?} would start at {} s, before the timeline", c.id, now.start)));
        }
        Ok(Some(now))
    };
    each(state, group, live, there, cue)
}

/// Held of a state once an edit is done: linked clips are in one group or in
/// none, and what has clips or captions in it has no keys of its own.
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
    if let Some(g) = state.layer_groups.iter().find(|g| (g.hidden || g.locked) && any(state, &g.group)) {
        return Err(invalid(format!("group {:?} has clips or captions in it, and only a group of layers can be hidden or locked yet", g.group)));
    }
    for g in state.layer_groups.iter().filter(|g| g.anchor.is_some() || !g.keyframes.is_empty()) {
        if any(state, &g.group) {
            return Err(invalid(format!("group {:?} has clips or captions in it, and keyframes and an anchor are for groups of layers only: they would leave the footage where it is. Give the keys to the clips, or to a group inside it that has only layers", g.group)));
        }
    }
    Ok(())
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
