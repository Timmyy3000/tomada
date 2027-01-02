//! Names for times. A [`Moment`] follows a word that is said, a place in a
//! clip's file or an edge of a clip, and times hang on it with a [`Tie`]. At
//! the end of each edit every moment is looked for once, and what hangs on it
//! is put where that says. What came of it is stored with the edit: nothing is
//! looked for while a frame is drawn, or when a history is played again.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use serde::{Deserialize, Serialize};

use crate::contract::{Animated, Clip, Code, Edge, EffectParam, Error, Keyframe, Keyframes, Layer, Op, Result, State, Stream, Time, Timeline};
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
    /// Files that came in its place and were not listened to yet: once they
    /// are, it is looked for in them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waits_for: Vec<String>,
    /// Files that came later still and were not listened to yet: in them it is
    /// known only with a word beside it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub looks_in: Vec<String>,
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
    fn words(&self, media: &str) -> Result<Option<Rc<[Said]>>>;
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

/// Of what plays a place: the clip that was meant, or the part behind when it
/// was cut there, and then the nearest to where it was. `parts`: the ids it has
/// got by being cut in this edit, its own first.
fn nearest<'t>(found: Vec<(bool, &'t Clip, Time)>, parts: &[String], last: Time) -> Result<Option<(&'t Clip, Time)>> {
    let mut best: Option<((bool, bool, Time, Time), &Clip)> = None;
    for (ends, c, at) in found {
        // Of two parts, the one that ends on it does not show it.
        let rank = (!parts.contains(&c.id), ends, at.max(last).minus(at.min(last))?, at);
        if best.as_ref().is_none_or(|b| rank < b.0) {
            best = Some((rank, c));
        }
    }
    Ok(best.map(|(rank, c)| (c, rank.3)))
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

/// Why a moment is not found.
struct Lost {
    why: String,
    /// Files to listen to first: that may be the take, and that came later.
    unheard: [Vec<String>; 2],
}

/// A moment as it is found now, or why it is not.
type Found = std::result::Result<(Time, Follows), Lost>;

fn lost(why: String) -> Result<Found> {
    Ok(Err(Lost { why, unheard: Default::default() }))
}

/// Look for what a moment follows. `was`: the clips before the edit.
fn find(tl: &Timeline, was: &[Clip], m: &Moment, follows: &Follows, parts: &[String], heard: &dyn Heard) -> Result<Found> {
    match follows {
        Follows::Cut { clip, edge } => match tl.clips.iter().find(|c| c.id == *clip) {
            Some(c) => Ok(Ok((if *edge == Edge::Start { c.start } else { end(c)? }, follows.clone()))),
            None => lost(format!("clip {clip:?} is gone")),
        },
        Follows::Source { clip, media, source } => {
            // A picture made again shows at a place what the one before showed there.
            let again = tl.clips.iter().find(|c| c.id == *clip && c.media != *media && c.stream == Stream::Video && !c.holds() && !c.still);
            if let Some(c) = again {
                let (first, last) = timeline::source_range(tl, c)?;
                if *source < first || last < *source {
                    return lost(format!("clip {clip:?} has another file now and does not play {source} s of it"));
                }
                return Ok(Ok((c.shows_at(*source)?, Follows::Source { clip: clip.clone(), media: c.media.clone(), source: *source })));
            }
            let mut found = Vec::new();
            // Another sound of the same kind that itself hangs on a moment is none to go over to.
            let hangs = |c: &Clip| c.id != *clip && c.sound.as_ref().is_some_and(|s| s.start_on.is_some());
            for c in tl.clips.iter().filter(|c| c.media == *media && !c.holds() && !c.still && !hangs(c)) {
                let (first, last) = timeline::source_range(tl, c)?;
                if first <= *source && *source <= last {
                    // The end of what it plays is shown by what goes on from there, when something does.
                    let ends = *source == if c.backwards() { first } else { last };
                    found.push((ends, c, c.shows_at(*source)?));
                }
            }
            match nearest(found, parts, m.at)? {
                Some((c, at)) => Ok(Ok((at, Follows::Source { clip: c.id.clone(), media: media.clone(), source: *source }))),
                None => lost(format!("no clip plays {source} s of {:?}", heard.name(media))),
            }
        }
        Follows::Word { text, clip, track, media, from, until, edge, before, after, nth, of } => {
            let sounds = || tl.clips.iter().filter(|c| c.stream == Stream::Audio);
            // The very clip has another file now: that is the take, whatever else plays the old one.
            let retaken = sounds().any(|c| c.id == *clip && c.media != *media);
            let mut found = Vec::new();
            for c in sounds().filter(|c| c.media == *media && !retaken) {
                if let Some(span) = plays_word(tl, c, *from, *until)? {
                    found.push((false, c, edge_of(span, *edge)));
                }
            }
            if let Some((c, at)) = nearest(found, parts, m.at)? {
                let mut now = follows.clone();
                if let Follows::Word { clip, track, .. } = &mut now {
                    (*clip, *track) = (c.id.clone(), c.track);
                }
                return Ok(Ok((at, now)));
            }
            if !retaken && sounds().any(|c| c.media == *media) {
                return lost(format!("the word {text:?} was cut out"));
            }
            // Another take: the clip of that name, or what came to its track. What was there
            // all along says the word in a sentence of its own.
            let named = sounds().any(|c| c.id == *clip);
            let came = |c: &&Clip| if named { c.id == *clip } else { c.track == *track && (m.waits_for.contains(&c.media) || m.looks_in.contains(&c.media) || !was.iter().any(|b| b.media == c.media)) };
            // Put there by the edit that took the old one away, it is the take. What comes
            // later may be anything, and is known by the words beside it.
            let take = |c: &Clip| named || !m.lost || m.waits_for.contains(&c.media);
            let (mut all, mut unheard): (Vec<(usize, Place)>, Vec<&Clip>) = (Vec::new(), Vec::new());
            for c in sounds().filter(came) {
                let Some(words) = heard.words(&c.media)? else {
                    unheard.push(c);
                    continue;
                };
                for p in places(tl, c, &words, &plain(text))? {
                    // The word right beside it says twice as much as the one after that.
                    let like = |a: &[String], b: &[String]| a.iter().zip(b).enumerate().filter(|(_, (a, b))| a == b).map(|(i, _)| NEAR - i).sum::<usize>();
                    let alike = like(&p.before, before) + like(&p.after, after);
                    if take(c) || alike >= NEAR {
                        all.push((alike, p));
                    }
                }
            }
            let best = all.iter().map(|(n, _)| *n).max().unwrap_or(0);
            if let Some(c) = unheard.first().filter(|_| best < NEAR) {
                let why = format!("{:?} was not listened to yet: call transcribe with media {}, and then any edit, or set_moment, finds the word {text:?}", heard.name(&c.media), c.media);
                return Ok(Err(Lost { why, unheard: [true, false].map(|now| {
                    let files: BTreeSet<String> = unheard.iter().filter(|c| take(c) == now).map(|c| c.media.clone()).collect();
                    files.into_iter().collect()
                }) }));
            }
            if best >= NEAR {
                // Of several, one that has no more than a word farther off in common is not known by it.
                all.retain(|(n, _)| *n == best);
                let one = &all[0].1.clip.id;
                // All are alike, and it is said as often as before: the same one of them.
                if all.len() > 1 && all.iter().all(|(_, p)| p.clip.id == *one && p.of == *of as usize) && all.iter().any(|(_, p)| p.nth == *nth as usize) {
                    all.retain(|(_, p)| p.nth == *nth as usize);
                }
            }
            match all.len() {
                0 => {
                    // A longer take in a clip as long as before: it is there, and not played.
                    for c in sounds().filter(came) {
                        let words = heard.words(&c.media)?;
                        if let Some(w) = words.iter().flat_map(|w| w.iter()).find(|w| plain(&w.text) == plain(text)) {
                            let (first, last) = timeline::source_range(tl, c)?;
                            return lost(format!("the word {text:?} is said at {:.3} s of {:?}, and clip {:?} plays {:.3} s to {:.3} s of it: move its edge with trim_clip", w.from.as_f64(), heard.name(&c.media), c.id, first.as_f64(), last.as_f64()));
                        }
                    }
                    lost(format!("the word {text:?} is not said in what came in its place"))
                }
                1 => Ok(Ok(all.remove(0).1.follows(text.clone(), *edge))),
                n => {
                    all.sort_by_key(|(_, p)| p.span);
                    let at: Vec<String> = all.iter().take(4).map(|(_, p)| format!("{:.3} s", p.span.0.as_f64())).collect();
                    lost(format!("the word {text:?} fits at {n} places ({}); say which with set_moment and nth", at.join(", ")))
                }
            }
        }
    }
}

/// The moments where they are now, in the middle of an edit or at its end.
/// `was`: the state before the edit, `done`: what it did so far, as stored.
/// With each that is not found, why.
fn now(was: &State, state: &State, done: &[Op], heard: &dyn Heard) -> Result<Vec<(Moment, Option<String>)>> {
    let mut all = state.moments.clone();
    // A clip keeps its name in its first part: its end goes to the part behind.
    let mut cuts: Vec<(String, String, Edge)> = was.moments.iter().filter_map(cut).collect();
    let end_of = |cuts: &mut Vec<(String, String, Edge)>, from: &str, to: &str| cuts.iter_mut().filter(|(_, clip, edge)| *edge == Edge::End && clip == from).for_each(|c| c.1 = to.into());
    for op in done {
        match op {
            Op::SetMoment { id, found: Some(m), .. } => {
                cuts.retain(|c| c.0 != *id);
                cuts.extend(cut(m));
            }
            Op::SplitClip { id, new_id: Some(new), .. } => end_of(&mut cuts, id, new),
            Op::JoinClips { id, next, .. } => end_of(&mut cuts, next, id),
            _ => {}
        }
    }
    for m in &mut all {
        if let (Some(Follows::Cut { clip, .. }), Some(c)) = (&mut m.follows, cuts.iter().find(|c| c.0 == m.id)) {
            clip.clone_from(&c.1);
        }
    }
    let Some(tl) = &state.timeline else { return Ok(all.into_iter().map(|m| (m, None)).collect()) };
    let clips = was.timeline.as_ref().map_or(&[][..], |t| &t.clips);
    let mut out = Vec::with_capacity(all.len());
    for mut m in all {
        let mut why = None;
        if let Some(follows) = &m.follows {
            // A time that cannot be worked out is no reason to refuse every edit from then on.
            let found = find(tl, clips, &m, follows, &parts_of(&m, done), heard).and_then(|f| f.map(|(at, f)| Ok((key_time(at)?, f))).map_or_else(|e| Ok(Err(e)), |ok: Result<_>| ok.map(Ok)));
            match found {
                Ok(Ok((at, follows))) => m = Moment { at, follows: Some(follows), lost: false, waits_for: Vec::new(), looks_in: Vec::new(), id: m.id },
                Ok(Err(l)) => {
                    m.lost = true;
                    [m.waits_for, m.looks_in] = l.unheard;
                    why = Some(l.why);
                }
                Err(e) => {
                    m.lost = true;
                    why = Some(e.message);
                }
            }
        }
        out.push((m, why));
    }
    Ok(out)
}

/// The clip a moment is in, and those cut off it since that was said.
fn parts_of(m: &Moment, done: &[Op]) -> Vec<String> {
    let (Some(Follows::Word { clip, .. }) | Some(Follows::Source { clip, .. }) | Some(Follows::Cut { clip, .. })) = &m.follows else { return Vec::new() };
    let mut out = vec![clip.clone()];
    let since = done.iter().rposition(|op| matches!(op, Op::SetMoment { id, .. } if *id == m.id)).map_or(0, |i| i + 1);
    for op in &done[since..] {
        if let Op::SplitClip { id, new_id: Some(new), .. } = op {
            if out.contains(id) {
                out.push(new.clone());
            }
        }
    }
    out
}

fn cut(m: &Moment) -> Option<(String, String, Edge)> {
    match &m.follows {
        Some(Follows::Cut { clip, edge }) => Some((m.id.clone(), clip.clone(), *edge)),
        _ => None,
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
    let moment = Moment { id: id.clone(), at: key_time(at)?, follows, lost: false, waits_for: Vec::new(), looks_in: Vec::new() };
    Ok(Some(put(moment)))
}

/// The op that keeps a moment as it is.
pub(crate) fn put(moment: Moment) -> Op {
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
    for c in clips {
        match heard.words(&c.media)? {
            Some(words) => all.extend(places(tl, c, &words, &text)?),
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
            for s in state.layers.iter_mut().filter_map(Layer::staging_mut) {
                [&mut s.start_on, &mut s.end_on].into_iter().filter(|on| this(on)).for_each(|on| *on = None);
            }
            for s in state.timeline.iter_mut().flat_map(|t| &mut t.clips).filter_map(|c| c.sound.as_mut()).filter(|s| this(&s.start_on)) {
                s.start_on = None;
            }
            lanes(state, |lane, _| {
                lane.keys.iter_mut().filter(|k| this(&k.on)).for_each(|k| k.on = None);
                Ok(())
            })?;
            Ok((op.clone(), patch(state, &was).expect("a moment is gone")))
        }
        Op::FollowMoments { patch: to } => {
            let next = crate::history::patched(state, to)?;
            only_times(state, &next)?;
            let was = std::mem::replace(state, next);
            let back = patch(state, &was).ok_or_else(|| invalid("follow_moments changes nothing"))?;
            Ok((op.clone(), back))
        }
        _ => unreachable!("an op of moments"),
    }
}

/// A file from somebody else is played again too: nothing but moments, ties and
/// the times that hang on them may differ, and those are held to the rules.
fn only_times(a: &State, b: &State) -> Result<()> {
    let unfit = || invalid("follow_moments changes what no moment moves");
    let hung: BTreeSet<String> = ties(a).into_keys().chain(ties(b).into_keys()).collect();
    let ending: BTreeSet<&str> = a.layers.iter().chain(&b.layers).filter(|l| l.staging().is_some_and(|s| s.end_on.is_some())).map(Layer::id).collect();
    let bare = |s: &State| -> Result<State> {
        let mut s = s.clone();
        s.moments.clear();
        for l in s.layers.iter_mut().filter_map(Layer::staging_mut) {
            (l.start, l.start_on) = (Time::ZERO, None);
        }
        for l in s.layers.iter_mut().filter(|l| ending.contains(l.id())) {
            // A title from somebody else can stand in the place of one that had an end.
            if let Some(l) = l.staging_mut() {
                (l.duration, l.end_on) = (None, None);
            }
        }
        for t in s.timeline.iter_mut() {
            for c in t.clips.iter_mut().filter(|c| hung.contains(&c.id)) {
                c.start = Time::ZERO;
                c.sound.iter_mut().for_each(|s| s.start_on = None);
            }
            // One that went past another has another place among them.
            t.clips.sort_by(|x, y| x.id.cmp(&y.id));
        }
        lanes(&mut s, |lane, _| {
            lane.keys.clear();
            Ok(())
        })?;
        Ok(s)
    };
    if bare(a)? != bare(b)? {
        return Err(unfit());
    }
    let all = |s: &State| {
        let mut out: Vec<Vec<Keyframe>> = Vec::new();
        let mut s = s.clone();
        s.timeline.iter_mut().for_each(|t| t.clips.sort_by(|x, y| x.id.cmp(&y.id)));
        lanes(&mut s, |lane, _| {
            out.push(std::mem::take(&mut lane.keys));
            Ok(())
        })?;
        Ok::<_, Error>(out)
    };
    for (a, b) in all(a)?.iter().zip(&all(b)?) {
        let what = |k: &Keyframe| (k.value, k.ease);
        let mut left: Vec<_> = a.iter().map(what).collect();
        let kept = a.len() == b.len() && (a.iter().map(what).eq(b.iter().map(what)) || b.iter().all(|k| left.iter().position(|l| *l == what(k)).map(|i| left.swap_remove(i)).is_some()));
        if !kept || !b.is_sorted_by(|x, y| x.at < y.at) {
            return Err(unfit());
        }
    }
    b.layers.iter().try_for_each(crate::staging::check)?;
    if b.timeline.iter().any(|t| t.clips.iter().any(|c| c.start.is_negative() || c.sound.as_ref().is_some_and(|s| s.start_on.is_some()) && !free(t, c, c.start))) {
        return Err(unfit());
    }
    if b.moments.len() > MOST || !b.moments.is_sorted_by(|x, y| x.id < y.id) || b.moments.iter().any(|m| m.at.is_negative()) {
        return Err(unfit());
    }
    Ok(())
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
        if let Layer::Vector(crate::contract::Vector { figure: Some(f), .. }) = l {
            f.keyframes.iter_mut().chain(f.parts.values_mut().flat_map(|p| &mut p.keyframes)).try_for_each(|lane| each(lane, from))?;
        }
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

/// How long a layer that begins at `from` stays until its end is where the tie
/// says. `None`: that is not after its start.
pub(crate) fn lasts(state: &State, tie: &Tie, from: Time) -> Result<Option<Time>> {
    Ok(Some(key_time(when(state, tie)?.minus(from)?)?).filter(|d| d.is_positive()))
}

/// Why a layer can't end there.
fn backwards(state: &State, id: &str, from: Time, tie: &Tie) -> Result<Error> {
    Ok(invalid(format!("layer {id:?} begins at {from} s and would end at {} s, where the moment {:?} puts its end: an end comes after the start. Move the start too, give end another offset, or take the end off the moment with end_on null", when(state, tie)?, tie.moment)))
}

/// Whether the end of a layer hung on this before the edit already, and it is as long as it was then.
fn hung_before(before: &State, id: &str, s: &crate::staging::Staging, tie: &Tie) -> bool {
    let old = before.layers.iter().find(|b| b.id() == id).and_then(Layer::staging);
    s.duration.is_some() && old.is_some_and(|o| o.end_on.as_ref() == Some(tie) && o.duration == s.duration && o.start_on == s.start_on && (s.start_on.is_some() || o.start == s.start))
}

/// The key of a lane whose keys count from `from`.
fn key(state: &State, tie: &Tie, from: Time) -> Result<Time> {
    key_time(when(state, tie)?.minus(from)?)
}

/// The state as it would be were nothing more to come in the batch.
fn by_now(was: &State, state: &State, done: &[Op], heard: &dyn Heard) -> Result<State> {
    let moments = now(was, state, done, heard)?.into_iter().map(|m| m.0).collect();
    let mut there = State { moments, ..state.clone() };
    hang(&mut there, was, &mut Vec::new())?;
    Ok(there)
}

/// The op with the times its ties say, and with a tie for a time that was
/// changed by hand and hangs on one. `None`: neither is in it.
///
/// The times are those of this place in the batch: what came before may have
/// moved a moment.
pub(crate) fn timed(was: &State, state: &State, done: &[Op], op: &Op, heard: &dyn Heard) -> Result<Option<Op>> {
    let keys = |l: &Keyframes| l.keys.iter().any(|k| k.on.is_some());
    let has = match op {
        Op::SetLayer { start, start_on, duration, end_on, .. } => start.is_some() || start_on.is_some() || duration.is_some() || end_on.is_some(),
        Op::AddText { start_on, end_on, .. } | Op::AddVector { start_on, end_on, .. } => start_on.is_some() || end_on.is_some(),
        Op::SetSound { start_on, .. } => start_on.is_some(),
        Op::SetKeyframe { on, layer, .. } => on.is_some() || state.layers.iter().any(|l| layer.as_deref() == Some(l.id()) && l.staging().is_some_and(|s| s.end_on.is_some())),
        Op::SetKeyframes { keys, .. } => keys.iter().any(|k| k.on.is_some()),
        Op::SetGroup { keyframes, .. } | Op::AddEffect { keyframes, .. } => keyframes.iter().any(keys),
        Op::MoveKeyframe { .. } => !state.moments.is_empty(),
        _ => false,
    };
    if !has {
        return Ok(None);
    }
    // As it will be at the end, were this the last op; keys are still named by where they are now.
    let known;
    let old = state;
    let state = if state.moments.is_empty() || done.is_empty() {
        state
    } else {
        known = by_now(was, state, done, heard)?;
        &known
    };
    let lane = |clip: &Option<String>, of: &Option<String>, property: Animated, effect: &Option<String>, param: Option<EffectParam>| {
        let all = match (clip, of) {
            (Some(id), _) => old.timeline.iter().flat_map(|t| &t.clips).find(|c| c.id == *id).map(|c| &c.keyframes),
            (_, Some(id)) => old.layers.iter().find(|l| l.id() == id).and_then(Layer::staging).map(|s| &s.keyframes),
            _ => None,
        };
        all.into_iter().flatten().find(|l| (l.property, &l.effect, l.param) == (property, effect, param))
    };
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
    // A layer whose end hangs is as long as it will be, not as long as it was before this edit.
    let ends = |id: &str| layer(id).filter(|l| l.staging().is_some_and(|s| s.end_on.is_some()));
    if let Op::MoveKeyframe { layer: Some(id), to, .. } = op {
        ends(id).map_or(Ok(()), |l| crate::staging::on_layer(l, *to))?;
    }
    let mut made = op.clone();
    match &mut made {
        Op::SetLayer { layer: id, start: at, start_on: on, duration, end_on, .. } => {
            let own = layer(id);
            let had = own.and_then(Layer::staging);
            // Moved by hand each stays on its moment, at another distance.
            match (&*on, *at) {
                (Some(Some(tie)), _) => *at = Some(start(state, tie)?),
                (None, Some(at)) => {
                    if let Some(tie) = had.and_then(|s| s.start_on.clone()) {
                        *on = Some(Some(moved(state, tie, at)?));
                    }
                }
                _ => {}
            }
            let from = at.or_else(|| own.and_then(Layer::time).map(|t| t.0)).unwrap_or(Time::ZERO);
            match (&*end_on, had.and_then(|s| s.end_on.clone()), *duration) {
                // Where that is before the start is judged once the edit is done: what comes later in it may move either.
                (Some(Some(tie)), ..) => {
                    if let Some(d) = lasts(state, tie, from)? {
                        *duration = Some(Some(d));
                    }
                }
                (None, Some(tie), Some(Some(d))) => *end_on = Some(Some(moved(state, tie, from.plus(d)?)?)),
                (None, Some(_), Some(None)) => *end_on = Some(None),
                // Its start alone: its end stays where it hangs.
                (None, Some(tie), None) if at.is_some() => {
                    *duration = lasts(state, &tie, from)?.map(Some);
                    *end_on = Some(Some(tie));
                }
                _ => {}
            }
        }
        Op::AddText { start: at, start_on, duration, end_on, .. } | Op::AddVector { start: at, start_on, duration, end_on, .. } => {
            if let Some(tie) = start_on {
                *at = start(state, tie)?;
            }
            if let Some(tie) = end_on {
                *duration = lasts(state, tie, *at)?;
            }
        }
        Op::SetSound { start: at, start_on: Some(tie), .. } => *at = Some(start(state, tie)?),
        Op::SetKeyframe { clip, layer, property, effect, param, at, on: Some(tie), .. } => {
            // One that hangs there already is the one that is meant.
            let there = lane(clip, layer, *property, effect, *param).and_then(|l| l.keys.iter().find(|k| k.on.as_ref() == Some(tie)));
            *at = there.map_or_else(|| key(state, tie, from(clip, layer)), |k| Ok(k.at))?;
        }
        Op::SetKeyframe { .. } => {}
        Op::SetKeyframes { clip, layer, keys: all, .. } => keys(all, from(clip, layer))?,
        Op::SetGroup { keyframes, .. } => keyframes.iter_mut().try_for_each(|l| keys(&mut l.keys, Time::ZERO))?,
        Op::AddEffect { clip, layer, keyframes, .. } => {
            let from = from(clip, layer);
            keyframes.iter_mut().try_for_each(|l| keys(&mut l.keys, from))?;
        }
        Op::MoveKeyframe { clip, layer: of, property, effect, param, from: old, to } => {
            let lane = lane(clip, of, *property, effect, *param);
            let Some(lane) = lane else { return Ok(None) };
            let Some(tie) = lane.keys.iter().find(|k| k.at == *old).and_then(|k| k.on.clone()) else { return Ok(None) };
            let mut keys = lane.keys.clone();
            let tie = moved(state, tie, to.plus(from(clip, of))?)?;
            keys.iter_mut().filter(|k| k.at == *old).for_each(|k| (k.at, k.on) = (*to, Some(tie.clone())));
            made = Op::SetKeyframes { clip: clip.clone(), layer: of.clone(), property: *property, effect: effect.clone(), param: *param, keys, part: None, repeat: None };
        }
        _ => return Ok(None),
    }
    if let Op::SetKeyframe { clip, layer: Some(id), property, effect, param, at, .. } = &made {
        let new = lane(clip, &Some(id.clone()), *property, effect, *param).is_none_or(|l| l.keys.iter().all(|k| k.at != *at));
        ends(id).filter(|_| new).map_or(Ok(()), |l| crate::staging::on_layer(l, *at))?;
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

/// The layers with parts that move.
fn figures(state: &State) -> impl Iterator<Item = (&Layer, &crate::figure::Figure)> {
    state.layers.iter().filter_map(|l| if let Layer::Vector(v) = l { Some((l, v.figure.as_ref()?)) } else { None })
}

/// How many times hang on a moment.
pub(crate) fn count(state: &State, id: &str) -> usize {
    let this = |t: &Option<Tie>| t.as_ref().is_some_and(|t| t.moment == id);
    let layers = state.layers.iter().filter_map(Layer::staging);
    let starts: usize = layers.clone().map(|s| usize::from(this(&s.start_on)) + usize::from(this(&s.end_on))).sum();
    let clips = state.timeline.iter().flat_map(|t| &t.clips).flat_map(|c| &c.keyframes);
    let all = layers.flat_map(|s| &s.keyframes).chain(clips).chain(state.layer_groups.iter().flat_map(|g| &g.keyframes));
    let of_parts: usize = figures(state).flat_map(|(_, f)| f.lanes()).map(|(_, l)| l.keys.iter().filter(|k| this(&k.on)).count()).sum();
    let sounds = state.timeline.iter().flat_map(|t| &t.clips).filter(|c| c.sound.as_ref().is_some_and(|s| this(&s.start_on))).count();
    starts + of_parts + sounds + all.flat_map(|l| &l.keys).filter(|k| this(&k.on)).count()
}

/// Where everything that hangs on each moment is in the film.
fn hanging(state: &State) -> BTreeMap<&str, Vec<(String, Time)>> {
    let mut out: BTreeMap<&str, Vec<(String, Time)>> = BTreeMap::new();
    let lane = |of: &str, id: &str, from: Time, lanes: &[Keyframes]| -> Vec<(String, String, Time)> {
        let mut found = Vec::new();
        for l in lanes {
            for (i, k) in l.keys.iter().enumerate() {
                if let (Some(tie), Ok(at)) = (&k.on, from.plus(k.at)) {
                    found.push((tie.moment.clone(), format!("{of} {id} {:?} {:?} {:?} {i}", l.property, l.effect, l.param), at));
                }
            }
        }
        found
    };
    let mut all = Vec::new();
    for (l, f) in figures(state) {
        let from = l.time().map_or(Time::ZERO, |t| t.0);
        for (part, keys) in f.lanes() {
            all.extend(lane("part", &format!("{} {part:?}", l.id()), from, std::slice::from_ref(keys)));
        }
    }
    for l in &state.layers {
        let Some(s) = l.staging() else { continue };
        if let Some(tie) = &s.start_on {
            all.push((tie.moment.clone(), format!("layer {}", l.id()), s.start));
        }
        if let (Some(tie), Some(Ok(end))) = (&s.end_on, s.duration.map(|d| s.start.plus(d))) {
            all.push((tie.moment.clone(), format!("end of layer {}", l.id()), end));
        }
        all.extend(lane("layer", l.id(), l.time().map_or(Time::ZERO, |t| t.0), &s.keyframes));
    }
    for c in state.timeline.iter().flat_map(|t| &t.clips) {
        if let Some(tie) = c.sound.as_ref().and_then(|s| s.start_on.as_ref()) {
            all.push((tie.moment.clone(), format!("clip {}", c.id), c.start));
        }
        all.extend(lane("clip", &c.id, c.start, &c.keyframes));
    }
    for g in &state.layer_groups {
        all.extend(lane("group", &g.group, Time::ZERO, &g.keyframes));
    }
    for m in &state.moments {
        out.insert(&m.id, Vec::new());
    }
    for (moment, name, at) in all {
        if let Some((id, _)) = out.get_key_value(moment.as_str()).map(|(k, v)| (*k, v.len())) {
            out.entry(id).or_default().push((name, at));
        }
    }
    out
}

/// What follows from an op that moves whole parts of the film, `before` it and
/// `after`: a moment that follows nothing goes along when all that hangs on it
/// did, and a layer that was trimmed stays where it was trimmed to.
pub(crate) fn along(was: &State, before: &State, after: &State, done: &[Op], op: &Op, heard: &dyn Heard) -> Result<Vec<Op>> {
    let mut out = Vec::new();
    match op {
        Op::SetSpeed { push: true, .. } | Op::MoveGroup { .. } => {
            let (then, there) = (hanging(before), hanging(after));
            for m in after.moments.iter().filter(|m| m.follows.is_none() || m.lost) {
                let (Some(a), Some(b)) = (then.get(m.id.as_str()), there.get(m.id.as_str())) else { continue };
                let by: BTreeSet<Time> = a.iter().zip(b).filter_map(|(a, b)| b.1.minus(a.1).ok()).collect();
                let same = !a.is_empty() && a.iter().map(|x| &x.0).eq(b.iter().map(|x| &x.0));
                if let (true, 1, Some(by)) = (same, by.len(), by.first().filter(|by| !by.is_zero())) {
                    out.push(put(Moment { at: key_time(m.at.plus(*by)?)?.max(Time::ZERO), ..m.clone() }));
                }
            }
        }
        Op::TrimGroup { edge, .. } => {
            let moments = now(was, after, done, heard)?;
            for l in &after.layers {
                let Some(s) = l.staging() else { continue };
                let Some(old) = before.layers.iter().find(|b| b.id() == l.id()).and_then(Layer::staging) else { continue };
                let place = |s: &crate::staging::Staging| -> Result<Option<Time>> { match edge {
                    Edge::Start => Ok(Some(s.start)),
                    Edge::End => s.duration.map(|d| s.start.plus(d)).transpose(),
                }};
                let (Some(tie), Some(at)) = (if *edge == Edge::Start { &s.start_on } else { &s.end_on }, place(s)?) else { continue };
                let Some((m, _)) = moments.iter().find(|(m, _)| m.id == tie.moment) else { continue };
                let new = Tie { offset: at.minus(m.at)?, ..tie.clone() };
                if place(old)? == Some(at) || new == *tie {
                    continue;
                }
                let (start_on, end_on) = if *edge == Edge::Start { (Some(Some(new)), None) } else { (None, Some(Some(new))) };
                out.push(Op::SetLayer { layer: l.id().into(), start: None, start_on, duration: None, end_on, anchor: None, below_track: None, hidden: None, locked: None, group: None, blend: None, follow: None, index: None });
            }
        }
        _ => {}
    }
    Ok(out)
}

/// Moments that each get a note of their own. More of them share one: a film cut to music has hundreds.
const TOLD: usize = 3;

/// Several moments in a few words.
fn several(ids: &[&str]) -> String {
    format!("{} moments ({:?} and {} more)", ids.len(), ids[0], ids.len() - 1)
}

/// Everything where its moment says, at the end of an edit that made `after`
/// of `before` with `done`: the op that does it, if anything is to be done,
/// and what to tell of it.
pub(crate) fn follow(before: &State, after: &State, done: &[Op], heard: &dyn Heard) -> Result<(Option<Op>, Vec<String>)> {
    let mut there = after.clone();
    let (mut notes, mut lost, mut stay) = (Vec::new(), Vec::new(), Vec::new());
    there.moments.clear();
    for (m, why) in now(before, after, done, heard)? {
        let old = after.moments.iter().find(|o| o.id == m.id);
        if let Some(why) = why.filter(|_| old.is_none_or(|o| !o.lost || (&o.waits_for, &o.looks_in) != (&m.waits_for, &m.looks_in))) {
            lost.push((m.id.clone(), why, m.at));
        }
        if let (Some(Follows::Source { media: was, .. }), Some(Follows::Source { media, clip, source })) = (old.and_then(|o| o.follows.as_ref()), &m.follows) {
            if was != media {
                stay.push((m.id.clone(), *source, clip.clone()));
            }
        }
        there.moments.push(m);
    }
    if lost.len() > TOLD {
        let ids: Vec<&str> = lost.iter().map(|l| l.0.as_str()).collect();
        let mut whys: Vec<&str> = Vec::new();
        for (_, why, _) in &lost {
            if !whys.contains(&why.as_str()) {
                whys.push(why);
            }
        }
        let more = whys.len().saturating_sub(TOLD);
        let why = whys[..whys.len() - more].join("; ") + &if more > 0 { format!("; and {more} more reasons") } else { String::new() };
        notes.push(format!("{} are lost: {why}. They stay where they were, with what hangs on them; project_status with detail full has them all", several(&ids)));
    } else {
        notes.extend(lost.iter().map(|(id, why, at)| format!("moment {id:?} is lost: {why}. It stays at {at} s, with what hangs on it")));
    }
    let mut clips: Vec<&str> = stay.iter().map(|(_, _, clip)| clip.as_str()).collect();
    clips.sort_unstable();
    clips.dedup();
    for clip in clips {
        let of: Vec<_> = stay.iter().filter(|s| s.2 == clip).collect();
        if of.len() > TOLD {
            let ids: Vec<&str> = of.iter().map(|s| s.0.as_str()).collect();
            notes.push(format!("{} stay at their seconds of clip {clip:?}, which has another file now: look whether those are still the places", several(&ids)));
        } else {
            notes.extend(of.iter().map(|(id, source, clip)| format!("moment {id:?} stays at {source} s of clip {clip:?}, which has another file now: look whether that is still the place")));
        }
    }
    hang(&mut there, before, &mut notes)?;
    // An end that was asked for in this edit, and not only taken along.
    for l in &there.layers {
        let Some((s, tie)) = l.staging().and_then(|s| Some((s, s.end_on.as_ref()?))) else { continue };
        let asked = |op: &Op| match op {
            Op::SetLayer { layer: id, end_on: Some(Some(_)), .. } | Op::AddText { id: Some(id), end_on: Some(_), .. } | Op::AddVector { id: Some(id), end_on: Some(_), .. } => id == l.id(),
            _ => false,
        };
        // One made again, as those of a graph are, is not asked for anew.
        if lasts(&there, tie, s.start)?.is_none() && done.iter().any(asked) && !hung_before(before, l.id(), s, tie) {
            return Err(backwards(&there, l.id(), s.start, tie)?);
        }
    }
    // One added with an end it could not have, that let go of it: nobody said how long it is.
    let mut never: BTreeSet<&str> = BTreeSet::new();
    for op in done {
        match op {
            Op::AddText { id: Some(id), duration, end_on, .. } | Op::AddVector { id: Some(id), duration, end_on, .. } if duration.is_none() && end_on.is_some() => never.insert(id),
            Op::AddText { id: Some(id), .. } | Op::AddVector { id: Some(id), .. } | Op::SetLayer { layer: id, duration: Some(_), .. } => never.remove(id.as_str()),
            _ => false,
        };
    }
    if let Some(l) = there.layers.iter().find(|l| never.contains(l.id()) && l.staging().is_some_and(|s| s.end_on.is_none() && s.duration.is_none())) {
        return Err(invalid(format!("layer {:?} was added with an end on a moment that was not after its start, and came off it in the same edit: an end comes after the start. Give it a duration", l.id())));
    }
    // What moves with a moment does not carry one: each would wait for the other.
    let tied = ties(&there);
    for m in there.moments.iter().filter(|m| !m.lost) {
        let (Some(Follows::Word { clip, .. }) | Some(Follows::Source { clip, .. }) | Some(Follows::Cut { clip, .. })) = &m.follows else { continue };
        if let Some(Tied(_, tie, _)) = tied.get(clip) {
            return Err(invalid(format!("moment {:?} follows the sound {clip:?}, which itself hangs on the moment {:?}: let both hang on what is in the picture, or give the sound a start in seconds", m.id, tie.moment)));
        }
    }
    let was: BTreeMap<&str, Time> = before.moments.iter().map(|m| (m.id.as_str(), m.at)).collect();
    let moved: Vec<(&Moment, Time)> = there.moments.iter().filter_map(|m| was.get(m.id.as_str()).filter(|at| **at != m.at).map(|at| (m, *at))).collect();
    if moved.len() > TOLD {
        let by = moved.iter().map(|(m, old)| m.at.minus(*old)).collect::<Result<BTreeSet<Time>>>()?;
        let by = match (by.first(), by.last()) {
            (Some(least), Some(most)) if least != most => format!("by {least} to {most} s"),
            (Some(by), _) => format!("by {by} s"),
            _ => String::new(),
        };
        let ids: Vec<&str> = moved.iter().map(|(m, _)| m.id.as_str()).collect();
        let hung: usize = hanging(&there).iter().filter(|(id, _)| ids.contains(id)).map(|(_, all)| all.len()).sum();
        notes.push(format!("{} moved {by}, and {hung} {} on them; project_status with detail full has them all", several(&ids), if hung == 1 { "time that hangs" } else { "times that hang" }));
    } else {
        for (m, old) in moved {
            let n = count(&there, &m.id);
            notes.push(format!("moment {:?} went from {old} s to {} s, and {n} {} on it", m.id, m.at, if n == 1 { "time that hangs" } else { "times that hang" }));
        }
    }
    // Only told: what can't be worked out for it is no reason to refuse the edit.
    notes.extend(left_behind(before, after, &there, done, heard).unwrap_or_default());
    for g in after.layer_groups.iter().filter(|g| crate::groups::around(after, Some(&g.group)).any(|g| g.locked)) {
        if there.layer_groups.iter().any(|n| n.group == g.group && n.keyframes != g.keyframes) {
            return Err(invalid(format!("group {:?} is locked; unlock it first with set_group", g.group)));
        }
    }
    let held: Vec<String> = done.iter().filter_map(|op| if let Op::MoveGroup { group, .. } = op { Some(group) } else { None }).filter(|group| {
        let mine = |l: &&Layer| crate::groups::of(l).is_some_and(|p| crate::groups::within(p, group)) && l.staging().is_some_and(|s| s.start_on.is_some() || s.end_on.is_some());
        after.layers.iter().filter(mine).any(|l| there.layers.iter().any(|n| n.id() == l.id() && n.time() != l.time()))
    }).map(|g| format!("{g:?}")).collect();
    if !held.is_empty() {
        notes.push(format!("group {} was moved, and layers in it that hang on a moment stay on it: move those with set_layer", held.join(", ")));
    }
    // Most edits move nothing: then there is nothing to compare in full.
    Ok((if there == *after { None } else { patch(after, &there) }, notes))
}

/// The layers that let go of their end in the edit that moved its moment: they end elsewhere than
/// where the moment is by now, which may not be what was meant.
fn left_behind(before: &State, after: &State, there: &State, done: &[Op], heard: &dyn Heard) -> Result<Vec<String>> {
    // One made anew, or given a length by hand, ends where it was asked to.
    let asked = |id: &str| done.iter().any(|op| matches!(op, Op::RemoveLayer { id: l } | Op::SetLayer { layer: l, duration: Some(_), end_on: None, .. } if l == id));
    let free = before.layers.iter().filter_map(|l| {
        let tie = l.staging()?.end_on.as_ref()?;
        let s = there.layers.iter().find(|n| n.id() == l.id())?.staging().filter(|s| s.end_on.is_none())?;
        Some((l.id(), tie, s.start, s.duration?))
    });
    let free: Vec<_> = free.filter(|(id, ..)| !asked(id)).collect();
    if free.is_empty() {
        return Ok(Vec::new());
    }
    // Where those would be that are gone.
    let gone = before.moments.iter().filter(|m| !after.moments.iter().any(|o| o.id == m.id)).cloned().collect();
    let gone = now(before, &State { moments: gone, ..after.clone() }, done, heard)?;
    let mut out = Vec::new();
    for (id, tie, start, d) in free {
        let Some(m) = there.moments.iter().chain(gone.iter().map(|g| &g.0)).find(|m| m.id == tie.moment && !m.lost) else { continue };
        let moved = before.moments.iter().any(|o| o.id == m.id && o.at != m.at);
        let (ends, would) = (start.plus(d)?, m.at.plus(tie.offset)?);
        if !moved || ends == would {
            continue;
        }
        let long = Some(would.minus(start)?).filter(|d| d.is_positive()).map_or(String::new(), |d| format!(". To end it at {would} s, where the moment puts its end now, give it duration {d}"));
        out.push(format!("layer {id:?} let go of the moment {:?} in the edit that moved it: it is {d} s long and ends at {ends} s{long}", tie.moment));
    }
    Ok(out)
}

/// Whether no other clip is on the track of `c` while it lasts from `start` on.
fn free(tl: &Timeline, c: &Clip, start: Time) -> bool {
    let Ok(until) = end(&Clip { start, ..c.clone() }) else { return false };
    tl.clips.iter().filter(|o| o.id != c.id && o.stream == c.stream && o.track == c.track).all(|o| o.start >= until || end(o).is_ok_and(|e| e <= start))
}

/// The sounds that hang on a moment: where each begins, and what it hangs on.
pub(crate) type Ties = BTreeMap<String, Tied>;

/// Where a sound begins, what it hangs on, and how long it is.
#[derive(PartialEq)]
pub(crate) struct Tied(Time, Tie, Time);

pub(crate) fn ties(state: &State) -> Ties {
    let clips = state.timeline.iter().flat_map(|t| &t.clips);
    clips.filter_map(|c| Some((c.id.clone(), Tied(c.start, c.sound.as_ref()?.start_on.clone()?, c.duration)))).collect()
}

/// A sound that an op put elsewhere stays on its moment, at the distance it has now. That is
/// measured once all is done that the op comes to, from where the moment is by then: one that
/// went along with the moment keeps its distance. `old`: the ties before the op. `cut`: it takes
/// time out of the film, and what is left of a sound it cut stays together.
pub(crate) fn retied(was: &State, old: &Ties, after: &State, done: &[Op], heard: &dyn Heard, cut: bool) -> Result<Option<Op>> {
    let mut new = ties(after);
    new.retain(|id, now| old.get(id).is_none_or(|was| (was.0, &was.1) != (now.0, &now.1) || cut && was.2 != now.2));
    if new.is_empty() {
        return Ok(None);
    }
    let moments = now(was, after, done, heard)?;
    let mut there = after.clone();
    for c in there.timeline.iter_mut().flat_map(|t| &mut t.clips).filter(|c| new.contains_key(&c.id)) {
        let Some(tie) = c.sound.as_mut().and_then(|s| s.start_on.as_mut()) else { continue };
        if let Some((m, _)) = moments.iter().find(|(m, _)| m.id == tie.moment) {
            tie.offset = c.start.minus(m.at)?;
        }
    }
    Ok(if there == *after { None } else { patch(after, &there) })
}

/// The clips that a lock keeps where they are.
fn locked_clips(state: &State) -> BTreeSet<String> {
    let Some(tl) = &state.timeline else { return BTreeSet::new() };
    let on_track = tl.clips.iter().filter(|c| c.stream == Stream::Audio && tl.audio_tracks.iter().any(|t| t.locked && t.track == c.track));
    let grouped = state.layer_groups.iter().filter(|g| g.locked).flat_map(|g| crate::footage::clips_in(state, &g.group));
    on_track.chain(grouped).map(|c| c.id.clone()).collect()
}

/// `before`: the film before the edit, so that nothing is said twice.
fn hang(state: &mut State, before: &State, notes: &mut Vec<String>) -> Result<()> {
    // A tie to what there is not, as in a clip put back from elsewhere, is none.
    let names: BTreeSet<String> = state.moments.iter().map(|m| m.id.clone()).collect();
    let none = |t: &Option<Tie>| t.as_ref().is_some_and(|t| !names.contains(&t.moment));
    for s in state.layers.iter_mut().filter_map(Layer::staging_mut) {
        [&mut s.start_on, &mut s.end_on].into_iter().filter(|on| none(on)).for_each(|on| *on = None);
    }
    lanes(state, |lane, _| {
        lane.keys.iter_mut().filter(|k| none(&k.on)).for_each(|k| k.on = None);
        Ok(())
    })?;
    let moments = State { layers: Vec::new(), layer_groups: Vec::new(), timeline: None, ..state.clone() };
    for l in &mut state.layers {
        let id = l.id().to_string();
        let Some(s) = l.staging_mut().filter(|s| s.start_on.is_some() || s.end_on.is_some()) else { continue };
        if let Some(tie) = &s.start_on {
            s.start = start(&moments, tie)?;
        }
        if let Some(tie) = &s.end_on {
            match lasts(&moments, tie, s.start)? {
                Some(d) => s.duration = Some(d),
                // It stays as long as it did, and is told of once.
                None => {
                    let stood = before.layers.iter().any(|b| b.id() == id && b.staging().is_some_and(|o| o.start == s.start));
                    if let (Some(d), false) = (s.duration, stood && hung_before(before, &id, s, tie) && when(before, tie).ok() == when(&moments, tie).ok()) {
                        notes.push(format!("layer {id:?} hangs with its end on moment {:?}, which would end it at {} s, not after its start at {} s: it stays {d} s long, as it was. Give it another end or start", tie.moment, when(&moments, tie)?, s.start));
                    }
                }
            }
        }
        let on = s.start_on.as_ref().or(s.end_on.as_ref()).map(|t| t.moment.clone()).unwrap_or_default();
        crate::staging::check(l).map_err(|e| Error::new(e.code, format!("layer {id:?}, which hangs on moment {on:?}: {}", e.message)))?;
    }
    let hung = ties(state);
    let locked = if hung.is_empty() { BTreeSet::new() } else { locked_clips(state) };
    let earlier = if hung.is_empty() { Ties::new() } else { ties(before) };
    // The sounds that hang on one, together: one may go where another was.
    if let Some(tl) = &mut state.timeline {
        for s in tl.clips.iter_mut().filter_map(|c| c.sound.as_mut()).filter(|s| none(&s.start_on)) {
            s.start_on = None;
        }
        let there = tl.clone();
        let tied = |c: &Clip| c.sound.as_ref().and_then(|s| s.start_on.clone());
        // Whether it was asked to go there before this edit, and has been told of then.
        let old_news = |c: &Clip, tie: &Tie, stays: Time| earlier.get(&c.id).is_some_and(|Tied(at, had, _)| *at == stays && had == tie && when(before, had).ok() == when(&moments, tie).ok());
        for c in tl.clips.iter_mut() {
            let Some(tie) = tied(c) else { continue };
            let at = when(&moments, &tie)?;
            let goes = at.max(Time::ZERO);
            if goes != c.start && locked.contains(&c.id) {
                if !old_news(c, &tie, c.start) {
                    notes.push(format!("the sound {:?} hangs on a moment and would go to {goes} s, but it is locked: it stays at {} s", c.id, c.start));
                }
                continue;
            }
            if at.is_negative() && !old_news(c, &tie, goes) {
                notes.push(format!("the sound {:?} hangs on a moment and would begin {} s before the film: it begins at 0 s, so it is late by that much", c.id, Time::ZERO.minus(at)?));
            }
            c.start = goes;
        }
        // One with no room there stays where it was.
        while let Some(i) = (0..tl.clips.len()).find(|i| tied(&tl.clips[*i]).is_some() && tl.clips[*i].start != there.clips[*i].start && !free(tl, &tl.clips[*i], tl.clips[*i].start)) {
            let stays = there.clips[i].start;
            let c = &mut tl.clips[i];
            if tied(c).is_some_and(|tie| old_news(c, &tie, stays)) {
                c.start = stays;
                continue;
            }
            notes.push(format!("the sound {:?} hangs on a moment and has no room at {} s on audio track {}, where another clip is: it stays at {} s. Give it a track of its own", c.id, c.start, c.track, there.clips[i].start));
            c.start = there.clips[i].start;
        }
        tl.clips.sort_by(|a, b| (a.stream, a.track, a.start, &a.id).cmp(&(b.stream, b.track, b.start, &b.id)));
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A stored step from somebody else that puts a title where a layer with a hanging end was.
    #[test]
    fn a_title_in_the_place_of_a_layer_that_ends_on_a_moment_is_refused() {
        let state: State = serde_json::from_value(serde_json::json!({
            "canvas": { "width": 64, "height": 36 }, "background": null,
            "timeline": { "frame_rate": "25", "audio_rate": 48000, "clips": [] },
            "moments": [{ "id": "m", "at": "3" }],
            "layers": [{ "kind": "vector", "id": "v", "svg": "s", "x": 0.0, "y": 0.0, "scale": 1.0, "opacity": 1.0, "paths": [], "start": "1", "duration": "2", "end_on": { "moment": "m" } }],
        })).unwrap();
        let mut title = state.clone();
        title.layers = vec![serde_json::from_value(serde_json::json!({ "id": "v", "text": "t", "font": "f", "size_px": 9.0, "x": 1.0, "y": 2.0, "align": "left", "color": "#010203", "opacity": 1.0, "tracking_px": 0.0 })).unwrap()];
        for (from, to) in [(&state, &title), (&title, &state)] {
            let e = apply(&mut from.clone(), &patch(from, to).unwrap()).unwrap_err();
            assert!(e.message.contains("changes what no moment moves"), "{}", e.message);
        }
    }
}
