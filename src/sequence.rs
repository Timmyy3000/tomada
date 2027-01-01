//! Scenes of a film: timelines of their own inside it, each with a name, its
//! layers, clips, tracks, captions, groups and moments. People read "scene";
//! here and in the tools one is a `sequence`, as a 3D scene is a layer.
//!
//! A sequence knows nothing of the film but its size and rates, which are the
//! film's alone. The film shows it with a clip whose media is
//! `sequence:<id>`, and its sound with another. All of it is one history: an
//! edit in a sequence is stored as [`Op::Within`].

mod regroup;

use std::collections::BTreeSet;
use std::ops::Deref;
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::contract::{AudioInfo, AudioTrack, Captions, Clip, Code, Error, Layer, LayerGroup, MediaInfo, Moment, Op, Result, State, Stream, Time, Timeline, Transition, VideoInfo, VideoTrack};
use crate::groups;
use crate::state::{sha256_hex, valid_id, AssetCheck};

/// What a clip that shows a sequence has as its media, before the id.
pub const MEDIA: &str = "sequence:";
/// Most sequences of a film.
pub const MOST: usize = 200;

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

/// One scene of a film. Whatever belongs to the film, its size and rates, its
/// media, files and effects, has no field here, and a file that gives a scene
/// its own is refused.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Sequence {
    pub id: String,
    /// What people call it.
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<Layer>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<Clip>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_tracks: Vec<AudioTrack>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub video_tracks: Vec<VideoTrack>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transitions: Vec<Transition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captions: Option<Captions>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layer_groups: Vec<LayerGroup>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moments: Vec<Moment>,
}

/// A sequence as the states of a film share it: an edit of one copies and
/// hashes that one, and no other.
#[derive(Clone)]
pub struct Shared(Arc<(Sequence, OnceLock<(String, usize)>)>);

impl Shared {
    pub fn new(sequence: Sequence) -> Shared {
        Shared(Arc::new((sequence, OnceLock::new())))
    }

    /// SHA-256 of its canonical JSON.
    pub fn hash(&self) -> &str {
        &self.written().0
    }

    /// How many bytes that is: how much there is in it.
    pub fn bytes(&self) -> usize {
        self.written().1
    }

    fn written(&self) -> &(String, usize) {
        self.0.1.get_or_init(|| {
            let json = serde_json::to_vec(&self.0.0).expect("a sequence serialises");
            (sha256_hex(&json), json.len())
        })
    }

    /// The very same one, and not only one like it.
    pub fn same(&self, other: &Shared) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    fn into_inner(self) -> Sequence {
        Arc::try_unwrap(self.0).map_or_else(|shared| shared.0.clone(), |own| own.0)
    }
}

impl Deref for Shared {
    type Target = Sequence;
    fn deref(&self) -> &Sequence {
        &self.0.0
    }
}

impl PartialEq for Shared {
    fn eq(&self, other: &Shared) -> bool {
        self.same(other) || self.0.0 == other.0.0
    }
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.0.fmt(f)
    }
}

impl Serialize for Shared {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        self.0.0.serialize(s)
    }
}

impl<'de> Deserialize<'de> for Shared {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Shared, D::Error> {
        Sequence::deserialize(d).map(Shared::new)
    }
}

impl Clip {
    /// The sequence it shows or plays, when it is no file.
    pub fn sequence(&self) -> Option<&str> {
        self.media.strip_prefix(MEDIA)
    }
}

/// What the rules for files are told of a sequence: a picture that can be seen
/// through, and sound, for as long as anybody wants.
pub fn as_media(media: &str) -> Option<MediaInfo> {
    media.strip_prefix(MEDIA)?;
    let end = Time::int(1_000_000);
    let video = VideoInfo { width: 16, height: 16, frames: u64::MAX >> 1, frame_rate: Time::int(1), codec: "sequence".into(), start: Time::ZERO, end, still: None, clear: Some(true) };
    let audio = AudioInfo { sample_rate: 48000, channels: 2, samples: u64::MAX >> 1, codec: "sequence".into(), start: Time::ZERO, end };
    Some(MediaInfo { hash: media.into(), name: media.into(), path: String::new(), bytes: 0, video: Some(video), audio: Some(audio), warnings: Vec::new() })
}

/// Refuse a clip that shows or plays a scene where a file is needed.
pub(crate) fn is_file(clip: &Clip) -> Result<()> {
    clip.sequence().map_or(Ok(()), |id| Err(Error::new(Code::InvalidRequest, format!("clip {:?} is a scene of the film, not a file: call this with sequence {id:?}, for the clips in it", clip.id))))
}

pub fn find<'a>(film: &'a State, id: &str) -> Result<&'a Shared> {
    film.sequences.iter().find(|s| s.id == id).ok_or_else(|| {
        let there: Vec<&str> = film.sequences.iter().take(20).map(|s| s.id.as_str()).collect();
        let has = if there.is_empty() { "this film has none; make one with set_sequence".to_string() } else { format!("there are {}", there.join(", ")) };
        Error::new(Code::NotFound, format!("no sequence with id {id:?}: {has}"))
    })
}

/// A sequence as a state of its own, with the size and rates of its film: what
/// edits, drawing and mixing work on.
pub fn opened(film: &State, sequence: Sequence) -> Result<State> {
    let tl = crate::timeline::of(film)?;
    let Sequence { id: _, name: _, layers, clips, audio_tracks, video_tracks, transitions, captions, layer_groups, moments } = sequence;
    let timeline = Timeline { frame_rate: tl.frame_rate, audio_rate: tl.audio_rate, clips, audio_tracks, video_tracks, master_gain_db: 0.0, target_duration: None, transitions, captions, around: Vec::new(), began: Vec::new(), placed: Vec::new(), scenes: Vec::new(), lasts: None };
    Ok(State { name: None, canvas: film.canvas, background: None, layers, timeline: Some(timeline), layer_groups, moments, sequences: Vec::new() })
}

pub fn inside(film: &State, id: &str) -> Result<State> {
    opened(film, Sequence::clone(find(film, id)?))
}

/// The film and each of its scenes by itself, with the id of the scene.
pub fn each(film: &State) -> Result<Vec<(Option<String>, State)>> {
    let mut out = vec![(None, film.clone())];
    for s in &film.sequences {
        out.push((Some(s.id.clone()), opened(film, Sequence::clone(s))?));
    }
    Ok(out)
}

/// The media files that a state plays itself, by hash, each once.
pub fn files(state: &State) -> BTreeSet<String> {
    let films = state.layers.iter().filter_map(|l| if let Layer::Scene(s) = l { Some(s) } else { None }).flat_map(|s| s.scene.videos()).map(|(_, v)| v.media.clone());
    let clips = clips(state).filter(|c| c.sequence().is_none() && c.sound.is_none());
    clips.flat_map(|c| std::iter::once(c.media.clone()).chain(c.mask.as_ref().and_then(|m| m.matte.clone()))).chain(films).collect()
}

pub(crate) fn listed(film: &State) -> Result<Vec<crate::contract::SequenceState>> {
    let one = |s: &Shared| {
        let own = opened(film, Sequence::clone(s))?;
        let of = |stream| s.clips.iter().filter(|c| c.stream == stream).count();
        Ok(crate::contract::SequenceState {
            id: s.id.clone(),
            name: s.name.clone(),
            duration: crate::timeline::duration(&own)?,
            layers: s.layers.len(),
            clips: of(Stream::Video),
            sounds: of(Stream::Audio),
            cues: s.captions.as_ref().map_or(0, |c| c.cues.len()),
            media: files(&own).into_iter().collect(),
            placed: clips(film).filter(|c| c.sequence() == Some(&s.id)).map(|c| c.id.clone()).collect(),
        })
    };
    film.sequences.iter().map(one).collect()
}

/// The sequence that `state`, as [`opened`] gave it, has become. What is not
/// a sequence's own must be as it was.
fn closed(film: &State, id: String, name: String, state: State) -> Result<Sequence> {
    let State { name: named, canvas, background, layers, timeline, layer_groups, moments, sequences } = state;
    let (tl, own) = (timeline.ok_or_else(|| invalid("a sequence has a timeline"))?, crate::timeline::of(film)?);
    let its = named.is_none() && canvas == film.canvas && background.is_none() && sequences.is_empty();
    if tl.clips.iter().any(|c| c.sequence().is_some()) {
        return Err(invalid("A scene can't hold another scene."));
    }
    if !its || (tl.frame_rate, tl.audio_rate) != (own.frame_rate, own.audio_rate) || tl.master_gain_db != 0.0 || tl.target_duration.is_some() {
        return Err(invalid(FILMS));
    }
    Ok(Sequence { id, name, layers, clips: tl.clips, audio_tracks: tl.audio_tracks, video_tracks: tl.video_tracks, transitions: tl.transitions, captions: tl.captions, layer_groups, moments })
}

/// Put what an edit made of a sequence back into its film.
pub fn put(film: &mut State, id: &str, state: State) -> Result<()> {
    let i = film.sequences.iter().position(|s| s.id == id).ok_or_else(|| invalid(format!("no sequence with id {id:?}")))?;
    let name = film.sequences[i].name.clone();
    film.sequences[i] = Shared::new(closed(film, id.into(), name, state)?);
    Ok(())
}

const FILMS: &str = "The size and rates belong to the film, and every scene has them. Leave out sequence to change them.";

/// Whether an op can be given for a sequence at all.
pub fn takes(op: &Op) -> Result<()> {
    match op {
        Op::SetCanvas { .. } | Op::SetTimelineRates { .. } => Err(invalid(FILMS)),
        Op::SetProjectName { .. } | Op::SetMasterGain { .. } | Op::SetTargetDuration { .. } => Err(invalid("The name, the level of the whole mix and the target length are the film's. Leave out sequence to change them.")),
        Op::SetBackground { .. } => Err(invalid("A scene has no background picture yet: add the picture as a clip on its lowest track.")),
        Op::SetSequence { .. } | Op::RemoveSequence { .. } => Err(invalid("Scenes are made, renamed and removed in the film. Leave out sequence.")),
        Op::AddClip { media, .. } | Op::ReplaceMedia { media, .. } if media.starts_with(MEDIA) => Err(invalid("A scene can't hold another scene. Leave out sequence to place it in the film.")),
        _ => Ok(()),
    }
}

/// Apply the ops there are for sequences. `None`: it is another.
pub(crate) fn apply(state: &mut State, op: &Op, rev: i64, index_in_batch: usize, check: Option<&dyn AssetCheck>) -> Result<Option<(Op, Op)>> {
    let new = check.is_some();
    Ok(Some(match op {
        Op::Within { sequence, edit } => {
            if new {
                return Err(invalid("within is what the engine stores; give sequence beside ops"));
            }
            if matches!(**edit, Op::Within { .. }) {
                return Err(invalid("a scene can't hold another scene"));
            }
            let i = state.sequences.iter().position(|s| s.id == *sequence).ok_or_else(|| invalid(format!("no sequence with id {sequence:?}")))?;
            // Taken out, so that one nobody else has is not copied.
            let own = std::mem::replace(&mut state.sequences[i], Shared::new(Sequence::default())).into_inner();
            let name = own.name.clone();
            let mut inner = opened(state, own)?;
            let (stored, inverse) = crate::state::apply(&mut inner, edit, rev, index_in_batch, None)?;
            state.sequences[i] = Shared::new(closed(state, sequence.clone(), name, inner)?);
            let within = |edit| Op::Within { sequence: sequence.clone(), edit: Box::new(edit) };
            (within(stored), within(inverse))
        }
        Op::SetSequence { file: Some(_), .. } => return Err(invalid("set_sequence with file is an edit of edit_apply, which reads the file")),
        // Of a part of the film, or what puts one back that was taken apart.
        Op::SetSequence { id, made: true, patch: Some(patch), .. } => {
            if new {
                return Err(invalid("patch is set by the engine; leave it out"));
            }
            let there = |s: &State| s.sequences.iter().any(|s| s.id == *id);
            let was = std::mem::replace(state, crate::history::patched(state, patch)?);
            if there(&was) || !there(state) {
                return Err(invalid(format!("patch doesn't make sequence {id:?}")));
            }
            (op.clone(), Op::RemoveSequence { id: id.clone(), apart: true, patch: Some(back(state, &was)?) })
        }
        Op::SetSequence { id, name, file: None, clips, layers, cues, group, clip, made, holds, patch, brought: _ } => {
            crate::timeline::of(state)?;
            if (holds.is_some() || patch.is_some()) && !made {
                return Err(invalid("holds and patch are set by the engine; leave them out"));
            }
            let chosen = regroup::Chosen { layers, clips, cues, group: group.as_deref(), clip: clip.as_deref() };
            if let Some(n) = name {
                let count = n.chars().count();
                if count == 0 || count > 200 || n.chars().any(char::is_control) || n.trim() != n {
                    return Err(invalid("the name of a scene is 1 to 200 characters, without control characters or space at either end"));
                }
            }
            match state.sequences.iter().position(|s| s.id == *id) {
                Some(_) if holds.is_some() || !chosen.is_empty() => return Err(invalid(format!("there is a sequence {id:?} already"))),
                Some(i) => {
                    let name = name.clone().ok_or_else(|| invalid(format!("there is a sequence {id:?} already; give name to rename it, or another id for a new one")))?;
                    let mut now = Sequence::clone(&state.sequences[i]);
                    if now.name == name {
                        return Err(invalid("set_sequence changes nothing"));
                    }
                    let was = std::mem::replace(&mut now.name, name.clone());
                    state.sequences[i] = Shared::new(now);
                    let set = |name| Op::SetSequence { id: id.clone(), name: Some(name), file: None, clips: Vec::new(), layers: Vec::new(), cues: Vec::new(), group: None, clip: None, made: false, holds: None, patch: None, brought: None };
                    (set(name), set(was))
                }
                None => {
                    if !valid_id(id) {
                        return Err(invalid("id must be 1 to 64 characters of a-z, A-Z, 0-9, '-' or '_'"));
                    }
                    if state.sequences.len() >= MOST {
                        return Err(invalid(format!("a film has at most {MOST} scenes")));
                    }
                    let name = name.clone().unwrap_or_else(|| id.clone());
                    if !chosen.is_empty() {
                        if !new || holds.is_some() {
                            return Err(invalid("a scene made of a part of the film is stored with its patch"));
                        }
                        let after = regroup::taken_in(state, id, &name, &chosen)?;
                        let was = std::mem::replace(state, after);
                        let made = Op::SetSequence { id: id.clone(), name: Some(name), file: None, clips: Vec::new(), layers: Vec::new(), cues: Vec::new(), group: None, clip: None, made: true, holds: None, patch: Some(back(&was, state)?), brought: None };
                        return Ok(Some((made, Op::RemoveSequence { id: id.clone(), apart: true, patch: Some(back(state, &was)?) })));
                    }
                    let made = match holds {
                        // As stored: the id and the name are those of the op.
                        Some(s) if s.id == *id && s.name == name => s.clone(),
                        Some(_) => return Err(invalid("holds is another sequence than the op makes")),
                        None => Shared::new(Sequence { id: id.clone(), name: name.clone(), ..Default::default() }),
                    };
                    state.sequences.push(made);
                    (Op::SetSequence { id: id.clone(), name: Some(name), file: None, clips: Vec::new(), layers: Vec::new(), cues: Vec::new(), group: None, clip: None, made: true, holds: holds.clone(), patch: None, brought: None }, gone(id))
                }
            }
        }
        Op::RemoveSequence { id, apart: true, patch } => {
            let name = find(state, id)?.name.clone();
            let after = match (check, patch) {
                (Some(_), Some(_)) => return Err(invalid("patch is set by the engine; leave it out")),
                (Some(check), None) => regroup::taken_apart(state, id, check)?,
                (None, Some(patch)) => crate::history::patched(state, patch)?,
                (None, None) => return Err(invalid("a scene that was taken apart is stored with its patch")),
            };
            if after.sequences.iter().any(|s| s.id == *id) {
                return Err(invalid(format!("patch doesn't take sequence {id:?} apart")));
            }
            let was = std::mem::replace(state, after);
            let made = Op::SetSequence { id: id.clone(), name: Some(name), file: None, clips: Vec::new(), layers: Vec::new(), cues: Vec::new(), group: None, clip: None, made: true, holds: None, patch: Some(back(state, &was)?), brought: None };
            (Op::RemoveSequence { id: id.clone(), apart: true, patch: Some(back(&was, state)?) }, made)
        }
        Op::RemoveSequence { id, apart: false, patch } => {
            if patch.is_some() {
                return Err(invalid("patch is set by the engine; leave it out"));
            }
            let i = state.sequences.iter().position(|s| s.id == *id);
            let i = if new { find(state, id).map(|_| i)? } else { i }.ok_or_else(|| invalid(format!("no sequence with id {id:?}")))?;
            let shown: Vec<String> = clips(state).filter(|c| c.sequence() == Some(id)).map(|c| format!("{:?}", c.id)).collect();
            if !shown.is_empty() {
                return Err(invalid(format!("sequence {id:?} is shown by {}: take these off with remove_clip first, in the same edit, or give apart to put what is in it in their place", shown.join(", "))));
            }
            let sequence = state.sequences.remove(i);
            (op.clone(), Op::RestoreSequence { index: i, sequence })
        }
        Op::RestoreSequence { index, sequence } => {
            if new {
                return Err(invalid("restore_sequence is what the engine stores; use edit_undo"));
            }
            if *index > state.sequences.len() || state.sequences.iter().any(|s| s.id == sequence.id) {
                return Err(invalid(format!("sequence {:?} can't be put back", sequence.id)));
            }
            state.sequences.insert(*index, sequence.clone());
            (op.clone(), gone(&sequence.id))
        }
        _ => return Ok(None),
    }))
}

fn gone(id: &str) -> Op {
    Op::RemoveSequence { id: id.into(), apart: false, patch: None }
}

/// What makes `to` of `from`, to be stored.
fn back(from: &State, to: &State) -> Result<Box<crate::history::Patch>> {
    crate::history::between(from, to).map(Box::new).ok_or_else(|| invalid("that changes nothing"))
}

fn clips(state: &State) -> impl Iterator<Item = &Clip> {
    state.timeline.iter().flat_map(|tl| &tl.clips)
}

/// What holds of the scenes of every film that an engine made, asked of each state that is read from a file: a file
/// is anybody's, and its hashes say only that it is as somebody wrote it.
pub(crate) fn sound(state: &State) -> Result<()> {
    if state.sequences.len() > MOST {
        return Err(invalid(format!("a film has at most {MOST} scenes")));
    }
    let mut known = BTreeSet::new();
    for s in &state.sequences {
        if !valid_id(&s.id) || !known.insert(s.id.as_str()) {
            return Err(invalid(format!("two scenes have the id {:?}, or it is none", s.id)));
        }
        if let Some(c) = s.clips.iter().find(|c| c.sequence().is_some()) {
            return Err(invalid(format!("a scene can't hold another scene, and {:?} does with clip {:?}", s.id, c.id)));
        }
    }
    settled(state)
}

/// What holds of the clips that show a sequence, asked at the end of an edit.
pub(crate) fn settled(state: &State) -> Result<()> {
    for c in clips(state) {
        let Some(id) = c.sequence() else { continue };
        find(state, id).map_err(|e| invalid(format!("clip {:?} shows a scene, and there is {}", c.id, e.message)))?;
        let tl = crate::timeline::of(state)?;
        let whole = |t: Time| Ok::<_, Error>(t.times(tl.frame_rate)?.is_integer());
        if !(whole(c.start)? && whole(c.source_in)? && whole(c.duration)?) {
            return Err(invalid(format!("clip {:?} shows a scene, so its start, source_in and duration have to be on whole frames, at {} a second", c.id, tl.frame_rate)));
        }
        let not_yet = |what: &str| Err(invalid(format!("clip {:?} shows a scene, and {what} on a scene is not there yet. Make the change inside it, with sequence {id:?}", c.id)));
        if c.speed.is_some() || c.ramped() {
            return not_yet("another speed");
        }
        if c.stream == Stream::Audio {
            continue;
        }
        if c.transform.is_some() || c.framing.is_some() || !c.keyframes.is_empty() {
            return not_yet("a place, a size, an opacity or keys");
        }
        if !c.effects.is_empty() || c.mask.is_some() || c.shutter.is_some() {
            return not_yet("an effect, a mask or motion blur");
        }
        if let Some(t) = tl.transitions.iter().find(|t| t.from == c.id || t.to == c.id) {
            return not_yet(&format!("a transition ({:?})", t.id));
        }
        if let Some(g) = groups::around(state, c.group.as_deref()).find(|g| crate::whole::changes_clips(g)) {
            return Err(invalid(format!("clip {:?} shows a scene and is in group {:?}, which has keys, effects or a shutter: these don't reach into a scene yet. Take the clip out of the group, or make the change inside it, with sequence {id:?}", c.id, g.group)));
        }
    }
    Ok(())
}

/// Whether a scene is the same in both, whatever it is called, with what the film gives it.
pub(crate) fn same(id: &str, a: &State, b: &State) -> bool {
    let content = |s: &Shared| Sequence { name: String::new(), ..Sequence::clone(s) };
    let of = |s: &State| Some((content(s.sequences.iter().find(|s| s.id == id)?), s.canvas, s.timeline.as_ref().map(|tl| (tl.frame_rate, tl.audio_rate))));
    of(a).is_some_and(|a| of(b) == Some(a))
}

/// Whether what an edit touched is in `state` as it was when the edit was made.
pub(crate) fn led_to(touched: &Touched, then: &State, state: &State) -> bool {
    let film = |s: &State| State { sequences: Vec::new(), ..s.clone() };
    let names = |s: &State| s.sequences.iter().map(|s| (s.id.clone(), s.name.clone())).collect::<Vec<_>>();
    touched.scenes.iter().all(|id| same(id, then, state)) && (touched.film == Film::Not || film(then) == film(state) && names(then) == names(state))
}

/// What to say of scenes that have sound now and are shown without it.
pub(crate) fn silent(before: &State, after: &State) -> Vec<String> {
    let sounds = |s: &State, id: &str| s.sequences.iter().any(|s| s.id == id && s.clips.iter().any(|c| c.stream == Stream::Audio));
    let mute = |s: &State, id: &str| clips(s).any(|c| c.stream == Stream::Video && c.sequence() == Some(id)) && !clips(s).any(|c| c.stream == Stream::Audio && c.sequence() == Some(id));
    let now = after.sequences.iter().filter(|s| mute(after, &s.id) && sounds(after, &s.id));
    now.filter(|s| !(mute(before, &s.id) && sounds(before, &s.id))).map(|s| {
        let clip = clips(after).find(|c| c.stream == Stream::Video && c.sequence() == Some(&s.id)).expect("one shows it");
        format!("sequence {:?} has sound, and no clip of the film plays it: only its picture is there. Add one in the film, without sequence: add_clip, media {:?}, stream audio, start {}, source_in {}, duration {}, and link it to clip {:?} with link_clips", s.id, clip.media, clip.start, clip.source_in, clip.duration, clip.id)
    }).collect()
}

/// What to say of clips that were linked, when one went into a new scene and the other stayed.
pub(crate) fn parted(before: &State, after: &State) -> Vec<String> {
    let new = after.sequences.iter().filter(|s| !before.sequences.iter().any(|b| b.id == s.id));
    let pairs = new.flat_map(|s| s.clips.iter().map(move |c| (s, c))).filter_map(|(s, c)| {
        let link = clips(before).find(|b| b.id == c.id && b.media == c.media)?.link.as_ref()?;
        let stays = clips(after).find(|o| o.link.as_ref() == Some(link) && clips(before).any(|b| b.id == o.id && b.link == o.link))?;
        Some(format!("clip {:?} went into sequence {:?}, and clip {:?}, which it was linked to, stays in the film: name both in clips to keep them together", c.id, s.id, stays.id))
    });
    crate::notes::few(pairs.collect())
}

/// What ops reach, for the question whether two edits meet.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Touched {
    pub scenes: BTreeSet<String>,
    pub film: Film,
}

#[derive(Debug, Default, PartialEq, PartialOrd, Clone, Copy)]
pub(crate) enum Film {
    /// Nothing of the film's own.
    #[default]
    Not,
    /// Its own clips and layers, which no scene knows of.
    Own,
    /// What scenes depend on, or may.
    Shared,
}

impl Touched {
    /// Stored ops, or those that somebody asks for in `sequence`.
    pub fn by(ops: &[Op], sequence: Option<&str>) -> Touched {
        let mut out = Touched::default();
        match sequence {
            Some(id) => drop(out.scenes.insert(id.into())),
            None => ops.iter().for_each(|op| match op {
                Op::Within { sequence, .. } => drop(out.scenes.insert(sequence.clone())),
                op => out.film = if out.film == Film::Shared || shared(op) { Film::Shared } else { Film::Own },
            }),
        }
        out
    }

    /// Whether it can have changed what a scene is, or what the film gives it, without being an edit in that scene.
    pub fn reaches_scenes(&self) -> bool {
        self.film == Film::Shared
    }

    /// Whether one of them made after the other was planned could be wrong.
    pub fn meets(&self, other: &Touched) -> bool {
        let reaches = |a: &Touched, b: &Touched| a.film == Film::Shared && (b.film != Film::Not || !b.scenes.is_empty());
        self.scenes.intersection(&other.scenes).next().is_some() || (self.film != Film::Not && other.film != Film::Not) || reaches(self, other) || reaches(other, self)
    }
}

/// Whether an op on the film can matter to an edit in a scene. Every op is named, so that a new one has to be
/// decided here: only what stays on the film's own clips and layers does not.
fn shared(op: &Op) -> bool {
    match op {
        Op::AddTitle { .. } | Op::UpdateTitle { .. } | Op::RemoveLayer { .. } | Op::SetLayer { .. } | Op::RestoreLayers { .. } | Op::RestoreLayer { .. } => false,
        Op::SetGroup { .. } | Op::GroupRange { .. } | Op::MoveGroup { .. } | Op::TrimGroup { .. } | Op::RenameGroup { .. } | Op::RemoveGroup { .. } => false,
        Op::AddClip { .. } | Op::MoveClip { .. } | Op::TrimClip { .. } | Op::SplitClip { .. } | Op::JoinClips { .. } | Op::RemoveClip { .. } | Op::RestoreClip { .. } => false,
        Op::SetSpeed { .. } | Op::ReplaceClips { .. } | Op::ShiftClips { .. } | Op::ShiftBeside { .. } | Op::ShiftFrom { .. } | Op::TakeOut { .. } | Op::LinkClips { .. } | Op::SetSound { .. } => false,
        Op::SetGain { .. } | Op::RemoveGain { .. } | Op::RestoreGain { .. } | Op::SetClipGain { .. } | Op::SetFade { .. } | Op::SetTransform { .. } | Op::SetShutter { .. } | Op::SetMask { .. } => false,
        Op::AddEffect { .. } | Op::UpdateEffect { .. } | Op::RemoveEffect { .. } => false,
        Op::SetKeyframe { .. } | Op::MoveKeyframe { .. } | Op::RemoveKeyframe { .. } | Op::ClearKeyframes { .. } | Op::SetKeyframes { .. } | Op::LoadKeys { .. } | Op::SetPlot { .. } => false,
        Op::AddText { .. } | Op::UpdateText { .. } | Op::EditText { .. } | Op::SetRange { .. } | Op::RemoveRange { .. } | Op::SetScene { .. } => false,
        Op::AddVector { .. } | Op::UpdateVector { .. } | Op::UpdatePath { .. } | Op::SetFigure { .. } | Op::SetMotion { .. } => false,
        Op::Within { .. } => false,
        // One made of a part of the film takes along what is shared by itself: captions, moments and transitions.
        // Any other new one is known to nobody yet, and no scene knows its own name.
        Op::SetSequence { clips, layers, cues, group, patch, .. } => patch.is_some() || group.is_some() || !(clips.is_empty() && layers.is_empty() && cues.is_empty()),
        Op::RemoveSequence { .. } | Op::RestoreSequence { .. } | Op::RestoreState { .. } => true,
        Op::SetBackground { .. } | Op::SetCanvas { .. } | Op::SetTimelineRates { .. } | Op::SetTargetDuration { .. } | Op::SetProjectName { .. } | Op::SetMasterGain { .. } => true,
        Op::AddTransition { .. } | Op::UpdateTransition { .. } | Op::RemoveTransition { .. } | Op::RestoreTransitions { .. } => true,
        Op::SetCaptions { .. } | Op::AddCue { .. } | Op::UpdateCue { .. } | Op::RemoveCue { .. } | Op::SetCaptionStyle { .. } | Op::SetCaptionTrack { .. } => true,
        Op::SetTrack { .. } | Op::MoveTrack { .. } | Op::SetDuck { .. } | Op::RemoveDuck { .. } => true,
        Op::ReplaceMedia { .. } => true,
        Op::SetMoment { .. } | Op::RemoveMoment { .. } | Op::FollowMoments { .. } => true,
    }
}
