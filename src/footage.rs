//! Clips and captions in groups. They name the group they are in as layers
//! do, so a part of a film is moved, trimmed, hidden, locked and removed with
//! everything in it. What a group op changed of them is kept to undo it: a
//! few fields of one that was only moved, all of one that was cut or removed.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::contract::{AudioTrack, Clip, Code, Cue, Error, Result, Role, State, Stream, Time, Timeline, VideoTrack};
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
    for g in state.layer_groups.iter().filter(|g| g.anchor.is_some() || !g.keyframes.is_empty()) {
        if any(state, &g.group) {
            return Err(invalid(format!("group {:?} has clips or captions in it, and keyframes and an anchor are for groups of layers only: they would leave the footage where it is. Give the keys to the clips, or to a group inside it that has only layers", g.group)));
        }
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
pub fn shown(state: State) -> State {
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

/// What to say of groups that an edit hid, whose sound goes with the picture.
pub(crate) fn silenced(before: &State, after: &State) -> Option<String> {
    let heard = |c: &&Clip| c.stream == Stream::Audio;
    let new = |g: &&groups::LayerGroup| g.hidden && !before.layer_groups.iter().any(|b| b.group == g.group && b.hidden) && clips_in(after, &g.group).any(|c| heard(&c));
    let groups: Vec<&groups::LayerGroup> = after.layer_groups.iter().filter(new).collect();
    let first = groups.first()?;
    let count: usize = groups.iter().map(|g| clips_in(after, &g.group).filter(heard).count()).sum();
    let more = if groups.len() > 1 { format!(" and {} more", groups.len() - 1) } else { String::new() };
    Some(format!("group {:?}{more} is hidden and its sound is silent with it: {count} sound clip{}. To hide only the picture, leave the sound out of the group or hide its video track", first.group, if count == 1 { "" } else { "s" }))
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
