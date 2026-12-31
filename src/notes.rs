//! What an edit did that its author may not have meant, a short line each:
//! told once, by the edit that brought it about.

use std::collections::HashMap;
use std::sync::Arc;

use crate::contract::{Animated, Clip, Cue, KeyValue, Keyframe, Keyframes, Layer, Result, State, Stream, Time, Timeline};
use crate::{groups, pose, timeline};

/// Most layers named for one reason. The rest are counted.
const MOST: usize = 3;

/// Each by its id: a long film has over a thousand, and every one of them is looked up.
fn layers(state: &State) -> HashMap<&str, &Layer> {
    state.layers.iter().map(|l| (l.id(), l)).collect()
}

fn clips(state: &State) -> HashMap<&str, &Clip> {
    state.timeline.iter().flat_map(|t| &t.clips).map(|c| (c.id.as_str(), c)).collect()
}

/// The notes on an edit that made `after` of `before`.
pub fn of(before: &State, after: &State) -> Vec<String> {
    let (was_layer, was_clip) = (layers(before), clips(before));
    let old = |l: &Layer| was_layer.get(l.id()).copied();
    let old_clip = |c: &Clip| was_clip.get(c.id.as_str()).copied();
    let mut out = few(after.layers.iter().filter(|l| lane(l, Animated::Position).is_some()).filter_map(|l| misplaced(old(l), l)).collect());
    let total = |s: &State| timeline::frames(s).unwrap_or(0);
    let (was, now) = (total(before), total(after));
    let unseen = after.layers.iter().filter_map(|l| {
        let why = never_seen(after, l, now)?;
        old(l).is_none_or(|b| never_seen(before, b, was).is_none()).then(|| format!("layer {:?} is never visible: {why}", l.id()))
    });
    out.extend(few(unseen.collect()));
    let unheard = after.layers.iter().filter_map(|l| {
        let why = unmet(l)?;
        old(l).is_none_or(|b| unmet(b).is_none()).then(|| format!("layer {:?}: {why}", l.id()))
    });
    out.extend(few(unheard.collect()));
    out.extend(left_behind(before, after));
    out.extend(crate::spoken::notes(before, after));
    let now_clips = || after.timeline.iter().flat_map(|t| &t.clips);
    let hardened = now_clips().filter(|c| hardened(c) && !old_clip(c).is_some_and(hardened));
    out.extend(few(hardened.map(|c| format!("the mask of clip {:?} has grow and clean_edge: grow makes a hard edge of the soft hair clean_edge keeps. Leave grow out, unless that is meant", c.id)).collect()));
    let keyed = |c: &Clip| find(&c.keyframes, Animated::Gain).is_some();
    // Its own level was changed under its keys, or it had one when the first key came.
    let overruled = now_clips().filter(|c| keyed(c) && old_clip(c).is_some_and(|b| b.gain_db != c.gain_db || !keyed(b) && c.gain_db != 0.0));
    out.splice(0..0, crate::footage::darkened(before, after));
    out.extend(few(overruled.map(|c| format!("clip {:?} takes its level from its keys of property gain, so its own gain_db ({} dB) is not heard while it has them: change the keys, or clear them with clear_keyframes", c.id, c.gain_db)).collect()));
    out.extend(few(after.layers.iter().filter_map(|l| painted_over(old(l)?, l)).collect()));
    out.extend(few(unmoved(&was_layer, &was_clip, after)));
    out.extend(target_missed(before, after));
    if black_end(before).is_none() {
        out.extend(black_end(after));
    }
    out
}

/// Where a film ends that was to be so long, when that is not its target: the goal itself makes it no longer.
pub fn off_target(state: &State) -> Option<String> {
    let tl = state.timeline.as_ref()?;
    let (target, end) = (tl.target_duration?, timeline::duration(state).ok()?);
    let (asked, there) = (timeline::frame_at_or_after(tl, target).ok()?, timeline::frames(state).ok()?);
    let apart = asked - there;
    let by = target.minus(end).ok()?.as_f64().abs();
    let frames = |n: i64| if n == 1 { "1 frame".to_string() } else { format!("{n} frames") };
    let (how, mend) = match apart {
        0 => return None,
        1.. => ("before", "the target is a goal and adds nothing: to fill it, make the last clip or layer longer"),
        _ => ("after", "the target is a goal and cuts nothing: to keep it, make what comes last shorter"),
    };
    Some(format!("the film ends at {:.3} s, {by:.3} s ({}) {how} its target of {:.3} s; {mend}", end.as_f64(), frames(apart.abs()), target.as_f64()))
}

/// [`off_target`] where it is news: as the target is set, or when an edit moves the end and misses it closely. While a
/// film grows it is far from it, and that is no mistake.
fn target_missed(before: &State, after: &State) -> Option<String> {
    let (tl, end) = (after.timeline.as_ref()?, timeline::duration(after).ok()?);
    let target = tl.target_duration?;
    let set = before.timeline.as_ref().is_none_or(|b| b.target_duration != tl.target_duration);
    let moved = timeline::duration(before).ok() != Some(end);
    let near = target.minus(end).is_ok_and(|by| by.as_f64().abs() < 1.0);
    // Set first, before there is anything in the film, it says how long that is to become.
    (end.is_positive() && (set || moved && near)).then(|| off_target(after)).flatten()
}

/// Scenes that a camera gone over the top shows upside down, which one look at the first frame doesn't tell.
/// `read` gives the bytes of a file of the project.
pub fn upside_down(before: &State, after: &State, read: impl Fn(&str) -> Result<Arc<Vec<u8>>>) -> Vec<String> {
    let since = |l: &Layer| if let Layer::Scene(s) = l { crate::solid::upside_down(&s.scene, &s.staging.keyframes, s.staging.duration, &read) } else { None };
    let told = after.layers.iter().filter(|l| matches!(l, Layer::Scene(_))).filter_map(|l| {
        let old = before.layers.iter().find(|b| b.id() == l.id());
        if old == Some(l) {
            return None;
        }
        let from = since(l)?.plus(l.staging()?.start).ok()?;
        old.is_none_or(|b| since(b).is_none()).then(|| {
            format!("the picture of 3D scene {:?} is upside down from {:.1} s on: its camera went over the top. To right it, give camera.roll keys from 0 to 180 on the way there (set_keyframes, property scene)", l.id(), from.as_f64())
        })
    });
    few(told.collect())
}

/// Captions go by the timeline, not by a clip: those a hold or a speed took the words from under, or the
/// picture where there is no sound.
fn left_behind(before: &State, after: &State) -> Option<String> {
    let (was, now) = (before.timeline.as_ref()?, after.timeline.as_ref()?);
    if !now.clips.iter().any(|c| was.clips.iter().find(|b| b.id == c.id).map_or(c.speed.is_some() || c.ramped(), |b| b.pacing() != c.pacing())) {
        return None;
    }
    let cues = &was.captions.as_ref()?.cues;
    let stream = if was.clips.iter().any(|c| c.stream == Stream::Audio) { Stream::Audio } else { Stream::Video };
    let has = |c: &Clip, t: Time| c.start <= t && c.start.plus(c.duration).is_ok_and(|end| t < end);
    let at = |tl: &Timeline, t: Time| -> Vec<(String, Time)> {
        let there = tl.clips.iter().filter(|c| c.stream == stream && has(c, t));
        there.filter_map(|c| Some((c.media.clone(), if c.still { Time::ZERO } else { c.source_at(t.minus(c.start).ok()?).ok()? }))).collect()
    };
    let lost = |t: Time| {
        let there = at(now, t);
        // Under a held frame that covers it, it has gone nowhere.
        let covered = now.clips.iter().any(|c| c.holds() && c.stream == stream && has(c, t));
        let elsewhere = |(media, from): &(String, Time)| now.clips.iter().any(|c| c.stream == stream && c.media == *media && !c.holds() && c.shows_at(*from).is_ok_and(|t| has(c, t)));
        at(was, t).iter().any(|w| !there.contains(w) && (!covered || elsewhere(w)))
    };
    let middle = |c: &Cue| c.start.plus(c.end).and_then(|both| both.over(Time::int(2))).is_ok_and(lost);
    let track = now.captions.as_ref().filter(|t| !t.hidden)?;
    // One that this edit put in its place is where it was wanted.
    let kept = track.cues.iter().filter(|c| cues.iter().any(|b| (&b.id, b.start, b.end) == (&c.id, c.start, c.end)));
    let left: Vec<&Cue> = kept.filter(|c| lost(c.start) || middle(c)).collect();
    let first = left.first()?;
    Some(format!("{} captions, the first at {} s, are no longer over what they were: captions keep their times when clips move or change speed. Move them now with update_cue, without asking: the words stay, only start and end change", left.len(), first.start))
}

fn hardened(clip: &Clip) -> bool {
    clip.mask.as_ref().is_some_and(|m| m.clean_edge > 0.0 && m.grow != 0.0)
}

/// Motion blur on what no key moves.
fn unmoved(was_layer: &HashMap<&str, &Layer>, was_clip: &HashMap<&str, &Clip>, after: &State) -> Vec<String> {
    let moved = |lanes: &[Keyframes]| lanes.iter().any(|l| crate::shutter::moves(l.property));
    let nothing = |what: String| format!("{what} has motion blur, and no keys of position, scale or rotation that move it, so nothing of it blurs: give it some with set_keyframes. What set_motion moves is not blurred by it");
    let mut out: Vec<String> = after.timeline.iter().flat_map(|t| &t.clips).filter(|c| c.shutter.is_some() && !moved(&c.keyframes) && !groups::around(after, c.group.as_deref()).any(|g| moved(&g.keyframes)) && was_clip.get(c.id.as_str()).is_some_and(|b| b.shutter.is_none())).map(|c| nothing(format!("clip {:?}", c.id))).collect();
    for l in &after.layers {
        let Some(s) = l.staging().filter(|s| s.shutter.is_some()) else { continue };
        let was = was_layer.get(l.id()).is_some_and(|b| b.staging().is_some_and(|s| s.shutter.is_none()));
        if was && !moved(&s.keyframes) && crate::hold::of_layer(l).is_none() && !groups::around(after, groups::of(l)).any(crate::hold::moves) {
            out.push(nothing(format!("layer {:?}", l.id())));
        }
    }
    out
}

pub(crate) fn few(mut notes: Vec<String>) -> Vec<String> {
    let more = notes.len().saturating_sub(MOST);
    notes.truncate(MOST);
    if let Some(last) = notes.last_mut().filter(|_| more > 0) {
        last.push_str(&format!(" (so it is with {more} more)"));
    }
    notes
}

fn lane(layer: &Layer, property: Animated) -> Option<&[Keyframe]> {
    find(&layer.staging()?.keyframes, property)
}

fn find(lanes: &[Keyframes], property: Animated) -> Option<&[Keyframe]> {
    lanes.iter().find(|l| l.property == property).map(|l| &l.keys[..])
}

/// A layer whose first position keys leave the place it was given: they are
/// in the units of its `x` and `y`, and were perhaps meant as steps from there.
fn misplaced(before: Option<&Layer>, layer: &Layer) -> Option<String> {
    if before.is_some_and(|b| lane(b, Animated::Position).is_some()) {
        return None;
    }
    let (x, y, _) = rest(layer)?;
    let mut away = lane(layer, Animated::Position)?.iter().filter_map(|k| match k.value {
        KeyValue::Point { x: to_x, y: to_y } => Some((to_x - x).hypot(to_y - y)),
        _ => None,
    });
    let first = away.next()?;
    if first < 0.5 || away.any(|d| d < 0.5) {
        return None;
    }
    let short = |v: f64| (v * 10.0).round() / 10.0;
    Some(format!(
        "layer {:?} stood at x {}, y {} and its first position key puts it {} px from there: a position is the layer's own x and y, not a step",
        layer.id(),
        short(x),
        short(y),
        short(first)
    ))
}

/// Where a layer is without keys, and its opacity.
fn rest(layer: &Layer) -> Option<(f64, f64, f64)> {
    match layer {
        Layer::Title(_) => None,
        Layer::Text(t) => Some((t.x, t.y, t.opacity)),
        Layer::Vector(v) => Some((v.x, v.y, v.opacity)),
        Layer::Scene(_) => Some((0.0, 0.0, 1.0)),
    }
}

/// Why no frame of `total` shows a layer that nobody hid.
fn never_seen(state: &State, layer: &Layer, total: i64) -> Option<String> {
    let (_, _, opacity) = rest(layer)?;
    let rate = state.timeline.as_ref()?.frame_rate;
    if groups::hidden(state, layer) {
        return None;
    }
    let (first, end) = pose::span(layer, rate).ok()?.map_or((0, None), |s| (s.first, s.end));
    // Without an end of its own a layer goes on to the end of the timeline, once there is one.
    let end = end.or((total > 0).then_some(total));
    if end.is_some_and(|end| end <= first) {
        let start = layer.time().map_or(Time::ZERO, |t| t.0);
        return Some(format!("it starts at {start} s, and there is no frame for it from there on"));
    }
    let (from, to) = (Time::int(first).over(rate).ok()?, end.map(|e| Time::int(e - 1).over(rate)).transpose().ok()?);
    if let Some(g) = groups::around(state, groups::of(layer)).find(|g| find(&g.keyframes, Animated::Opacity).is_some_and(|keys| zero(keys, from, to))) {
        return Some(format!("the opacity keys of group {:?} are at 0 all the time it is on screen, from {from} s on (the last key holds)", g.group));
    }
    let start = layer.time().map_or(Time::ZERO, |t| t.0);
    match lane(layer, Animated::Opacity) {
        Some(keys) => zero(keys, from.minus(start).ok()?, to.map(|t| t.minus(start)).transpose().ok()?).then(|| "its opacity keys are at 0 all the time it is on screen".to_string()),
        None => (opacity <= 0.0 && layer.motion().is_none()).then(|| "its opacity is 0".to_string()),
    }
}

/// A colour that was given under keys of that colour.
fn painted_over(before: &Layer, after: &Layer) -> Option<String> {
    let id = after.id();
    match (before, after) {
        (Layer::Text(b), Layer::Text(a)) if a.color != b.color => {
            lane(after, Animated::Color)?;
            Some(format!("layer {id:?} takes its colour from its keys of property color, so its own ({}) is not seen while it has them: change the keys, or clear them with clear_keyframes", a.color))
        }
        (Layer::Vector(b), Layer::Vector(a)) => {
            let own = |v: &crate::contract::Vector, path: &str| v.paths.iter().find(|e| e.path == path).and_then(|e| e.fill.clone());
            let keyed = |path: &str| lane(after, Animated::Fill).is_some() || a.figure.as_ref().and_then(|f| f.parts.get(path)).is_some_and(|p| find(&p.keyframes, Animated::Fill).is_some());
            let path = a.paths.iter().find(|e| e.fill.as_deref().is_some_and(|f| f != "none") && e.fill != own(b, &e.path) && keyed(&e.path))?;
            Some(format!("path {:?} of layer {id:?} takes its fill from keys of property fill, so the one given to it is not seen while they are there: change the keys, or clear them with clear_keyframes", path.path))
        }
        _ => None,
    }
}

/// A time of a word that nothing comes of.
fn unmet(layer: &Layer) -> Option<String> {
    let Layer::Text(t) = layer else { return None };
    let words = crate::telling::count_words(&t.text);
    if t.word_times.len() > words {
        return Some(format!("word_times has {} times and the text {words} words", t.word_times.len()));
    }
    let end = layer.time()?.1?;
    let late = t.word_times.iter().position(|at| *at >= end)?;
    Some(format!("word {} comes at {} s, and the layer ends {end} s after it appears", late + 1, t.word_times[late]))
}

/// Whether keys come to 0 all the way `from .. to`: every key that has a part in it is 0.
fn zero(keys: &[Keyframe], from: Time, to: Option<Time>) -> bool {
    let first = keys.partition_point(|k| k.at <= from).saturating_sub(1);
    let last = to.and_then(|to| keys.iter().position(|k| k.at >= to)).unwrap_or(keys.len().saturating_sub(1)).max(first);
    keys.get(first..=last).is_some_and(|part| part.iter().all(|k| matches!(k.value, KeyValue::Number(v) if v <= 0.0)))
}

/// Where there was a video clip before and is none now, inside the film as it
/// is now. What was bare already is not named, also where it lies at another
/// time now, nor a film that ends sooner.
pub fn uncovered(before: &State, after: &State) -> Option<String> {
    let now = after.timeline.as_ref()?;
    let end = timeline::duration(after).ok()?;
    let gone = left(shown(before), &shown(after));
    let frame = |t: Time| timeline::frame_at_or_after(now, t).unwrap_or(0);
    let gone: Vec<(Time, Time)> = gone.into_iter().map(|(a, b)| (a, b.min(end))).filter(|(a, b)| a < b && frame(*a) < frame(*b)).filter(|gap| !was_bare(before, after, *gap)).collect();
    let bare = if after.background.is_some() { "only the background shows there" } else { "it is black there" };
    let some: Vec<String> = gone.iter().take(MOST).map(|(a, b)| format!("from {a} to {b} s")).collect();
    let more = if gone.len() > MOST { format!(" and in {} more places", gone.len() - MOST) } else { String::new() };
    (!gone.is_empty()).then(|| format!("there is no video clip any more {}{more}, where there was one before: {bare} unless something else covers the frame. Look, and tell the person", some.join(", ")))
}

/// Whether the hole that `gap` lies in was there before between the same two clips, and as long.
fn was_bare(before: &State, after: &State, gap: (Time, Time)) -> bool {
    let holes = |state: &State| -> Vec<(Time, Time)> { std::iter::once(Time::ZERO).chain(shown(state).iter().map(|s| s.1)).zip(shown(state).iter().map(|s| s.0)).filter(|(a, b)| a < b).collect() };
    // The names of the clips that end where a hole begins, and of those that begin where it ends.
    let beside = |state: &State, (a, b): (Time, Time)| {
        let ends = |at: Time, last: bool| pictures(state).into_iter().filter(|p| at == if last { p.2 } else { p.1 }).map(|p| p.0.to_string()).collect::<Vec<_>>();
        (ends(a, true), ends(b, false))
    };
    let Some(now) = holes(after).into_iter().find(|h| h.0 <= gap.0 && gap.1 <= h.1) else { return false };
    let long = |h: (Time, Time)| h.1.minus(h.0).unwrap_or(Time::ZERO);
    let (left, right) = beside(after, now);
    holes(before).into_iter().any(|was| {
        let (l, r) = beside(before, was);
        let same = |a: &[String], b: &[String]| a.iter().any(|id| b.contains(id));
        long(was) >= long(now) && same(&r, &right) && (same(&l, &left) || l.is_empty() && left.is_empty())
    })
}

/// The video clips that are not hidden: name, start and end.
fn pictures(state: &State) -> Vec<(&str, Time, Time)> {
    let Some(tl) = &state.timeline else { return Vec::new() };
    let dark = |track: u32| tl.video_tracks.iter().any(|t| t.track == track && t.hidden);
    let clips = tl.clips.iter().filter(|c| c.stream == Stream::Video && !dark(c.track) && !crate::footage::hidden(state, &c.group));
    clips.filter_map(|c| Some((c.id.as_str(), c.start, c.start.plus(c.duration).ok()?))).collect()
}

/// The stretches with a video clip that is not hidden, in order, none touching another.
fn shown(state: &State) -> Vec<(Time, Time)> {
    let mut all: Vec<(Time, Time)> = pictures(state).into_iter().map(|p| (p.1, p.2)).collect();
    all.sort();
    let mut out: Vec<(Time, Time)> = Vec::new();
    for (a, b) in all {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// What of `these` none of `those` covers, both as [`shown`] gives them.
fn left(these: Vec<(Time, Time)>, those: &[(Time, Time)]) -> Vec<(Time, Time)> {
    let mut out = Vec::new();
    for (mut a, b) in these {
        for &(from, until) in those {
            if from >= b || until <= a {
                continue;
            }
            if a < from {
                out.push((a, from));
            }
            a = until;
        }
        if a < b {
            out.push((a, b));
        }
    }
    out
}

/// Sound that goes on after the last picture, over black.
fn black_end(state: &State) -> Option<String> {
    let tl = state.timeline.as_ref().filter(|_| state.background.is_none())?;
    let shown = |l: &&Layer| !groups::hidden(state, l);
    // One without an end is there for as long as the sound is.
    if state.layers.iter().filter(shown).any(|l| l.time().is_none_or(|(_, duration)| duration.is_none())) {
        return None;
    }
    let dark = |track: u32| tl.video_tracks.iter().any(|t| t.track == track && t.hidden);
    let ends = |stream: Stream| tl.clips.iter().filter(move |c| c.stream == stream && !crate::footage::hidden(state, &c.group)).filter_map(|c| Some((c.start.plus(c.duration).ok()?, c)));
    let layers = state.layers.iter().filter(shown).filter_map(|l| l.time().and_then(|(start, d)| start.plus(d?).ok()));
    let picture = ends(Stream::Video).filter(|(_, c)| !dark(c.track)).map(|e| e.0).chain(layers).max()?;
    let (sound, clip) = ends(Stream::Audio).max_by_key(|e| e.0)?;
    let frame = |t: Time| timeline::frame_at_or_after(tl, t).ok();
    // A sound that goes on for less than a frame makes none.
    let black = frame(sound)?.min(timeline::frames(state).ok()?) - frame(picture)?;
    let frames = if black == 1 { "the last frame is" } else { "the last frames are" };
    (black > 0).then(|| format!("the sound of clip {:?} ends at {sound} s and the last picture at {picture} s: {frames} black ({black})", clip.id))
}
