//! Room in the film: `shift_from` moves what comes at a time or later, so that something new fits in or a hole closes.
//! What belongs together goes together or stays together, by its earliest start: linked clips, a whole group, captions
//! with the voice they lie over, a moment with the clip it follows, and what hangs on a moment with that moment.
//!
//! The app shows the same before it asks for it (`desktop/src/domain/scenes.ts`): change both or neither.

use std::collections::HashMap;

use crate::contract::{Clip, Cue, Error, Code, Layer, Op, Result, Role, State, Stream, Time, Timeline};
use crate::moments::{Follows, Moment};
use crate::{groups, moments};

fn invalid(m: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, m)
}

/// What `shift_from` comes to.
pub(crate) struct Room {
    pub ops: Vec<Op>,
    /// The clips that lie across the time, and stay.
    pub stayed: Vec<String>,
}

/// Things that belong together, by name.
#[derive(Default)]
struct Wholes {
    of: HashMap<String, String>,
    begins: Vec<(String, Time)>,
}

impl Wholes {
    fn root(&self, key: &str) -> String {
        let mut top = key;
        while let Some(up) = self.of.get(top) {
            top = up;
        }
        top.to_string()
    }

    fn join(&mut self, a: &str, b: &str) {
        let (a, b) = (self.root(a), self.root(b));
        if a != b {
            self.of.insert(a, b);
        }
    }

    fn know(&mut self, key: &str, start: Time, group: Option<&str>) {
        self.begins.push((key.to_string(), start));
        if let Some(path) = group {
            self.join(key, &format!("group:{}", outermost(path)));
        }
    }
}

fn outermost(path: &str) -> &str {
    path.split('/').next().unwrap_or(path)
}

fn end(c: &Clip) -> Result<Time> {
    c.start.plus(c.duration)
}

/// The clip whose sound a caption was said in: the one it lies over longest, on the track the captions were made from,
/// else on one for voices, else any that is not on a track for music or effects.
fn voice<'t>(tl: &'t Timeline, cue: &Cue) -> Result<Option<&'t Clip>> {
    let role = |track: u32| tl.audio_tracks.iter().find(|t| t.track == track).map_or(Role::Audio, |t| t.role);
    let source = tl.captions.as_ref().and_then(|c| c.source.as_ref()).map(|s| s.track);
    let ranks: [&dyn Fn(u32) -> bool; 3] = [&|t| source == Some(t), &|t| matches!(role(t), Role::Voiceover | Role::Dialogue), &|t| !matches!(role(t), Role::Music | Role::Effects)];
    for on in ranks {
        let mut best: Option<(Time, &Clip)> = None;
        for c in tl.clips.iter().filter(|c| c.stream == Stream::Audio && on(c.track)) {
            let over = cue.end.min(end(c)?).minus(cue.start.max(c.start))?;
            // As long over both: the shorter clip is the closer one.
            if over.is_positive() && best.is_none_or(|(most, b)| over > most || over == most && c.duration < b.duration) {
                best = Some((over, c));
            }
        }
        if let Some((_, c)) = best {
            return Ok(Some(c));
        }
    }
    Ok(None)
}

/// The moment a layer goes with: the one it starts on, else the one it ends on, else that of its first key that hangs.
fn hangs(layer: &Layer) -> Option<&str> {
    let s = layer.staging()?;
    let keys = s.keyframes.iter().flat_map(|l| &l.keys).filter_map(|k| k.on.as_ref());
    s.start_on.iter().chain(&s.end_on).chain(keys).next().map(|t| t.moment.as_str())
}

pub(crate) fn from(state: &State, at: Time, by: Time) -> Result<Room> {
    let tl = crate::timeline::of(state)?;
    if at.is_negative() {
        return Err(invalid(format!("shift_from: at is a time of the film, from 0 s on, not {at}")));
    }
    if by.is_zero() {
        return Err(invalid("by is 0, so shift_from changes nothing"));
    }
    let clip = |id: &str| format!("clip:{id}");
    let moment = |id: &str| format!("moment:{id}");
    let layer = |id: &str| format!("layer:{id}");
    let mut all = Wholes::default();
    for c in &tl.clips {
        all.know(&clip(&c.id), c.start, c.group.as_deref());
        if let Some(link) = &c.link {
            all.join(&clip(&c.id), &format!("link:{link}"));
        }
    }
    for m in &state.moments {
        all.know(&moment(&m.id), m.at, None);
        let of = match &m.follows {
            Some(Follows::Word { clip, .. } | Follows::Source { clip, .. } | Follows::Cut { clip, .. }) if !m.lost => Some(clip),
            _ => None,
        };
        if let Some(of) = of.filter(|id| tl.clips.iter().any(|c| c.id == **id)) {
            all.join(&moment(&m.id), &clip(of));
        }
    }
    // One without a time is there all through the film.
    for (l, start) in state.layers.iter().filter_map(|l| Some((l, l.time()?.0))) {
        all.know(&layer(l.id()), start, groups::of(l));
        if let Some(on) = hangs(l) {
            all.join(&layer(l.id()), &moment(on));
        }
    }
    // A sound goes with the moment it hangs on, as a layer does.
    for (c, on) in tl.clips.iter().filter_map(|c| Some((c, c.sound.as_ref()?.start_on.as_ref()?))) {
        all.join(&clip(&c.id), &moment(&on.moment));
    }
    // A caption goes with its voice and has no say in when that begins: it may come a breath before it.
    let cues: &[Cue] = tl.captions.as_ref().map_or(&[], |c| &c.cues);
    let mut with = Vec::with_capacity(cues.len());
    for c in cues {
        with.push(match if c.group.is_none() { voice(tl, c)? } else { None } {
            Some(v) => clip(&v.id),
            None => {
                let key = format!("cue:{}", c.id);
                all.know(&key, c.start, c.group.as_deref());
                key
            }
        });
    }
    let mut first: HashMap<String, Time> = HashMap::new();
    for (key, start) in &all.begins {
        first.entry(all.root(key)).and_modify(|t| *t = (*t).min(*start)).or_insert(*start);
    }
    let later = |key: &str| first.get(&all.root(key)).is_some_and(|t| *t >= at);

    let (goes, stays): (Vec<&Clip>, Vec<&Clip>) = tl.clips.iter().partition(|c| later(&clip(&c.id)));
    for c in &goes {
        let (from, until) = (c.start.plus(by)?, end(c)?.plus(by)?);
        if from.is_negative() {
            return Err(invalid(format!("shift_from: clip {:?} would start at {from} s, before the film", c.id)));
        }
        for s in stays.iter().filter(|s| (s.stream, s.track) == (c.stream, c.track)) {
            if s.start < until && end(s)? > from {
                return Err(invalid(format!("shift_from: clip {:?} goes along to {from} s, where clip {:?} is, which stays as it begins before {at} s. Move or shorten one of them first", c.id, s.id)));
            }
        }
    }
    let moves = |id: &str| goes.iter().any(|c| c.id == id);
    if let Some(t) = tl.transitions.iter().find(|t| moves(&t.from) != moves(&t.to)) {
        let (goes, stays) = if moves(&t.from) { (&t.from, &t.to) } else { (&t.to, &t.from) };
        return Err(invalid(format!("shift_from: transition {:?} would come apart: clip {goes:?} goes along and clip {stays:?} stays. Remove it first with remove_transition", t.id)));
    }
    let lines: Vec<(&Cue, bool)> = cues.iter().zip(&with).map(|(c, key)| (c, later(key))).collect();
    for (c, _) in lines.iter().filter(|(_, goes)| *goes) {
        let (from, until) = (c.start.plus(by)?, c.end.plus(by)?);
        if let Some((s, _)) = lines.iter().find(|(s, goes)| !goes && s.start < until && s.end > from) {
            return Err(invalid(format!("shift_from: caption {:?} goes along to {from} s, where caption {:?} is, which stays. Move or shorten one of them first", c.id, s.id)));
        }
    }

    // Groups go by their outermost, whole.
    let grouped = |path: Option<&str>| path.map(|p| outermost(p).to_string()).filter(|g| later(&format!("group:{g}")));
    let layers: Vec<&Layer> = state.layers.iter().filter(|l| l.time().is_some() && later(&layer(l.id()))).collect();
    let mut whole: Vec<String> = layers.iter().filter_map(|l| grouped(groups::of(l))).collect();
    whole.extend(lines.iter().filter_map(|(c, _)| grouped(c.group.as_deref())));
    whole.extend(state.layer_groups.iter().filter(|g| !g.keyframes.is_empty()).filter_map(|g| grouped(Some(&g.group))));
    whole.sort();
    whole.dedup();
    let alone = |path: Option<&str>| grouped(path).is_none();

    let mut ops = Vec::new();
    // Free moments, and those that lost what they followed. The others go by what they follow.
    for m in state.moments.iter().filter(|m| (m.follows.is_none() || m.lost) && later(&moment(&m.id))) {
        ops.push(moments::put(Moment { at: m.at.plus(by)?, ..m.clone() }));
    }
    if !goes.is_empty() {
        ops.push(Op::ShiftClips { clips: goes.iter().map(|c| c.id.clone()).collect(), by });
    }
    let cues: Vec<String> = lines.iter().filter(|(c, goes)| *goes && alone(c.group.as_deref())).map(|(c, _)| c.id.clone()).collect();
    let layers: Vec<String> = layers.iter().filter(|l| alone(groups::of(l))).map(|l| l.id().to_string()).collect();
    if !(cues.is_empty() && layers.is_empty() && whole.is_empty()) {
        ops.push(Op::ShiftBeside { by, cues, layers, groups: whole });
    }
    if ops.is_empty() {
        return Err(invalid(format!("nothing begins at {at} s or later, so shift_from changes nothing")));
    }
    let mut stayed = Vec::new();
    for c in stays {
        if c.start < at && end(c)? > at {
            stayed.push(c.id.clone());
        }
    }
    Ok(Room { ops, stayed })
}
