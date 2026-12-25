//! A clip that fills the frame and, while its keys move it, no longer does, so
//! that black shows beside it: told by the edit that brings it about.
//!
//! Worked out from where the pictures lie, without drawing anything. What the
//! other clips cover is taken off, so two that share the frame leave nothing bare.

use std::collections::{HashMap, HashSet};

use crate::contract::{Clip, Keyframes, Layer, Result, State, Stream, Time, Timeline, Transform};
use crate::state::AssetCheck;
use crate::timeline::grid;
use crate::zoom::{framed, lies, moved, turned};
use crate::{footage, groups, shutter, whole};

/// Most frames of one clip that are looked at while it moves. A longer move is looked at in steps.
const FRAMES: i64 = 2000;

type Polygon = Vec<(f64, f64)>;

/// Twice the area is what the cross products add up to.
fn area(p: &[(f64, f64)]) -> f64 {
    (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()])).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum::<f64>().abs() / 2.0
}

/// What of `p` lies on the inner side of the line from `a` to `b`, or on the outer.
fn side(p: &[(f64, f64)], a: (f64, f64), b: (f64, f64), inner: bool) -> Polygon {
    let sign = if inner { 1.0 } else { -1.0 };
    let off = |q: (f64, f64)| sign * ((b.0 - a.0) * (q.1 - a.1) - (b.1 - a.1) * (q.0 - a.0));
    let mut out = Vec::with_capacity(p.len() + 1);
    for i in 0..p.len() {
        let (q, r) = (p[i], p[(i + 1) % p.len()]);
        let (dq, dr) = (off(q), off(r));
        if dq >= 0.0 {
            out.push(q);
        }
        if (dq > 0.0 && dr < 0.0) || (dq < 0.0 && dr > 0.0) {
            let w = dq / (dq - dr);
            out.push((q.0 + (r.0 - q.0) * w, q.1 + (r.1 - q.1) * w));
        }
    }
    out
}

/// What is left of `pieces` outside of a picture, whose corners go clockwise.
fn without(pieces: Vec<Polygon>, picture: &[(f64, f64); 4]) -> Vec<Polygon> {
    let mut out = Vec::new();
    for mut rest in pieces {
        for i in 0..4 {
            let (a, b) = (picture[i], picture[(i + 1) % 4]);
            let outside = side(&rest, a, b, false);
            if outside.len() > 2 {
                out.push(outside);
            }
            rest = side(&rest, a, b, true);
            if rest.len() < 3 {
                break;
            }
        }
    }
    out
}

/// Whether a picture lies over the whole canvas: its four corners are in it. Most often they are, and nothing has to be cut.
fn covers((w, h): (f64, f64), size: (f64, f64), t: &Transform) -> bool {
    let (x, y) = (size.0 * t.scale / 2.0, size.1 * t.scale / 2.0);
    let inside = |p: (f64, f64)| p.0.abs() <= x && p.1.abs() <= y;
    [(-w, -h), (w, -h), (w, h), (-w, h)].into_iter().all(|(cx, cy)| inside(turned((cx / 2.0 - t.x, cy / 2.0 - t.y), -t.rotation)))
}

fn corners((w, h): (f64, f64), t: &Transform) -> [(f64, f64); 4] {
    let (x, y) = (w * t.scale / 2.0, h * t.scale / 2.0);
    [(-x, -y), (x, -y), (x, y), (-x, y)].map(|p| turned(p, t.rotation)).map(|(x, y)| (x + t.x, y + t.y))
}

/// Something that may hide what is behind a clip, on these frames: `first .. end`.
struct Beside<'a> {
    first: i64,
    end: i64,
    /// `None`: a drawing under it, of which only its times are known.
    clip: Option<(&'a Clip, (f64, f64))>,
}

/// What one clip leaves bare.
#[derive(PartialEq)]
struct Bare {
    /// Frames from the clip's first.
    first: i64,
    worst: i64,
    /// Of a hundred parts of the frame.
    most: f64,
}

struct Film<'a> {
    state: &'a State,
    tl: &'a Timeline,
    check: &'a dyn AssetCheck,
}

/// Whether a clip hides all that is behind it where it lies.
fn solid(c: &Clip) -> bool {
    c.stream == Stream::Video && !c.clear && c.mask.is_none()
}

impl<'a> Film<'a> {
    fn of(state: &'a State, check: &'a dyn AssetCheck) -> Option<Film<'a>> {
        // The background still is behind everything, and fills the canvas.
        let tl = state.timeline.as_ref().filter(|_| state.background.is_none())?;
        Some(Film { state, tl, check })
    }

    fn drawn(&self, c: &Clip) -> bool {
        !footage::hidden(self.state, &c.group) && !self.tl.video_tracks.iter().any(|t| t.track == c.track && t.hidden)
    }

    /// The timeline seconds of the first and last key that moves a clip.
    fn moves(&self, c: &Clip) -> Option<(Time, Time)> {
        let own = c.keyframes.iter().filter(|l| shutter::moves(l.property)).flat_map(|l| &l.keys).filter_map(|k| c.start.plus(k.at).ok());
        let round = whole::round(self.tl, c).flat_map(|g| &g.keyframes).filter(|l| shutter::moves(l.property)).flat_map(|l| &l.keys).map(|k| k.at);
        let mut all = own.chain(round);
        let one = all.next()?;
        Some(all.fold((one, one), |(a, b), t| (a.min(t), b.max(t))))
    }

    /// The frames a clip is drawn in, with those of a transition past its own edges.
    fn frames(&self, c: &Clip) -> Result<(i64, i64)> {
        let end = c.start.plus(c.duration)?;
        let (mut from, mut until) = (c.start, end);
        for t in &self.tl.transitions {
            if t.to == c.id {
                from = from.min(c.start.minus(t.before)?);
            } else if t.from == c.id {
                until = until.max(end.plus(t.after)?);
            }
        }
        Ok((grid(from, self.tl.frame_rate)?, grid(until, self.tl.frame_rate)?))
    }

    fn size(&self, c: &Clip) -> Result<(f64, f64)> {
        framed(c, self.state.canvas, self.check)
    }

    /// Everything else that is there while `c` is.
    fn beside(&self, c: &Clip, (first, end): (i64, i64)) -> Result<Vec<Beside<'a>>> {
        let mut out = Vec::new();
        for o in self.tl.clips.iter().filter(|o| o.id != c.id && solid(o) && self.drawn(o)) {
            let (a, b) = self.frames(o)?;
            if a < end && b > first && !self.see_through(o)? {
                out.push(Beside { first: a, end: b, clip: Some((o, self.size(o)?)) });
            }
        }
        for l in self.state.layers.iter().filter(|l| matches!(l, Layer::Vector(_)) && !groups::hidden(self.state, l)) {
            if l.staging().and_then(|s| s.below_track).is_none_or(|t| t > c.track) {
                continue;
            }
            let (a, b) = match l.time() {
                None => (first, end),
                Some((start, lasts)) => (grid(start, self.tl.frame_rate)?, lasts.map_or(Ok(end), |d| grid(start.plus(d)?, self.tl.frame_rate))?),
            };
            if a < end && b > first {
                out.push(Beside { first: a, end: b, clip: None });
            }
        }
        Ok(out)
    }

    /// A picture that holds still can have transparency, which its file says.
    fn see_through(&self, c: &Clip) -> Result<bool> {
        Ok(c.still && self.check.media(&c.media)?.and_then(|m| m.video).and_then(|v| v.still).is_some_and(|s| s.clear))
    }

    fn of_clip(&self, c: &Clip) -> Result<Option<Bare>> {
        let Some((from, until)) = self.moves(c).filter(|_| solid(c) && self.drawn(c)) else { return Ok(None) };
        if self.see_through(c)? {
            return Ok(None);
        }
        let rate = self.tl.frame_rate;
        let (first, end) = (grid(c.start, rate)?, grid(c.start.plus(c.duration)?, rate)?);
        if first >= end {
            return Ok(None);
        }
        let (w, h) = (self.state.canvas.width as f64, self.state.canvas.height as f64);
        // Less than half a pixel along an edge is what rounding leaves.
        let speck = w.min(h) / 2.0;
        let canvas = || vec![vec![(-w / 2.0, -h / 2.0), (w / 2.0, -h / 2.0), (w / 2.0, h / 2.0), (-w / 2.0, h / 2.0)]];
        let size = self.size(c)?;
        let left = |pieces: &[Polygon]| pieces.iter().map(|p| area(p)).sum::<f64>();
        // What it leaves of the frame by itself. `None`: it is see-through then.
        let alone = |k: i64| -> Result<Option<Vec<Polygon>>> {
            let (t, faded) = lies(self.tl, c, Time::int(k).over(rate)?)?;
            Ok((t.opacity * faded >= 1.0).then(|| if covers((w, h), size, &t) { Vec::new() } else { without(canvas(), &corners(size, &t)) }))
        };
        let (a, b) = (grid(from, rate)?.clamp(first, end - 1), grid(until, rate)?.clamp(first, end - 1));
        let step = (b - a) / FRAMES + 1;
        let mut frames: Vec<i64> = (a..=b).step_by(step as usize).chain([first, b, end - 1]).collect();
        // Nothing to look for where it always fills the frame, which is most often so.
        let mut full = false;
        let mut open = false;
        for k in &frames {
            match alone(*k)? {
                Some(rest) if left(&rest) <= speck => full = true,
                Some(_) => open = true,
                None => {}
            }
        }
        if !(full && open) {
            return Ok(None);
        }
        let beside = self.beside(c, (first, end))?;
        frames.extend(beside.iter().flat_map(|o| [o.first, o.end]).filter(|k| (first..end).contains(k)));
        frames.sort_unstable();
        frames.dedup();
        let bare = |k: i64| -> Result<f64> {
            let Some(mut rest) = alone(k)?.filter(|rest| left(rest) > speck) else { return Ok(0.0) };
            for o in beside.iter().filter(|o| o.first <= k && k < o.end) {
                let Some((o, size)) = o.clip else { return Ok(0.0) };
                let (t, faded) = lies(self.tl, o, Time::int(k).over(rate)?)?;
                if t.opacity * faded > 0.0 {
                    rest = without(rest, &corners(size, &t));
                }
            }
            Ok(left(&rest))
        };
        let mut found: Option<Bare> = None;
        // One that comes in from outside, or grows from nothing, is meant to.
        let mut counts = alone(first)?.is_some_and(|rest| left(&rest) <= w * h / 2.0);
        let mut before = first;
        for k in frames {
            counts = counts || alone(k)?.is_some_and(|rest| left(&rest) <= speck);
            let much = if counts { bare(k)? } else { 0.0 };
            if much > speck {
                let most = much / (w * h) * 100.0;
                match &mut found {
                    None => {
                        // It may have begun between two frames that were looked at.
                        let mut begins = k;
                        for j in before + 1..k {
                            if bare(j)? > speck {
                                begins = j;
                                break;
                            }
                        }
                        found = Some(Bare { first: begins - first, worst: k - first, most });
                    }
                    Some(b) if most > b.most + 1e-9 => (b.worst, b.most) = (k - first, most),
                    Some(_) => {}
                }
            }
            before = k;
        }
        Ok(found)
    }
}

/// The clips `after` has, or `before` had, that are not the same in both.
fn changed<'a>(before: &'a Timeline, after: &'a Timeline) -> Vec<&'a Clip> {
    let by_id = |tl: &'a Timeline| tl.clips.iter().map(|c| (c.id.as_str(), c)).collect::<HashMap<_, _>>();
    let (was, now) = (by_id(before), by_id(after));
    let differ = |all: &'a Timeline, other: &HashMap<&str, &Clip>| all.clips.iter().filter(|c| c.stream == Stream::Video && other.get(c.id.as_str()) != Some(c)).collect::<Vec<_>>();
    let mut out = differ(after, &was);
    out.extend(differ(before, &now));
    out
}

/// Whether something but the clips decides differently what is behind one.
fn same_around(before: &State, after: &State, was: &Timeline, now: &Timeline) -> bool {
    let under = |s: &State| s.layers.iter().filter(|l| l.staging().is_some_and(|s| s.below_track.is_some())).cloned().collect::<Vec<_>>();
    before.background == after.background && before.canvas == after.canvas && before.layer_groups == after.layer_groups && was.around == now.around && was.video_tracks == now.video_tracks && was.transitions == now.transitions && under(before) == under(after)
}

fn all(before: &State, after: &State, check: &dyn AssetCheck) -> Result<Vec<String>> {
    let Some(film) = Film::of(after, check) else { return Ok(Vec::new()) };
    let moving: Vec<&Clip> = film.tl.clips.iter().filter(|c| solid(c) && film.moves(c).is_some()).collect();
    if moving.is_empty() {
        return Ok(Vec::new());
    }
    let old = before.timeline.as_ref();
    let other = old.map(|tl| changed(tl, film.tl)).unwrap_or_default();
    let ids: HashSet<&str> = other.iter().map(|c| c.id.as_str()).collect();
    let all = old.is_none_or(|was| !same_around(before, after, was, film.tl));
    let meet = |a: &Clip, b: &Clip| b.start.plus(b.duration).is_ok_and(|end| a.start < end) && a.start.plus(a.duration).is_ok_and(|end| b.start < end);
    let earlier = Film::of(before, check);
    let mut out = Vec::new();
    for c in moving.into_iter().filter(|c| all || ids.contains(c.id.as_str()) || other.iter().any(|o| meet(c, o))) {
        let Some(now) = film.of_clip(c)? else { continue };
        let was = match &earlier {
            Some(film) => film.tl.clips.iter().find(|b| b.id == c.id).map(|b| film.of_clip(b)).transpose()?.flatten(),
            None => None,
        };
        // Said before, wherever the clip has gone since.
        if was.is_some_and(|was| was == now) {
            continue;
        }
        let starts = grid(c.start, film.tl.frame_rate)?;
        let at = |k: i64| -> Result<String> { Ok(format!("{:.2} s (frame {})", Time::int(starts + k).over(film.tl.frame_rate)?.as_f64(), starts + k)) };
        let most = if now.most < 1.0 { "less than 1%".to_string() } else { format!("{:.0}%", now.most) };
        out.push(format!("clip {:?} does not fill the frame all the while it moves: from {} on some of it is bare, at most {most}, at {}. Make it larger there or move it less, unless that is meant", c.id, at(now.first)?, at(now.worst)?));
    }
    Ok(out)
}

/// The notes on an edit that made `after` of `before`. What cannot be worked out is not told, and refuses no edit.
pub(crate) fn notes(before: &State, after: &State, check: &dyn AssetCheck) -> Vec<String> {
    let moves = |l: &Keyframes| shutter::moves(l.property);
    let clips = || after.timeline.iter().flat_map(|tl| &tl.clips);
    if !clips().any(|c| c.keyframes.iter().any(moves)) && !after.layer_groups.iter().any(|g| g.keyframes.iter().any(moves)) {
        return Vec::new();
    }
    crate::notes::few(all(&moved(before), &moved(after), check).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: [(f64, f64); 4] = [(0.0, 0.0), (100.0, 0.0), (100.0, 50.0), (0.0, 50.0)];

    fn left(pictures: &[[(f64, f64); 4]]) -> f64 {
        pictures.iter().fold(vec![FRAME.to_vec()], without).iter().map(|p| area(p)).sum()
    }

    #[test]
    fn what_pictures_leave_is_counted_once() {
        let all = |x: f64, y: f64| FRAME.map(|(a, b)| (a + x, b + y));
        assert_eq!(left(&[]), 5000.0);
        assert_eq!(left(&[all(0.0, 0.0)]), 0.0);
        assert_eq!(left(&[all(10.0, 0.0)]), 500.0);
        assert_eq!(left(&[all(10.0, 5.0)]), 500.0 + 90.0 * 5.0);
        assert_eq!(left(&[all(200.0, 0.0)]), 5000.0);
        // One goes out as the other comes in.
        assert_eq!(left(&[all(-30.0, 0.0), all(70.0, 0.0)]), 0.0);
        // Two over each other cover no more than one.
        assert_eq!(left(&[all(10.0, 0.0), all(10.0, 0.0)]), 500.0);
        // Turned by 45 degrees about the middle: a square of 50 has corners 35.36 from there.
        let square = corners((50.0, 50.0), &Transform { x: 50.0, y: 25.0, rotation: 45.0, ..Transform::NONE });
        let cut = 2.0 * (50f64.hypot(50.0) / 2.0 - 25.0).powi(2);
        assert!((left(&[square]) - (5000.0 - (2500.0 - cut))).abs() < 1e-6);
        // The short way says the same as the cutting.
        for i in 0..4000 {
            let f = |by: i32, n: i32| f64::from(i * by % n) / f64::from(n);
            let t = Transform { x: 40.0 * f(7, 101) - 20.0, y: 40.0 * f(13, 97) - 20.0, scale: 0.8 + 1.5 * f(29, 89), rotation: 360.0 * f(31, 83) * f64::from(i % 3), ..Transform::NONE };
            let canvas = vec![vec![(-50.0, -25.0), (50.0, -25.0), (50.0, 25.0), (-50.0, 25.0)]];
            let bare: f64 = without(canvas, &corners((100.0, 50.0), &t)).iter().map(|p| area(p)).sum();
            assert_eq!(covers((100.0, 50.0), (100.0, 50.0), &t), bare < 1e-9, "{t:?} leaves {bare}");
        }
    }
}
