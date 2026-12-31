//! Picture and sound that belong together. Clips with one `link` are moved,
//! trimmed, cut, joined and removed as one: a new edit of one of them becomes
//! an edit of each, and those are what is stored. Replay and undo therefore
//! know nothing of links, and a clip gets one only when an edit asks for it.
//!
//! A link that no other clip has says that the clip goes by itself on purpose.
//! One without any was never asked about, as in projects from before there were links.

use std::collections::HashMap;

use crate::contract::{Clip, Code, Edge, Error, Op, Result, Role, Sound, State, Stream, Time, Timeline};
use crate::effects::EffectKind;
use crate::state::{AssetCheck, MAX_TRACK};

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

/// One stored edit that an edit comes to.
pub(crate) struct Step {
    pub op: Op,
    pub partner: Option<Partner>,
}

/// For an edit of a clip nobody named: that clip, and the one that was.
pub(crate) struct Partner {
    clip: String,
    of: String,
}

impl Step {
    fn with(op: Op, clip: &str, of: &str) -> Step {
        Step { op, partner: Some(Partner { clip: clip.to_string(), of: of.to_string() }) }
    }

    /// What to say when this step is refused.
    pub fn refused(&self, mut e: Error) -> Error {
        if let Some(Partner { clip, of }) = &self.partner {
            e.message = match self.op {
                Op::AddClip { .. } => format!("the sound of {of:?}: {}. Give sound another audio track, or leave it out", e.message),
                _ => format!("clip {clip:?}, which is linked to {of:?}: {}. To change {of:?} alone, give alone true", e.message),
            };
        }
        e
    }

    /// What to say when it was done.
    pub fn told(&self) -> Option<String> {
        let Partner { clip, of } = self.partner.as_ref()?;
        let did = match self.op {
            Op::MoveClip { .. } => "moved",
            Op::TrimClip { .. } => "was trimmed",
            Op::SplitClip { .. } => "was split",
            Op::JoinClips { .. } => "was joined",
            Op::RemoveClip { .. } => "was removed",
            _ => return None,
        };
        Some(format!("clip {clip:?} {did} with {of:?}, which it is linked to"))
    }
}

/// The links of a batch as it goes.
pub(crate) struct Links<'a> {
    batch: &'a [Op],
    /// The link of what lies behind a cut, by the link that was cut and where.
    behind: HashMap<(String, Time), String>,
    /// Who takes a clip along when it is moved, or one edge of it trimmed: of
    /// several that are linked with it and named, the first, and always that one.
    carried: HashMap<(Option<bool>, String), String>,
    /// What to tell of the edit first, before all other notes.
    pub said: Vec<String>,
    /// Clips that went on through what was taken out, whatever number of times.
    pub on: Vec<crate::shorten::On>,
    /// Clips that lie across a time that room was made at.
    pub stayed: Vec<String>,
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

/// `wanted`, or the same with a number, that no clip is linked by.
fn free_link(tl: &Timeline, wanted: String) -> String {
    let used = |link: &str| tl.clips.iter().any(|c| c.link.as_deref() == Some(link));
    std::iter::once(wanted.clone()).chain((2..).map(|n| format!("{wanted}-{n}"))).find(|link| !used(link)).expect("one is free")
}

/// The lowest track of a kind that is empty all the time a clip takes, and fit for it as it is set.
fn free_track(tl: &Timeline, stream: Stream, start: Time, duration: Time) -> Result<u32> {
    let until = start.plus(duration)?;
    let shut = |n: u32| match stream {
        Stream::Video => tl.video_tracks.iter().any(|t| t.track == n && (t.locked || t.hidden)),
        // Nor one that is turned down under others, or is for music: a voice would be lost there.
        Stream::Audio => tl.audio_tracks.iter().any(|t| t.track == n && (t.locked || t.muted || t.duck.is_some() || t.role == Role::Music)),
    };
    let taken = |n: u32| tl.clips.iter().any(|c| (c.stream, c.track) == (stream, n) && c.start < until && end(c).is_ok_and(|e| start < e));
    (0..=MAX_TRACK).find(|n| !shut(*n) && !taken(*n)).ok_or_else(|| invalid(format!("every {stream:?} track has a clip there or is locked").to_lowercase()))
}

impl<'a> Links<'a> {
    pub fn new(batch: &'a [Op]) -> Links<'a> {
        Links { batch, behind: HashMap::new(), carried: HashMap::new(), said: Vec::new(), on: Vec::new(), stayed: Vec::new() }
    }

    /// All that is to be told first, once for the whole batch.
    pub fn told(&mut self) -> Vec<String> {
        let mut out = std::mem::take(&mut self.said);
        out.extend(crate::shorten::went_on(&std::mem::take(&mut self.on)));
        out
    }

    /// Whether `of` is the one that takes `clip` along: when it is moved, or for `Some` its start (true) or end is trimmed.
    fn carries(&mut self, what: Option<bool>, clip: &Clip, of: &str) -> bool {
        self.carried.entry((what, clip.id.clone())).or_insert_with(|| of.to_string()) == of
    }

    /// The edits that `op`, the `nth` of its batch, comes to. A partner that
    /// the batch edits in the same way itself, and not as `alone`, does what
    /// that says, once.
    pub fn spread(&mut self, state: &State, op: &Op, rev: i64, nth: usize, check: &dyn AssetCheck) -> Result<Vec<Step>> {
        let only = |op: Op| vec![Step { op, partner: None }];
        let set = |field: &str| Err(invalid(format!("{field} is set by the engine; to link clips use sound in add_clip, or link_clips")));
        if let Some(steps) = placed_in_order(state, op, rev, nth, check) {
            return Ok(steps);
        }
        let Some(tl) = &state.timeline else { return Ok(only(op.clone())) };
        let find = |id: &String| tl.clips.iter().find(|c| c.id == *id);
        match op {
            Op::AddClip { link: Some(_), .. } => set("link"),
            Op::SplitClip { links: Some(_), .. } => set("links"),
            Op::JoinClips { link: Some(_), .. } => set("link"),
            Op::LinkClips { links: Some(_), .. } => set("links"),
            Op::ReplaceMedia { .. } => {
                let (steps, said) = crate::replace::spread(state, op, check)?;
                self.said.extend(said);
                Ok(steps)
            }
            Op::SetSpeed { .. } => {
                let (steps, said) = crate::speed::spread(state, op, rev, nth, check)?;
                self.said.extend(said);
                self.said.extend(crate::speed::unasked_pitch(state, op, &steps));
                Ok(steps)
            }
            Op::SetTransform { zoom: Some(_), .. } => {
                let (steps, said) = crate::zoom::spread(state, op, check)?;
                self.said.extend(said);
                Ok(steps)
            }
            // Stored as the two ops it stands for.
            Op::AddVector { id, effect: Some(asked), params, follow, .. } => {
                let mut layer = op.clone();
                let own = id.clone().unwrap_or_else(|| format!("vector-{rev}-{nth}"));
                if let Op::AddVector { id, effect, params, follow, .. } = &mut layer {
                    (*id, *effect, *params, *follow) = (Some(own.clone()), None, None, None);
                }
                let EffectKind::File(_) = asked else {
                    return Err(invalid("add_vector takes an effect file; put a blur on the layer with add_effect"));
                };
                // It is called as the layer is, so that two bursts of one effect are not the same: the seed comes from its id.
                let called = own.clone();
                let effect = Op::AddEffect { clip: None, layer: Some(own), group: None, effect: *asked, hash: None, radius: None, params: params.clone(), follow: follow.clone(), id: Some(called), index: None, bypass: false, keyframes: Vec::new() };
                Ok(vec![Step { op: layer, partner: None }, Step { op: effect, partner: None }])
            }
            Op::ShiftFrom { at, by } => {
                let room = crate::room::from(state, *at, *by)?;
                if !room.stayed.is_empty() {
                    let some: Vec<String> = room.stayed.iter().take(5).map(|id| format!("{id:?}")).collect();
                    let more = if room.stayed.len() > 5 { format!(" and {} more", room.stayed.len() - 5) } else { String::new() };
                    self.said.push(format!("shift_from left what lies across {at} s where it is: {} {}{more}", if room.stayed.len() == 1 { "clip" } else { "clips" }, some.join(", ")));
                }
                self.stayed.extend(room.stayed);
                Ok(room.ops.into_iter().map(|op| Step { op, partner: None }).collect())
            }
            Op::TakeOut { .. } => {
                let (steps, said, on) = crate::shorten::spread(state, op, rev, nth, check)?;
                self.said.extend(said);
                self.on.extend(on);
                Ok(steps)
            }
            Op::AddClip { sound: Some(sound), .. } if *sound != Sound::On(false) => self.placed(state, tl, op, *sound, rev, nth, check),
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
                    let itself = |p: &Clip| self.batch.iter().any(|o| matches!(o, Op::MoveClip { id, alone: false, start, delta_frames, .. } if *id == p.id && (start.is_some() || delta_frames.is_some())));
                    let along: Vec<&Clip> = partners(tl, clip).filter(|p| !itself(p)).collect();
                    for p in along {
                        if !self.carries(None, p, id) {
                            continue;
                        }
                        let op = Op::MoveClip { id: p.id.clone(), start: Some(p.start.plus(by)?), delta_frames: None, track: None, alone: false };
                        steps.push(Step::with(op, &p.id, id));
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
                let along: Vec<&Clip> = partners(tl, clip).filter(|p| new != old && !itself(p)).collect();
                for p in along {
                    if !self.carries(Some(*edge == Edge::Start), p, id) {
                        continue;
                    }
                    let was = edge_of(p)?;
                    // Each keeps its place against the other. Only where they are in step and one ends
                    // sooner because its file is over, as the sound of many files, they end together.
                    let shorter = if (was < old) == (*edge == Edge::End) { p } else { clip };
                    let in_step = p.in_step(clip)?;
                    let over = || Ok::<_, Error>(last_of(shorter, *edge, check)?.is_some_and(|e| shorter.shows_at(e).is_ok_and(|e| edge_of(shorter).is_ok_and(|at| if *edge == Edge::End { at >= e } else { at <= e }))));
                    let level = was == old || in_step && over()?;
                    let mut to = if level { new } else { was.plus(new.minus(old)?)? };
                    if let (true, Some(e)) = (level, last_of(p, *edge, check)?) {
                        let e = p.shows_at(e)?;
                        to = if *edge == Edge::End { to.min(e) } else { to.max(e) };
                    }
                    if to != was {
                        let op = Op::TrimClip { id: p.id.clone(), edge: *edge, to: Some(to), delta_frames: None, restore: None, shortens: false, source_in: None, alone: false };
                        steps.push(Step::with(op, &p.id, id));
                    }
                }
                Ok(steps)
            }
            Op::SplitClip { id, at, frame, alone, .. } => {
                let (Some(clip), Some(cut)) = (find(id), cut_at(tl, at, frame)) else { return Ok(only(op.clone())) };
                let Some(link) = clip.link.clone() else { return Ok(only(op.clone())) };
                // What is parted from the others has a link of its own, also when one op cuts several times.
                let new = free_link(tl, format!("link-{rev}-{nth}"));
                let own = Some(new.clone());
                if *alone {
                    return Ok(only(with_links(op, Some(link), own)));
                }
                let itself = |p: &Clip| self.batch.iter().any(|o| matches!(o, Op::SplitClip { id, at, frame, alone: false, .. } if *id == p.id && cut_at(tl, at, frame) == Some(cut)));
                let named = partners(tl, clip).any(itself);
                let crossed: Vec<&Clip> = partners(tl, clip).filter(|p| !itself(p) && p.start < cut && end(p).is_ok_and(|e| cut < e)).collect();
                let ahead = partners(tl, clip).any(|p| end(p).is_ok_and(|e| e <= cut));
                let after: Vec<&Clip> = partners(tl, clip).filter(|p| p.start >= cut).collect();
                if !named && crossed.is_empty() && !ahead && !after.is_empty() {
                    // Everything it goes with lies behind the cut, and stays with the part there.
                    return Ok(only(with_links(op, own, Some(link))));
                }
                // By the link and the place of the cut, so that a partner that is cut later in the
                // batch comes to the same, also one that is not linked with this part any more.
                let behind = self.behind.entry((link.clone(), cut)).or_insert(new).clone();
                let mut steps = only(with_links(op, Some(link.clone()), Some(behind.clone())));
                let mut taken = Vec::new();
                let first = if let Op::SplitClip { new_id: Some(new), .. } = op { new.clone() } else { format!("clip-{rev}-{nth}") };
                taken.push(first.clone());
                for p in crossed {
                    let new = free_id(tl, format!("{first}-{}", if p.stream == Stream::Audio { "sound" } else { "picture" }), &taken);
                    taken.push(new.clone());
                    let op = Op::SplitClip { id: p.id.clone(), at: Some(cut), frame: None, new_id: Some(new), source_in: None, alone: false, links: Some([Some(link.clone()), Some(behind.clone())]) };
                    steps.push(Step::with(op, &p.id, id));
                }
                steps.extend(relinked(&after, &behind, id));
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
                        steps.push(Step::with(op, &p.id, id));
                    }
                }
                // The whole goes with whatever either part went with.
                let link = if partners(tl, a).next().is_some() { a.link.clone() } else { b.link.clone().or(a.link.clone()) };
                let mut gone: Vec<String> = self.batch.iter().filter_map(|o| if let Op::JoinClips { next, .. } = o { Some(next.clone()) } else { None }).collect();
                for step in &mut steps {
                    if let Op::JoinClips { link: of, next, .. } = &mut step.op {
                        *of = link.clone();
                        gone.push(next.clone());
                    }
                }
                // What went with the second part, and is not joined to anything itself, goes with the whole.
                let left: Vec<&Clip> = partners(tl, b).filter(|q| !alone && b.link != link && !gone.contains(&q.id)).collect();
                steps.extend(link.iter().flat_map(|link| relinked(&left, link, id)));
                Ok(steps)
            }
            Op::GroupRange { start, end, split, .. } if start.is_some() || end.is_some() || *split => crate::stretch::spread(self, state, op, rev, nth, check),
            Op::GroupRange { group, clips, cues, layers, .. } => {
                // Linked clips are in one group or in none.
                let mut all = clips.clone();
                for clip in clips.iter().filter_map(find) {
                    let along = partners(tl, clip).filter(|p| p.group != *group).map(|p| p.id.clone());
                    for id in along.collect::<Vec<_>>() {
                        if !all.contains(&id) {
                            self.said.push(format!("clip {id:?} goes along with {:?}, which it is linked to", clip.id));
                            all.push(id);
                        }
                    }
                }
                Ok(only(Op::GroupRange { group: group.clone(), start: None, end: None, split: false, clips: all, cues: cues.clone(), layers: layers.clone() }))
            }
            Op::MoveGroup { along: Some(_), .. } => set("along"),
            Op::MoveGroup { push: true, .. } => {
                let (op, said) = crate::footage::pushed(state, op)?;
                self.said.extend(said);
                Ok(only(op))
            }
            Op::TrimGroup { group, edge, to, delta_frames } if crate::footage::clips_in(state, group).next().is_some() => {
                let mut steps = only(op.clone());
                steps.extend(crate::groups::trims(state, group, *edge, *to, *delta_frames, check)?.into_iter().map(|op| Step { op, partner: None }));
                Ok(steps)
            }
            Op::RemoveClip { id, alone: false } => {
                let mut steps = only(op.clone());
                let itself = |p: &Clip| self.batch.iter().any(|o| matches!(o, Op::RemoveClip { id, alone: false } if *id == p.id));
                for p in find(id).into_iter().flat_map(|clip| partners(tl, clip)).filter(|p| !itself(p)) {
                    steps.push(Step::with(Op::RemoveClip { id: p.id.clone(), alone: false }, &p.id, id));
                }
                Ok(steps)
            }
            _ => Ok(only(op.clone())),
        }
    }

    /// The picture of a file and its sound, linked.
    #[allow(clippy::too_many_arguments)]
    fn placed(&self, state: &State, tl: &Timeline, op: &Op, sound: Sound, rev: i64, nth: usize, check: &dyn AssetCheck) -> Result<Vec<Step>> {
        let Op::AddClip { id, media, stream, track, start, source_in, duration, gains, .. } = op else { return Ok(Vec::new()) };
        let info = check.media(media)?;
        let name = info.as_ref().map_or(media.as_str(), |m| m.name.as_str());
        let heard = info.as_ref().and_then(|m| m.audio.as_ref());
        if *stream != Stream::Video || info.as_ref().is_some_and(|m| m.video.is_none()) {
            return Err(invalid("sound goes with stream video: it puts the picture of a file and its sound down as two linked clips"));
        }
        // A scene that has none yet is put down as a picture alone.
        let mute = media.strip_prefix(crate::sequence::MEDIA).is_some_and(|id| state.sequences.iter().any(|s| s.id == id && !s.clips.iter().any(|c| c.stream == Stream::Audio)));
        let heard = heard.filter(|_| !mute);
        if info.is_some() && heard.is_none() && !mute {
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
        steps.push(Step::with(op, &id, &picture));
        Ok(steps)
    }
}

/// The edit that links `clips` with what has `link`, when there are any.
fn relinked(clips: &[&Clip], link: &str, of: &str) -> Option<Step> {
    let first = clips.first()?;
    let op = Op::LinkClips { clips: clips.iter().map(|c| c.id.clone()).collect(), linked: None, links: Some(vec![Some(link.to_string()); clips.len()]) };
    Some(Step::with(op, &first.id, of))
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

/// A change of a layer that also says its place in the paint order: the change, and the move, which comes
/// first where the change locks it. `None`: it says none, or nothing else, or the layer is new.
fn placed_in_order(state: &State, op: &Op, rev: i64, nth: usize, check: &dyn AssetCheck) -> Option<Vec<Step>> {
    let mut rest = op.clone();
    let (layer, to) = match &mut rest {
        Op::SetLayer { layer, index, .. } | Op::SetScene { layer, index, .. } => (layer.clone(), index.take()?),
        _ => return None,
    };
    let now = state.layers.iter().position(|l| l.id() == layer)?;
    let moved = |index: Option<usize>| Op::SetLayer { layer: layer.clone(), start: None, start_on: None, duration: None, end_on: None, anchor: None, below_track: None, hidden: None, locked: None, group: None, blend: None, follow: None, index };
    if rest == moved(None) {
        return None;
    }
    let mut ops = vec![rest];
    if now != to {
        // Where all else is so already, only the move is left.
        if crate::state::apply(&mut state.clone(), &ops[0], rev, nth, Some(check)).is_err_and(|e| crate::state::unchanged(&e)) {
            ops.clear();
        }
        let first = matches!(ops.first(), Some(Op::SetLayer { locked: Some(true), .. }));
        ops.insert(if first { 0 } else { ops.len() }, moved(Some(to)));
    }
    Some(ops.into_iter().map(|op| Step { op, partner: None }).collect())
}

