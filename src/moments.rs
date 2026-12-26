//! Names for times. A [`Moment`] follows a word that is said, a place in a
//! clip's file or an edge of a clip, and times hang on it with a [`Tie`]. At
//! the end of each edit every moment is looked for once, and what hangs on it
//! is put where that says. What came of it is stored with the edit: nothing is
//! looked for while a frame is drawn, or when a history is played again.

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use crate::contract::{Clip, Code, Edge, Error, Keyframe, Keyframes, Layer, Op, Result, State, Stream, Time, Timeline};
use crate::links::end;
use crate::speed::key_time;
use crate::timeline;

/// Moments one project may have.
const MOST: usize = 1000;
/// Words kept on each side of one, to know it by in another take.
const NEAR: usize = 2;

/// A name for a time of the film.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Moment {
    pub id: String,
    /// Timeline seconds, as last found.
    pub at: Time,
    /// Absent: nothing, it is a time of the film.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<Follows>,
    /// What it follows is no longer in the film: `at` is where it was last.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lost: bool,
}

/// What a moment follows.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Follows {
    /// A word as it was heard. In another take it is found by its text and
    /// the words beside it.
    Word {
        text: String,
        /// The clip that says it, and its track.
        clip: String,
        track: u32,
        /// The file, and from where to where the word is in it, in seconds.
        media: String,
        from: Time,
        until: Time,
        /// Its start or its end.
        edge: Edge,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        before: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        after: Vec<String>,
        /// Which of how many times the clip says it, from zero.
        nth: u32,
        of: u32,
    },
    /// A place in a file, in seconds of it.
    Source { clip: String, media: String, source: Time },
    /// Where a clip begins or ends.
    Cut { clip: String, edge: Edge },
}

/// What a time hangs on: it is `offset` seconds after the moment, or before it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Tie {
    pub moment: String,
    #[serde(default = "zero", skip_serializing_if = "Time::is_zero")]
    pub offset: Time,
}

fn zero() -> Time {
    Time::ZERO
}

fn invalid(m: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, m)
}

/// A word of a file, in seconds of it.
#[derive(Clone, Debug)]
pub(crate) struct Said {
    pub text: String,
    pub from: Time,
    pub until: Time,
}

/// What was heard in the files of a project.
pub(crate) trait Heard {
    /// The words of a file. `None`: it was not listened to yet.
    fn words(&self, media: &str) -> Result<Option<Vec<Said>>>;
    fn name(&self, media: &str) -> String;
}

/// A word as it is compared: letters and digits, small.
fn plain(word: &str) -> String {
    word.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Where a clip plays a word: from when to when. `None`: less than half of it, or nothing.
fn plays_word(tl: &Timeline, c: &Clip, from: Time, until: Time) -> Result<Option<(Time, Time)>> {
    if c.holds() || c.still {
        return Ok(None);
    }
    let (first, last) = timeline::source_range(tl, c)?;
    let (a, b) = (from.max(first), until.min(last));
    if b <= a || b.minus(a)?.times(Time::int(2))? < until.minus(from)? {
        return Ok(None);
    }
    let (a, b) = (c.shows_at(a)?, c.shows_at(b)?);
    Ok(Some((a.min(b), a.max(b))))
}

fn edge_of(span: (Time, Time), edge: Edge) -> Time {
    if edge == Edge::Start { span.0 } else { span.1 }
}

/// Of what plays a place: the clip that was meant, else the nearest to where it was.
fn nearest<'t>(found: Vec<(&'t Clip, Time)>, clip: &str, last: Time) -> Result<Option<(&'t Clip, Time)>> {
    let mut best: Option<(bool, Time, Time, &Clip)> = None;
    for (c, at) in found {
        let away = at.max(last).minus(at.min(last))?;
        let one = (c.id != clip, away, at, c);
        if best.as_ref().is_none_or(|b| (one.0, one.1, one.2) < (b.0, b.1, b.2)) {
            best = Some(one);
        }
    }
    Ok(best.map(|(_, _, at, c)| (c, at)))
}

/// A place where a word is said, with all that tells it from others.
struct Place<'t> {
    clip: &'t Clip,
    said: Said,
    span: (Time, Time),
    before: Vec<String>,
    after: Vec<String>,
    nth: usize,
    of: usize,
}

impl Place<'_> {
    fn follows(self, text: String, edge: Edge) -> (Time, Follows) {
        let Place { clip, said, span, before, after, nth, of } = self;
        let follows = Follows::Word { text, clip: clip.id.clone(), track: clip.track, media: clip.media.clone(), from: said.from, until: said.until, edge, before, after, nth: nth as u32, of: of as u32 };
        (edge_of(span, edge), follows)
    }
}

/// Every place where a clip says a word, by time.
fn places<'t>(tl: &Timeline, clip: &'t Clip, words: &[Said], text: &str) -> Result<Vec<Place<'t>>> {
    let mut all = Vec::new();
    for said in words {
        if let Some(span) = plays_word(tl, clip, said.from, said.until)? {
            all.push((span, said));
        }
    }
    all.sort_by_key(|(span, _)| *span);
    let texts: Vec<String> = all.iter().map(|(_, s)| plain(&s.text)).collect();
    let here: Vec<usize> = (0..texts.len()).filter(|i| texts[*i] == text).collect();
    let near = |i: usize| {
        // The nearest first, so that takes that differ farther off still compare.
        let before = texts[i.saturating_sub(NEAR)..i].iter().rev().cloned().collect();
        (before, texts[i + 1..texts.len().min(i + 1 + NEAR)].to_vec())
    };
    let of = here.len();
    let place = |(nth, i): (usize, &usize)| {
        let (before, after) = near(*i);
        Place { clip, said: all[*i].1.clone(), span: all[*i].0, before, after, nth, of }
    };
    Ok(here.iter().enumerate().map(place).collect())
}

/// A moment as it is found now, or why it is not.
type Found = std::result::Result<(Time, Follows), String>;

/// Look for what a moment follows. `was`: the clips before the edit.
fn find(tl: &Timeline, was: &[Clip], m: &Moment, follows: &Follows, heard: &dyn Heard) -> Result<Found> {
    match follows {
        Follows::Cut { clip, edge } => match tl.clips.iter().find(|c| c.id == *clip) {
            Some(c) => Ok(Ok((if *edge == Edge::Start { c.start } else { end(c)? }, follows.clone()))),
            None => Ok(Err(format!("clip {clip:?} is gone"))),
        },
        Follows::Source { clip, media, source } => {
            let mut found = Vec::new();
            for c in tl.clips.iter().filter(|c| c.media == *media && !c.holds() && !c.still) {
                let (first, last) = timeline::source_range(tl, c)?;
                if first <= *source && *source <= last {
                    found.push((c, c.shows_at(*source)?));
                }
            }
            Ok(match nearest(found, clip, m.at)? {
                Some((c, at)) => Ok((at, Follows::Source { clip: c.id.clone(), media: media.clone(), source: *source })),
                None => Err(format!("no clip plays {source} s of {:?}", heard.name(media))),
            })
        }
        Follows::Word { text, clip, track, media, from, until, edge, before, after, nth, of } => {
            let sounds = || tl.clips.iter().filter(|c| c.stream == Stream::Audio);
            let mut found = Vec::new();
            for c in sounds().filter(|c| c.media == *media) {
                if let Some(span) = plays_word(tl, c, *from, *until)? {
                    found.push((c, edge_of(span, *edge)));
                }
            }
            if let Some((c, at)) = nearest(found, clip, m.at)? {
                let mut now = follows.clone();
                if let Follows::Word { clip, track, .. } = &mut now {
                    (*clip, *track) = (c.id.clone(), c.track);
                }
                return Ok(Ok((at, now)));
            }
            if sounds().any(|c| c.media == *media) {
                return Ok(Err(format!("the word {text:?} was cut out")));
            }
            // Another take: the clip of that name, else what is on its track.
            let same: Vec<&Clip> = sounds().filter(|c| c.id == *clip).collect();
            let named = !same.is_empty();
            let takes = if named { same } else { sounds().filter(|c| c.track == *track).collect() };
            let mut all: Vec<(usize, Place)> = Vec::new();
            for c in &takes {
                let Some(words) = heard.words(&c.media)? else {
                    return Ok(Err(format!("{:?} was not listened to yet: call transcribe with media {}, and then any edit, or set_moment, finds the word {text:?}", heard.name(&c.media), c.media)));
                };
                let new = !was.iter().any(|b| b.media == c.media);
                for p in places(tl, c, &words, &plain(text))? {
                    // The word right beside it says twice as much as the one after that.
                    let like = |a: &[String], b: &[String]| a.iter().zip(b).enumerate().filter(|(_, (a, b))| a == b).map(|(i, _)| NEAR - i).sum::<usize>();
                    let alike = like(&p.before, before) + like(&p.after, after);
                    // What was there all along says the word in a sentence of its own.
                    if named || new || alike > 0 {
                        all.push((alike, p));
                    }
                }
            }
            let best = all.iter().map(|(n, _)| *n).max();
            // Of several, one that has no more than a word farther off in common is not known by it.
            all.retain(|(n, _)| Some(*n) == best || best < Some(NEAR));
            if all.len() > 1 {
                // It is said as often as before in the same clip: the same one of them.
                let one = &all[0].1.clip.id;
                if all.iter().all(|(_, p)| p.clip.id == *one && p.of == *of as usize) {
                    all.retain(|(_, p)| p.nth == *nth as usize);
                }
            }
            match (all.pop(), all.is_empty()) {
                (None, _) => Ok(Err(format!("the word {text:?} is not said in the clips there are now"))),
                (Some((_, p)), true) => Ok(Ok(p.follows(text.clone(), *edge))),
                (Some((_, p)), false) => {
                    all.push((0, p));
                    all.sort_by_key(|(_, p)| p.span);
                    let at: Vec<String> = all.iter().take(4).map(|(_, p)| format!("{:.3} s", p.span.0.as_f64())).collect();
                    Ok(Err(format!("the word {text:?} fits at {} places ({}); say which with set_moment and nth", all.len(), at.join(", "))))
                }
            }
        }
    }
}

/// What `set_moment` asks for, found. The same op with nothing but that.
pub(crate) fn set(state: &State, op: &Op, heard: &dyn Heard) -> Result<Option<Op>> {
    let Op::SetMoment { id, word, nth, clip, edge, source, at, found } = op else { return Ok(None) };
    if found.is_some() {
        return Err(invalid("set_moment takes word, clip, source, edge or at; found is what the engine stores"));
    }
    let tl = timeline::of(state)?;
    let of = |id: &String| tl.clips.iter().find(|c| c.id == *id).ok_or_else(|| invalid(format!("no clip with id {id:?}")));
    let (at, follows) = match (word, clip, source, at) {
        (Some(word), clip, None, None) => {
            let (at, follows) = word_at(tl, word, *nth, clip.as_ref().map(of).transpose()?, edge.unwrap_or(Edge::Start), heard)?;
            (at, Some(follows))
        }
        (None, Some(clip), Some(source), None) if edge.is_none() && nth.is_none() => {
            let c = of(clip)?;
            let (first, last) = timeline::source_range(tl, c)?;
            if c.holds() || c.still {
                return Err(invalid(format!("clip {clip:?} holds one picture, so it has no place at {source} s to follow; follow an edge of it")));
            }
            if *source < first || last < *source {
                return Err(invalid(format!("clip {clip:?} plays {first} s to {last} s of its file, and not {source} s")));
            }
            (c.shows_at(*source)?, Some(Follows::Source { clip: clip.clone(), media: c.media.clone(), source: *source }))
        }
        (None, Some(clip), None, None) if edge.is_some() && nth.is_none() => {
            let (c, edge) = (of(clip)?, edge.expect("it is there"));
            (if edge == Edge::Start { c.start } else { end(c)? }, Some(Follows::Cut { clip: clip.clone(), edge }))
        }
        (None, None, None, Some(at)) if edge.is_none() && nth.is_none() => (*at, None),
        _ => return Err(invalid("set_moment follows one thing: a word (with clip, nth and edge if you like), clip and source, clip and edge, or at alone for a time of the film")),
    };
    let moment = Moment { id: id.clone(), at: key_time(at)?, follows, lost: false };
    Ok(Some(put(moment)))
}

/// The op that keeps a moment as it is.
fn put(moment: Moment) -> Op {
    Op::SetMoment { id: moment.id.clone(), word: None, nth: None, clip: None, edge: None, source: None, at: None, found: Some(Box::new(moment)) }
}

fn word_at(tl: &Timeline, word: &str, nth: Option<u32>, clip: Option<&Clip>, edge: Edge, heard: &dyn Heard) -> Result<(Time, Follows)> {
    let text = plain(word);
    if text.is_empty() || word.split_whitespace().count() != 1 {
        return Err(invalid(format!("word is one word as transcribe gives it, not {word:?}")));
    }
    let clips: Vec<&Clip> = match clip {
        Some(c) if c.stream == Stream::Audio => vec![c],
        // A picture is meant with its sound.
        Some(c) => crate::links::partners(tl, c).filter(|p| p.stream == Stream::Audio).take(1).collect(),
        None => tl.clips.iter().filter(|c| c.stream == Stream::Audio).collect(),
    };
    if let (Some(c), true) = (clip, clips.is_empty()) {
        return Err(invalid(format!("clip {:?} is picture alone: give the clip of its sound", c.id)));
    }
    let (mut all, mut unheard) = (Vec::new(), BTreeSet::new());
    let mut files: HashMap<&str, Option<Vec<Said>>> = HashMap::new();
    for c in clips {
        if !files.contains_key(c.media.as_str()) {
            files.insert(&c.media, heard.words(&c.media)?);
        }
        match &files[c.media.as_str()] {
            Some(words) => all.extend(places(tl, c, words, &text)?),
            None => drop(unheard.insert(format!("{:?} ({})", heard.name(&c.media), c.media))),
        }
    }
    all.sort_by_key(|p| p.span);
    let count = all.len();
    if count == 0 {
        let not_yet = if unheard.is_empty() { String::new() } else { format!(". Not listened to yet: {}. Call transcribe with media first", unheard.into_iter().collect::<Vec<_>>().join(", ")) };
        return Err(invalid(format!("the word {word:?} is not said there{not_yet}")));
    }
    let i = match nth {
        Some(n) if (n as usize) < count => n as usize,
        Some(n) => return Err(invalid(format!("the word {word:?} is said {count} times, so nth goes from 0 to {}, not {n}", count - 1))),
        None if count == 1 => 0,
        None => {
            let at: Vec<String> = all.iter().take(8).map(|p| format!("{:.3} s in {:?}", p.span.0.as_f64(), p.clip.id)).collect();
            return Err(invalid(format!("the word {word:?} is said {count} times: {}. Say which with nth, from 0", at.join(", "))));
        }
    };
    Ok(all.swap_remove(i).follows(word.trim().into(), edge))
}

/// `set_moment` and `remove_moment`, as stored and undone.
pub(crate) fn apply(state: &mut State, op: &Op) -> Result<(Op, Op)> {
    match op {
        Op::SetMoment { id, found: Some(m), .. } => {
            if m.id != *id || !crate::state::valid_id(id) {
                return Err(invalid("a moment's id is 1 to 64 letters, digits, - and _"));
            }
            crate::timeline::of(state)?;
            if m.at.is_negative() || m.at > Time::int(86_400) {
                return Err(invalid(format!("a moment is between 0 and 86400 s, not at {} s", m.at)));
            }
            let place = state.moments.binary_search_by(|o| o.id.cmp(id));
            let undo = match place {
                Ok(i) => put(std::mem::replace(&mut state.moments[i], (**m).clone())),
                Err(_) if state.moments.len() >= MOST => return Err(invalid(format!("a project has at most {MOST} moments"))),
                Err(i) => {
                    state.moments.insert(i, (**m).clone());
                    Op::RemoveMoment { id: id.clone() }
                }
            };
            Ok((put((**m).clone()), undo))
        }
        Op::SetMoment { .. } => Err(invalid("set_moment was not looked for")),
        Op::RemoveMoment { id } => {
            let was = state.clone();
            state.moments.retain(|m| m.id != *id);
            if state.moments.len() == was.moments.len() {
                return Err(invalid(format!("no moment {id:?}{}", there_are(&was))));
            }
            let this = |t: &Option<Tie>| t.as_ref().is_some_and(|t| t.moment == *id);
            for s in state.layers.iter_mut().filter_map(Layer::staging_mut).filter(|s| this(&s.start_on)) {
                s.start_on = None;
            }
            lanes(state, |lane, _| {
                lane.keys.iter_mut().filter(|k| this(&k.on)).for_each(|k| k.on = None);
                Ok(())
            })?;
            Ok((op.clone(), patch(state, &was).expect("a moment is gone")))
        }
        Op::FollowMoments { patch: to } => {
            let was = std::mem::replace(state, crate::history::patched(state, to)?);
            let back = patch(state, &was).ok_or_else(|| invalid("follow_moments changes nothing"))?;
            Ok((op.clone(), back))
        }
        _ => unreachable!("an op of moments"),
    }
}

fn patch(from: &State, to: &State) -> Option<Op> {
    crate::history::between(from, to).map(|p| Op::FollowMoments { patch: Box::new(p) })
}

fn there_are(state: &State) -> String {
    match state.moments.iter().take(8).map(|m| format!("{:?}", m.id)).collect::<Vec<_>>() {
        none if none.is_empty() => "; there is none yet, name one with set_moment".into(),
        some => format!("; there are {}{}", some.join(", "), if state.moments.len() > 8 { " and more" } else { "" }),
    }
}

/// Every lane of keys, with the time its keys count from.
fn lanes(state: &mut State, mut each: impl FnMut(&mut Keyframes, Time) -> Result<()>) -> Result<()> {
    for l in &mut state.layers {
        let from = l.time().map_or(Time::ZERO, |t| t.0);
        l.staging_mut().into_iter().flat_map(|s| &mut s.keyframes).try_for_each(|lane| each(lane, from))?;
    }
    for c in state.timeline.iter_mut().flat_map(|t| &mut t.clips) {
        let from = c.start;
        c.keyframes.iter_mut().try_for_each(|lane| each(lane, from))?;
    }
    // Those of a group are times of the film.
    state.layer_groups.iter_mut().flat_map(|g| &mut g.keyframes).try_for_each(|lane| each(lane, Time::ZERO))
}

/// When a tie says, in timeline seconds.
fn when(state: &State, tie: &Tie) -> Result<Time> {
    let m = state.moments.iter().find(|m| m.id == tie.moment).ok_or_else(|| invalid(format!("no moment {:?}{}", tie.moment, there_are(state))))?;
    m.at.plus(tie.offset)
}

/// When a layer's start is that hangs on it: never before the film.
fn start(state: &State, tie: &Tie) -> Result<Time> {
    Ok(key_time(when(state, tie)?)?.max(Time::ZERO))
}

/// The key of a lane whose keys count from `from`.
fn key(state: &State, tie: &Tie, from: Time) -> Result<Time> {
    key_time(when(state, tie)?.minus(from)?)
}

/// The op with the times its ties say, and with a tie for a time that was
/// changed by hand and hangs on one. `None`: neither is in it.
pub(crate) fn timed(state: &State, op: &Op) -> Result<Option<Op>> {
    let layer = |id: &str| state.layers.iter().find(|l| l.id() == id);
    let from = |clip: &Option<String>, of: &Option<String>| match (clip, of) {
        (Some(id), _) => state.timeline.iter().flat_map(|t| &t.clips).find(|c| c.id == *id).map_or(Time::ZERO, |c| c.start),
        (_, Some(id)) => layer(id).and_then(Layer::time).map_or(Time::ZERO, |t| t.0),
        _ => Time::ZERO,
    };
    let keys = |keys: &mut Vec<Keyframe>, from: Time| -> Result<()> {
        for k in keys.iter_mut() {
            if let Some(tie) = &k.on {
                k.at = key(state, tie, from)?;
            }
        }
        Ok(())
    };
    let mut made = op.clone();
    match &mut made {
        Op::SetLayer { start: at, start_on: Some(Some(tie)), .. } => *at = Some(start(state, tie)?),
        Op::SetLayer { layer: id, start: Some(at), start_on: on @ None, .. } => {
            // Moved by hand it stays on its moment, at another distance.
            if let Some(tie) = layer(id).and_then(Layer::staging).and_then(|s| s.start_on.clone()) {
                *on = Some(Some(moved(state, tie, *at)?));
            }
        }
        Op::AddText { start: at, start_on: Some(tie), .. } | Op::AddVector { start: at, start_on: Some(tie), .. } => *at = start(state, tie)?,
        Op::SetKeyframe { clip, layer, at, on: Some(tie), .. } => *at = key(state, tie, from(clip, layer))?,
        Op::SetKeyframes { clip, layer, keys: all, .. } => keys(all, from(clip, layer))?,
        Op::SetGroup { keyframes, .. } => keyframes.iter_mut().try_for_each(|l| keys(&mut l.keys, Time::ZERO))?,
        Op::AddEffect { clip, layer, keyframes, .. } => {
            let from = from(clip, layer);
            keyframes.iter_mut().try_for_each(|l| keys(&mut l.keys, from))?;
        }
        Op::MoveKeyframe { clip, layer: of, property, effect, param, from: old, to } => {
            let all = match (&*clip, &*of) {
                (Some(id), _) => state.timeline.iter().flat_map(|t| &t.clips).find(|c| c.id == *id).map(|c| &c.keyframes),
                (_, Some(id)) => layer(id).and_then(Layer::staging).map(|s| &s.keyframes),
                _ => None,
            };
            let lane = all.into_iter().flatten().find(|l| (l.property, &l.effect, l.param) == (*property, &*effect, *param));
            let Some(lane) = lane else { return Ok(None) };
            let Some(tie) = lane.keys.iter().find(|k| k.at == *old).and_then(|k| k.on.clone()) else { return Ok(None) };
            let mut keys = lane.keys.clone();
            let tie = moved(state, tie, to.plus(from(clip, of))?)?;
            keys.iter_mut().filter(|k| k.at == *old).for_each(|k| (k.at, k.on) = (*to, Some(tie.clone())));
            made = Op::SetKeyframes { clip: clip.clone(), layer: of.clone(), property: *property, effect: effect.clone(), param: *param, keys };
        }
        _ => return Ok(None),
    }
    Ok((made != *op).then_some(made))
}

fn moved(state: &State, tie: Tie, to: Time) -> Result<Tie> {
    let at = when(state, &Tie { offset: Time::ZERO, ..tie.clone() })?;
    Ok(Tie { offset: to.minus(at)?, ..tie })
}

/// Moments that follow nothing, or what is gone, where they are once stretches of time are taken out.
pub(crate) fn shortened(state: &State, now: impl Fn(Time) -> Result<Time>) -> Result<Vec<Op>> {
    let mut out = Vec::new();
    for m in state.moments.iter().filter(|m| m.follows.is_none() || m.lost) {
        let at = key_time(now(m.at)?)?;
        if at != m.at {
            out.push(put(Moment { at, ..m.clone() }));
        }
    }
    Ok(out)
}

/// How many times hang on a moment.
pub(crate) fn count(state: &State, id: &str) -> usize {
    let this = |t: &Option<Tie>| t.as_ref().is_some_and(|t| t.moment == id);
    let layers = state.layers.iter().filter_map(Layer::staging);
    let starts = layers.clone().filter(|s| this(&s.start_on)).count();
    let clips = state.timeline.iter().flat_map(|t| &t.clips).flat_map(|c| &c.keyframes);
    let all = layers.flat_map(|s| &s.keyframes).chain(clips).chain(state.layer_groups.iter().flat_map(|g| &g.keyframes));
    starts + all.flat_map(|l| &l.keys).filter(|k| this(&k.on)).count()
}

/// Everything where its moment says, at the end of an edit that made `after`
/// of `before`: the op that does it, if anything is to be done, and what to
/// tell of it.
pub(crate) fn follow(before: &State, after: &State, heard: &dyn Heard) -> Result<(Option<Op>, Vec<String>)> {
    let mut now = after.clone();
    let mut notes = Vec::new();
    if let Some(tl) = &after.timeline {
        let was = before.timeline.as_ref().map_or(&[][..], |t| &t.clips);
        for m in &mut now.moments {
            let Some(follows) = &m.follows else { continue };
            match find(tl, was, m, follows, heard)? {
                Ok((at, follows)) => (m.at, m.follows, m.lost) = (key_time(at)?, Some(follows), false),
                Err(why) => {
                    if !m.lost {
                        notes.push(format!("moment {:?} is lost: {why}. It stays at {} s, with what hangs on it", m.id, m.at));
                    }
                    m.lost = true;
                }
            }
        }
    }
    hang(&mut now, &mut notes)?;
    for m in &now.moments {
        let Some(old) = before.moments.iter().find(|o| o.id == m.id && o.at != m.at) else { continue };
        let n = count(&now, &m.id);
        notes.push(format!("moment {:?} went from {} s to {} s, and {n} {} on it", m.id, old.at, m.at, if n == 1 { "time that hangs" } else { "times that hang" }));
    }
    // Most edits move nothing: then there is nothing to compare in full.
    Ok((if now == *after { None } else { patch(after, &now) }, notes))
}

fn hang(state: &mut State, notes: &mut Vec<String>) -> Result<()> {
    let moments = State { layers: Vec::new(), layer_groups: Vec::new(), timeline: None, ..state.clone() };
    for l in &mut state.layers {
        let id = l.id().to_string();
        let Some((s, tie)) = l.staging_mut().and_then(|s| s.start_on.clone().map(|t| (s, t))) else { continue };
        s.start = start(&moments, &tie)?;
        crate::staging::check(l).map_err(|e| Error::new(e.code, format!("layer {id:?}, which hangs on moment {:?}: {}", tie.moment, e.message)))?;
    }
    let mut crossed = 0;
    lanes(state, |lane, from| {
        if lane.keys.iter().all(|k| k.on.is_none()) {
            return Ok(());
        }
        let mut taken: BTreeSet<Time> = lane.keys.iter().filter(|k| k.on.is_none()).map(|k| k.at).collect();
        for k in &mut lane.keys {
            let Some(tie) = &k.on else { continue };
            let mut at = key(&moments, tie, from)?;
            // Two keys are never at one time: this one steps aside.
            while !taken.insert(at) {
                at = key_time(at.plus(Time::new(1, 1_000_000).expect("a time"))?)?;
            }
            k.at = at;
        }
        if !lane.keys.is_sorted_by(|a, b| a.at < b.at) {
            crossed += 1;
            lane.keys.sort_by_key(|k| k.at);
        }
        Ok(())
    })?;
    if crossed > 0 {
        notes.push(format!("keys changed places in {crossed} {}: some that hang on a moment went past others. Look whether the movement is still what was meant", if crossed == 1 { "lane" } else { "lanes" }));
    }
    Ok(())
}
