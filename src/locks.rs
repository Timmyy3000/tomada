//! Hide and lock. A hidden video track or layer is left out of every picture
//! and kept in the project; a locked track or layer refuses edits.
//!
//! What a lock holds is judged by comparing the state before and after a new
//! edit, so it holds whichever operation would change it. See [`Held`]. Undo, redo and
//! replay are not new edits: they go back to states that were there before. In a
//! scene by itself they are, as its lock lies in the film: see [`scene_is_free`].

use std::collections::{HashMap, HashSet};

use crate::contract::{Clip, Code, Cue, Duck, Error, Layer, Op, Result, Role, State, Stream, Timeline, Transition, VideoTrack};
use crate::{footage, groups};

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

/// What is set on a video track, or what one with nothing set has.
pub fn video_track(tl: &Timeline, track: u32) -> VideoTrack {
    tl.video_tracks.iter().find(|t| t.track == track).cloned().unwrap_or(VideoTrack {
        track,
        hidden: false,
        locked: false,
    })
}

/// Store what is set on a video track. One with nothing set has no entry.
pub(crate) fn put_video_track(tl: &mut Timeline, after: VideoTrack) {
    tl.video_tracks.retain(|t| t.track != after.track);
    if after.hidden || after.locked {
        tl.video_tracks.push(after);
        tl.video_tracks.sort_by_key(|t| t.track);
    }
}

/// Apply `set_track` for a video track.
pub(crate) fn set_video_track(tl: &mut Timeline, track: u32, hidden: Option<bool>, locked: Option<bool>) -> Result<(Op, Op)> {
    if hidden.is_none() && locked.is_none() {
        return Err(invalid(
            "set_track on a video track needs hidden or locked; role, muted, gain_db and solo are for audio tracks",
        ));
    }
    let before = video_track(tl, track);
    let after = VideoTrack {
        track,
        hidden: hidden.unwrap_or(before.hidden),
        locked: locked.unwrap_or(before.locked),
    };
    if after == before {
        return Err(invalid("set_track changes nothing"));
    }
    let whole = |t: &VideoTrack| Op::SetTrack {
        stream: Some(Stream::Video),
        track,
        role: None,
        muted: None,
        gain_db: None,
        solo: None,
        hidden: Some(t.hidden),
        locked: Some(t.locked),
    };
    let ops = (whole(&after), whole(&before));
    put_video_track(tl, after);
    Ok(ops)
}

/// The locked tracks, video first.
fn locked_tracks(tl: &Timeline) -> impl Iterator<Item = (Stream, u32)> + '_ {
    let video = tl.video_tracks.iter().filter(|t| t.locked).map(|t| (Stream::Video, t.track));
    video.chain(tl.audio_tracks.iter().filter(|t| t.locked).map(|t| (Stream::Audio, t.track)))
}

/// Everything set on an audio track but its lock and its mute, which is how it is left out.
type Settings = (Role, bool, f64, Option<Duck>);

fn settings(tl: &Timeline, stream: Stream, track: u32) -> Option<Settings> {
    let set = tl.audio_tracks.iter().find(|t| t.track == track).filter(|_| stream == Stream::Audio);
    set.map(|t| (t.role, t.solo, t.gain_db, t.duck.clone()))
}

/// A locked track as it has to stay.
struct HeldTrack {
    stream: Stream,
    track: u32,
    clips: Vec<Clip>,
    ids: HashSet<String>,
    transitions: Vec<Transition>,
    settings: Option<Settings>,
}

impl HeldTrack {
    fn new(tl: &Timeline, (stream, track): (Stream, u32)) -> HeldTrack {
        let clips: Vec<Clip> = tl.clips.iter().filter(|c| (c.stream, c.track) == (stream, track)).cloned().collect();
        let ids: HashSet<String> = clips.iter().map(|c| c.id.clone()).collect();
        let transitions = tl
            .transitions
            .iter()
            .filter(|t| ids.contains(&t.from) || ids.contains(&t.to))
            .cloned()
            .collect();
        HeldTrack {
            stream,
            track,
            clips,
            ids,
            transitions,
            settings: settings(tl, stream, track),
        }
    }

    fn stays(&self, tl: &Timeline) -> bool {
        let clips = tl.clips.iter().filter(|c| (c.stream, c.track) == (self.stream, self.track));
        let transitions = tl.transitions.iter().filter(|t| self.ids.contains(&t.from) || self.ids.contains(&t.to));
        let set = |s: Option<Settings>| s.unwrap_or_default();
        clips.eq(&self.clips) && transitions.eq(&self.transitions) && set(settings(tl, self.stream, self.track)) == set(self.settings.clone())
    }

    fn refusal(&self) -> Error {
        let (kind, track) = (if self.stream == Stream::Video { "video" } else { "audio" }, self.track);
        invalid(format!(
            "{kind} track {track} is locked; unlock it first with set_track, stream {kind}, track {track}, locked false"
        ))
    }
}

/// Refuse an edit in a scene that the film shows only with locked clips. A lock on the picture of a scene is one on
/// what is in it; the clips of its sound count where no other shows it. One that lies nowhere is free, and so is one
/// that a free clip shows too.
pub(crate) fn scene_is_free(film: &State, id: &str) -> Result<()> {
    let Some(tl) = &film.timeline else { return Ok(()) };
    let of = |stream: Stream| tl.clips.iter().filter(move |c| c.stream == stream && c.sequence() == Some(id));
    let stream = if of(Stream::Video).next().is_some() { Stream::Video } else { Stream::Audio };
    let mut found = None;
    for c in of(stream) {
        let lock = if locked_tracks(tl).any(|t| t == (c.stream, c.track)) {
            let (kind, track) = (if stream == Stream::Video { "video" } else { "audio" }, c.track);
            format!("{kind} track {track} is locked; unlock it first with set_track, stream {kind}, track {track}, locked false")
        } else if let Some(g) = groups::around(film, c.group.as_deref()).find(|g| g.locked) {
            format!("group {:?} is locked; unlock it first with set_group, locked false", g.group)
        } else {
            return Ok(());
        };
        found.get_or_insert((c, lock));
    }
    found.map_or(Ok(()), |(c, lock)| Err(invalid(format!("sequence {id:?} is locked with clip {:?}, which shows it in the film: {lock}, in the film, so without sequence", c.id))))
}

/// What an op can change, as far as locks go.
enum Reach<'a> {
    /// One layer, by its id.
    Layer(&'a str),
    /// The timeline, or a layer that was not there before.
    Timeline,
    /// The settings of one track.
    Track(Stream, u32),
    /// The place of a track among the others.
    Order(Stream, u32),
    /// The whole project's size or rates.
    Project,
    /// What a group has set, and not what is in it.
    Group,
    /// Not known, or many layers: everything held is looked at.
    Anything,
}

fn reach(op: &Op) -> Reach<'_> {
    match op {
        Op::UpdateTitle { id, .. } | Op::RemoveLayer { id } | Op::UpdateText { id, .. } | Op::EditText { id, .. } | Op::UpdateVector { id, .. } => {
            Reach::Layer(id)
        }
        Op::SetLayer { layer, .. }
        | Op::SetRange { layer, .. }
        | Op::RemoveRange { layer, .. }
        | Op::UpdatePath { layer, .. }
        | Op::SetScene { layer, .. }
        | Op::SetFigure { layer, .. }
        | Op::SetMotion { layer, .. } => Reach::Layer(layer),
        Op::SetKeyframe { layer, .. }
        | Op::MoveKeyframe { layer, .. }
        | Op::RemoveKeyframe { layer, .. }
        | Op::ClearKeyframes { layer, .. }
        | Op::SetKeyframes { layer, .. } => layer.as_deref().map_or(Reach::Timeline, Reach::Layer),
        Op::AddTitle { .. } | Op::AddText { .. } | Op::AddVector { .. } => Reach::Timeline,
        Op::AddClip { .. } | Op::MoveClip { .. } | Op::TrimClip { .. } | Op::SplitClip { .. } | Op::JoinClips { .. } | Op::RemoveClip { .. } | Op::LinkClips { .. } | Op::ShiftClips { .. } | Op::ReplaceClips { .. } | Op::ShiftFrom { .. } | Op::ReplaceMedia { .. } | Op::SetPlot { .. } | Op::LoadKeys { .. } | Op::TakeOut { .. } | Op::SetSpeed { .. } | Op::SetSound { .. } => Reach::Timeline,
        Op::SetGain { .. } | Op::RemoveGain { .. } | Op::SetClipGain { .. } | Op::SetFade { .. } | Op::SetTransform { .. } | Op::SetMask { .. } => {
            Reach::Timeline
        }
        Op::AddEffect { group: Some(_), .. } | Op::UpdateEffect { group: Some(_), .. } | Op::RemoveEffect { group: Some(_), .. } => Reach::Group,
        Op::AddEffect { layer, .. } | Op::UpdateEffect { layer, .. } | Op::RemoveEffect { layer, .. } => layer.as_deref().map_or(Reach::Timeline, Reach::Layer),
        Op::AddTransition { .. } | Op::UpdateTransition { .. } | Op::RemoveTransition { .. } => Reach::Timeline,
        Op::AddCue { .. } | Op::UpdateCue { .. } | Op::RemoveCue { .. } | Op::SetDuck { .. } | Op::RemoveDuck { .. } => Reach::Timeline,
        Op::SetCaptions { .. } | Op::SetCaptionStyle { .. } | Op::SetCaptionTrack { .. } => Reach::Timeline,
        Op::SetBackground { .. } | Op::SetProjectName { .. } | Op::SetMasterGain { .. } | Op::SetTargetDuration { .. } => Reach::Timeline,
        Op::SetTrack { stream, track, .. } => Reach::Track(stream.unwrap_or(Stream::Audio), *track),
        Op::SetGroup { .. } | Op::SetShutter { group: Some(_), .. } => Reach::Group,
        Op::SetShutter { layer, .. } => layer.as_deref().map_or(Reach::Timeline, Reach::Layer),
        Op::MoveTrack { stream, from, .. } => Reach::Order(*stream, *from),
        Op::SetCanvas { .. } | Op::SetTimelineRates { .. } => Reach::Project,
        _ => Reach::Anything,
    }
}

/// What is locked, as it was when it was locked, for the edits of one batch.
/// Copied once, and again only where an op changes a lock or moves everything:
/// a batch of hundreds of ops meets hundreds of locked layers.
#[derive(Default)]
pub struct Held {
    kept: Option<Kept>,
}

struct Kept {
    tracks: Vec<HeldTrack>,
    layers: HashMap<String, Layer>,
    /// Those of locked groups, with the transitions of the clips.
    clips: HashMap<String, Clip>,
    cues: HashMap<String, Cue>,
    transitions: Vec<Transition>,
    /// The locked groups.
    groups: Vec<String>,
}

/// Refuse when `now` is not the locked layer `was`, its hide and lock aside.
fn layer_stays(was: &Layer, now: Option<&Layer>) -> Result<()> {
    if now == Some(was) {
        return Ok(());
    }
    let mut now = now.cloned();
    if let (Some(now), Some(was)) = (now.as_mut().and_then(|l| l.staging_mut()), was.staging()) {
        (now.hidden, now.locked) = (was.hidden, was.locked);
    }
    if now.as_ref() == Some(was) {
        return Ok(());
    }
    // Locked with a group, it is the group that has to be unlocked.
    if let (false, Some(group)) = (was.staging().is_some_and(|s| s.locked), groups::of(was)) {
        return Err(invalid(format!(
            "layer {:?} is locked with its group {group:?}; unlock that first with set_group, or the group around it that is locked, in an op of its own",
            was.id()
        )));
    }
    Err(invalid(format!(
        "layer {:?} is locked; unlock it first with set_layer, locked false, in an op of its own",
        was.id()
    )))
}

impl Held {
    /// Look at what is locked before an edit, unless that is known.
    pub(crate) fn see(&mut self, state: &State) {
        self.kept.get_or_insert_with(|| {
            let locked: Vec<&str> = state.layer_groups.iter().filter(|g| g.locked).map(|g| g.group.as_str()).collect();
            let clips: HashMap<String, Clip> = locked.iter().flat_map(|g| footage::clips_in(state, g)).map(|c| (c.id.clone(), c.clone())).collect();
            Kept {
            transitions: transitions_of(state, &clips),
            cues: locked.iter().flat_map(|g| footage::cues_in(state, g)).map(|c| (c.id.clone(), c.clone())).collect(),
            clips,
            tracks: state.timeline.iter().flat_map(|tl| locked_tracks(tl).map(|t| HeldTrack::new(tl, t))).collect(),
            groups: state.layer_groups.iter().filter(|g| g.locked).map(|g| g.group.clone()).collect(),
            layers: state
                .layers
                .iter()
                .filter(|l| groups::locked(state, l))
                .map(|l| (l.id().to_string(), l.clone()))
                .collect(),
            }
        });
    }

    /// Refuse `op`, which led to `after`, when it changed something that was
    /// locked before it. Then hold what is locked now.
    pub(crate) fn check(&mut self, op: &Op, after: &State) -> Result<()> {
        let Some(kept) = &mut self.kept else { return Ok(()) };
        // Nothing enters a locked group, and one that is locked, holds one or is in one is not edited.
        let shut = kept.groups.iter().find(|g| {
            groups::enters(op).is_some_and(|to| groups::within(to, g)) || groups::edits(op).is_some_and(|e| groups::within(e, g) || groups::within(g, e))
        });
        if let Some(group) = shut {
            return Err(invalid(format!(
                "group {group:?} is locked; unlock it first with set_group, locked false, in an op of its own"
            )));
        }
        match reach(op) {
            Reach::Layer(id) => {
                let relocks = matches!(op, Op::SetLayer { .. });
                if relocks || kept.layers.contains_key(id) {
                    let now = after.layers.iter().find(|l| l.id() == id);
                    if let Some(was) = kept.layers.get(id) {
                        layer_stays(was, now)?;
                    }
                    match now.filter(|l| groups::locked(after, l)) {
                        Some(now) => kept.layers.insert(id.to_string(), now.clone()),
                        None => kept.layers.remove(id),
                    };
                }
            }
            Reach::Timeline => kept.tracks_stay(after)?,
            // The layers are as they were; which of them are held may have changed.
            Reach::Group => {
                if matches!(op, Op::SetGroup { locked: Some(_), .. }) {
                    self.kept = None;
                }
            }
            Reach::Track(stream, track) => {
                kept.tracks_stay(after)?;
                kept.tracks.retain(|t| (t.stream, t.track) != (stream, track));
                if let Some(tl) = after.timeline.as_ref().filter(|tl| locked_tracks(tl).any(|t| t == (stream, track))) {
                    kept.tracks.push(HeldTrack::new(tl, (stream, track)));
                }
            }
            // A locked track is not taken from its place. One that others pass only gets another number.
            Reach::Order(stream, from) => {
                if let Some(held) = kept.tracks.iter().find(|t| (t.stream, t.track) == (stream, from)) {
                    return Err(held.refusal());
                }
                self.kept = None;
            }
            // Everything goes along, locked or not.
            Reach::Project => self.kept = None,
            Reach::Anything => {
                kept.tracks_stay(after)?;
                kept.layers_stay(after)?;
                // By whatever way a layer came into a locked group.
                let came = |l: &&Layer| kept.groups.iter().any(|g| groups::of(l).is_some_and(|path| groups::within(path, g))) && !kept.layers.contains_key(l.id());
                if let Some(path) = after.layers.iter().find(came).and_then(groups::of) {
                    return Err(invalid(format!("group {path:?} is locked, or in one that is; unlock it first with set_group, locked false, in an op of its own")));
                }
                self.kept = None;
            }
        }
        Ok(())
    }

    /// Look at everything held once more, after the last op of a batch: no op
    /// gets round a lock by reaching more than [`reach`] says.
    pub(crate) fn finish(&self, after: &State) -> Result<()> {
        self.kept.iter().try_for_each(|kept| {
            kept.tracks_stay(after)?;
            kept.layers_stay(after)
        })
    }
}

/// The transitions into or out of any of `clips`.
fn transitions_of(state: &State, clips: &HashMap<String, Clip>) -> Vec<Transition> {
    if clips.is_empty() {
        return Vec::new();
    }
    let all = state.timeline.iter().flat_map(|tl| &tl.transitions);
    all.filter(|t| clips.contains_key(&t.from) || clips.contains_key(&t.to)).cloned().collect()
}

impl Kept {
    /// The clips and captions of locked groups are the same ones, each as it was.
    fn footage_stays(&self, after: &State) -> Result<()> {
        if self.groups.is_empty() {
            return Ok(());
        }
        let refusal = |what: &str, group: &Option<String>| {
            let group = group.as_deref().unwrap_or_default();
            Err(invalid(format!("{what} is locked with its group {group:?}; unlock that first with set_group, or the group around it that is locked, in an op of its own")))
        };
        let clips = after.timeline.iter().flat_map(|tl| &tl.clips);
        let now: HashMap<&str, &Clip> = clips.map(|c| (c.id.as_str(), c)).collect();
        if let Some(c) = self.clips.values().find(|c| now.get(c.id.as_str()) != Some(c)) {
            return refusal(&format!("clip {:?}", c.id), &c.group);
        }
        let cues = after.timeline.iter().filter_map(|tl| tl.captions.as_ref()).flat_map(|c| &c.cues);
        let there: HashMap<&str, &Cue> = cues.map(|c| (c.id.as_str(), c)).collect();
        if let Some(c) = self.cues.values().find(|c| there.get(c.id.as_str()) != Some(c)) {
            return refusal(&format!("caption {:?}", c.id), &c.group);
        }
        // Nor did anything come in.
        for group in &self.groups {
            if let Some(c) = footage::clips_in(after, group).find(|c| !self.clips.contains_key(&c.id)) {
                return refusal(&format!("clip {:?} would come into what", c.id), &c.group);
            }
            if let Some(c) = footage::cues_in(after, group).find(|c| !self.cues.contains_key(&c.id)) {
                return refusal(&format!("caption {:?} would come into what", c.id), &c.group);
            }
        }
        let now = transitions_of(after, &self.clips);
        let other = self.transitions.iter().find(|t| !now.contains(t)).or(now.iter().find(|t| !self.transitions.contains(t)));
        if let Some(t) = other {
            // Of its two clips the one that is locked.
            let clip = self.clips.get(&t.from).or(self.clips.get(&t.to));
            return refusal(&format!("transition {:?} is on clip {:?}, which", t.id, clip.map_or("", |c| c.id.as_str())), &clip.and_then(|c| c.group.clone()));
        }
        Ok(())
    }

    /// Everything on locked tracks and in locked groups that is on the timeline.
    fn tracks_stay(&self, after: &State) -> Result<()> {
        self.footage_stays(after)?;
        let Some(tl) = &after.timeline else { return Ok(()) };
        self.tracks.iter().find(|t| !t.stays(tl)).map_or(Ok(()), |t| Err(t.refusal()))
    }

    fn layers_stay(&self, after: &State) -> Result<()> {
        if self.layers.is_empty() {
            return Ok(());
        }
        let now: HashMap<&str, &Layer> = after.layers.iter().map(|l| (l.id(), l)).collect();
        self.layers.iter().try_for_each(|(id, was)| layer_stays(was, now.get(id.as_str()).copied()))
    }
}
