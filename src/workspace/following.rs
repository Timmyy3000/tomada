//! `set_layer` and `set_group` with `follow`: where a point of a clip goes is measured before
//! the edit, and the edit is the keys it comes to. See [`crate::follow`].

use super::{Source, Workspace};
use crate::contract::*;
use crate::follow::{instead, needed, Follower, Grey, Seen};
use crate::{groups, media, pose, shutter, store, timeline, zoom};

/// Most source frames looked at for one layer.
const MOST_FRAMES: i64 = 3600;
/// Frames asked for at once: each is named in what FFmpeg is told, which Windows allows 32,767 characters.
const READ: i64 = 400;
/// Frames read at once when going back, which are held meanwhile.
const HELD: i64 = 48;
/// How near the keys keep to what was measured, in canvas pixels.
const NEAR: f64 = 0.35;

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

/// How it is said where a time is on the timeline.
fn at_frame(k: i64, rate: Time) -> Result<String> {
    Ok(format!("{:.2} s (frame {k})", Time::int(k).over(rate)?.as_f64()))
}

/// What is to stick to the point.
enum Who<'a> {
    Layer(&'a Layer, &'a Staging),
    /// By its path. All in it moves as one.
    Group(&'a str),
}

impl Who<'_> {
    fn name(&self) -> String {
        match self {
            Who::Layer(l, _) => format!("layer {:?}", l.id()),
            Who::Group(path) => format!("group {path:?}"),
        }
    }

    /// The group round it.
    fn round(&self) -> Option<&str> {
        match self {
            Who::Layer(_, s) => s.group.as_deref(),
            Who::Group(path) => path.rsplit_once('/').map(|(outer, _)| outer),
        }
    }

    /// The timeline time its keys count from.
    fn since(&self) -> Time {
        if let Who::Layer(_, s) = self { s.start } else { Time::ZERO }
    }

    /// The first frame it is on screen, and one past the last, if there is one.
    fn span(&self, state: &State, rate: Time) -> Result<(i64, Option<i64>)> {
        match self {
            Who::Layer(l, _) => Ok(pose::span(l, rate)?.map_or((0, None), |s| (s.first, s.end))),
            Who::Group(path) => {
                // Sound is not seen, and captions stay where they are.
                let layers = state.layers.iter().filter(|l| l.staging().and_then(|s| s.group.as_deref()).is_some_and(|g| groups::within(g, path)));
                let layers = layers.map(|l| l.time().unwrap_or((Time::ZERO, None))).map(|(start, long)| Ok((start, long.map(|d| start.plus(d)).transpose()?)));
                let clips = crate::footage::clips_in(state, path).filter(|c| c.stream == Stream::Video).map(|c| Ok((c.start, Some(c.start.plus(c.duration)?))));
                let all = layers.chain(clips).collect::<Result<Vec<(Time, Option<Time>)>>>()?;
                let whole = all.into_iter().reduce(|(s, e), (start, end)| (s.min(start), e.zip(end).map(|(a, b)| a.max(b))));
                let (start, end) = whole.ok_or_else(|| invalid(format!("group {path:?} has no layer and no video clip in it, which is what its keys move")))?;
                Ok((timeline::frame_at_or_after(timeline::of(state)?, start)?, end.map(|e| timeline::frame_at_or_after(timeline::of(state)?, e)).transpose()?))
            }
        }
    }

    /// Where it is without position keys: a layer in its own `x` and `y`, a group as far as it is moved.
    fn rest(&self) -> (f64, f64) {
        match self {
            Who::Layer(Layer::Text(t), _) => (t.x, t.y),
            Who::Layer(Layer::Vector(v), _) => (v.x, v.y),
            Who::Layer(Layer::Title(_) | Layer::Scene(_), _) | Who::Group(_) => (0.0, 0.0),
        }
    }

    fn keys<'s>(&self, state: &'s State) -> Option<&'s Keyframes> {
        let position = |lanes: &'s [Keyframes]| lanes.iter().find(|l| l.property == Animated::Position);
        match self {
            Who::Layer(l, _) => state.layers.iter().find(|o| o.id() == l.id()).and_then(Layer::staging).and_then(|s| position(&s.keyframes)),
            Who::Group(path) => state.layer_groups.iter().find(|g| g.group == *path).and_then(|g| position(&g.keyframes)),
        }
    }
}

impl Workspace {
    /// The ops with every `follow` in them worked out, and what to say of it.
    /// `None`: there is none, or this is a retry of an edit that was made.
    pub(super) fn followed(&mut self, project: &str, branch: &str, sequence: Option<&str>, revision: i64, ops: &[Op], batch_id: Option<&str>) -> Result<Option<store::Measured>> {
        let asks = |op: &Op| matches!(op, Op::SetLayer { follow: Some(Some(Follow::Clip(_))), .. } | Op::SetGroup { follow: Some(Some(Follow::Clip(_))), .. });
        if !ops.iter().any(asks) {
            return Ok(None);
        }
        if !ops.iter().all(asks) {
            return Err(invalid("follow is measured on the film as it is: send it in an edit of its own, once the clip and what is to follow it are there. Nothing was committed"));
        }
        let conn = self.open(project)?;
        let Some(revision) = store::measured_on(&conn, branch, sequence, revision, ops, batch_id)? else { return Ok(None) };
        let (_, mut state, _) = store::replay(&conn, Some(revision))?;
        if let Some(id) = sequence {
            state = crate::sequence::inside(&state, id)?;
        }
        let library = self.library(&conn)?;
        drop(conn);
        let (mut out, mut of, mut notes) = (Vec::new(), Vec::new(), Vec::new());
        for (i, op) in ops.iter().enumerate() {
            let told = |mut e: Error| {
                e.message = format!("ops[{i}]: {}. Nothing was committed", e.message);
                e
            };
            let (keys, note) = self.follow_one(&state, &library, op).map_err(told)?;
            let set = match op {
                // The same op takes the keys of a group.
                Op::SetGroup { group, follow, .. } => {
                    let lane = Keyframes { property: Animated::Position, effect: None, param: None, keys };
                    vec![Op::SetGroup { group: group.clone(), hidden: None, locked: None, anchor: None, keyframes: vec![lane], follow: follow.clone() }]
                }
                Op::SetLayer { layer, follow, .. } => {
                    let keys = Op::SetKeyframes { clip: None, layer: Some(layer.clone()), property: Animated::Position, effect: None, param: None, keys, part: None, repeat: None };
                    // What it follows is in the state already when it is measured anew.
                    let known = state.layers.iter().any(|l| l.id() == layer && l.staging().is_some_and(|s| Some(&s.follow) == follow.as_ref()));
                    if known { vec![keys] } else { vec![op.clone(), keys] }
                }
                _ => unreachable!("only these ask"),
            };
            // The next is measured with this one done: a group that follows takes along what is in it.
            for made in &set {
                match crate::state::apply(&mut state, made, revision + 1, i, None) {
                    Err(e) if !crate::state::unchanged(&e) => return Err(told(e)),
                    _ => {}
                }
            }
            of.extend(set.iter().map(|_| i));
            out.extend(set);
            notes.push(format!("ops[{i}]: {note}"));
        }
        Ok(Some(store::Measured { ops: out, of, notes }))
    }

    fn follow_one(&mut self, state: &State, library: &timeline::Library, op: &Op) -> Result<(Vec<Keyframe>, String)> {
        let (layer, group, asked) = match op {
            Op::SetLayer { layer, start: None, start_on: None, duration: None, end_on: None, anchor: None, below_track: None, hidden: None, locked: None, group: None, blend: None, follow: Some(Some(Follow::Clip(asked))), index: None } => (Some(layer), None, asked),
            Op::SetGroup { group, hidden: None, locked: None, anchor: None, keyframes, follow: Some(Some(Follow::Clip(asked))) } if keyframes.is_empty() => (None, Some(group), asked),
            _ => return Err(invalid("follow goes alone: give the other fields in an edit before it")),
        };
        let tl = timeline::of(state)?;
        // Called by its own id, as a layer or a group would be.
        let as_clip = |id: &str| {
            let clip = tl.clips.iter().find(|c| c.id == id && c.stream == Stream::Video)?;
            Some(invalid(instead(id, clip.group.as_deref(), &serde_json::json!(asked))))
        };
        if let Some(e) = layer.filter(|id| !state.layers.iter().any(|l| l.id() == id.as_str())).and_then(|id| as_clip(id)) {
            return Err(e);
        }
        if let Some(e) = group.filter(|g| matches!(groups::span(state, g), Ok(None))).and_then(|g| as_clip(g)) {
            return Err(e);
        }
        let who = match (layer, group) {
            (Some(id), _) => {
                let layer = state.layers.iter().find(|l| l.id() == id).ok_or_else(|| invalid(format!("no layer with id {id:?}")))?;
                Who::Layer(layer, layer.staging().ok_or_else(|| invalid(format!("layer {id:?} is a title, which takes no keys; use add_text")))?)
            }
            (None, path) => Who::Group(path.expect("one of the two")),
        };
        let name = who.name();
        let clip = tl.clips.iter().find(|c| c.id == asked.clip).ok_or_else(|| invalid(format!("no clip with id {:?}", asked.clip)))?;
        let info = &library.get(&clip.media).ok_or_else(|| Error::new(Code::NotFound, format!("the media of clip {:?} is not in the project", clip.id)))?.info;
        let video = info.video.clone().filter(|v| clip.stream == Stream::Video && v.still.is_none());
        let video = video.ok_or_else(|| invalid(format!("clip {:?} is no video: nothing moves in it to follow", clip.id)))?;

        if let Who::Group(path) = &who {
            if clip.group.as_deref().is_some_and(|g| groups::within(g, path)) {
                return Err(invalid(format!("clip {:?} is in {name} itself, which would run after its own tail: take it out with group_range, group null", clip.id)));
            }
        }
        if let Who::Group(path) = &who {
            let moved = |f: &Option<Follow>, lanes: &[Keyframes]| matches!(f, Some(Follow::Clip(_))) && lanes.iter().any(|l| l.property == Animated::Position);
            let layer = state.layers.iter().filter_map(|l| Some((l.id(), l.staging()?))).find(|(_, s)| s.group.as_deref().is_some_and(|g| groups::within(g, path)) && moved(&s.follow, &s.keyframes));
            let inner = state.layer_groups.iter().find(|g| g.group != **path && groups::within(&g.group, path) && moved(&g.follow, &g.keyframes));
            if let Some(what) = layer.map(|(id, _)| format!("layer {id:?}")).or_else(|| inner.map(|g| format!("group {:?}", g.group))) {
                return Err(invalid(format!("{what} in {name} follows a point already, and would go twice as far: clear its position keys and put it where it belongs, in an edit before")));
            }
        }
        // One that holds on to a scene is moved by its camera as well, which is not in what is measured here.
        let held = |g: &&groups::LayerGroup| crate::hold::of_group(g).is_some();
        let own = match who {
            Who::Layer(layer, _) => crate::hold::of_layer(layer).is_some(),
            Who::Group(path) => state.layer_groups.iter().any(|g| g.group == *path && held(&g)),
        };
        if own {
            return Err(invalid(format!("{name} holds on to a point of a 3D scene: let go of it first with follow null, in an edit before")));
        }
        if let Some(g) = groups::around(state, who.round()).find(held) {
            return Err(invalid(format!("{name} is in group {:?}, which holds on to a point of a 3D scene and goes with its camera, so it can't stay on a clip: take it out of that group first", g.group)));
        }
        // Groups that move the clip count. One that moves both is left out for both.
        let moves = |g: &&groups::LayerGroup| g.keyframes.iter().any(|l| shutter::moves(l.property));
        let moving = |of: Option<&str>| groups::around(state, of).filter(moves).map(|g| g.group.clone()).collect::<Vec<_>>();
        let (round_layer, round_clip) = (moving(who.round()), moving(clip.group.as_deref()));
        let together = !round_layer.is_empty() && round_layer == round_clip;
        if !round_layer.is_empty() && !together {
            return Err(invalid(format!("{name} is moved by the keys of group {:?}, and clip {:?} is not moved in the same way, so the two would drift apart. Take {name} out of that group, or clear the group's position, scale and rotation keys", round_layer[0], clip.id)));
        }
        let shown = zoom::moved(state);
        let shown_tl = timeline::of(&shown)?;
        let shown_clip = shown_tl.clips.iter().find(|c| c.id == clip.id).expect("the same clips");
        let canvas = (state.canvas.width as f64, state.canvas.height as f64);
        let size = clip.framing.filter(|f| *f != Framing::Stretch).map_or(canvas, |f| f.size(video.width, video.height, state.canvas));
        let lies = |at: Time| -> Result<Transform> {
            if together { timeline::transform_at(clip, at.minus(clip.start)?) } else { Ok(zoom::lies(shown_tl, shown_clip, at)?.0) }
        };

        let time = |k: i64| Time::int(k).over(tl.frame_rate);
        let whole = timeline::clip_timing(tl, clip)?;
        let from = asked.at.times(tl.frame_rate)?.floor();
        if asked.at.is_negative() || from < whole.first || from >= whole.end_index {
            return Err(invalid(format!("clip {:?} is not on screen at {} s; it runs from {} to {} s", clip.id, asked.at, clip.start, clip.start.plus(clip.duration)?)));
        }
        let (first, end) = who.span(state, tl.frame_rate)?;
        let (first, end) = (first.max(whole.first), end.unwrap_or(i64::MAX).min(whole.end_index));
        if first >= end {
            return Err(invalid(format!("{name} and clip {:?} are never on screen together", clip.id)));
        }

        // The point in the picture as it was filmed.
        // It is named as it is seen, with all that moves the clip.
        let t = zoom::lies(shown_tl, shown_clip, time(from)?)?.0;
        let seen = zoom::turned((asked.x - canvas.0 / 2.0 - t.x, asked.y - canvas.1 / 2.0 - t.y), -t.rotation);
        let in_source = |on: f64, size: f64, pixels: u32| (on / t.scale / size + 0.5) * pixels as f64;
        let point = (in_source(seen.0, size.0, video.width), in_source(seen.1, size.1, video.height));
        if !(0.0..video.width as f64).contains(&point.0) || !(0.0..video.height as f64).contains(&point.1) {
            return Err(invalid(format!("the picture of clip {:?} is not at x {}, y {} in the frame at {} s. Count in canvas pixels from the top left, as in render_png", clip.id, asked.x, asked.y, asked.at)));
        }

        let index = &library[&clip.media].index;
        let source_of = |k: i64| -> Result<i64> { clip.frame_at(index, time(k)?.minus(clip.start)?) };
        let ks = first.min(from)..end.max(from + 1);
        let sources = ks.clone().map(source_of).collect::<Result<Vec<_>>>()?;
        let begin = source_of(from)?;
        let (low, high) = (*sources.iter().min().expect("one at least"), *sources.iter().max().expect("one at least"));
        if high - low + 1 > MOST_FRAMES {
            return Err(invalid(format!("following takes at most {MOST_FRAMES} frames and this is {}: give it a shorter time on screen, or split it", high - low + 1)));
        }
        let source = Source { media: info.hash.clone(), file: self.locate(info)?, width: video.width, height: video.height, clear: None, halved: 0, many: None };
        self.ask_matrices(library, std::iter::once(&source))?;
        let index = media::Index { matrix: self.matrix(&library[&clip.media])?, ..(**index).clone() };
        let (w, h) = (video.width as usize, video.height as usize);
        let job = self.job.clone();
        let read = |wanted: &[i64], each: &mut dyn FnMut(usize, Grey) -> bool| media::picked_frames(&source.file, video.width, video.height, &index, wanted, |i, rgb| !job.is_cancelled() && each(i, Grey::new(rgb, w, h)));

        // On from the point's own frame, then back from it.
        let mut places: Vec<Option<Seen>> = vec![None; (high - low + 1) as usize];
        let mut follower = None;
        let mut on = None;
        let total = (high - low + 1) as f64;
        let mut start = begin;
        let mut held_on = true;
        while held_on && start <= high {
            let some = (start..=high.min(start + READ - 1)).collect::<Vec<_>>();
            job.progress((start - begin) as f64 / total, "following the point");
            read(&some, &mut |i, frame| {
                let seen = match &mut on {
                    None => {
                        follower = Follower::new(&frame, point.0, point.1);
                        on = follower.clone();
                        on.as_ref().map(|_| Seen { x: point.0, y: point.1, alike: 1.0 })
                    }
                    Some(f) => f.next(&frame),
                };
                places[(start - low) as usize + i] = seen;
                held_on = seen.is_some();
                held_on
            })?;
            job.check()?;
            start += READ;
        }
        let Some(mut back) = follower else {
            return Err(invalid(format!("there is nothing to go by at x {}, y {} in the frame at {} s: it is plain round there. Take a point with an edge or a pattern", asked.x, asked.y, asked.at)));
        };
        let repeats = back.repeats;
        let mut until = begin;
        while until > low {
            job.progress((high - until) as f64 / total, "following the point");
            let start = (until - HELD).max(low);
            let mut held = Vec::new();
            read(&(start..until).collect::<Vec<_>>(), &mut |_, frame| {
                held.push(frame);
                true
            })?;
            job.check()?;
            let mut lost = false;
            for (i, frame) in held.iter().enumerate().rev() {
                let Some(seen) = back.next(frame) else {
                    lost = true;
                    break;
                };
                places[(start - low) as usize + i] = Some(seen);
            }
            until = if lost { low } else { start };
        }

        // Where that is on the canvas in each frame that shows both.
        let canvas_at = |k: i64, seen: &Seen| -> Result<(f64, f64)> {
            let t = lies(time(k)?)?;
            let on = ((seen.x / video.width as f64 - 0.5) * size.0 * t.scale, (seen.y / video.height as f64 - 0.5) * size.1 * t.scale);
            let (x, y) = zoom::turned(on, t.rotation);
            Ok((x + t.x + canvas.0 / 2.0, y + t.y + canvas.1 / 2.0))
        };
        let seen_in = |k: i64| places[(sources[(k - ks.start) as usize] - low) as usize];
        // The stretch round the point's own frame through which it was held.
        let held = |k: &i64| seen_in(*k).is_some();
        let until = (from..end).take_while(held).last().unwrap_or(from);
        let since = (first..=from).rev().take_while(held).last().unwrap_or(from);
        let origin = canvas_at(from, &seen_in(from).expect("it starts there"))?;
        let rest = who.rest();
        let mut told = Vec::new();
        let base = match who.keys(state) {
            Some(lane) => {
                told.push(format!("The {} position keys it had are replaced; its distance to the point is what it was at {} s", lane.keys.len(), asked.at));
                match timeline::value_at(&lane.keys, time(from)?.minus(who.since())?)? {
                    KeyValue::Point { x, y } => (x, y),
                    _ => rest,
                }
            }
            None => rest,
        };
        let mut way = Vec::new();
        for k in since.max(first)..=until.min(end - 1) {
            let (x, y) = canvas_at(k, &seen_in(k).expect("held"))?;
            way.push((k as f64, base.0 + x - origin.0, base.1 + y - origin.1));
        }
        if way.is_empty() {
            return Err(invalid(format!("the point is lost before that is on screen: take it in a frame that shows {name}")));
        }
        let hundredth = |v: f64| (v * 100.0).round() / 100.0 + 0.0;
        let kept = needed(&way, NEAR);
        let keys = kept.iter().map(|i| {
            let (k, x, y) = way[*i];
            Ok(Keyframe { at: time(k as i64)?.minus(who.since())?, value: KeyValue::Point { x: hundredth(x), y: hundredth(y) }, ease: Default::default(), on: None })
        });
        let keys = keys.collect::<Result<Vec<_>>>()?;
        let (a, b) = (way[0].0 as i64, way[way.len() - 1].0 as i64);
        told.insert(0, format!("{name} follows the point from {} to {}, with {} keys", at_frame(a, tl.frame_rate)?, at_frame(b, tl.frame_rate)?, keys.len()));
        if b + 1 < end {
            told.push(format!("The point was LOST after {}: from there it stands still. End it there, or go on with a second one that follows from a later frame", at_frame(b, tl.frame_rate)?));
        }
        if a > first {
            told.push(format!("Before {} the point was not found, and it stands still", at_frame(a, tl.frame_rate)?));
        }
        let doubt = (a..=b).filter(|k| seen_in(*k).is_some_and(|s| s.doubtful()));
        if let Some(k) = doubt.min_by_key(|k| (k - from).abs()) {
            let sure = if k > from { format!("only until {}", at_frame(k - 1, tl.frame_rate)?) } else { format!("only from {} on", at_frame(k + 1, tl.frame_rate)?) };
            told.insert(1, format!("It is SURE of that {sure}: past it, it no longer looks as it did at first and may have slid off. Look at frames there"));
        }
        if let Who::Group(path) = &who {
            if state.layer_groups.iter().any(|g| g.group == *path && g.anchor.is_none() && g.keyframes.iter().any(|l| matches!(l.property, Animated::Scale | Animated::Rotation))) {
                told.push("The group also grows or turns, about the middle of the canvas, which takes it off the point: give it an anchor on the thing".into());
            }
        }
        if repeats {
            told.push("What is round the point repeats evenly near it, as a fence or stripes do, so it may have jumped to the next one: look at frames, or take a point beside it".into());
        }
        told.push("The keys stay as they are when the clip or what follows it is later moved in time, or the clip is trimmed, sped up or framed anew. Then clear those keys (clear_keyframes, or for a group set_group with position and no keys), put it where it belongs, and send follow again".into());
        Ok((keys, told.join(". ")))
    }
}
