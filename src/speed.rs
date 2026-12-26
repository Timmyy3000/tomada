//! How fast a clip goes through its source, and `set_speed`.
//!
//! One rule gives every place in the source: `source_in` and what the clip has
//! covered since its start, which is the time into it times its speed. A clip
//! without a speed goes as the source does. At speed 0 it holds one frame, and
//! below 0 it goes back from `source_in`. Where it goes over from one speed to
//! another, [`crate::ramp`] says where it is.
//!
//! `set_speed` is not stored. It comes to clips put in the place of others, or
//! for a hold to cuts, one shift of what lies behind and the clip that holds,
//! and those are: replay and undo know nothing of it.

use crate::contract::{Clip, Code, Edge, Error, HoldSound, KeyEase, Op, Pitch, Ramp, Result, State, Stream, Time, Timeline};
use crate::footage::Behind;
use crate::media::Index;
use crate::links::{end, free_id, partners, source_ends, Step};
use crate::ramp::{Way, TICKS};
use crate::state::AssetCheck;
use crate::timeline::value_at;

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

const FREEZE: &str = "to hold a frame give at and duration as well, in seconds of the timeline, such as { \"op\": \"set_speed\", \"clip\": \"talk\", \"speed\": 0, \"at\": 12, \"duration\": 2 }";

impl Clip {
    /// The source time `into` seconds after the clip's start.
    pub fn source_at(&self, into: Time) -> Result<Time> {
        if self.ramped() {
            return self.way()?.source(into);
        }
        match self.speed {
            None => self.source_in.plus(into),
            Some(speed) => self.source_in.plus(into.times(speed)?),
        }
    }

    /// It goes over from one speed to another.
    pub fn ramped(&self) -> bool {
        !self.ramps.is_empty()
    }

    /// Where it is in its source, for one with ramps.
    pub(crate) fn way(&self) -> Result<Way> {
        Way::new(self.pace(), &self.ramps)
    }

    /// It changes speed between its own ends, and not only in a part that a cut or a trim took off.
    pub(crate) fn ramps_inside(&self) -> bool {
        self.shown_ramps().next().is_some()
    }

    /// How fast it goes at its start, or went before a ramp that is under way there. All through, when no ramp lies inside.
    pub(crate) fn opens(&self) -> Time {
        let gone = self.ramps.iter().rfind(|r| r.at.plus(r.duration).is_ok_and(|e| !e.is_positive()));
        gone.map_or(self.pace(), |r| r.to)
    }

    /// Those of its ramps that lie between its ends, at least in part.
    pub(crate) fn shown_ramps(&self) -> impl Iterator<Item = &Ramp> {
        self.ramps.iter().filter(|r| r.at < self.duration && r.at.plus(r.duration).is_ok_and(|e| e.is_positive()))
    }

    /// The slowest and the fastest it goes between its ends.
    pub(crate) fn speeds(&self) -> Result<(Time, Time)> {
        if self.ramped() { self.way()?.speeds(Time::ZERO, self.duration) } else { Ok((self.pace(), self.pace())) }
    }

    /// Its ramps as they would be with its start `by` seconds later on the same source.
    pub(crate) fn shift_ramps(&mut self, by: Time) -> Result<()> {
        self.ramps.iter_mut().try_for_each(|r| r.at.minus(by).map(|at| r.at = at))
    }

    /// The other goes as fast as this one at every time of the timeline, and over at the same times.
    pub(crate) fn alike(&self, o: &Clip) -> Result<bool> {
        if self.speed != o.speed || self.ramps.len() != o.ramps.len() {
            return Ok(false);
        }
        let by = o.start.minus(self.start)?;
        for (a, b) in self.ramps.iter().zip(&o.ramps) {
            if (a.duration, a.to, a.at) != (b.duration, b.to, b.at.plus(by)?) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// How it goes through its source, wherever on the timeline.
    pub(crate) fn pacing(&self) -> (Option<Time>, Vec<(Time, Time, Time)>) {
        (self.speed, self.ramps.iter().map(|r| (r.from, r.duration, r.to)).collect())
    }

    /// Both play the same source times at the same moments, where both do.
    pub(crate) fn in_step(&self, o: &Clip) -> Result<bool> {
        Ok(self.alike(o)? && match (self.ramps.first(), o.ramps.first()) {
            (Some(a), Some(b)) => a.from == b.from,
            _ => self.shows_at(Time::ZERO)? == o.shows_at(Time::ZERO)?,
        })
    }

    /// Its speed, 1 for one that has none. Of one with ramps, that before the first. Nothing is divided by that of a hold.
    pub(crate) fn pace(&self) -> Time {
        self.speed.filter(|s| !s.is_zero()).unwrap_or(Time::int(1))
    }

    /// The timeline time at which it comes to source time `at`, inside it or not.
    pub(crate) fn shows_at(&self, at: Time) -> Result<Time> {
        if self.ramped() {
            return self.start.plus(self.way()?.when(at)?);
        }
        self.start.plus(at.minus(self.source_in)?.over(self.pace())?)
    }

    /// The source frame on screen `into` seconds after the clip's start.
    pub(crate) fn frame_at(&self, index: &Index, into: Time) -> Result<i64> {
        let at = self.source_at(into)?;
        if self.backwards() { index.frame_before(at) } else { index.frame_at(at) }
    }

    /// It goes from the end of what it plays to the beginning.
    pub fn backwards(&self) -> bool {
        self.speed.is_some_and(Time::is_negative)
    }

    /// Its sound is not that of the file sample by sample, either way.
    pub(crate) fn paced(&self) -> bool {
        self.ramped() || self.speed.is_some_and(|s| s != Time::int(-1))
    }

    /// It holds one frame of its source.
    pub fn holds(&self) -> bool {
        self.speed == Some(Time::ZERO)
    }
}

/// The slowest and the fastest, and the largest number in the fraction.
const SPEEDS: (i64, i64) = (100, 100);
const PARTS: i64 = 1_000_000;

/// How many ramps a clip may have.
const RAMPS: usize = 200;

/// The rules of a clip's speed, whatever made it.
pub(crate) fn check(c: &Clip) -> Result<()> {
    if c.ramped() {
        check_ramps(c)?;
    }
    let Some(speed) = c.speed else { return Ok(()) };
    if c.still {
        return Err(invalid(format!("clip {:?} is a picture, which has no speed: make it as long as you want it with trim_clip", c.id)));
    }
    if speed.is_zero() {
        return if c.stream == Stream::Video { Ok(()) } else { Err(invalid(format!("clip {:?} is sound, and only a picture can be held", c.id))) };
    }
    if speed == Time::int(1) {
        return Err(invalid("speed 1 is the source's own, and stored as none"));
    }
    in_range(speed)
}

fn in_range(speed: Time) -> Result<()> {
    let pace = if speed.is_negative() { Time::ZERO.minus(speed)? } else { speed };
    if pace < Time::int(1).over(Time::int(SPEEDS.0))? || pace > Time::int(SPEEDS.1) {
        return Err(invalid(format!("the speed would be {:.4}; it can be from 1/{} to {}, and the same below 0 for backwards", speed.as_f64(), SPEEDS.0, SPEEDS.1)));
    }
    if pace.num() > PARTS || speed.den() > PARTS {
        return Err(invalid(format!("the speed would be {speed}; as a fraction it can have numbers up to {PARTS}. Give a rounder speed or duration, such as whole frames")));
    }
    Ok(())
}

/// Each ramp begins where the one before it leaves off, and the clip is where they say.
fn check_ramps(c: &Clip) -> Result<()> {
    if c.still || c.holds() || c.backwards() {
        return Err(invalid(format!("clip {:?} holds still or goes backwards, and a speed ramp is for one that goes forwards", c.id)));
    }
    if c.ramps.len() > RAMPS {
        return Err(invalid(format!("clip {:?} would have {} speed ramps; it can have {RAMPS}: cut it with split_clip first", c.id, c.ramps.len())));
    }
    let mut now = c.pace();
    for (i, r) in c.ramps.iter().enumerate() {
        in_range(r.to)?;
        if !r.duration.is_positive() || !r.to.is_positive() || r.to == now {
            return Err(invalid(format!("a speed ramp of clip {:?} has to last longer than 0 s and go forwards to another speed", c.id)));
        }
        if let Some(next) = c.ramps.get(i + 1) {
            let ends = r.at.plus(r.duration)?;
            let covers = r.duration.times(now.plus(r.to)?)?.over(Time::int(2))?;
            if next.at < ends || next.from != r.from.plus(covers)?.plus(next.at.minus(ends)?.times(r.to)?)? {
                return Err(invalid(format!("the speed ramps of clip {:?} do not follow on each other", c.id)));
            }
        }
        now = r.to;
    }
    if c.source_at(Time::ZERO)? != c.source_in {
        return Err(invalid(format!("the speed ramps of clip {:?} do not begin where it does", c.id)));
    }
    Ok(())
}

/// The edits `set_speed` comes to, and what to say of them first.
pub(crate) fn spread(state: &State, op: &Op, rev: i64, nth: usize, check: &dyn AssetCheck) -> Result<(Vec<Step>, Vec<String>)> {
    let Op::SetSpeed { clip, speed, at, duration, sound, push, pitch } = op else { return Err(invalid("not a set_speed")) };
    let tl = state.timeline.as_ref().ok_or_else(|| invalid("this project has no timeline; create a project with frame_rate to place clips"))?;
    let c = tl.clips.iter().find(|c| c.id == *clip).ok_or_else(|| invalid(format!("no clip with id {clip:?}")))?;
    if *speed != Some(Time::ZERO) {
        if sound.is_some() {
            return Err(invalid(format!("sound is for a frame that is held, with speed 0: {FREEZE}")));
        }
        if let Some(at) = at {
            let speed = speed.ok_or_else(|| invalid("with at give speed too, the one to go over to from there, such as \"1/4\"; duration is how long that takes"))?;
            return ramp(state, tl, c, speed, *at, *duration, *pitch, *push, check);
        }
        return change(state, tl, c, *speed, *duration, *pitch, *push);
    }
    if pitch.is_some() {
        return Err(invalid("pitch is for sound that goes faster or slower; a held frame takes sound, on or pause"));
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
    let mut made = Making { state, tl, clip: c, rev, nth, taken: Vec::new(), steps: Vec::new(), said: Vec::new() };
    let hold = made.hold(*at, *lasts, check)?;
    match sound.unwrap_or(HoldSound::On) {
        HoldSound::On => made.over(hold, *push, check)?,
        HoldSound::Pause => made.between(hold, *push)?,
    }
    Ok((made.steps, made.said))
}

/// What to say of sound whose pitch nobody asked about: it follows the speed.
pub(crate) fn unasked_pitch(state: &State, op: &Op, steps: &[Step]) -> Option<String> {
    let Op::SetSpeed { pitch: None, .. } = op else { return None };
    let before = |c: &Clip| state.timeline.as_ref()?.clips.iter().find(|b| b.id == c.id).map(Clip::pacing);
    let made = steps.iter().filter_map(|s| if let Op::ReplaceClips { clips } = &s.op { Some(clips) } else { None }).flatten();
    let sound = made.into_iter().find(|c| c.stream == Stream::Audio && if c.ramped() { c.ramps_inside() || c.opens() != Time::int(1) } else { c.paced() } && before(c) != Some(c.pacing()))?;
    if sound.ramps_inside() {
        return Some(format!("the sound of clip {:?} gets lower and higher with its speed (pitch \"follow\"): keeping the pitch is not possible yet", sound.id));
    }
    let pace = sound.opens().as_f64().abs();
    Some(format!("the sound of clip {:?} is {} with its speed (pitch \"follow\"): keeping the pitch is not possible yet", sound.id, if pace > 1.0 { "higher" } else { "lower" }))
}

/// Another speed for a clip and those it is linked with, which stay in step.
fn change(state: &State, tl: &Timeline, c: &Clip, speed: Option<Time>, lasts: Option<Time>, pitch: Option<Pitch>, push: bool) -> Result<(Vec<Step>, Vec<String>)> {
    if c.still || c.holds() {
        return Err(invalid(format!("clip {:?} holds still, and has no speed: make it longer or shorter with trim_clip", c.id)));
    }
    let (new, less) = match (speed, lasts) {
        (Some(speed), None) => (speed, false),
        // What it plays of its source, in that time.
        (None, Some(lasts)) if lasts.is_positive() => match c.ramped() {
            true => speed_for(c.source_at(c.duration)?.minus(c.source_in)?, lasts)?,
            false => speed_for(c.duration.times(c.pace())?, lasts)?,
        },
        (None, Some(_)) => return Err(invalid("duration must be greater than zero")),
        (Some(_), Some(_)) => return Err(invalid("give speed, or duration for how long the clip is to last, not both; with at as well they make a ramp that begins there and takes that long")),
        (None, None) => return Err(invalid(format!("set_speed needs speed, such as 2 or \"1/2\", or duration, how long the clip is to last. Or {FREEZE}"))),
    };
    let mut group: Vec<Clip> = std::iter::once(c).chain(partners(tl, c)).cloned().collect();
    let ramped = group.iter().any(Clip::ramped);
    let mut said = Vec::new();
    if ramped {
        // One speed all through first, and what follows is as ever.
        in_range(new)?;
        same_way(c, &group)?;
        let one = if new.is_negative() { Time::ZERO.minus(new)? } else { new };
        let even = Clip { speed: Some(one).filter(|s| *s != Time::int(1)), ramps: Vec::new(), ..c.clone() };
        let moves = |t: Time| even.shows_at(c.source_at(t.minus(c.start)?)?);
        group = group.iter().map(|p| laid(p, even.speed, &[], &moves)).collect::<Result<_>>()?;
        said.push(format!("clip {:?} goes at one speed now, and its speed ramps are gone: to change the speed from some moment on, give at", c.id));
    } else if new == c.pace() {
        return Err(invalid("set_speed changes nothing"));
    }
    let c = &group[0].clone();
    if less {
        in_range(new)?;
    }
    let by = new.over(c.pace())?;
    let mut made: Vec<Clip> = Vec::new();
    for p in &group {
        made.push(match by.is_negative() {
            true => scaled(&mirrored(p, c)?, c.start, Time::ZERO.minus(by)?)?,
            false => scaled(p, c.start, by)?,
        });
    }
    if let Some(lasts) = lasts.filter(|_| less) {
        // Exactly as long as it is to last, and those that end with it too.
        let (was, until) = (end(&made[0])?, c.start.plus(lasts)?);
        for now in &mut made {
            if end(now)? == was {
                shortened(now, until)?;
            }
        }
    }
    let (steps, more) = put(state, tl, &c.id, made, pitch, push)?;
    said.extend(more);
    Ok((steps, said))
}

/// Those clips, the one that is changed and its partners, in the place of what they were.
fn put(state: &State, tl: &Timeline, id: &str, made: Vec<Clip>, pitch: Option<Pitch>, push: bool) -> Result<(Vec<Step>, Vec<String>)> {
    let c = tl.clips.iter().find(|c| c.id == id).ok_or_else(|| invalid(format!("no clip with id {id:?}")))?;
    let group: Vec<&Clip> = std::iter::once(c).chain(partners(tl, c)).collect();
    for (p, now) in group.iter().zip(&made) {
        if now.start.is_negative() {
            return Err(invalid(format!("clip {:?}, which is linked to {:?}, would start at {} s, before the timeline; move them later first", p.id, c.id, now.start)));
        }
        check(now)?;
        if now.stream == Stream::Audio && now.paced() && pitch.is_some_and(|p| p != Pitch::Follow) {
            return Err(invalid(format!("clip {:?} is sound, and at another speed only pitch \"follow\" is built yet: higher when faster, lower when slower. Give that, or for the picture alone unlink it with link_clips first", p.id)));
        }
    }
    let mut made = made;
    let place = |p: &Clip| (p.stream, p.track);
    let mut goes: Option<(Behind, Time)> = None;
    if push {
        // What comes after them on their tracks goes along, all by the same: as the end of the picture does, so that
        // a cut stays one, or further where a sound that is longer needs it.
        let (shown, now) = group.iter().zip(&made).find(|(p, _)| p.stream == Stream::Video).unwrap_or((&group[0], &made[0]));
        let mut by = end(now)?.minus(end(shown)?)?;
        let mut later: Vec<&Clip> = Vec::new();
        for on in group.iter().map(|p| place(p)) {
            let last = |of: &mut dyn Iterator<Item = &Clip>| of.filter(|p| place(p) == on).try_fold(Time::ZERO, |last, p| Ok::<_, Error>(last.max(end(p)?)));
            let was = last(&mut group.iter().copied())?;
            let now = last(&mut made.iter())?;
            for o in tl.clips.iter().filter(|o| place(o) == on && o.start >= was) {
                by = by.max(now.minus(o.start)?);
                if !later.iter().any(|l| l.id == o.id) {
                    later.push(o);
                }
            }
        }
        let mine = |id: &str| group.iter().any(|p| p.id == id);
        goes = Some((Behind::of_clip(state, c.group.as_deref(), later, end(shown)?, mine), by));
    }
    let with: &[(&Clip, &Clip)] = goes.as_ref().map_or(&[], |(b, _)| &b.with);
    let stay: Vec<&Clip> = tl.clips.iter().filter(|o| !group.iter().any(|p| p.id == o.id) && !with.iter().any(|(p, _)| p.id == o.id)).collect();
    for now in &made {
        let until = end(now)?;
        let Some(o) = stay.iter().find(|o| place(o) == place(now) && o.start < until && end(o).is_ok_and(|e| e > now.start)) else { continue };
        if o.start < now.start || push {
            return Err(invalid(format!("clip {:?} would be at {} .. {until} s to stay in step, where clip {:?} is until {} s; move or trim that one first", now.id, now.start, o.id, end(o)?)));
        }
        let short = until.minus(o.start)?;
        return Err(invalid(format!("clip {:?} would last {} s and needs {short} s more room before clip {:?} at {} s. Give push true to move the later clips along, or a duration that fits", now.id, now.duration, o.id, o.start)));
    }
    let (mut steps, mut said) = (Vec::new(), Vec::new());
    if let Some((behind, by)) = goes.as_ref().filter(|(_, by)| !by.is_zero()) {
        let stay: Vec<&Clip> = stay.into_iter().chain(&made).collect();
        let moved = moved(with, *by, &stay)?;
        made.extend(moved);
        steps.extend(behind.beside(state, *by).map(|op| Step { op, partner: None }));
        said.extend(behind.told_of_clip(&c.id, *by));
    }
    steps.insert(0, Step { op: Op::ReplaceClips { clips: made }, partner: None });
    Ok((steps, said))
}

/// What a clip goes together with has to go as it does for one ramp to fit both.
fn same_way(c: &Clip, group: &[Clip]) -> Result<()> {
    for p in group {
        if p.still || !c.alike(p)? {
            return Err(invalid(format!("clip {:?} is linked to {:?} and does not go at the same speed all through: unlink it with link_clips first, or give both one speed with set_speed and no at", p.id, c.id)));
        }
    }
    Ok(())
}

/// A clip whose moments are moved as `moves` says, a time of the timeline to another, with all that has
/// a place in it. `ramps` have their times on the timeline, and their places in the source of this clip.
fn laid(p: &Clip, speed: Option<Time>, ramps: &[Ramp], moves: &dyn Fn(Time) -> Result<Time>) -> Result<Clip> {
    let mut now = Clip { speed, ramps: ramps.to_vec(), start: moves(p.start)?, resampler: None, ..p.clone() };
    now.shift_ramps(now.start)?;
    if now.ramped() && now.start != p.start {
        now.source_in = now.source_at(Time::ZERO)?;
        if now.source_in.is_negative() && !p.source_in.is_negative() {
            // Times inside a ramp are rounded down, and this one begins with its file.
            let one = Time::new(1, TICKS).expect("a time");
            now.start = now.start.plus(one)?;
            now.shift_ramps(one)?;
            now.source_in = now.source_at(Time::ZERO)?;
        }
    }
    let to = |into: Time| moves(p.start.plus(into)?)?.minus(now.start);
    now.duration = to(p.duration)?;
    now.fade_in = to(p.fade_in)?;
    now.fade_out = now.duration.minus(to(p.duration.minus(p.fade_out)?)?)?;
    for (g, was) in now.gains.iter_mut().zip(&p.gains) {
        let until = was.offset.plus(was.duration)?;
        let (first, last) = (was.offset.minus(was.cut_before)?, until.plus(was.cut_after)?);
        let (a, b) = (to(first)?, to(last)?);
        (g.offset, g.duration) = (to(was.offset)?, to(until)?.minus(to(was.offset)?)?);
        (g.cut_before, g.cut_after) = (g.offset.minus(a)?, b.minus(to(until)?)?);
        // Up and down it takes as long as the shorter of both would.
        g.ramp = to(first.plus(was.ramp)?)?.minus(a)?.min(b.minus(to(last.minus(was.ramp)?)?)?);
    }
    for k in now.keyframes.iter_mut().flat_map(|l| l.keys.iter_mut()) {
        k.at = key_time(to(k.at)?)?;
    }
    Ok(now)
}

/// Rounded down to a microsecond, when it is finer than that.
fn rounded(t: Time) -> Result<Time> {
    if t.den() <= TICKS { Ok(t) } else { Time::new(t.times(Time::int(TICKS))?.floor(), TICKS).ok_or_else(|| invalid("that time cannot be worked out")) }
}

/// To the nearest microsecond, when it is finer than a key's time may be.
pub(crate) fn key_time(t: Time) -> Result<Time> {
    if t.den() <= TICKS { Ok(t) } else { rounded(t.plus(Time::new(1, 2 * TICKS).expect("a time"))?) }
}

/// The speed at which `covers` seconds of a source last `lasts`, and whether it is a little less than that:
/// a part that was cut inside a ramp begins or ends at a place that no fraction a speed may have fits.
fn speed_for(covers: Time, lasts: Time) -> Result<(Time, bool)> {
    let exact = covers.over(lasts)?;
    let fits = |n: i64, d: i64| n.unsigned_abs() <= PARTS as u64 && d <= PARTS;
    if fits(exact.num(), exact.den()) {
        return Ok((exact, false));
    }
    // The largest fraction below it: between two that lie around it there is always their sum.
    let (n, d) = (exact.num().unsigned_abs() as i128, exact.den() as i128);
    let (mut low, mut high) = ((n / d, 1i128), (n / d + 1, 1i128));
    let most = PARTS as i128;
    // A million steps at most, which is a few milliseconds.
    while low.0 + high.0 <= most && low.1 + high.1 <= most {
        let middle = (low.0 + high.0, low.1 + high.1);
        if middle.0 * d <= n * middle.1 { low = middle } else { high = middle }
    }
    let sign = if exact.is_negative() { -1 } else { 1 };
    Time::new(sign * low.0 as i64, low.1 as i64).map(|s| (s, true)).ok_or_else(|| invalid("that speed cannot be worked out"))
}

/// Ends at `until`, a next to nothing sooner than it did.
pub(crate) fn shortened(now: &mut Clip, until: Time) -> Result<()> {
    now.duration = until.minus(now.start)?;
    for g in &mut now.gains {
        let over = g.offset.plus(g.duration)?.minus(now.duration)?;
        if over.is_positive() {
            g.duration = g.duration.minus(over)?;
            g.cut_after = if g.ramp.is_zero() { g.cut_after } else { g.cut_after.plus(over)? };
        }
    }
    let over = now.fade_in.plus(now.fade_out)?.minus(now.duration)?;
    if over.is_positive() {
        let out = over.min(now.fade_out);
        now.fade_out = now.fade_out.minus(out)?;
        now.fade_in = now.fade_in.minus(over.minus(out)?)?;
    }
    Ok(())
}

/// From `at` on to another speed, within `lasts` seconds: the clip and those it is linked with.
#[allow(clippy::too_many_arguments)]
fn ramp(state: &State, tl: &Timeline, c: &Clip, speed: Time, at: Time, lasts: Option<Time>, pitch: Option<Pitch>, push: bool, check: &dyn AssetCheck) -> Result<(Vec<Step>, Vec<String>)> {
    if c.still || c.holds() {
        return Err(invalid(format!("clip {:?} holds still, and has no speed: make it longer or shorter with trim_clip", c.id)));
    }
    if c.backwards() || speed.is_negative() {
        return Err(invalid("a clip goes over to another speed only forwards: for one that turns back, cut it there with split_clip and give the part behind a speed below 0, without at"));
    }
    in_range(speed)?;
    let until = end(c)?;
    if at < c.start || at >= until {
        return Err(invalid(format!("clip {:?} covers {} .. {until} s; at {at} s it is not there to change speed. at is a time of the timeline, as the edits before this one have left it", c.id, c.start)));
    }
    if lasts.is_some_and(|d| !d.is_positive()) {
        return Err(invalid("duration must be greater than zero"));
    }
    let group: Vec<Clip> = std::iter::once(c).chain(partners(tl, c)).cloned().collect();
    same_way(c, &group)?;
    let into = at.minus(c.start)?;
    // Those before, one that begins at the same moment and is replaced, and those behind.
    let first = c.ramps.partition_point(|r| r.at < into);
    let (earlier, rest) = c.ramps.split_at(first);
    let replaces = rest.first().is_some_and(|r| r.at == into);
    let later = &rest[usize::from(replaces)..];
    if let Some(r) = earlier.last().filter(|r| r.at.plus(r.duration).is_ok_and(|e| into < e)) {
        let (a, b) = (c.start.plus(r.at)?, c.start.plus(r.at.plus(r.duration)?)?);
        let mut ways = Vec::new();
        if b < until {
            ways.push(format!("begin at {b} s or later"));
        }
        if a >= c.start {
            ways.push(format!("begin at {a} s to put this in the place of that"));
        }
        if ways.is_empty() {
            ways.push("give the clip one speed first, with speed and no at".into());
        }
        return Err(invalid(format!("clip {:?} is on its way to speed {} from {a} to {b} s: {}", c.id, r.to, ways.join(", or "))));
    }
    let before = earlier.last().map_or(c.pace(), |r| r.to);
    let from = c.source_at(into)?;
    // What is left of the source for it: to the next ramp, or the clip's end.
    let mut speeds = speed;
    let kept: Vec<&Ramp> = later.iter().filter(|r| std::mem::replace(&mut speeds, r.to) != r.to).collect();
    // One that a trim or a cut left behind the end is no limit, the end is.
    let ends = c.source_at(c.duration)?;
    let next = kept.first().filter(|r| r.from < ends);
    let left = next.map_or(ends, |r| r.from);
    let mut ramps = earlier.to_vec();
    let mut goes = None;
    if speed != before {
        let both = before.plus(speed)?;
        let longest = rounded(left.minus(from)?.times(Time::int(2))?.over(both)?)?;
        let what = || next.map_or("the clip ends".to_string(), |r| format!("the next ramp, to speed {}, begins", r.to));
        if !longest.is_positive() {
            return Err(invalid(format!("at {at} s there is no room for a ramp in clip {:?} before {}: begin sooner", c.id, what())));
        }
        let duration = match lasts {
            Some(lasts) if lasts > longest => return Err(invalid(format!("from {at} s clip {:?} has only as much of its source left as a ramp to speed {speed} of {longest} s takes, before {}: give duration {longest} or less, or begin sooner", c.id, what()))),
            Some(lasts) => lasts,
            None => longest.min(Time::new(1, 2).expect("a time")),
        };
        ramps.push(Ramp { at: into, duration, to: speed, from });
        goes = Some(duration);
    } else if !replaces {
        return Err(invalid(format!("clip {:?} goes at speed {speed} already at {at} s. In a batch each edit goes by what the ones before it have made: give the ramps in order of time", c.id)));
    }
    // Those behind stay on their place in the source, and last as long as they did.
    for r in kept {
        let now = Clip { ramps: ramps.clone(), ..c.clone() };
        let next = Ramp { at: now.shows_at(r.from)?.minus(c.start)?, ..*r };
        if let Some(last) = ramps.last() {
            let ends = last.at.plus(last.duration)?;
            if next.at < ends && r.from >= c.source_at(c.duration)? {
                // Out of sight behind the clip's end, and no longer where it could be.
                break;
            }
            if next.at < ends {
                return Err(invalid(format!("the ramp to speed {} at {} s would then go on beyond where the one to speed {} begins: make that one shorter first", last.to, c.start.plus(last.at)?, r.to)));
            }
        }
        ramps.push(next);
    }
    let now = Clip { ramps, ..c.clone() };
    let moves = |t: Time| if t <= at { Ok(t) } else { now.shows_at(c.source_at(t.minus(c.start)?)?) };
    let mut made = Vec::new();
    for p in &group {
        // The others are as far ahead in their files all through.
        let ahead = p.source_at(at.minus(p.start)?)?.minus(from)?;
        let ramps: Vec<Ramp> = now.ramps.iter().map(|r| Ok(Ramp { at: r.at.plus(c.start)?, from: r.from.plus(ahead)?, ..*r })).collect::<Result<_>>()?;
        made.push(laid(p, c.speed, &ramps, &moves)?);
    }
    let picture = made.iter().find(|p| p.stream == Stream::Video).map(|p| repeats(p, tl.frame_rate, check)).transpose()?.flatten();
    let long = made[0].duration;
    let (steps, more) = put(state, tl, &c.id, made, pitch, push)?;
    let mut text = match goes {
        Some(lasts) => format!("clip {:?} goes from speed {before} to {speed} from {} to {} s, and stays at it until ", c.id, short(at), short(at.plus(lasts)?)),
        None => format!("clip {:?} has no ramp at {} s any more, and stays at speed {speed} until ", c.id, short(at)),
    };
    let mut behind = now.ramps.iter().filter(|r| r.at > into && r.at < long);
    text += &match behind.next() {
        Some(r) => format!("its ramp to {} at {} s", r.to, short(c.start.plus(r.at)?)),
        None => "its end".to_string(),
    };
    for r in behind {
        text += &format!(", then to {} at {} s", r.to, short(c.start.plus(r.at)?));
    }
    text += &format!(". It is {} s long now and ends at {} s", short(long), short(c.start.plus(long)?));
    if let (Some(took), None) = (goes, lasts) {
        text += &format!(". No duration was given, so the ramp takes {} s{}", short(took), if took < Time::new(1, 2).expect("a time") { ", all there is room for" } else { "" });
    }
    if let Some(slow) = picture {
        text += &format!(". For {slow:.1} s in all it shows less than one new frame of its file for each frame of the film, so frames repeat and the picture can stutter");
    }
    Ok((steps, std::iter::once(text).chain(more).collect()))
}

/// Seconds for a reader: to the thousandth.
fn short(t: Time) -> String {
    let text = format!("{:.3}", t.as_f64());
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// For how many seconds a slowed picture has fewer frames than the film.
fn repeats(p: &Clip, fps: Time, check: &dyn AssetCheck) -> Result<Option<f64>> {
    let Some(video) = check.media(&p.media)?.and_then(|m| m.video) else { return Ok(None) };
    if !p.ramped() || !video.frame_rate.is_positive() {
        return Ok(None);
    }
    let (way, enough) = (p.way()?, (fps.as_f64() / video.frame_rate.as_f64()).min(1.0));
    let parts = p.duration.times(fps)?.ceil().clamp(1, 20_000);
    let slow = (0..parts).map(|i| way.place(p.duration.times(Time::new(2 * i + 1, 2 * parts).expect("a time"))?)).filter(|at| at.as_ref().map_or(true, |at| at.speed < enough - 1e-9));
    let slow = slow.collect::<Result<Vec<_>>>()?.len() as f64 / parts as f64 * p.duration.as_f64();
    Ok((slow >= 0.05).then_some(slow))
}

/// `later` and all they are linked with, wherever that is: each with the one it goes along with.
pub(crate) fn along<'t>(tl: &'t Timeline, later: Vec<&'t Clip>) -> Vec<(&'t Clip, &'t Clip)> {
    let mut out: Vec<(&Clip, &Clip)> = later.iter().map(|o| (*o, *o)).collect();
    for o in later {
        for p in partners(tl, o) {
            if !out.iter().any(|(m, _)| m.id == p.id) {
                out.push((p, o));
            }
        }
    }
    out
}

/// Those clips moved by `by`. One that cannot because of what stays is named: left behind, it would be out of step.
pub(crate) fn moved(with: &[(&Clip, &Clip)], by: Time, stay: &[&Clip]) -> Result<Vec<Clip>> {
    let one = |(p, o): &(&Clip, &Clip)| {
        let now = Clip { start: p.start.plus(by)?, ..(*p).clone() };
        let until = end(&now)?;
        let linked = if p.id == o.id { String::new() } else { format!(", which is linked to {:?},", o.id) };
        let cannot = |why: String| invalid(format!("clip {:?}{linked} has to move along to {} s, {why}, or unlink it with link_clips", p.id, now.start));
        if now.start.is_negative() {
            return Err(cannot("which is before the timeline; move it later first".into()));
        }
        match stay.iter().find(|s| (s.stream, s.track) == (p.stream, p.track) && s.start < until && end(s).is_ok_and(|e| e > now.start)) {
            Some(s) => Err(cannot(format!("where clip {:?} is in the way; move or trim that one first", s.id))),
            None => Ok(now),
        }
    };
    with.iter().map(one).collect()
}

/// `p` the other way round, in the time that `c` takes: what both show and
/// sound like from its end to its start. A second time it is as it was.
fn mirrored(p: &Clip, c: &Clip) -> Result<Clip> {
    let mut now = p.clone();
    now.start = c.start.plus(end(c)?)?.minus(end(p)?)?;
    if !p.still && !p.holds() {
        now.source_in = p.source_at(p.duration)?;
        now.speed = Some(Time::ZERO.minus(p.pace())?);
    }
    for g in &mut now.gains {
        g.offset = p.duration.minus(g.offset)?.minus(g.duration)?;
        std::mem::swap(&mut g.cut_before, &mut g.cut_after);
    }
    now.gains.reverse();
    // What hangs on moments stays where it is in the film, and keeps its order and its eases.
    for lane in now.keyframes.iter_mut().filter(|l| l.keys.iter().any(|k| k.on.is_none())) {
        for k in &mut lane.keys {
            k.at = p.duration.minus(k.at)?;
        }
        // The way into a key is now the way out of it, into the one that was before.
        lane.keys.reverse();
        let eases = lane.keys.iter().map(|k| turned(k.ease)).collect::<Option<Vec<KeyEase>>>();
        let eases = eases.ok_or_else(|| invalid(format!("clip {:?} has a key whose cubic_bezier would go further than 10 the other way round, and cannot go backwards with it: give it y1 and y2 from -9 to 10 first", p.id)))?;
        let n = eases.len();
        (0..n).for_each(|i| lane.keys[i].ease = eases[(i + n - 1) % n]);
    }
    Ok(now)
}

/// The same curve gone the other way. One that runs past its end and settles
/// there cannot be: it does so at the key it now comes to. `None`: a curve
/// that would be out of what one may be.
fn turned(ease: KeyEase) -> Option<KeyEase> {
    // Rounded, so that a second time it is what it was.
    let from_one = |v: f64| ((1.0 - v) * 1e12).round() / 1e12 + 0.0;
    let made = match ease {
        KeyEase::EaseIn => KeyEase::EaseOut,
        KeyEase::EaseOut => KeyEase::EaseIn,
        KeyEase::CubicBezier(x1, y1, x2, y2) => KeyEase::CubicBezier(from_one(x2), from_one(y2), from_one(x1), from_one(y1)),
        KeyEase::Hold => KeyEase::Jump,
        KeyEase::Jump => KeyEase::Hold,
        same => same,
    };
    crate::easing::valid_ease(made).is_ok().then_some(made)
}

/// A clip `by` times as fast, with all that has a place in it, about the timeline time `about`.
fn scaled(p: &Clip, about: Time, by: Time) -> Result<Clip> {
    let mut now = p.clone();
    now.start = about.plus(p.start.minus(about)?.over(by)?)?;
    now.duration = p.duration.over(by)?;
    if !p.still && !p.holds() {
        now.speed = Some(p.pace().times(by)?).filter(|s| *s != Time::int(1));
    }
    // The engine names the filter for the speed it has now.
    now.resampler = None;
    (now.fade_in, now.fade_out) = (p.fade_in.over(by)?, p.fade_out.over(by)?);
    for g in &mut now.gains {
        for t in [&mut g.offset, &mut g.duration, &mut g.ramp, &mut g.cut_before, &mut g.cut_after] {
            *t = t.over(by)?;
        }
    }
    for k in now.keyframes.iter_mut().flat_map(|l| l.keys.iter_mut()) {
        k.at = key_time(k.at.over(by)?)?;
    }
    Ok(now)
}

struct Making<'a> {
    state: &'a State,
    tl: &'a Timeline,
    clip: &'a Clip,
    rev: i64,
    nth: usize,
    /// Ids that are given away already.
    taken: Vec<String>,
    steps: Vec<Step>,
    said: Vec<String>,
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

    fn step(&mut self, op: Op) {
        self.steps.push(Step { op, partner: None });
    }

    /// The clip that holds what `self.clip` shows at `at`, for `lasts` seconds from there.
    fn hold(&mut self, at: Time, lasts: Time, check: &dyn AssetCheck) -> Result<Clip> {
        let c = self.clip;
        // The very output frame: at its end, the last there is.
        let rate = self.tl.frame_rate;
        let last = end(c)?.times(rate)?.ceil() - 1;
        let frame = at.times(rate)?.floor().min(last);
        let into = Time::int(frame).over(rate)?.minus(c.start)?.max(Time::ZERO);
        // Backwards it shows what is just before that time: less than any frame lasts.
        let just = if c.backwards() { Time::new(1, 1_000_000).expect("a time") } else { Time::ZERO };
        let mut hold = Clip { id: self.id(&c.id, "hold"), start: at, source_in: c.source_at(into)?.minus(just)?.max(Time::ZERO), duration: lasts, speed: Some(Time::ZERO), ramps: Vec::new(), link: None, ..c.clone() };
        // What moves stands still too, as it was then.
        for lane in &mut hold.keyframes {
            // Inside what the property takes, as it is drawn: an easing can run past its key.
            let value = crate::state::held_key_value(c, lane, value_at(&lane.keys, into)?, check)?;
            lane.keys.truncate(1);
            (lane.keys[0].at, lane.keys[0].value, lane.keys[0].on) = (Time::ZERO, value, None);
        }
        Ok(hold)
    }

    /// Cut `of` at `at`; the part behind is called `id`.
    fn cut(&mut self, of: &Clip, name: String, at: Time, id: String, links: [Option<String>; 2]) -> Result<()> {
        let (whole, out) = (of.start.plus(of.fade_in)?, end(of)?.minus(of.fade_out)?);
        let fade = if at < whole { Some(format!("fades in until {whole} s")) } else if at > out { Some(format!("fades out from {out} s on")) } else { None };
        if let Some(fade) = fade {
            return Err(invalid(format!("the hold cuts the sound of clip {:?} at {at} s, and {:?} {fade}: hold another frame or for another duration, or shorten the fade with set_fade first", self.clip.id, of.id)));
        }
        let links = self.linked().then_some(links);
        self.step(Op::SplitClip { id: name, at: Some(at), frame: None, new_id: Some(id), source_in: None, alone: false, links });
        Ok(())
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
                let file = source_ends(p, check)?.map(|e| p.shows_at(e)).transpose()?;
                let next = self.tl.clips.iter().filter(|o| (o.stream, o.track) == (p.stream, p.track) && o.start >= until).map(|o| o.start).min();
                let to = [file, next].into_iter().flatten().fold(back, Time::min);
                if level && to > until {
                    self.step(Op::TrimClip { id: p.id.clone(), edge: Edge::End, to: Some(to), delta_frames: None, restore: None, shortens: false, source_in: None, alone: true });
                }
                continue;
            }
            // From behind, so that the name stays with what is before.
            if inside(back) && back < until {
                let id = self.id(&p.id, "after");
                let before = if inside(at) || at > p.start { first.clone() } else { held.clone() };
                self.cut(p, p.id.clone(), back, id, [before, last.clone()])?;
            }
            if inside(at) {
                let id = self.id(&p.id, "during");
                self.cut(p, p.id.clone(), at, id, [first.clone(), held.clone()])?;
            } else if p.start >= at && !(inside(back) && back < until) {
                // Whole, it goes with the part of the picture it begins under.
                let with = if p.start >= back { last.clone() } else { held.clone() };
                self.step(Op::LinkClips { clips: vec![p.id.clone()], linked: None, links: Some(vec![with]) });
            }
        }
        if back < until {
            let id = self.id(&c.id, "after");
            self.cut(c, c.id.clone(), back, id, [first, last])?;
        }
        if at == c.start {
            self.step(Op::RemoveClip { id: c.id.clone(), alone: true });
        } else if at < until {
            self.step(Op::TrimClip { id: c.id.clone(), edge: Edge::End, to: Some(at), delta_frames: None, restore: None, shortens: false, source_in: None, alone: true });
        }
        hold.link = held;
        // Only a hold that goes past the clip's end needs room.
        if back > until {
            let by = back.minus(if at == until { at } else { until })?;
            self.make_room(&hold, until, by, Vec::new(), push)?;
        }
        self.step(Op::RestoreClip { clip: hold });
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
                self.cut(p, p.id.clone(), at, id, links.clone())?;
            }
        }
        debug_assert!(!ends || !behind.contains(&c.id));
        self.make_room(&hold, at, hold.duration, behind, push)?;
        hold.link = None;
        self.step(Op::RestoreClip { clip: hold });
        Ok(())
    }

    /// Shift `behind`, what of the clip and its partners lies behind `from`, by
    /// `by`. Whatever else is in the way there goes along with `push`, together with
    /// what it is linked with; otherwise the edit is refused.
    fn make_room(&mut self, hold: &Clip, from: Time, by: Time, mut behind: Vec<String>, push: bool) -> Result<()> {
        let mine = |id: &str| *id == *self.clip.id || partners(self.tl, self.clip).any(|p| p.id == id);
        // The tracks on which something moves: that of the hold, and those of what is behind.
        let moves = |p: &Clip| end(p).is_ok_and(|e| e > from);
        let tracks: Vec<(Stream, u32)> = std::iter::once(self.clip).chain(partners(self.tl, self.clip).filter(|p| !behind.is_empty() && moves(p))).map(|p| (p.stream, p.track)).collect();
        let later: Vec<&Clip> = self.tl.clips.iter().filter(|o| !mine(&o.id) && o.start >= from && tracks.contains(&(o.stream, o.track))).collect();
        let mut beside = None;
        if push {
            let goes = Behind::of_clip(self.state, self.clip.group.as_deref(), later, from, mine);
            let with = &goes.with;
            let stay: Vec<&Clip> = self.tl.clips.iter().filter(|o| !behind.contains(&o.id) && !with.iter().any(|(p, _)| p.id == o.id)).chain([hold]).collect();
            moved(with, by, &stay)?;
            behind.extend(with.iter().map(|(p, _)| p.id.clone()));
            beside = goes.beside(self.state, by);
            self.said.extend(goes.told_of_clip(&self.clip.id, by));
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
            self.step(Op::ShiftClips { clips: behind, by });
        }
        if let Some(op) = beside {
            self.step(op);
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
