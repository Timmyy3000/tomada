//! How fast a clip goes through its source, and `set_speed`.
//!
//! One rule gives every place in the source: `source_in` and what the clip has
//! covered since its start, which is the time into it times its speed. A clip
//! without a speed goes as the source does. At speed 0 it holds one frame.
//!
//! `set_speed` is not stored. It comes to cuts, one shift of what lies behind
//! and the clip that holds, and those are: replay and undo know nothing of it.

use crate::contract::{Clip, Code, Edge, Error, HoldSound, Op, Result, State, Stream, Time, Timeline};
use crate::links::{end, free_id, partners, source_ends, Step};
use crate::state::AssetCheck;
use crate::timeline::value_at;

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

const FREEZE: &str = "to hold a frame give at and duration as well, in seconds of the timeline, such as { \"op\": \"set_speed\", \"clip\": \"talk\", \"speed\": 0, \"at\": 12, \"duration\": 2 }";

impl Clip {
    /// The source time `into` seconds after the clip's start. A speed that
    /// changes over the clip would come in here, and nowhere else.
    pub fn source_at(&self, into: Time) -> Result<Time> {
        match self.speed {
            None => self.source_in.plus(into),
            Some(speed) => self.source_in.plus(into.times(speed)?),
        }
    }

    /// It holds one frame of its source.
    pub fn holds(&self) -> bool {
        self.speed == Some(Time::ZERO)
    }
}

/// The rules of a clip's speed, whatever made it.
pub(crate) fn check(c: &Clip) -> Result<()> {
    match c.speed {
        None => Ok(()),
        Some(speed) if !speed.is_zero() => Err(invalid(format!("clip {:?} has speed {speed}; this engine knows 0, a frame that is held", c.id))),
        Some(_) if c.stream != Stream::Video || c.still => Err(invalid(format!("clip {:?} holds no frame: that is for the picture of a video", c.id))),
        Some(_) => Ok(()),
    }
}

/// The edits `set_speed` comes to.
pub(crate) fn spread(state: &State, op: &Op, rev: i64, nth: usize, check: &dyn AssetCheck) -> Result<Vec<Step>> {
    let Op::SetSpeed { clip, speed, at, duration, sound, push } = op else { return Err(invalid("not a set_speed")) };
    let tl = state.timeline.as_ref().ok_or_else(|| invalid("this project has no timeline; create a project with frame_rate to place clips"))?;
    let c = tl.clips.iter().find(|c| c.id == *clip).ok_or_else(|| invalid(format!("no clip with id {clip:?}")))?;
    if *speed != Some(Time::ZERO) {
        return Err(invalid(format!("set_speed takes speed 0 for now, which holds a frame: {FREEZE}")));
    }
    let (Some(at), Some(lasts)) = (at, duration) else { return Err(invalid(FREEZE)) };
    if c.stream != Stream::Video {
        return Err(invalid(format!("clip {clip:?} is sound, and a frame is held of a picture: name the video clip")));
    }
    if c.still || c.holds() {
        return Err(invalid(format!("clip {clip:?} holds still already: make it longer with trim_clip")));
    }
    if !lasts.is_positive() {
        return Err(invalid("duration must be greater than zero"));
    }
    let until = end(c)?;
    if *at < c.start || *at > until {
        return Err(invalid(format!("clip {clip:?} covers {} .. {until} s; at {at} s it shows no frame to hold", c.start)));
    }
    let mut made = Making { tl, clip: c, rev, nth, taken: Vec::new(), steps: Vec::new() };
    let hold = made.hold(*at, *lasts)?;
    match sound.unwrap_or(HoldSound::On) {
        HoldSound::On => made.over(hold, *push, check)?,
        HoldSound::Pause => made.between(hold, *push)?,
    }
    Ok(made.steps)
}

struct Making<'a> {
    tl: &'a Timeline,
    clip: &'a Clip,
    rev: i64,
    nth: usize,
    /// Ids that are given away already.
    taken: Vec<String>,
    steps: Vec<Step>,
}

impl Making<'_> {
    fn id(&mut self, of: &str, what: &str) -> String {
        let wanted = format!("{of}-{what}");
        // Room for a number behind it.
        let wanted = if wanted.len() > 58 { format!("clip-{}-{}-{what}", self.rev, self.nth) } else { wanted };
        let id = free_id(self.tl, wanted, &self.taken);
        self.taken.push(id.clone());
        id
    }

    fn link(&self, what: &str) -> Option<String> {
        self.linked().then(|| format!("link-{}-{}{what}", self.rev, self.nth))
    }

    fn linked(&self) -> bool {
        partners(self.tl, self.clip).next().is_some()
    }

    fn step(&mut self, op: Op, of: &Clip) {
        let partner = (of.id != self.clip.id).then(|| (of.id.clone(), self.clip.id.clone()));
        self.steps.push(Step { op, partner });
    }

    /// The clip that holds what `self.clip` shows at `at`, for `lasts` seconds from there.
    fn hold(&mut self, at: Time, lasts: Time) -> Result<Clip> {
        let c = self.clip;
        // The very output frame: at its end, the last there is.
        let rate = self.tl.frame_rate;
        let last = end(c)?.times(rate)?.ceil() - 1;
        let frame = at.times(rate)?.floor().min(last);
        let into = Time::int(frame).over(rate)?.minus(c.start)?.max(Time::ZERO);
        let mut hold = Clip { id: self.id(&c.id, "hold"), start: at, source_in: c.source_at(into)?, duration: lasts, speed: Some(Time::ZERO), link: None, ..c.clone() };
        // What moves stands still too, as it was then.
        for lane in &mut hold.keyframes {
            let value = value_at(&lane.keys, into)?;
            lane.keys.truncate(1);
            (lane.keys[0].at, lane.keys[0].value) = (Time::ZERO, value);
        }
        Ok(hold)
    }

    /// Cut `of` at `at`; the part behind is called `id`.
    fn cut(&mut self, of: &Clip, name: String, at: Time, id: String, links: [Option<String>; 2]) {
        let links = self.linked().then_some(links);
        self.step(Op::SplitClip { id: name, at: Some(at), frame: None, new_id: Some(id), source_in: None, alone: false, links }, of);
    }

    /// The hold lies over the clip while its sound goes on: nothing moves.
    fn over(&mut self, mut hold: Clip, push: bool, check: &dyn AssetCheck) -> Result<()> {
        let c = self.clip;
        let (at, back, until) = (hold.start, hold.start.plus(hold.duration)?, end(c)?);
        let (first, held, last) = (c.link.clone().filter(|_| self.linked()), self.link("-hold"), self.link(""));
        // The sound is cut where the picture is, so that each part goes with its own. It plays on as it did.
        for p in partners(self.tl, c) {
            let inside = |t: Time| p.start < t && end(p).is_ok_and(|e| t < e);
            if at == until {
                // Past the end of the picture, as far as there is sound and room for it.
                let level = p.stream == Stream::Audio && end(p)? == until;
                let file = source_ends(p, check)?.map(|e| p.start.plus(e.minus(p.source_in)?)).transpose()?;
                let next = self.tl.clips.iter().filter(|o| (o.stream, o.track) == (p.stream, p.track) && o.start >= until).map(|o| o.start).min();
                let to = [file, next].into_iter().flatten().fold(back, Time::min);
                if level && to > until {
                    self.step(Op::TrimClip { id: p.id.clone(), edge: Edge::End, to: Some(to), delta_frames: None, restore: None, shortens: false, source_in: None, alone: true }, p);
                }
                continue;
            }
            // From behind, so that the name stays with what is before.
            if inside(back) && back < until {
                let id = self.id(&p.id, "after");
                let before = if inside(at) || at > p.start { first.clone() } else { held.clone() };
                self.cut(p, p.id.clone(), back, id, [before, last.clone()]);
            }
            if inside(at) {
                let id = self.id(&p.id, "during");
                self.cut(p, p.id.clone(), at, id, [first.clone(), held.clone()]);
            } else if p.start >= at && !(inside(back) && back < until) {
                // Whole, it goes with the part of the picture it begins under.
                let with = if p.start >= back { last.clone() } else { held.clone() };
                self.step(Op::LinkClips { clips: vec![p.id.clone()], linked: None, links: Some(vec![with]) }, p);
            }
        }
        if back < until {
            let id = self.id(&c.id, "after");
            self.cut(c, c.id.clone(), back, id, [first, last]);
        }
        if at == c.start {
            self.step(Op::RemoveClip { id: c.id.clone(), alone: true }, c);
        } else if at < until {
            self.step(Op::TrimClip { id: c.id.clone(), edge: Edge::End, to: Some(at), delta_frames: None, restore: None, shortens: false, source_in: None, alone: true }, c);
        }
        hold.link = held;
        // Only a hold that goes past the clip's end needs room.
        if back > until {
            let by = back.minus(if at == until { at } else { until })?;
            self.make_room(until, by, Vec::new(), push)?;
        }
        self.steps.push(Step { op: Op::RestoreClip { clip: hold }, partner: None });
        Ok(())
    }

    /// The hold goes between what is before and what is behind, which moves: the sound pauses.
    fn between(&mut self, mut hold: Clip, push: bool) -> Result<()> {
        let c = self.clip;
        let at = hold.start;
        let (starts, ends) = (at == c.start, at == end(c)?);
        let (own, new) = (c.link.clone().filter(|_| self.linked()), self.link(""));
        // The clip's own side keeps the link; what is cut off from it has a new one.
        let links = if starts { [new, own] } else { [own, new] };
        let mut behind = Vec::new();
        for p in std::iter::once(c).chain(partners(self.tl, c)) {
            if p.start >= at {
                behind.push(p.id.clone());
            } else if end(p)? > at {
                let id = self.id(&p.id, "after");
                behind.push(id.clone());
                self.cut(p, p.id.clone(), at, id, links.clone());
            }
        }
        debug_assert!(!ends || !behind.contains(&c.id));
        self.make_room(at, hold.duration, behind, push)?;
        hold.link = None;
        self.steps.push(Step { op: Op::RestoreClip { clip: hold }, partner: None });
        Ok(())
    }

    /// Shift `behind`, what of the clip and its partners lies behind `from`, by
    /// `by`. Whatever else is in the way there goes along with `push`, together with
    /// what it is linked with; otherwise the edit is refused.
    fn make_room(&mut self, from: Time, by: Time, mut behind: Vec<String>, push: bool) -> Result<()> {
        let mine = |id: &str| *id == *self.clip.id || partners(self.tl, self.clip).any(|p| p.id == id);
        // The tracks on which something moves: that of the hold, and those of what is behind.
        let moves = |p: &Clip| end(p).is_ok_and(|e| e > from);
        let tracks: Vec<(Stream, u32)> = std::iter::once(self.clip).chain(partners(self.tl, self.clip).filter(|p| !behind.is_empty() && moves(p))).map(|p| (p.stream, p.track)).collect();
        let later: Vec<&Clip> = self.tl.clips.iter().filter(|o| !mine(&o.id) && o.start >= from && tracks.contains(&(o.stream, o.track))).collect();
        if push {
            for o in &later {
                for p in std::iter::once(*o).chain(partners(self.tl, o).filter(|p| p.start >= from)) {
                    if !behind.contains(&p.id) && !mine(&p.id) {
                        behind.push(p.id.clone());
                    }
                }
            }
        } else {
            for o in later {
                // Up to where the clip and its partners reach on that track, without the hold.
                let reach = std::iter::once(self.clip).chain(partners(self.tl, self.clip)).filter(|p| (p.stream, p.track) == (o.stream, o.track)).map(end).collect::<Result<Vec<_>>>()?;
                let reach = reach.into_iter().max().unwrap_or(from).max(from).plus(by)?;
                if reach > o.start {
                    let short = reach.minus(o.start)?;
                    return Err(invalid(format!("a hold of clip {:?} needs {short} s more room before clip {:?} at {} s. Give push true to move the later clips along, or a shorter duration", self.clip.id, o.id, o.start)));
                }
            }
        }
        if !behind.is_empty() {
            self.steps.push(Step { op: Op::ShiftClips { clips: behind, by }, partner: None });
        }
        Ok(())
    }
}

/// `shift_clips`: move clips by the same time, all at once, so that what meets
/// at a cut still does and a transition there stays.
pub(crate) fn shift(tl: &mut Timeline, clips: &[String], by: Time) -> Result<(Op, Op)> {
    if clips.is_empty() || by.is_zero() {
        return Err(invalid("shift_clips changes nothing"));
    }
    let mut moved = Vec::new();
    for id in clips {
        let i = tl.clips.iter().position(|c| c.id == *id).ok_or_else(|| invalid(format!("no clip with id {id:?}")))?;
        let c = tl.clips.remove(i);
        moved.push(Clip { start: c.start.plus(by)?, ..c });
    }
    for c in moved {
        crate::state::place_clip(tl, c)?;
    }
    let op = |by: Time| Op::ShiftClips { clips: clips.to_vec(), by };
    Ok((op(by), op(Time::ZERO.minus(by)?)))
}
