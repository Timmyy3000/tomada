//! Picture and sound that belong together. Clips with one `link` are moved,
//! trimmed, cut, joined and removed as one: a new edit of one of them becomes
//! an edit of each, and those are what is stored. Replay and undo therefore
//! know nothing of links, and a clip gets one only when an edit asks for it.
//!
//! A link that no other clip has says that the clip goes by itself on purpose.
//! One without any was never asked about, as in projects from before there were links.

use std::collections::HashMap;

use crate::contract::{Clip, Code, Edge, Error, Op, Result, Sound, State, Stream, Time, Timeline};
use crate::state::{AssetCheck, MAX_TRACK};

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

/// One stored edit that an edit comes to.
pub(crate) struct Step {
    pub op: Op,
    /// For an edit of a clip nobody named: that clip, and the one that was.
    pub partner: Option<(String, String)>,
}

impl Step {
    /// What to say when this step is refused.
    pub fn refused(&self, mut e: Error) -> Error {
        if let Some((clip, of)) = &self.partner {
            e.message = format!("clip {clip:?}, which is linked to {of:?}: {}. To change {of:?} alone, give alone true", e.message);
        }
        e
    }
}

/// The links of a batch as it goes.
pub(crate) struct Links<'a> {
    batch: &'a [Op],
    /// The link of what lies behind a cut, by the link that was cut and where.
    behind: HashMap<(String, Time), String>,
}

/// The other clips that `clip` is linked with.
pub(crate) fn partners<'t>(tl: &'t Timeline, clip: &'t Clip) -> impl Iterator<Item = &'t Clip> + 't {
    tl.clips.iter().filter(move |c| clip.link.is_some() && c.link == clip.link && c.id != clip.id)
}

pub(crate) fn end(c: &Clip) -> Result<Time> {
    c.start.plus(c.duration)
}

/// Where a cut is, on the timeline.
fn cut_at(tl: &Timeline, at: &Option<Time>, frame: &Option<i64>) -> Option<Time> {
    at.or_else(|| Time::int((*frame)?).over(tl.frame_rate).ok())
}

/// `wanted`, or the same with a number, that no clip has.
pub(crate) fn free_id(tl: &Timeline, wanted: String, taken: &[String]) -> String {
    let used = |id: &str| tl.clips.iter().any(|c| c.id == id) || taken.iter().any(|t| t == id);
    let short: String = wanted.chars().take(58).collect();
    std::iter::once(short.clone()).chain((2..).map(|n| format!("{short}-{n}"))).find(|id| !used(id)).expect("one is free")
}

/// The lowest track of a kind that is empty all the time a clip takes, and neither locked, hidden nor muted.
fn free_track(tl: &Timeline, stream: Stream, start: Time, duration: Time) -> Result<u32> {
    let until = start.plus(duration)?;
    let shut = |n: u32| match stream {
        Stream::Video => tl.video_tracks.iter().any(|t| t.track == n && (t.locked || t.hidden)),
        Stream::Audio => tl.audio_tracks.iter().any(|t| t.track == n && (t.locked || t.muted)),
    };
    let taken = |n: u32| tl.clips.iter().any(|c| (c.stream, c.track) == (stream, n) && c.start < until && end(c).is_ok_and(|e| start < e));
    (0..=MAX_TRACK).find(|n| !shut(*n) && !taken(*n)).ok_or_else(|| invalid(format!("every {stream:?} track has a clip there or is locked").to_lowercase()))
}

impl<'a> Links<'a> {
    pub fn new(batch: &'a [Op]) -> Links<'a> {
        Links { batch, behind: HashMap::new() }
    }

    /// The edits that `op`, the `nth` of its batch, comes to. A partner that
    /// the batch edits in the same way itself, and not as `alone`, does what
    /// that says, once.
    pub fn spread(&mut self, state: &State, op: &Op, rev: i64, nth: usize, check: &dyn AssetCheck) -> Result<Vec<Step>> {
        let only = |op: Op| vec![Step { op, partner: None }];
        let set = |field: &str| Err(invalid(format!("{field} is set by the engine; to link clips use sound in add_clip, or link_clips")));
        let Some(tl) = &state.timeline else { return Ok(only(op.clone())) };
        let find = |id: &String| tl.clips.iter().find(|c| c.id == *id);
        match op {
            Op::AddClip { link: Some(_), .. } => set("link"),
            Op::SplitClip { links: Some(_), .. } => set("links"),
            Op::JoinClips { link: Some(_), .. } => set("link"),
            Op::LinkClips { links: Some(_), .. } => set("links"),
            Op::SetSpeed { .. } => crate::speed::spread(state, op, rev, nth, check),
            Op::AddClip { sound: Some(sound), .. } if *sound != Sound::On(false) => self.placed(tl, op, *sound, rev, nth, check),
            Op::MoveClip { id, start, delta_frames, alone: false, .. } => {
                let Some(clip) = find(id) else { return Ok(only(op.clone())) };
                let to = match (start, delta_frames) {
                    (Some(start), None) => *start,
                    (None, Some(frames)) => clip.start.plus(Time::int(*frames).over(tl.frame_rate)?)?,
                    _ => clip.start,
                };
                let by = to.minus(clip.start)?;
                let mut steps = only(op.clone());
                if !by.is_zero() {
                    let itself = |p: &Clip| self.batch.iter().any(|o| matches!(o, Op::MoveClip { id, alone: false, .. } if *id == p.id));
                    for p in partners(tl, clip).filter(|p| !itself(p)) {
                        let op = Op::MoveClip { id: p.id.clone(), start: Some(p.start.plus(by)?), delta_frames: None, track: None, alone: false };
                        steps.push(Step { op, partner: Some((p.id.clone(), id.clone())) });
                    }
                    // Those on one track must not run into each other on the way.
                    let place = |s: &Step| if let Op::MoveClip { id, .. } = &s.op { find(id).map(|c| c.start) } else { None };
                    steps.sort_by_key(place);
                    if !by.is_negative() {
                        steps.reverse();
                    }
                }
                Ok(steps)
            }
            Op::TrimClip { id, edge, to, delta_frames, restore: None, alone: false, .. } => {
                let mut steps = only(op.clone());
                let Some(clip) = find(id) else { return Ok(steps) };
                let edge_of = |c: &Clip| if *edge == Edge::Start { Ok(c.start) } else { end(c) };
                let old = edge_of(clip)?;
                let new = match (to, delta_frames) {
                    (Some(to), None) => *to,
                    (None, Some(frames)) => old.plus(Time::int(*frames).over(tl.frame_rate)?)?,
                    _ => return Ok(steps),
                };
                let itself = |p: &Clip| self.batch.iter().any(|o| matches!(o, Op::TrimClip { id, edge: e, alone: false, .. } if *id == p.id && e == edge));
                for p in partners(tl, clip).filter(|p| new != old && !itself(p)) {
                    let was = edge_of(p)?;
                    // Each keeps its place against the other. Only where they are in step and one ends
                    // sooner because its file is over, as the sound of many files, they end together.
                    let shorter = if (was < old) == (*edge == Edge::End) { p } else { clip };
                    let in_step = p.speed == clip.speed && p.shows_at(Time::ZERO)? == clip.shows_at(Time::ZERO)?;
                    let over = || Ok::<_, Error>(last_of(shorter, *edge, check)?.is_some_and(|e| shorter.shows_at(e).is_ok_and(|e| edge_of(shorter).is_ok_and(|at| if *edge == Edge::End { at >= e } else { at <= e }))));
                    let level = was == old || in_step && over()?;
                    let mut to = if level { new } else { was.plus(new.minus(old)?)? };
                    if let (true, Some(e)) = (level, last_of(p, *edge, check)?) {
                        let e = p.shows_at(e)?;
                        to = if *edge == Edge::End { to.min(e) } else { to.max(e) };
                    }
                    if to != was {
                        let op = Op::TrimClip { id: p.id.clone(), edge: *edge, to: Some(to), delta_frames: None, restore: None, shortens: false, source_in: None, alone: false };
                        steps.push(Step { op, partner: Some((p.id.clone(), id.clone())) });
                    }
                }
                Ok(steps)
            }
            Op::SplitClip { id, at, frame, alone, .. } => {
                let (Some(clip), Some(cut)) = (find(id), cut_at(tl, at, frame)) else { return Ok(only(op.clone())) };
                let Some(link) = clip.link.clone().filter(|_| partners(tl, clip).next().is_some()) else { return Ok(only(op.clone())) };
                // What is parted from the others has a link of its own.
                let own = Some(format!("link-{rev}-{nth}"));
                if *alone {
                    return Ok(only(with_links(op, Some(link), own)));
                }
                let itself = |p: &Clip| self.batch.iter().any(|o| matches!(o, Op::SplitClip { id, at, frame, alone: false, .. } if *id == p.id && cut_at(tl, at, frame) == Some(cut)));
                let named: Vec<&Clip> = partners(tl, clip).filter(|p| itself(p)).collect();
                let crossed: Vec<&Clip> = partners(tl, clip).filter(|p| !itself(p) && p.start < cut && end(p).is_ok_and(|e| cut < e)).collect();
                if named.is_empty() && crossed.is_empty() {
                    // The partner lies on one side of the cut, and stays with the part there.
                    let ahead = partners(tl, clip).any(|p| end(p).is_ok_and(|e| e <= cut));
                    return Ok(only(if ahead { with_links(op, Some(link), own) } else { with_links(op, own, Some(link)) }));
                }
                let behind = self.behind.entry((link.clone(), cut)).or_insert_with(|| format!("link-{rev}-{nth}")).clone();
                let mut steps = only(with_links(op, Some(link.clone()), Some(behind.clone())));
                let mut taken = Vec::new();
                let first = if let Op::SplitClip { new_id: Some(new), .. } = op { new.clone() } else { format!("clip-{rev}-{nth}") };
                taken.push(first.clone());
                for p in crossed {
                    let new = free_id(tl, format!("{first}-{}", if p.stream == Stream::Audio { "sound" } else { "picture" }), &taken);
                    taken.push(new.clone());
                    let op = Op::SplitClip { id: p.id.clone(), at: Some(cut), frame: None, new_id: Some(new), source_in: None, alone: false, links: Some([Some(link.clone()), Some(behind.clone())]) };
                    steps.push(Step { op, partner: Some((p.id.clone(), id.clone())) });
                }
                Ok(steps)
            }
            Op::JoinClips { id, next, alone, .. } => {
                let (Some(a), Some(b)) = (find(id), find(next)) else { return Ok(only(op.clone())) };
                let mut steps = only(op.clone());
                for p in partners(tl, a).filter(|_| !alone) {
                    let itself = self.batch.iter().any(|o| matches!(o, Op::JoinClips { id, alone: false, .. } if *id == p.id));
                    let q = partners(tl, b).find(|q| (q.stream, q.track) == (p.stream, p.track) && end(p).is_ok_and(|e| e == q.start));
                    if let Some(q) = q.filter(|_| !itself) {
                        let op = Op::JoinClips { id: p.id.clone(), next: q.id.clone(), alone: false, link: None };
                        steps.push(Step { op, partner: Some((p.id.clone(), id.clone())) });
                    }
                }
                // The whole goes with whatever either part went with.
                let link = if partners(tl, a).next().is_some() { a.link.clone() } else { b.link.clone().or(a.link.clone()) };
                for step in &mut steps {
                    if let Op::JoinClips { link: of, .. } = &mut step.op {
                        *of = link.clone();
                    }
                }
                Ok(steps)
            }
            Op::RemoveClip { id, alone: false } => {
                let mut steps = only(op.clone());
                let itself = |p: &Clip| self.batch.iter().any(|o| matches!(o, Op::RemoveClip { id, alone: false } if *id == p.id));
                for p in find(id).into_iter().flat_map(|clip| partners(tl, clip)).filter(|p| !itself(p)) {
                    steps.push(Step { op: Op::RemoveClip { id: p.id.clone(), alone: false }, partner: Some((p.id.clone(), id.clone())) });
                }
                Ok(steps)
            }
            _ => Ok(only(op.clone())),
        }
    }

    /// The picture of a file and its sound, linked.
    fn placed(&self, tl: &Timeline, op: &Op, sound: Sound, rev: i64, nth: usize, check: &dyn AssetCheck) -> Result<Vec<Step>> {
        let Op::AddClip { id, media, stream, track, start, source_in, duration, gains, .. } = op else { return Ok(Vec::new()) };
        let info = check.media(media)?;
        let name = info.as_ref().map_or(media.as_str(), |m| m.name.as_str());
        let heard = info.as_ref().and_then(|m| m.audio.as_ref());
        if *stream != Stream::Video || info.as_ref().is_some_and(|m| m.video.is_none()) {
            return Err(invalid("sound goes with stream video: it puts the picture of a file and its sound down as two linked clips"));
        }
        if info.is_some() && heard.is_none() {
            return Err(invalid(format!("{name:?} has no sound; leave sound out")));
        }
        let picture = id.clone().unwrap_or_else(|| format!("clip-{rev}-{nth}"));
        let link = Some(format!("link-{rev}-{nth}"));
        let on = match track {
            Some(track) => *track,
            None => free_track(tl, Stream::Video, *start, *duration)?,
        };
        let mut first = op.clone();
        if let Op::AddClip { id, track, gains, sound, link: of, .. } = &mut first {
            (*id, *track, *sound, *of) = (Some(picture.clone()), Some(on), None, link.clone());
            gains.clear();
        }
        let mut steps = vec![Step { op: first, partner: None }];
        let Some(heard) = heard else { return Ok(steps) };
        // A sound that is over before the picture is as long as it is.
        let lasts = heard.end.minus(*source_in)?.min(*duration);
        if !lasts.is_positive() {
            return Err(invalid(format!("the sound of {name:?} ends at {} s, before source_in {source_in} s; leave sound out", heard.end)));
        }
        let to = match sound {
            Sound::Track(n) => n,
            Sound::On(_) => free_track(tl, Stream::Audio, *start, lasts)?,
        };
        let id = free_id(tl, format!("{picture}-sound"), &[]);
        let op = Op::AddClip { id: Some(id.clone()), media: media.clone(), stream: Stream::Audio, track: Some(to), start: *start, source_in: *source_in, duration: lasts, gains: gains.clone(), resampler: None, framing: None, still: false, clear: false, sound: None, link };
        steps.push(Step { op, partner: Some((id, picture)) });
        Ok(steps)
    }
}

fn with_links(op: &Op, first: Option<String>, second: Option<String>) -> Op {
    let mut op = op.clone();
    if let Op::SplitClip { links, .. } = &mut op {
        *links = Some([first, second]);
    }
    op
}

/// The source time at which what a clip plays is over in its file, which for one
/// that goes backwards is its beginning. `None`: a picture that holds still never is.
pub(crate) fn source_ends(c: &Clip, check: &dyn AssetCheck) -> Result<Option<Time>> {
    if c.backwards() {
        return Ok(Some(Time::ZERO));
    }
    file_ends(c, check)
}

/// The place in its source beyond which it cannot be trimmed out at `edge`, where files that go
/// together can differ: they begin together, so not at the start of one that goes forwards.
fn last_of(c: &Clip, edge: Edge, check: &dyn AssetCheck) -> Result<Option<Time>> {
    match edge {
        Edge::End => source_ends(c, check),
        Edge::Start if c.backwards() => file_ends(c, check),
        Edge::Start => Ok(None),
    }
}

fn file_ends(c: &Clip, check: &dyn AssetCheck) -> Result<Option<Time>> {
    let info = check.media(&c.media)?;
    Ok(match c.stream {
        Stream::Video => info.and_then(|m| m.video).filter(|_| !c.still && !c.holds()).map(|v| v.end),
        Stream::Audio => info.and_then(|m| m.audio).map(|a| a.end),
    })
}

/// `link_clips`: the links it leaves, as stored, and those there were.
pub(crate) fn apply(tl: &mut Timeline, clips: &[String], linked: Option<bool>, links: Option<&[Option<String>]>, name: String) -> Result<(Op, Op)> {
    let places = clips.iter().map(|id| tl.clips.iter().position(|c| c.id == *id).ok_or_else(|| invalid(format!("no clip with id {id:?}")))).collect::<Result<Vec<_>>>()?;
    if clips.iter().enumerate().any(|(i, id)| clips[..i].contains(id)) {
        return Err(invalid("link_clips names a clip twice"));
    }
    let was: Vec<Option<String>> = places.iter().map(|i| tl.clips[*i].link.clone()).collect();
    let new = match links {
        Some(links) if links.len() == clips.len() => links.to_vec(),
        Some(_) => return Err(invalid("link_clips has one link for each clip")),
        None if linked == Some(false) => {
            let others = |link: &Option<String>| tl.clips.iter().filter(|c| c.link == *link).count() > 1;
            was.iter().enumerate().map(|(i, link)| if link.is_none() || others(link) { Some(format!("{name}-{i}")) } else { link.clone() }).collect()
        }
        None => {
            if !(2..=8).contains(&clips.len()) {
                return Err(invalid("link_clips takes 2 to 8 clips that belong together, such as a picture and its sound"));
            }
            let together = was[0].is_some() && was.iter().all(|l| *l == was[0]) && tl.clips.iter().filter(|c| c.link == was[0]).count() == clips.len();
            if together { was.clone() } else { vec![Some(name); clips.len()] }
        }
    };
    if new == was {
        return Err(invalid("link_clips changes nothing"));
    }
    places.iter().zip(&new).for_each(|(i, link)| tl.clips[*i].link.clone_from(link));
    let op = |links: Vec<Option<String>>| Op::LinkClips { clips: clips.to_vec(), linked: None, links: Some(links) };
    Ok((op(new), op(was)))
}
