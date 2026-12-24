//! `take_out`: stretches of time leave the film, and what comes after them
//! moves up. The clips that were named are cut there, with those that have to
//! stay in step with them. Whatever else lies over a cut goes on through it and
//! ends sooner by as much, and captions, layers and the keys of groups keep
//! their place over what was said. It comes to ops there are, and those are
//! stored: replay knows nothing of it.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::contract::{Clip, Code, Edge, Error, Keyframes, Layer, Motion, Op, Result, State, Time, Timeline};
use crate::links::{end, free_id, partners, Step};
use crate::state::{self, AssetCheck};
use crate::{groups, locks};

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

/// Stretches that go, in order and apart.
pub(crate) type Stretches = [[Time; 2]];

/// Where a time is once the stretches are gone.
pub(crate) fn now(at: Time, gone: &Stretches) -> Result<Time> {
    let mut by = Time::ZERO;
    for [a, b] in gone.iter().take_while(|s| s[0] < at) {
        by = by.plus(at.min(*b).minus(*a)?)?;
    }
    at.minus(by)
}

fn crosses(c: &Clip, [a, b]: &[Time; 2]) -> bool {
    c.start < *b && end(c).is_ok_and(|e| *a < e)
}

/// The clips that are cut: those named, what is linked with them or plays the
/// same recording in step, and every other one that would be out of step with
/// what it is linked with if it went on through a cut.
pub(crate) fn through(tl: &Timeline, named: &[String], gone: &Stretches) -> Result<HashSet<String>> {
    let mut out: HashSet<String> = named.iter().cloned().collect();
    let covers = |c: &Clip, s: &[Time; 2]| c.start <= s[0] && end(c).is_ok_and(|e| s[1] <= e);
    for c in &tl.clips {
        if partners(tl, c).any(|p| gone.iter().any(|s| crosses(c, s) && !(covers(c, s) && covers(p, s)))) {
            out.insert(c.id.clone());
        }
    }
    loop {
        let mut more = Vec::new();
        for c in tl.clips.iter().filter(|c| out.contains(&c.id)) {
            let in_step = |o: &Clip| Ok::<_, Error>(o.media == c.media && !o.still && o.speed == c.speed && o.start < end(c)? && c.start < end(o)? && o.shows_at(Time::ZERO)? == c.shows_at(Time::ZERO)?);
            for o in tl.clips.iter().filter(|o| !out.contains(&o.id)) {
                if o.link.is_some() && o.link == c.link || in_step(o)? {
                    more.push(o.id.clone());
                }
            }
        }
        if more.is_empty() {
            return Ok(out);
        }
        out.extend(more);
    }
}

/// Why a stretch cannot go: what would be lost with it.
pub(crate) fn in_the_way(state: &State, cut: &HashSet<String>, gone: &[Time; 2]) -> Result<Option<String>> {
    let Some(tl) = &state.timeline else { return Ok(None) };
    let [a, b] = gone;
    let whole = |start: Time, until: Time| start >= *a && until <= *b;
    for c in tl.clips.iter().filter(|c| crosses(c, gone)) {
        let until = end(c)?;
        if !cut.contains(&c.id) {
            if whole(c.start, until) {
                return Ok(Some(format!("clip {:?} is shown or heard only there", c.id)));
            }
            continue;
        }
        if !c.fade_in.is_zero() && *a < c.start.plus(c.fade_in)? || !c.fade_out.is_zero() && *b > until.minus(c.fade_out)? {
            return Ok(Some(format!("clip {:?} fades there", c.id)));
        }
    }
    for l in &state.layers {
        let (start, until) = groups::times(l)?;
        if until.is_some_and(|until| whole(start, until)) {
            return Ok(Some(format!("layer {:?} is on screen only there", l.id())));
        }
    }
    Ok(None)
}

/// Keys at the times they have then. Of two that come to one time the later one counts.
fn keys(lane: &Keyframes, from: Time, gone: &Stretches) -> Result<Keyframes> {
    let start = now(from, gone)?;
    let mut out = Keyframes { keys: Vec::new(), ..lane.clone() };
    for k in &lane.keys {
        let mut k = k.clone();
        k.at = now(from.plus(k.at)?, gone)?.minus(start)?;
        if out.keys.last().is_some_and(|l| l.at == k.at) {
            out.keys.pop();
        }
        out.keys.push(k);
    }
    Ok(out)
}

fn lanes(all: &[Keyframes], from: Time, gone: &Stretches) -> Result<Vec<Keyframes>> {
    all.iter().map(|l| keys(l, from, gone)).collect()
}

/// A clip that goes on through the cuts, with what happens in it at the same moments of the film.
fn runs_on(c: &Clip, gone: &Stretches) -> Result<Clip> {
    let start = now(c.start, gone)?;
    let place = |offset: Time| now(c.start.plus(offset)?, gone)?.minus(start);
    let mut out = Clip { start, duration: place(c.duration)?, keyframes: lanes(&c.keyframes, c.start, gone)?, gains: Vec::new(), ..c.clone() };
    for g in &c.gains {
        let offset = place(g.offset)?;
        let duration = place(g.offset.plus(g.duration)?)?.minus(offset)?;
        if duration.is_positive() {
            let ramp = g.ramp.min(g.cut_before.plus(duration)?.plus(g.cut_after)?.over(Time::int(2))?);
            out.gains.push(crate::contract::Gain { offset, duration, ramp, ..g.clone() });
        }
    }
    let fades = c.fade_in.plus(c.fade_out)?;
    if fades > out.duration {
        out.fade_in = c.fade_in.times(out.duration)?.over(fades)?;
        out.fade_out = out.duration.minus(out.fade_in)?;
    }
    Ok(out)
}

/// The motion of a layer that begins at `from`, each part of it at the same moment of the film.
fn motion(m: &Motion, from: Time, gone: &Stretches) -> Result<Motion> {
    let mut out = m.clone();
    let start = now(from, gone)?;
    let camera = out.camera.as_mut().map(|c| &mut c.scale);
    let channels = [&mut out.depth, &mut out.opacity, &mut out.squash, &mut out.tracking, &mut out.trim, &mut out.blur].into_iter().flatten().chain(camera);
    for track in channels.flat_map(|c| &mut c.tracks) {
        track.start = now(from.plus(track.start)?, gone)?.minus(start)?;
    }
    Ok(out)
}

/// The edit that changes only when the words of a text come.
fn words(id: &str, times: Vec<Time>) -> Result<Op> {
    let op = serde_json::json!({ "op": "update_text", "id": id, "word_times": times });
    serde_json::from_value(op).map_err(|e| invalid(e.to_string()))
}

/// A layer's new time and keys.
fn layer(l: &Layer, gone: &Stretches, out: &mut Vec<Op>) -> Result<()> {
    let Some((from, lasts)) = l.time() else { return Ok(()) };
    let start = now(from, gone)?;
    let duration = lasts.map(|d| now(from.plus(d)?, gone)?.minus(start)).transpose()?;
    let id = l.id().to_string();
    if (start, duration) != (from, lasts) {
        out.push(Op::SetLayer { layer: id.clone(), start: Some(start), duration: lasts.map(|_| duration), anchor: None, below_track: None, hidden: None, locked: None, group: None });
    }
    for lane in l.staging().iter().flat_map(|s| &s.keyframes) {
        let new = keys(lane, from, gone)?;
        if new != *lane {
            out.push(Op::SetKeyframes { clip: None, layer: Some(id.clone()), property: lane.property, effect: lane.effect.clone(), param: lane.param, keys: new.keys });
        }
    }
    if let Layer::Text(t) = l {
        let times = t.word_times.iter().map(|at| now(from.plus(*at)?, gone)?.minus(start)).collect::<Result<Vec<_>>>()?;
        if times != t.word_times {
            out.push(words(&id, times)?);
        }
    }
    if let Some(was) = l.motion() {
        let mut new = motion(was, from, gone)?;
        if new != *was {
            // Its own time went to the layer with `set_layer`.
            (new.start, new.duration) = (Time::ZERO, None);
            out.push(Op::SetMotion { layer: id, motion: Some(new) });
        }
    }
    Ok(())
}

/// The edits a `take_out` comes to, and what to say of them.
pub(crate) fn spread(state: &State, op: &Op, rev: i64, nth: usize, check: &dyn AssetCheck) -> Result<(Vec<Step>, Vec<String>)> {
    let Op::TakeOut { stretches: gone, clips } = op else { return Err(invalid("not a take_out")) };
    let tl = state.timeline.as_ref().ok_or_else(|| invalid("this project has no timeline; create a project with frame_rate to place clips"))?;
    if gone.is_empty() || gone[0][0].is_negative() || gone.iter().any(|[a, b]| a >= b) || gone.windows(2).any(|w| w[0][1] > w[1][0]) {
        return Err(invalid("take_out needs stretches, each [start, end] in seconds of the timeline, in order and none over another"));
    }
    if let Some(id) = clips.iter().find(|id| !tl.clips.iter().any(|c| c.id == **id)) {
        return Err(invalid(format!("no clip with id {id:?}")));
    }
    let cut = through(tl, clips, gone)?;
    for s in gone {
        if let Some(why) = in_the_way(state, &cut, s)? {
            return Err(invalid(format!("{} .. {} s cannot be taken out: {why}", s[0], s[1])));
        }
    }

    let mut ops: Vec<Op> = Vec::new();
    let mut now_is = state.clone();
    let mut held = locks::Held::default();
    let mut run = |now_is: &mut State, op: Op, ops: &mut Vec<Op>| -> Result<()> {
        state::apply_new(now_is, &op, rev, nth, check, &mut held)?;
        ops.push(op);
        Ok(())
    };
    // One cut at the end of each stretch; the part before it is trimmed to the stretch's start below.
    let mut part_of: HashMap<String, String> = cut.iter().map(|id| (id.clone(), id.clone())).collect();
    let mut taken: Vec<String> = Vec::new();
    for [a, b] in gone {
        let there = now_is.timeline.as_ref().expect("there is one");
        // The picture first, so that its sound is named after it.
        let mut over: Vec<Clip> = there.clips.iter().filter(|c| part_of.contains_key(&c.id) && c.start < *a && end(c).is_ok_and(|e| *b < e)).cloned().collect();
        over.sort_by_key(|c| c.stream);
        for c in over {
            let root = part_of[&c.id].clone();
            let new = free_id(now_is.timeline.as_ref().expect("there is one"), format!("{root}-{}", 2 + part_of.values().filter(|r| **r == root).count() - 1), &taken);
            taken.push(new.clone());
            part_of.insert(new.clone(), root);
            // Links are given below, when all parts are there.
            let links = c.link.clone().map(|l| [Some(l.clone()), Some(l)]);
            run(&mut now_is, Op::SplitClip { id: c.id, at: Some(*b), frame: None, new_id: Some(new), source_in: None, alone: false, links }, &mut ops)?;
        }
    }

    // Each part as long as what is left of it, where that is then, all put down at once.
    let parts = now_is.timeline.as_ref().expect("there is one").clips.clone();
    let mut made: Vec<Clip> = Vec::new();
    let mut lost: Vec<String> = Vec::new();
    let mut shorter: Vec<&str> = Vec::new();
    let mut names: BTreeMap<(String, usize), String> = BTreeMap::new();
    for c in &parts {
        if !part_of.contains_key(&c.id) {
            let new = runs_on(c, gone)?;
            if new.duration != c.duration {
                shorter.push(&c.id);
            }
            if new != *c {
                made.push(new);
            }
            continue;
        }
        let until = end(c)?;
        if gone.iter().any(|[a, b]| *a <= c.start && until <= *b) {
            lost.push(c.id.clone());
            continue;
        }
        let mut trimmed = now_is.clone();
        for [a, b] in gone.iter().filter(|s| crosses(c, s)) {
            let (edge, to) = if *a <= c.start { (Edge::Start, *b) } else { (Edge::End, *a) };
            let op = Op::TrimClip { id: c.id.clone(), edge, to: Some(to), delta_frames: None, restore: None, shortens: false, source_in: None, alone: true };
            state::apply_new(&mut trimmed, &op, rev, nth, check, &mut locks::Held::default())?;
        }
        let mut new = trimmed.timeline.as_ref().and_then(|tl| tl.clips.iter().find(|t| t.id == c.id)).expect("it was only trimmed").clone();
        // Parts between the same two cuts belong together, and no others.
        let nth_part = gone.iter().filter(|s| s[1] <= new.start).count();
        if let (Some(link), true) = (&c.link, nth_part > 0 && gone.iter().any(|s| linked_before(&parts, c, s))) {
            let next = names.len();
            new.link = Some(names.entry((link.clone(), nth_part)).or_insert_with(|| format!("link-{rev}-{nth}-{next}")).clone());
        }
        new.start = now(new.start, gone)?;
        if new != *c {
            made.push(new);
        }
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
            (q.start, q.end) = (now(q.start, gone)?, now(q.end, gone)?);
        }
        new.cues.retain(|q| q.start < q.end);
        if new != *track {
            ops.push(Op::SetCaptions { captions: Some(new) });
        }
    }
    for l in &state.layers {
        layer(l, gone, &mut ops)?;
    }
    for g in &state.layer_groups {
        let new = lanes(&g.keyframes, Time::ZERO, gone)?;
        if new != g.keyframes {
            ops.push(Op::SetGroup { group: g.group.clone(), hidden: None, locked: None, anchor: None, keyframes: new });
        }
    }
    let mut said = Vec::new();
    if !shorter.is_empty() {
        let named: Vec<String> = shorter.iter().take(4).map(|id| format!("{id:?}")).collect();
        let more = shorter.len() - named.len();
        said.push(format!("went on through the cuts and ends sooner by as much: {}{}. To have a clip cut along, link it with link_clips first", named.join(", "), if more > 0 { format!(" and {more} more clips") } else { String::new() }));
    }
    Ok((ops.into_iter().map(|op| Step { op, partner: None }).collect(), said))
}

/// Whether a part of what `c` is linked with lies before the end of a stretch that `c` lies behind.
fn linked_before(parts: &[Clip], c: &Clip, gone: &[Time; 2]) -> bool {
    c.start >= gone[0] && parts.iter().any(|p| p.link == c.link && p.start < gone[0])
}
