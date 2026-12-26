//! Zoom to a point: the keys of position and scale that bring a point of a
//! clip's picture to the middle of the canvas. `set_transform` with `zoom` is
//! understood here and stored as the `set_keyframes` it comes to.
//!
//! The point is where it is seen in the frame at the start of the move. Which
//! part of the picture lies there follows from everything that places the clip
//! then: its framing, transform and keys, and the keys of the groups it is in.
//! Where it has to go is worked out for the end of the move in the same way.

use std::borrow::Cow;

use crate::contract::{Animated, Canvas, Clip, Code, Error, Framing, KeyEase, KeyValue, Keyframe, Op, Rect, Result, State, Stream, Time, Timeline, Transform, Zoom, MAX_SCALE, MIN_SCALE};
use crate::links::Step;
use crate::state::AssetCheck;
use crate::timeline::{transform_at, value_at};
use crate::{mask, whole};

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

/// `(x, y)` turned by `degrees` clockwise.
pub(crate) fn turned((x, y): (f64, f64), degrees: f64) -> (f64, f64) {
    let turns = degrees / 360.0;
    let (sin, cos) = (crate::motion::sin_turns(turns), crate::motion::sin_turns(turns + 0.25));
    (x * cos - y * sin, x * sin + y * cos)
}

/// The size of a clip's picture on the canvas before its transform.
pub(crate) fn framed(c: &Clip, canvas: Canvas, check: &dyn AssetCheck) -> Result<(f64, f64)> {
    let whole = (canvas.width as f64, canvas.height as f64);
    let Some(framing) = c.framing.filter(|f| *f != Framing::Stretch) else { return Ok(whole) };
    let video = check.media(&c.media)?.and_then(|m| m.video);
    Ok(video.map_or(whole, |v| framing.size(v.width, v.height, canvas)))
}

/// A state as [`lies`] reads it: with the groups that move clips beside them.
pub(crate) fn moved(state: &State) -> Cow<'_, State> {
    if state.layer_groups.is_empty() {
        return Cow::Borrowed(state);
    }
    Cow::Owned(crate::footage::shown(state.clone()))
}

/// How a clip lies `at` seconds into the timeline, moved with the groups it is in, and how strongly those are drawn.
pub(crate) fn lies(tl: &Timeline, c: &Clip, at: Time) -> Result<(Transform, f64)> {
    let mut t = transform_at(c, at.minus(c.start)?)?;
    let (faded, _) = whole::carry(tl, c, at, &mut t)?;
    Ok((t, faded))
}

/// For what is told: whole pixels are enough.
fn px(v: f64) -> f64 {
    v.round() + 0.0
}

/// The edits a zoom comes to, and what to say of it.
pub(crate) fn spread(state: &State, op: &Op, check: &dyn AssetCheck) -> Result<(Vec<Step>, Vec<String>)> {
    let Op::SetTransform { clip, x: None, y: None, scale: None, rotation: None, opacity: None, framing: None, zoom: Some(zoom) } = op else {
        return Err(invalid("zoom sets keys of position and scale; give the other fields of set_transform in an op of their own, before it"));
    };
    let state = &*moved(state);
    let tl = crate::timeline::of(state)?;
    let c = tl.clips.iter().find(|c| c.id == *clip).ok_or_else(|| invalid(format!("no clip with id {clip:?}")))?;
    if c.stream != Stream::Video {
        return Err(invalid(format!("clip {clip:?} is an audio clip; a zoom needs a video clip")));
    }
    let Zoom { start, end, ease, .. } = *zoom;
    let until = c.start.plus(c.duration)?;
    if start >= end || start < c.start || end > until {
        return Err(invalid(format!("a zoom runs from start to a later end, in timeline seconds, while its clip is there: {clip:?} is there from {} to {until} s", c.start)));
    }
    let Canvas { width, height } = state.canvas;
    let (w, h) = (width as f64, height as f64);
    let (point, by) = asked(zoom, (w, h))?;
    let size = framed(c, state.canvas, check)?;
    let ((from, _), (then, _)) = (lies(tl, c, start)?, lies(tl, c, end)?);

    // The point on the picture as it is framed, from the picture's middle.
    let seen = turned((point.0 - w / 2.0 - from.x, point.1 - h / 2.0 - from.y), -from.rotation);
    let on = (seen.0 / from.scale, seen.1 / from.scale);
    let edges = |at: Time| edges(c, at.minus(c.start)?, size, state.canvas, check);
    let there = edges(start)?;
    // A hair is what rounding makes of a point on the very edge.
    let hair = 1e-6 * w.max(h);
    if on.0 < there.x0 - hair || on.0 > there.x1 + hair || on.1 < there.y0 - hair || on.1 > there.y1 + hair {
        let corners = [(there.x0, there.y0), (there.x1, there.y0), (there.x1, there.y1), (there.x0, there.y1)].map(|(x, y)| {
            let (x, y) = turned((x * from.scale, y * from.scale), from.rotation);
            (x + from.x + w / 2.0, y + from.y + h / 2.0)
        });
        // Its box says nothing of one that lies askew.
        if from.rotation % 90.0 != 0.0 {
            let [a, b, c, d] = corners.map(|(x, y)| format!("({}, {})", px(x), px(y)));
            return Err(invalid(format!("the picture of clip {clip:?} is not at x {}, y {} in the frame at {start} s: it lies turned by {} degrees, with its corners at {a}, {b}, {c} and {d}", px(point.0), px(point.1), (from.rotation * 10.0).round() / 10.0)));
        }
        let least = |of: fn(&(f64, f64)) -> f64| corners.iter().map(of).fold(f64::INFINITY, f64::min);
        let most = |of: fn(&(f64, f64)) -> f64| corners.iter().map(of).fold(f64::NEG_INFINITY, f64::max);
        return Err(invalid(format!("the picture of clip {clip:?} is not at x {}, y {} in the frame at {start} s: it lies from x {} to {} and y {} to {}", px(point.0), px(point.1), px(least(|c| c.0)), px(most(|c| c.0)), px(least(|c| c.1)), px(most(|c| c.1)))));
    }

    // What the groups do to a clip in the middle at the end, to be taken back from where it has to be.
    let mut round = Transform::NONE;
    whole::carry(tl, c, end, &mut round)?;
    if from.scale <= MIN_SCALE {
        return Err(invalid(format!("clip {clip:?} is at its smallest at {start} s, where a zoom cannot be worked out. Start the zoom where it is larger")));
    }
    if round.scale <= MIN_SCALE || round.scale >= MAX_SCALE {
        return Err(invalid(format!("a group that clip {clip:?} is in has it at its smallest or largest at {end} s, where a zoom cannot be worked out")));
    }
    let scale = from.scale * by;
    let own = (scale / round.scale * 1e6).round() / 1e6;
    if !(MIN_SCALE..=MAX_SCALE).contains(&own) {
        let (than, by) = if own > MAX_SCALE { ("larger", "less") } else { ("smaller", "more") };
        return Err(invalid(format!("clip {clip:?} would get {than} than it can: its scale is from {MIN_SCALE} to {MAX_SCALE}. Zoom by {by}")));
    }
    // How much of the picture the canvas takes, turned as the picture will be.
    let (sin, cos) = (turned((1.0, 0.0), then.rotation).1.abs(), turned((1.0, 0.0), then.rotation).0.abs());
    let half = ((w * cos + h * sin) / 2.0, (w * sin + h * cos) / 2.0);
    let last = edges(end)?;
    let near = |on: f64, lo: f64, hi: f64, half: f64, scale: f64| {
        // Covered where the picture is large enough, and else no more of it cut off than needed.
        let (a, b) = (lo * scale + half, hi * scale - half);
        (on * scale).clamp(a.min(b), a.max(b))
    };
    // What of the picture comes to the middle at a scale, and how far from there the point is on the canvas.
    let lands = |scale: f64| {
        let middle = (near(on.0, last.x0, last.x1, half.0, scale), near(on.1, last.y0, last.y1, half.1, scale));
        (middle, turned((on.0 * scale - middle.0, on.1 * scale - middle.1), then.rotation))
    };
    let (middle, off) = lands(scale);
    let out = |off: (f64, f64)| off.0.abs() > w / 2.0 + 0.5 || off.1.abs() > h / 2.0 + 0.5;
    if out(off) {
        // The larger the picture, the nearer to its edge the frame can go.
        let most = MAX_SCALE * round.scale / from.scale;
        let enough = (1..).map(|i| (by * 1.1f64.powi(i) * 10.0).ceil() / 10.0).take_while(|by| *by <= most).find(|by| !out(lands(from.scale * by).1));
        let how = enough.map_or(String::new(), |by| format!("by {by} or more, or "));
        return Err(invalid(format!("the zoom would take the point out of the frame, to x {}, y {}: nearer the middle, the edge of the picture of clip {clip:?} would show. Zoom {how}to a point farther from that edge", px(off.0 + w / 2.0), px(off.1 + h / 2.0))));
    }
    let (x, y) = turned(middle, then.rotation);
    let (x, y) = turned((-x - round.x, -y - round.y), -round.rotation);
    let place = |v: f64| (v / round.scale * 1e3).round() / 1e3 + 0.0;

    let was = transform_at(c, start.minus(c.start)?)?;
    let mut said = Vec::new();
    let mut steps = Vec::new();
    for (property, before, after) in [
        (Animated::Position, KeyValue::Point { x: was.x, y: was.y }, KeyValue::Point { x: place(x), y: place(y) }),
        (Animated::Scale, KeyValue::Number(was.scale), KeyValue::Number(own)),
    ] {
        let old = c.keyframes.iter().find(|l| l.property == property).map_or(&[][..], |l| &l.keys);
        if old.is_empty() && before == after {
            continue;
        }
        let keys = keyed(c, old, before, after, (start.minus(c.start)?, end.minus(c.start)?), ease)?;
        if let Some(next) = keys.iter().find(|k| k.at > end.minus(c.start).unwrap_or(k.at)).filter(|k| k.value != after) {
            let goes = if next.ease == KeyEase::Hold { "the zoom stands until then" } else { "from the end of the zoom on it goes there. To keep the zoom until then, set the same value a moment before" };
            said.push(format!("clip {clip:?} has a later key of {}, at {} s: {goes}", name(property), c.start.plus(next.at)?));
        }
        // One of the two can be there already.
        if keys == old {
            continue;
        }
        steps.push(Step { op: Op::SetKeyframes { clip: Some(clip.clone()), layer: None, property, effect: None, param: None, keys, part: None, repeat: None }, partner: None });
    }
    if steps.is_empty() {
        return Err(invalid("the zoom changes nothing: the point is in the middle already, as near as the picture's edge allows"));
    }
    if off.0.hypot(off.1) >= 1.0 {
        said.push(format!("the zoom of clip {clip:?} ends with the point at x {}, y {}: nearer the middle, the picture's edge would show", px(off.0 + w / 2.0), px(off.1 + h / 2.0)));
    }
    Ok((steps, said))
}

fn name(property: Animated) -> &'static str {
    if property == Animated::Scale { "scale" } else { "position" }
}

/// The point that is asked for, on the canvas, and how many times larger it is to be.
fn asked(zoom: &Zoom, (w, h): (f64, f64)) -> Result<((f64, f64), f64)> {
    let (point, by) = match (zoom.x, zoom.y, &zoom.r#box) {
        (Some(x), Some(y), None) => ((x, y), zoom.by.ok_or_else(|| invalid("a zoom to a point needs by: 2 is twice as large"))?),
        (None, None, Some(b)) => {
            if !(b.x0 < b.x1 && b.y0 < b.y1) {
                return Err(invalid("the box of a zoom needs x0 smaller than x1 and y0 smaller than y1"));
            }
            (b.centre(), zoom.by.unwrap_or((w / (b.x1 - b.x0)).min(h / (b.y1 - b.y0))))
        }
        _ => return Err(invalid("a zoom goes to a point, x and y, or to a box: one of the two")),
    };
    if !(by.is_finite() && by > 0.0) {
        return Err(invalid(format!("by is how many times larger the picture gets, above 0: 2 is twice as large, 0.5 half; not {by}")));
    }
    if !((0.0..=w).contains(&point.0) && (0.0..=h).contains(&point.1)) {
        return Err(invalid(format!("x {}, y {} is not on the canvas, which is {w} x {h} pixels from the top left. Give the point in canvas pixels", px(point.0), px(point.1))));
    }
    Ok((point, by))
}

/// Where the picture ends, as it is framed and from its middle: at the outline of a mask that crops it, if it has one.
fn edges(c: &Clip, at: Time, (w, h): (f64, f64), canvas: Canvas, check: &dyn AssetCheck) -> Result<Rect> {
    let all = Rect { x0: -w / 2.0, y0: -h / 2.0, x1: w / 2.0, y1: h / 2.0 };
    let Some(shown) = mask::outline(c, at, |hash| check.svg(hash))? else { return Ok(all) };
    let (mx, my) = (canvas.width as f64 / 2.0, canvas.height as f64 / 2.0);
    Ok(Rect { x0: all.x0.max(shown.x0 - mx), y0: all.y0.max(shown.y0 - my), x1: all.x1.min(shown.x1 - mx), y1: all.y1.min(shown.y1 - my) })
}

/// The keys of a lane with a move to `after` between two times of the clip. What was there in between makes way.
fn keyed(c: &Clip, old: &[Keyframe], before: KeyValue, after: KeyValue, (start, end): (Time, Time), ease: KeyEase) -> Result<Vec<Keyframe>> {
    let next = old.iter().position(|k| k.at >= start);
    let mut into = KeyEase::Linear;
    if let Some([a, b]) = next.filter(|i| *i > 0 && old[*i].at > start).map(|i| [old[i - 1].clone(), old[i].clone()]) {
        match b.ease {
            KeyEase::Hold | KeyEase::Jump => into = b.ease,
            KeyEase::Linear => {}
            _ if a.value == b.value => {}
            // Cut in two, the curve would be another one before the cut as well.
            _ => return Err(invalid(format!("clip {:?} is on a curved move from {} to {} s, which a zoom that starts in it would bend: start the zoom at one of its ends", c.id, c.start.plus(a.at)?, c.start.plus(b.at)?))),
        }
    }
    let mut keys: Vec<Keyframe> = old.iter().filter(|k| k.at <= start).cloned().collect();
    if keys.last().is_none_or(|k| k.at < start) {
        let value = if old.is_empty() { before } else { value_at(old, start)? };
        keys.push(Keyframe { at: start, value, ease: into, on: None });
    }
    keys.push(Keyframe { at: end, value: after, ease, on: None });
    keys.extend(old.iter().filter(|k| k.at > end).cloned());
    Ok(keys)
}
