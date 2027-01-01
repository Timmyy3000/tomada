//! A film with scenes as it is drawn and heard. The clips and layers of each
//! scene that a clip shows are put among the film's own, on the film's clock
//! and on tracks of their own in the place of that clip. Each layer still
//! knows the scene it is of: it is laid out and posed there, on the scene's
//! clock, so nothing of it is drawn again when the scene moves in the film.
//!
//! The sound of a scene is a mix of its own, which its clip plays like a file.
//!
//! Only for drawing, mixing and writing files, never to be stored.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::contract::{Clip, Code, Cue, Error, Effect, Keyframes, Layer, Result, State, Stream, Time, Timeline, Transition, VideoTrack};
use crate::footage;
use crate::groups::LayerGroup;
use crate::sequence;
use crate::staging::Follow;
use crate::timeline;

/// Between the clip that shows a scene and the id of something in it. No id of
/// the project has one.
const IN: char = ':';

/// Most that the scenes of a film come to where they are shown, in bytes as they are stored, each as often as a clip
/// shows it. All of it is held at once, for a file or a preview.
pub const MOST_BYTES: usize = 64 << 20;

/// Refuse to put more in place than fits. `clips` show a scene each.
fn fits<'a>(state: &State, clips: impl Iterator<Item = &'a Clip>) -> Result<()> {
    let mut times: Vec<usize> = vec![0; state.sequences.len()];
    let at: HashMap<&str, usize> = state.sequences.iter().enumerate().map(|(i, s)| (s.id.as_str(), i)).collect();
    clips.filter_map(|c| at.get(c.sequence()?)).for_each(|i| times[*i] += 1);
    let each = || state.sequences.iter().zip(&times).map(|(s, n)| (s.bytes().saturating_mul(*n), s, *n));
    let all = each().fold(0usize, |sum, (bytes, ..)| sum.saturating_add(bytes));
    match each().max_by_key(|e| e.0).filter(|_| all > MOST_BYTES) {
        None => Ok(()),
        Some((_, s, n)) => Err(Error::new(Code::InvalidRequest, format!(
            "the scenes of this film are too much to be shown together: each as often as a clip shows it, they come to {} MB, and {} MB is the most. Sequence {:?} is most of it, with {} layers and {} clips, shown by {n} clips of the film. Show it with fewer clips, or render it to a file with sequence {:?} and use the file in its place",
            all >> 20, MOST_BYTES >> 20, s.id, s.layers.len(), s.clips.len(), s.id
        ))),
    }
}

/// A scene where it lies in the film.
#[derive(Debug, PartialEq)]
pub struct Placed {
    /// The clip that shows it.
    pub clip: String,
    pub sequence: String,
    /// What is in it, with the film's size and rates, as [`footage::shown`] gives it.
    pub state: Arc<State>,
    /// Its place among the layers of `state`, by the id of each.
    by_id: HashMap<String, usize>,
    /// How far its clock is behind the film's: in seconds and in frames.
    pub by: Time,
    pub frames: i64,
    /// The film's frames in which it shows.
    pub first: i64,
    pub end: i64,
    /// The tracks its clips have in the film: from this one to before the other.
    pub tracks: (u32, u32),
}

impl Placed {
    /// What something in it is called in the film as drawn.
    pub fn named(&self, id: &str) -> String {
        named(&self.clip, id)
    }

    /// The other way round. `None`: it is not of this scene.
    pub fn own<'a>(&self, id: &'a str) -> Option<&'a str> {
        id.strip_prefix(self.clip.as_str())?.strip_prefix(IN)
    }

    /// Whether it shows in frame `k` of the film.
    pub fn covers(&self, k: i64) -> bool {
        (self.first..self.end).contains(&k)
    }

    pub fn layer(&self, own: &str) -> Option<&Layer> {
        self.by_id.get(own).map(|i| &self.state.layers[*i])
    }
}

fn named(clip: &str, id: &str) -> String {
    format!("{clip}{IN}{id}")
}

/// What something is called in its own scene, or in the film when it is of the film.
pub fn own_name(id: &str) -> &str {
    id.split_once(IN).map_or(id, |(_, own)| own)
}

/// The scene that a clip, layer or group of the film as drawn is of.
pub fn of<'a>(tl: &'a Timeline, id: &str) -> Option<&'a Arc<Placed>> {
    if tl.placed.is_empty() {
        return None;
    }
    let (clip, _) = id.split_once(IN)?;
    tl.placed.iter().find(|p| p.clip == clip)
}

/// Where something lies among the scenes that show at frame `k`: what is of a scene has an odd number, and what is of
/// the film an even one, below or above it. `below` is the track that a layer of the film lies under.
pub fn tier<'a>(placed: impl Iterator<Item = &'a Arc<Placed>>, of: Option<&Placed>, below: Option<u32>, k: i64) -> u32 {
    let track = of.map_or(below.unwrap_or(u32::MAX), |p| p.tracks.0);
    2 * placed.filter(|p| p.covers(k) && p.tracks.0 < track).count() as u32 + u32::from(of.is_some())
}

/// The frames of the film in which a clip of it as drawn can show. `None`: it is the film's own.
pub fn window(tl: &Timeline, clip: &Clip) -> Option<(i64, i64)> {
    of(tl, &clip.id).map(|p| (p.first, p.end))
}

/// What hangs on a layer by its id, by the name it has in the film.
fn followed(effects: &mut [Effect], clip: &str) {
    effects.iter_mut().filter_map(|e| e.follow.as_mut()).for_each(|f| *f = named(clip, f));
}

/// And what holds on to a point of a 3D scene of its own.
fn held(follow: &mut Option<Follow>, clip: &str) {
    if let Some(Follow::Scene(p)) = follow {
        p.scene = named(clip, &p.scene);
    }
}

pub(crate) fn later(lanes: &mut [Keyframes], by: Time) -> Result<()> {
    lanes.iter_mut().flat_map(|l| &mut l.keys).try_for_each(|k| {
        k.at = k.at.plus(by)?;
        Ok(())
    })
}

/// A film whose captions are those of its scenes too, each where it is seen: for a file of captions.
pub fn with_cues(mut state: State) -> Result<State> {
    let drawn = seen(state.clone())?;
    let mut more = Vec::new();
    for p in drawn.timeline.iter().flat_map(|tl| &tl.placed) {
        let rate = timeline::of(&drawn)?.frame_rate;
        let (first, end) = (Time::int(p.first).over(rate)?, Time::int(p.end).over(rate)?);
        for cue in timeline::of(&p.state)?.captions.iter().flat_map(|t| &t.cues) {
            let (start, stop) = (cue.start.plus(p.by)?.max(first), cue.end.plus(p.by)?.min(end));
            if start < stop {
                more.push(Cue { id: p.named(&cue.id), start, end: stop, words: Vec::new(), group: None, ..cue.clone() });
            }
        }
    }
    if let Some(tl) = state.timeline.as_mut().filter(|_| !more.is_empty()) {
        let track = tl.captions.get_or_insert_with(Default::default);
        track.cues.extend(more);
        track.cues.sort_by_key(|c| (c.start, c.end));
    }
    Ok(state)
}

/// A state as it is seen and heard, with what its scenes show in place. The
/// film itself comes back when it has none.
pub fn seen(state: State) -> Result<State> {
    seen_in(state, None)
}

/// [`seen`] for pictures of the frames `within` alone: a scene that shows in none of them is left out. All that is there
/// lies where it does in the whole film. Not for sound.
pub fn seen_in(state: State, within: Option<(i64, i64)>) -> Result<State> {
    let clock = crate::timing::start();
    let state = footage::shown(state);
    let Some(tl) = state.timeline.as_ref().filter(|tl| !state.sequences.is_empty() && tl.placed.is_empty() && tl.lasts.is_none()) else { return Ok(state) };
    let lasts = timeline::duration(&state)?;
    let there = |c: &Clip| -> Result<bool> {
        let Some((first, end)) = within else { return Ok(true) };
        Ok(timeline::frame_at_or_after(tl, c.start)? < end && timeline::frame_at_or_after(tl, c.start.plus(c.duration)?)? > first)
    };
    let mut here = Vec::new();
    for c in tl.clips.iter().filter(|c| c.stream == Stream::Video && c.sequence().is_some()) {
        if there(c)? {
            here.push(c);
        }
    }
    fits(&state, here.into_iter())?;
    let mut scenes: Vec<(String, Arc<State>)> = Vec::new();
    for c in &tl.clips {
        let Some(id) = c.sequence() else { continue };
        if !there(c)? {
            continue;
        }
        if !scenes.iter().any(|(known, _)| known == id) {
            scenes.push((id.to_string(), Arc::new(footage::shown(sequence::inside(&state, id)?))));
        }
    }
    let scene = |id: &str| scenes.iter().find(|(known, _)| known == id).map(|(_, s)| s.clone()).expect("each was just opened");
    let hidden = |track: u32| !footage::known(track) || tl.video_tracks.iter().any(|t| t.track == track && t.hidden);
    let shows = |c: &&Clip| c.stream == Stream::Video && c.sequence().is_some() && !hidden(c.track);
    // As many tracks as the scene has that has most, for each of the film's that shows any: also of one left out here.
    let needs = |s: &sequence::Sequence| s.clips.iter().filter(|c| c.stream == Stream::Video && footage::known(c.track)).map(|c| c.track + 1).max().unwrap_or(1);
    let mut wide: Vec<(u32, u32)> = Vec::new();
    for c in tl.clips.iter().filter(shows) {
        let n = needs(sequence::find(&state, c.sequence().expect("it shows one"))?);
        match wide.iter_mut().find(|(track, _)| *track == c.track) {
            Some((_, most)) => *most = n.max(*most),
            None => wide.push((c.track, n)),
        }
    }
    // Where a track of the film begins once those below it have room for their scenes.
    let on = |track: u32| if footage::known(track) { track + wide.iter().filter(|(t, _)| *t < track).map(|(_, n)| n - 1).sum::<u32>() } else { track };

    let mut out = state.clone();
    out.sequences = Vec::new();
    let film = out.timeline.as_mut().expect("it has one");
    film.lasts = Some(lasts);
    film.clips.retain(|c| c.stream == Stream::Audio || c.sequence().is_none());
    film.clips.iter_mut().filter(|c| c.stream == Stream::Video).for_each(|c| c.track = on(c.track));
    film.video_tracks.iter_mut().for_each(|t| t.track = on(t.track));
    for s in out.layers.iter_mut().filter_map(Layer::staging_mut) {
        s.below_track = s.below_track.map(on);
    }
    for c in tl.clips.iter().filter(shows) {
        if !there(c)? {
            continue;
        }
        let id = c.sequence().expect("it shows one");
        let own = scene(id);
        let by = c.start.minus(c.source_in)?;
        let top = on(c.track);
        let most = wide.iter().find(|(t, _)| *t == c.track).map_or(1, |(_, n)| *n);
        let place = Placed {
            clip: c.id.clone(),
            sequence: id.to_string(),
            by_id: own.layers.iter().enumerate().map(|(i, l)| (l.id().to_string(), i)).collect(),
            by,
            frames: by.times(tl.frame_rate)?.floor(),
            first: timeline::frame_at_or_after(tl, c.start)?,
            end: timeline::frame_at_or_after(tl, c.start.plus(c.duration)?)?,
            tracks: (top, top + most),
            state: own.clone(),
        };
        let at = |id: &str| named(&c.id, id);
        let inner = timeline::of(&own)?;
        let until = c.start.plus(c.duration)?;
        let cut: HashSet<&str> = inner.transitions.iter().flat_map(|t| [t.from.as_str(), t.to.as_str()]).collect();
        let mut held = HashSet::new();
        for clip in inner.clips.iter().filter(|c| c.stream == Stream::Video && footage::known(c.track)) {
            let (own, mut clip) = (clip.id.as_str(), clip.clone());
            (clip.id, clip.start, clip.track) = (at(&clip.id), clip.start.plus(by)?, clip.track + top);
            clip.group = clip.group.as_deref().map(at);
            clip.link = None;
            followed(&mut clip.effects, &c.id);
            // One of a cut that a transition reaches over is needed past its own end.
            if cut.contains(own) || (clip.start < until && clip.start.plus(clip.duration)? > c.start) {
                film.clips.push(clip);
                held.insert(own);
            }
        }
        for t in &inner.transitions {
            if held.contains(t.from.as_str()) && held.contains(t.to.as_str()) {
                film.transitions.push(Transition { id: at(&t.id), from: at(&t.from), to: at(&t.to), ..t.clone() });
            }
        }
        film.video_tracks.extend(inner.video_tracks.iter().filter(|t| footage::known(t.track)).map(|t| VideoTrack { track: t.track + top, ..t.clone() }));
        let group = |g: &LayerGroup| -> Result<LayerGroup> {
            let mut g = LayerGroup { group: at(&g.group), ..g.clone() };
            later(&mut g.keyframes, by)?;
            followed(&mut g.effects, &c.id);
            self::held(&mut g.follow, &c.id);
            Ok(g)
        };
        for g in &own.layer_groups {
            out.layer_groups.push(group(g)?);
        }
        for g in &inner.around {
            film.around.push(group(g)?);
        }
        for (g, began) in &inner.began {
            film.began.push((at(g), began.plus(by)?));
        }
        for layer in &own.layers {
            let mut layer = layer.clone();
            let name = at(layer.id());
            match &mut layer {
                Layer::Title(t) => t.id = name,
                Layer::Text(t) => t.id = name,
                Layer::Vector(v) => v.id = name,
                Layer::Scene(s) => s.id = name,
            }
            if let Some(s) = layer.staging_mut() {
                s.start = s.start.plus(by)?;
                s.group = s.group.as_deref().map(at);
                // Over all of its own scene, and below what the film has over that.
                s.below_track = Some(s.below_track.map_or(top + most, |t| (t + top).min(top + most)));
                followed(&mut s.effects, &c.id);
                self::held(&mut s.follow, &c.id);
            }
            out.layers.push(layer);
        }
        film.placed.push(Arc::new(place));
    }
    film.placed.sort_by_key(|p| (p.first, p.tracks.0));
    film.scenes = scenes;
    film.clips.sort_by(|a, b| (a.stream, a.track, a.start, &a.id).cmp(&(b.stream, b.track, b.start, &b.id)));
    crate::state::sort_transitions(film);
    crate::timing::add("project: put its scenes in place", clock);
    Ok(out)
}
