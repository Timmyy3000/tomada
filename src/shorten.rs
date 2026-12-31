//! `take_out`: stretches of time leave the film, and what comes after them
//! moves up. The clips that were named are cut there, with those that have to
//! stay in step with them. Whatever else lies over a cut goes on through it and
//! ends sooner by as much, and captions, layers and the keys of groups keep
//! their place over what was said: up to a cut everything looks as it did, and
//! from it on as it did after. It comes to ops there are, and those are
//! stored: replay knows nothing of it.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::contract::{Animated, Clip, Code, Edge, Effect, Error, Gain, KeyEase, KeyValue, Keyframe, Keyframes, Layer, Motion, MotionTrack, Op, Result, Role, State, Stream, Time, Timeline};
use crate::effects::stored;
use crate::links::{end, free_id, Step};
use crate::state::{self, AssetCheck};
use crate::{easing, groups, locks};

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

/// Stretches that go, in order and apart, with how much goes before each.
pub(crate) struct Gone {
    all: Vec<[Time; 2]>,
    before: Vec<Time>,
}

impl Gone {
    /// Of stretches in order. Those that touch are one.
    pub fn new(stretches: &[[Time; 2]]) -> Result<Gone> {
        let mut out = Gone { all: Vec::with_capacity(stretches.len()), before: Vec::new() };
        for [a, b] in stretches {
            match out.all.last_mut().filter(|l| l[1] == *a) {
                Some(l) => l[1] = *b,
                None => out.all.push([*a, *b]),
            }
        }
        let mut sum = Time::ZERO;
        for [a, b] in &out.all {
            out.before.push(sum);
            sum = sum.plus(b.minus(*a)?)?;
        }
        Ok(out)
    }

    /// Where a time is once they are gone.
    pub fn now(&self, at: Time) -> Result<Time> {
        let n = self.all.partition_point(|s| s[0] < at);
        let Some(i) = n.checked_sub(1) else { return Ok(at) };
        let [a, b] = self.all[i];
        at.minus(self.before[i])?.minus(at.min(b).minus(a)?)
    }

    /// Those that take something of `from .. to`.
    fn over(&self, from: Time, to: Time) -> &[[Time; 2]] {
        let (a, b) = (self.all.partition_point(|s| s[1] <= from), self.all.partition_point(|s| s[0] < to));
        &self.all[a..b.max(a)]
    }

    /// Whether one begins after `from`, and at `to` or before.
    fn begins(&self, from: Time, to: Time) -> bool {
        self.all.partition_point(|s| s[0] <= from) < self.all.partition_point(|s| s[0] <= to)
    }
}

fn crosses(c: &Clip, [a, b]: &[Time; 2]) -> bool {
    c.start < *b && end(c).is_ok_and(|e| *a < e)
}

/// Whether two clips play one recording at the same moments, at least for a while.
fn in_step(c: &Clip, o: &Clip) -> Result<bool> {
    Ok(o.media == c.media && !o.still && o.start < end(c)? && c.start < end(o)? && o.in_step(c)?)
}

fn linked(c: &Clip, o: &Clip) -> bool {
    o.link.is_some() && o.link == c.link
}

/// The clips that are cut: those named, and what is linked with them or plays
/// the same recording in step.
pub(crate) fn through(tl: &Timeline, named: &[String]) -> Result<HashSet<String>> {
    let mut out: HashSet<String> = named.iter().cloned().collect();
    let mut new: Vec<&Clip> = tl.clips.iter().filter(|c| out.contains(&c.id)).collect();
    let mut rest: Vec<&Clip> = tl.clips.iter().filter(|c| !out.contains(&c.id)).collect();
    while let Some(c) = new.pop() {
        let mut stay = Vec::with_capacity(rest.len());
        for o in rest {
            if linked(c, o) || in_step(c, o)? {
                out.insert(o.id.clone());
                new.push(o);
            } else {
                stay.push(o);
            }
        }
        rest = stay;
    }
    Ok(out)
}

/// When something in the motion of a layer is under way, for each that has one.
pub(crate) fn moving(state: &State, check: &dyn AssetCheck) -> Result<Vec<(String, Vec<[Time; 2]>)>> {
    let mut out = Vec::new();
    for l in &state.layers {
        let (Some(m), (from, _)) = (l.motion(), l.time().unwrap_or((Time::ZERO, None))) else { continue };
        // How many letters or paths come one after the other, at most.
        let many = match l {
            Layer::Text(t) => t.text.chars().count(),
            Layer::Vector(v) => check.svg_paths(&v.svg)?.len(),
            Layer::Title(_) | Layer::Scene(_) => 0,
        };
        let last = Time::int(many.saturating_sub(1) as i64);
        let mut times = Vec::new();
        for t in tracks(m) {
            // A step is there at once, and moves with its moment.
            if t.duration.is_zero() && t.stagger.is_zero() {
                continue;
            }
            let (first, late) = (from.plus(t.start)?, t.stagger.times(last)?);
            times.push([first.plus(late.min(Time::ZERO))?, first.plus(late.max(Time::ZERO))?.plus(t.duration)?]);
        }
        out.push((l.id().to_string(), times));
    }
    Ok(out)
}

/// Why a stretch cannot go: what would be lost with it, or not be what it was.
pub(crate) fn in_the_way(state: &State, cut: &HashSet<String>, moving: &[(String, Vec<[Time; 2]>)], gone: &[Time; 2]) -> Result<Option<String>> {
    let Some(tl) = &state.timeline else { return Ok(None) };
    let [a, b] = gone;
    let whole = |start: Time, until: Time| start >= *a && until <= *b;
    // How much sooner a clip that goes on begins.
    let sooner = |c: &Clip| c.start.min(*b).minus(*a).map(|by| by.max(Time::ZERO));
    for c in tl.clips.iter().filter(|c| crosses(c, gone)) {
        let until = end(c)?;
        if cut.contains(&c.id) {
            if c.ramps_inside() {
                return Ok(Some(format!("clip {:?} has speed ramps, and taking a part out of it is not possible yet: do this first and give it its ramps after, or give it one speed with set_speed and no at", c.id)));
            }
            if !c.fade_in.is_zero() && *a < c.start.plus(c.fade_in)? || !c.fade_out.is_zero() && *b > until.minus(c.fade_out)? {
                return Ok(Some(format!("clip {:?} fades there", c.id)));
            }
            continue;
        }
        if whole(c.start, until) {
            return Ok(Some(format!("clip {:?} is shown or heard only there", c.id)));
        }
        for o in tl.clips.iter().filter(|o| o.id != c.id && o.start < until && end(o).is_ok_and(|e| c.start < e)) {
            if (linked(c, o) || in_step(c, o)?) && sooner(c)? != sooner(o)? {
                return Ok(Some(format!("clip {:?} would be out of step with {:?}, which begins at another time", c.id, o.id)));
            }
        }
    }
    for l in &state.layers {
        let (start, until) = groups::times(l)?;
        if until.is_some_and(|until| whole(start, until)) {
            return Ok(Some(format!("layer {:?} is on screen only there", l.id())));
        }
        let there = start < *b && until.is_none_or(|until| *a < until);
        if there && moving.iter().any(|(id, times)| id == l.id() && times.iter().any(|t| t[0] < *b && *a < t[1])) {
            return Ok(Some(format!("the motion of layer {:?} runs there", l.id())));
        }
    }
    Ok(None)
}

/// How long before a cut the last value of a lane is set: next to nothing,
/// and two keys cannot be at one time.
fn hair() -> Time {
    Time::new(1, 1000).expect("a thousand is not zero")
}

/// A lane whose times count from `from`, as it is once the stretches are gone.
/// Up to each cut it has the values it had, and from the cut on those it had
/// after it: what is under way there jumps, as the picture under it does.
/// `held` brings a value into the range its property has.
fn keys(lane: &Keyframes, from: Time, gone: &Gone, rate: Time, held: &dyn Fn(KeyValue) -> Result<KeyValue>) -> Result<Keyframes> {
    let start = gone.now(from)?;
    let local = |at: Time| gone.now(from.plus(at)?)?.minus(start);
    let (Some(first), Some(last)) = (lane.keys.first(), lane.keys.last()) else { return Ok(lane.clone()) };
    let cuts = gone.over(from.plus(first.at)?, from.plus(last.at)?);
    let mut out: Vec<Keyframe> = Vec::with_capacity(lane.keys.len());
    let moved = |k: &Keyframe| Ok::<_, Error>(Keyframe { at: local(k.at)?, ..k.clone() });
    let tie = |at: Time| lane.keys.iter().find(|k| k.at == at).and_then(|k| k.on.clone());
    let mut left = lane.keys.iter().peekable();
    // What is after the cut before, until the next one.
    let mut piece: Option<Time> = None;
    for i in 0..=cuts.len() {
        let until = cuts.get(i).map(|c| c[0].minus(from)).transpose()?;
        // What the next key is reached from, when that is no key, and what the cut is.
        let (mut at, mut went) = (piece, piece);
        if let Some(p) = piece {
            // Its value there, for what goes on from it.
            let value = held(lane.value_at(p)?)?;
            let same = out.last().map_or(p < first.at, |l| l.value == value);
            if !(same && stands(&lane.keys, p)) {
                out.push(Keyframe { at: local(p)?, value, ease: KeyEase::Hold, on: tie(p) });
            }
        }
        while let Some(k) = left.next_if(|k| until.is_none_or(|u| k.at < u)) {
            match at.take().filter(|p| *p < k.at && *p > first.at) {
                Some(p) => part(lane, p, k.at, gone, from, rate, held, &mut out)?,
                None => out.push(moved(k)?),
            }
            went = Some(k.at);
        }
        let Some(u) = until else { break };
        // The value it has come to at the cut, unless it stands still up to there.
        let edge = u.minus(hair())?;
        let value = held(lane.value_at(edge)?)?;
        let after = held(lane.value_at(cuts[i][1].minus(from)?)?)?;
        let stood = out.last().map_or(value == after, |l| l.value == value && stands(&lane.keys, edge));
        let goes_from = went.unwrap_or(edge);
        if !stood && edge > goes_from {
            part(lane, goes_from, edge, gone, from, rate, held, &mut out)?;
        } else if !stood && out.is_empty() {
            out.push(Keyframe { at: local(edge)?, value, ease: KeyEase::Linear, on: None });
        }
        piece = Some(cuts[i][1].minus(from)?);
        // Those in the cut are gone.
        while left.next_if(|k| piece.is_some_and(|p| k.at <= p)).is_some() {}
    }
    out.dedup_by(|b, a| a.at == b.at && {
        *a = Keyframe { on: b.on.clone().or(a.on.take()), ..b.clone() };
        true
    });
    Ok(Keyframes { keys: out, ..lane.clone() })
}

/// Whether a lane keeps its value from `at` to the next key, and has had it since the last.
fn stands(keys: &[Keyframe], at: Time) -> bool {
    let i = keys.partition_point(|k| k.at <= at);
    match (i.checked_sub(1).map(|i| &keys[i]), keys.get(i)) {
        (Some(a), Some(b)) => matches!(b.ease, KeyEase::Hold | KeyEase::Jump) || a.value == b.value,
        _ => true,
    }
}

/// The way of a lane from `p` to `q`, which lie between two keys next to each
/// other, into a key at `q`: the same curve where a key can have it, and else a
/// key at each frame.
#[allow(clippy::too_many_arguments)]
fn part(lane: &Keyframes, p: Time, q: Time, gone: &Gone, from: Time, rate: Time, held: &dyn Fn(KeyValue) -> Result<KeyValue>, out: &mut Vec<Keyframe>) -> Result<()> {
    let start = gone.now(from)?;
    let local = |at: Time| gone.now(from.plus(at)?)?.minus(start);
    let j = lane.keys.partition_point(|k| k.at < q);
    let raw = lane.keys.get(j).filter(|k| k.at == q).map_or_else(|| lane.value_at(q), |k| Ok(k.value))?;
    let value = held(raw)?;
    // A key that was there hangs on what it hung on.
    let on = lane.keys.get(j).filter(|k| k.at == q).and_then(|k| k.on.clone());
    let (Some(a), Some(b)) = (j.checked_sub(1).map(|i| &lane.keys[i]), lane.keys.get(j)) else {
        out.push(Keyframe { at: local(q)?, value, ease: KeyEase::Linear, on });
        return Ok(());
    };
    let span = b.at.minus(a.at)?.as_f64();
    let place = |t: Time| Ok::<_, Error>((t.minus(a.at)?.as_f64() / span).clamp(0.0, 1.0));
    let begins = lane.value_at(p)?;
    // A colour cut off where no screen shows it isn't on the curve any more.
    let beyond = |t: Time| Ok::<_, Error>(crate::ink::colours(lane.property) && crate::ink::beyond(&lane.keys, t)?);
    let kept = raw == value && begins == held(begins)? && !beyond(p)? && !beyond(q)?;
    match easing::part(b.ease, place(p)?, place(q)?).filter(|_| kept) {
        Some(ease) => out.push(Keyframe { at: local(q)?, value, ease, on }),
        None if begins == raw && a.value == b.value => out.push(Keyframe { at: local(q)?, value, ease: KeyEase::Linear, on }),
        None => {
            let (first, last) = (from.plus(p)?, from.plus(q)?);
            let shift = first.minus(gone.now(first)?)?;
            // On the frames of the film as it is then.
            let mut n = gone.now(first)?.times(rate)?.floor() + 1;
            loop {
                let film = Time::int(n).over(rate)?.plus(shift)?;
                if film >= last {
                    break;
                }
                let t = film.minus(from)?;
                out.push(Keyframe { at: local(t)?, value: held(lane.value_at(t)?)?, ease: KeyEase::Linear, on: None });
                n += 1;
            }
            out.push(Keyframe { at: local(q)?, value, ease: KeyEase::Linear, on });
        }
    }
    Ok(())
}

/// A clip that goes on through the cuts, with what happens in it at the same moments of the film.
fn runs_on(c: &Clip, gone: &Gone, rate: Time, check: &dyn AssetCheck) -> Result<Clip> {
    let start = gone.now(c.start)?;
    let place = |offset: Time| gone.now(c.start.plus(offset)?)?.minus(start);
    let mut out = Clip { start, duration: place(c.duration)?, keyframes: Vec::new(), gains: Vec::new(), ..c.clone() };
    for lane in &c.keyframes {
        out.keyframes.push(keys(lane, c.start, gone, rate, &|v| state::held_key_value(c, lane, v, check))?);
    }
    for g in &c.gains {
        let until = g.offset.plus(g.duration)?;
        if g.ramp.is_zero() {
            let offset = place(g.offset)?;
            let duration = place(until)?.minus(offset)?;
            if duration.is_positive() {
                out.gains.push(Gain { offset, duration, ..g.clone() });
            }
            continue;
        }
        // One that rises and falls goes on after a cut from where it is by then.
        let mut from = g.offset;
        let cuts = gone.over(c.start.plus(g.offset)?, c.start.plus(until)?);
        for next in cuts.iter().map(Some).chain([None]) {
            let to = next.map_or(Ok(until), |s| s[0].minus(c.start))?;
            if to > from {
                let id = |n: usize| if n == 1 { g.id.clone() } else { format!("{}-{n}", g.id.chars().take(56).collect::<String>()) };
                let id = (1..).map(id).find(|id| !out.gains.iter().any(|o| o.id == *id) && (*id == g.id || !c.gains.iter().any(|o| o.id == *id))).expect("one is free");
                let (cut_before, cut_after) = (g.cut_before.plus(from.minus(g.offset)?)?, g.cut_after.plus(until.minus(to)?)?);
                out.gains.push(Gain { id, offset: place(from)?, duration: to.minus(from)?, cut_before, cut_after, ..g.clone() });
            }
            if let Some(s) = next {
                from = s[1].minus(c.start)?;
            }
        }
    }
    let fades = c.fade_in.plus(c.fade_out)?;
    if fades > out.duration {
        out.fade_in = c.fade_in.times(out.duration)?.over(fades)?;
        out.fade_out = out.duration.minus(out.fade_in)?;
    }
    Ok(out)
}

fn tracks(m: &Motion) -> impl Iterator<Item = &MotionTrack> {
    let camera = m.camera.as_ref().map(|c| &c.scale);
    [&m.depth, &m.opacity, &m.squash, &m.tracking, &m.trim, &m.blur].into_iter().flatten().chain(camera).flat_map(|c| &c.tracks)
}

/// The motion of a layer that begins at `from`, each part of it at the same moment of the film.
fn motion(m: &Motion, from: Time, gone: &Gone) -> Result<Motion> {
    let mut out = m.clone();
    let start = gone.now(from)?;
    let camera = out.camera.as_mut().map(|c| &mut c.scale);
    let channels = [&mut out.depth, &mut out.opacity, &mut out.squash, &mut out.tracking, &mut out.trim, &mut out.blur].into_iter().flatten().chain(camera);
    for track in channels.flat_map(|c| &mut c.tracks) {
        track.start = gone.now(from.plus(track.start)?)?.minus(start)?;
    }
    Ok(out)
}

/// The edit that changes only when the words of a text come.
fn words(id: &str, times: Vec<Time>) -> Result<Op> {
    let op = serde_json::json!({ "op": "update_text", "id": id, "word_times": times });
    serde_json::from_value(op).map_err(|e| invalid(e.to_string()))
}

/// Keys that name poses or shapes, at the same moments of the film. Of those that come to one moment the last stands.
fn by_name(keys: &[Keyframe], from: Time, gone: &Gone) -> Result<Vec<Keyframe>> {
    let start = gone.now(from)?;
    let mut out: Vec<Keyframe> = Vec::new();
    for k in keys {
        let at = gone.now(from.plus(k.at)?)?.minus(start)?;
        out.retain(|o| o.at != at);
        out.push(Keyframe { at, ..k.clone() });
    }
    Ok(out)
}

/// A colour that is come to between two keys, as a key can say it.
fn whole_colours(mut lane: Keyframes) -> Keyframes {
    for k in &mut lane.keys {
        if let KeyValue::Color(c) = &mut k.value {
            c.0 = c.0.map(f64::round);
        }
    }
    lane
}

/// A layer's new time and keys.
fn layer(l: &Layer, gone: &Gone, rate: Time, check: &dyn AssetCheck, out: &mut Vec<Op>) -> Result<()> {
    // One without a time of its own is there from the start on.
    let (from, lasts) = l.time().unwrap_or((Time::ZERO, None));
    let start = gone.now(from)?;
    let duration = lasts.map(|d| gone.now(from.plus(d)?)?.minus(start)).transpose()?;
    let id = l.id().to_string();
    let retimed = (start, duration) != (from, lasts);
    if retimed {
        out.push(Op::SetLayer { layer: id.clone(), start: Some(start), start_on: None, duration: lasts.map(|_| duration), end_on: None, anchor: None, below_track: None, hidden: None, locked: None, group: None, blend: None, follow: None, index: None });
    }
    if let Some(s) = l.staging() {
        for lane in &s.keyframes {
            let new = whole_colours(keys(lane, from, gone, rate, &|v| held(&s.effects, lane, v, check))?);
            if new != *lane {
                out.push(Op::SetKeyframes { clip: None, layer: Some(id.clone()), property: lane.property, effect: lane.effect.clone(), param: lane.param, keys: new.keys, part: None, repeat: None });
            }
        }
    }
    if let Layer::Vector(crate::contract::Vector { figure: Some(f), .. }) = l {
        for (part, lane) in f.lanes() {
            let new = match lane.property {
                Animated::Pose | Animated::Shape => by_name(&lane.keys, from, gone)?,
                _ => whole_colours(keys(lane, from, gone, rate, &|v| held(&[], lane, v, check))?).keys,
            };
            if new != lane.keys {
                out.push(Op::SetKeyframes { clip: None, layer: Some(id.clone()), property: lane.property, effect: None, param: None, keys: new, part: part.cloned(), repeat: None });
            }
        }
    }
    if let Layer::Text(t) = l {
        let times = t.word_times.iter().map(|at| gone.now(from.plus(*at)?)?.minus(start)).collect::<Result<Vec<_>>>()?;
        if times != t.word_times {
            out.push(words(&id, times)?);
        }
    }
    if let Some(was) = l.motion() {
        let mut new = motion(was, from, gone)?;
        if new != *was {
            if retimed {
                // Its own time went to the layer with `set_layer`.
                (new.start, new.duration) = (Time::ZERO, None);
            }
            out.push(Op::SetMotion { layer: id, motion: Some(new) });
        }
    }
    Ok(())
}

/// A value of a layer's or a group's lane in the range it may have.
fn held(effects: &[Effect], lane: &Keyframes, value: KeyValue, check: &dyn AssetCheck) -> Result<KeyValue> {
    Ok(match (lane.property, value) {
        (Animated::Effect, _) => stored::held_key(effects, lane, value, check)?,
        (Animated::Opacity | Animated::Trim, KeyValue::Number(v)) => KeyValue::Number(v.clamp(0.0, 1.0)),
        (Animated::Scale, KeyValue::Number(v)) => KeyValue::Number(v.clamp(0.0, crate::contract::MAX_SCALE)),
        (Animated::Scale, KeyValue::Point { x, y }) => KeyValue::Point { x: x.clamp(0.0, crate::contract::MAX_SCALE), y: y.clamp(0.0, crate::contract::MAX_SCALE) },
        _ => value,
    })
}

/// A clip that went on through a cut and is shorter for it.
pub(crate) struct On {
    id: String,
    /// It ended with the film, and still does.
    to_the_end: bool,
    music: bool,
}

/// What to say of those, each once.
pub(crate) fn went_on(all: &[On]) -> Option<String> {
    let mut ids: Vec<&str> = Vec::new();
    all.iter().for_each(|c| if !ids.contains(&c.id.as_str()) { ids.push(&c.id) });
    let ends = |id: &str| all.iter().filter(|c| c.id == id).all(|c| c.to_the_end);
    let (last, others): (Vec<&str>, Vec<&str>) = ids.into_iter().partition(|id| ends(id));
    let mut said = Vec::new();
    if !last.is_empty() {
        said.push(format!("not broken at the cuts, only trimmed at the end so it still ends with the film: {}", named(last.into_iter())));
    }
    if !others.is_empty() {
        said.push(format!("goes on through the cuts and ends sooner by as much: {}", named(others.into_iter())));
    }
    if all.iter().any(|c| !c.music) {
        said.push("One that belongs to the talk, such as a second camera or microphone, is out of step then: link it with the talk with link_clips first, and it is cut along".into());
    }
    (!said.is_empty()).then(|| said.join(". "))
}

/// The edits a `take_out` comes to, what to say of them, and what went on through it.
pub(crate) fn spread(state: &State, op: &Op, rev: i64, nth: usize, check: &dyn AssetCheck) -> Result<(Vec<Step>, Vec<String>, Vec<On>)> {
    let Op::TakeOut { stretches: gone, clips } = op else { return Err(invalid("not a take_out")) };
    let tl = state.timeline.as_ref().ok_or_else(|| invalid("this project has no timeline; create a project with frame_rate to place clips"))?;
    if gone.is_empty() || gone[0][0].is_negative() || gone.iter().any(|[a, b]| a >= b) || gone.windows(2).any(|w| w[0][1] > w[1][0]) {
        return Err(invalid("take_out needs stretches, each [start, end] in seconds of the timeline, in order and none over another"));
    }
    if let Some(id) = clips.iter().find(|id| !tl.clips.iter().any(|c| c.id == **id)) {
        return Err(invalid(format!("no clip with id {id:?}")));
    }
    let (cut, moves) = (through(tl, clips)?, moving(state, check)?);
    let gone = &Gone::new(gone)?;
    for s in &gone.all {
        if let Some(why) = in_the_way(state, &cut, &moves, s)? {
            return Err(invalid(format!("{} .. {} s cannot be taken out: {why}", s[0], s[1])));
        }
    }

    let mut ops: Vec<Op> = Vec::new();
    let mut now_is = State { layers: Vec::new(), layer_groups: Vec::new(), ..state.clone() };
    let mut run = |now_is: &mut State, op: Op, ops: &mut Vec<Op>| -> Result<()> {
        state::apply_new(now_is, &op, rev, nth, check, &mut locks::Held::default())?;
        ops.push(op);
        Ok(())
    };
    // One cut at the end of each stretch; the part before it is trimmed to the stretch's start below.
    let mut part_of: HashMap<String, String> = cut.iter().map(|id| (id.clone(), id.clone())).collect();
    let mut count: HashMap<String, usize> = HashMap::new();
    for [a, b] in &gone.all {
        let there = now_is.timeline.as_ref().expect("there is one");
        // The picture first, so that its sound is named after it.
        let mut over: Vec<Clip> = there.clips.iter().filter(|c| c.start < *a && end(c).is_ok_and(|e| *b < e) && part_of.contains_key(&c.id)).cloned().collect();
        over.sort_by_key(|c| c.stream);
        for c in over {
            let root = part_of[&c.id].clone();
            let n = count.entry(root.clone()).or_insert(1);
            *n += 1;
            let new = free_id(now_is.timeline.as_ref().expect("there is one"), format!("{root}-{n}"), &[]);
            part_of.insert(new.clone(), root);
            // Links are given below, when all parts are there.
            let links = c.link.clone().map(|l| [Some(l.clone()), Some(l)]);
            run(&mut now_is, Op::SplitClip { id: c.id, at: Some(*b), frame: None, new_id: Some(new), source_in: None, alone: false, links }, &mut ops)?;
        }
    }

    // Each part as long as what is left of it, where that is then, all put down at once.
    let parts = now_is.timeline.as_ref().expect("there is one").clips.clone();
    // A timeline to trim one clip on.
    let bare = {
        let tl = Timeline { clips: Vec::new(), transitions: Vec::new(), captions: None, ..tl.clone() };
        State { timeline: Some(tl), layers: Vec::new(), layer_groups: Vec::new(), ..state.clone() }
    };
    let mut first_of: HashMap<&String, Time> = HashMap::new();
    for (link, c) in parts.iter().filter_map(|c| Some((c.link.as_ref()?, c))) {
        first_of.entry(link).and_modify(|t| *t = c.start.min(*t)).or_insert(c.start);
    }
    let mut made: Vec<Clip> = Vec::new();
    let mut lost: Vec<String> = Vec::new();
    let mut on: Vec<On> = Vec::new();
    let film = crate::timeline::duration(state)?;
    let mut names: BTreeMap<(String, usize), String> = BTreeMap::new();
    for c in &parts {
        if !part_of.contains_key(&c.id) {
            let new = runs_on(c, gone, tl.frame_rate, check)?;
            if new.duration != c.duration {
                let music = c.stream == Stream::Audio && tl.audio_tracks.iter().any(|t| t.track == c.track && t.role == Role::Music);
                on.push(On { id: c.id.clone(), to_the_end: end(c)? >= film, music });
            }
            if new != *c {
                made.push(new);
            }
            continue;
        }
        let until = end(c)?;
        let over = gone.over(c.start, until);
        if over.iter().any(|[a, b]| *a <= c.start && until <= *b) {
            lost.push(c.id.clone());
            continue;
        }
        let mut new = c.clone();
        if !over.is_empty() {
            let mut trimmed = bare.clone();
            trimmed.timeline.as_mut().expect("there is one").clips.push(new);
            for [a, b] in over {
                let (edge, to) = if *a <= c.start { (Edge::Start, *b) } else { (Edge::End, *a) };
                let op = Op::TrimClip { id: c.id.clone(), edge, to: Some(to), delta_frames: None, restore: None, shortens: false, source_in: None, alone: true };
                state::apply_new(&mut trimmed, &op, rev, nth, check, &mut locks::Held::default())?;
            }
            new = trimmed.timeline.and_then(|mut tl| tl.clips.pop()).expect("it was only trimmed");
        }
        // Parts between the same two cuts belong together, and no others.
        let nth_part = gone.all.partition_point(|s| s[1] <= new.start);
        if let (Some(link), true) = (&c.link, nth_part > 0) {
            if first_of.get(link).is_some_and(|first| gone.begins(*first, c.start)) {
                let next = names.len();
                new.link = Some(names.entry((link.clone(), nth_part)).or_insert_with(|| format!("link-{rev}-{nth}-{next}")).clone());
            }
        }
        new.start = gone.now(new.start)?;
        if new != *c {
            made.push(new);
        }
    }
    let mut said = Vec::new();
    if !lost.is_empty() {
        said.push(format!("gone with it, because it was only there: {}", named(lost.iter().map(String::as_str))));
    }
    for id in lost {
        run(&mut now_is, Op::RemoveClip { id, alone: true }, &mut ops)?;
    }
    if !made.is_empty() {
        ops.push(Op::ReplaceClips { clips: made });
    }

    if let Some(track) = &tl.captions {
        let mut new = track.clone();
        for q in &mut new.cues {
            crate::spoken::shortened(q, |at| gone.now(at))?;
        }
        new.cues.retain(|q| q.start < q.end);
        if new != *track {
            ops.push(Op::SetCaptions { captions: Some(new) });
        }
    }
    for l in &state.layers {
        layer(l, gone, tl.frame_rate, check, &mut ops)?;
    }
    ops.extend(crate::moments::shortened(state, |at| gone.now(at))?);
    for g in &state.layer_groups {
        let new = g.keyframes.iter().map(|lane| keys(lane, Time::ZERO, gone, tl.frame_rate, &|v| held(&g.effects, lane, v, check))).collect::<Result<Vec<_>>>()?;
        if new != g.keyframes {
            ops.push(Op::SetGroup { group: g.group.clone(), hidden: None, locked: None, anchor: None, keyframes: new, follow: None });
        }
    }
    Ok((ops.into_iter().map(|op| Step { op, partner: None }).collect(), said, on))
}

/// The first few by name, and how many more.
fn named<'a>(ids: impl ExactSizeIterator<Item = &'a str>) -> String {
    let more = ids.len().saturating_sub(12);
    let shown: Vec<String> = ids.take(12).map(|id| format!("{id:?}")).collect();
    shown.join(", ") + &if more > 0 { format!(" and {more} more clips") } else { String::new() }
}
