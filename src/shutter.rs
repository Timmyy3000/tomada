//! Motion blur: a thing that its own keys move is drawn as a camera would have
//! caught it, spread over where it was while the shutter was open.
//!
//! The shutter is one number, in degrees of the time a frame lasts: 360 is all
//! of it, 180 the usual half. It is open round the frame's own time, as long
//! before as after, so a thing stays where it is without blur. Its place is
//! worked out from its keys at so many moments of that time, evenly apart, and
//! what is drawn is the mean of them all.
//!
//! A cut made with keys stays one: see [`this_side`].
//!
//! How strongly it shows is that of the frame's own time. What moves less than
//! half a pixel meanwhile is drawn as ever, to the bit, and costs nothing.

use crate::contract::{Animated, Clip, Code, Error, KeyValue, KeyEase, Keyframe, Keyframes, Op, Result, State, Stream, Time, Timeline, Transform, MAX_SCALE, MIN_SCALE};
use crate::svg::{self, Affine};
use crate::timeline::value_at;
use crate::whole;

/// The most moments one thing is drawn at.
pub const MOST: usize = 64;
/// Open all the time.
pub const WIDEST: u32 = 360;
/// The pixels it has to move while the shutter is open.
const LEAST: f64 = 0.5;
/// How many times as fast as before and after it a jump goes.
const JUMP: f64 = 4.0;

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

/// Where a clip's picture is at one moment, as [`Transform`] has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub rotation: f64,
}

impl Move {
    pub fn bits(&self) -> [u8; 32] {
        let mut out = [0; 32];
        for (to, v) in out.chunks_exact_mut(8).zip([self.x, self.y, self.scale, self.rotation]) {
            to.copy_from_slice(&v.to_le_bytes());
        }
        out
    }

    /// Where the point `u`, `v` pixels from the middle of the picture goes.
    fn point(&self, (u, v): (f64, f64)) -> (f64, f64) {
        let (cos, sin) = crate::render::turn(self.rotation);
        let (u, v) = (u * self.scale, v * self.scale);
        (self.x + cos * u - sin * v, self.y + sin * u + cos * v)
    }
}

/// Whether a value of a lane is about where a thing is.
pub fn moves(property: Animated) -> bool {
    matches!(property, Animated::Position | Animated::Scale | Animated::Rotation)
}

pub(crate) fn valid(shutter: Option<u32>) -> Result<()> {
    match shutter {
        Some(s) if s == 0 || s > WIDEST => Err(invalid(format!("a shutter is from 1 to {WIDEST} degrees; 0 is off, and stored as none"))),
        _ => Ok(()),
    }
}

/// The moments a thing is drawn at in frame `frame`, in timeline seconds, or
/// none when it stands still. `path` is how far it goes from one to the next
/// of the moments it is asked with, all together, in pixels.
pub(crate) fn moments(frame: i64, rate: Time, shutter: u32, path: impl FnOnce(&[Time]) -> Result<f64>) -> Result<Vec<Time>> {
    let own = Time::int(frame).over(rate)?;
    // `part / of` of the time from the frame's own to where the shutter closes.
    let at = |part: i64, of: i64| {
        let aside = Time::new(part * i64::from(shutter), of * 720)?;
        Time::int(frame).plus(aside).and_then(|f| f.over(rate)).ok()
    };
    let at = |part, of| at(part, of).unwrap_or(own);
    let long = path(&(-4..=4).map(|i| at(i, 4)).collect::<Vec<_>>())?;
    if long.is_nan() || long < LEAST {
        return Ok(Vec::new());
    }
    // About one for every pixel.
    let n = (long.ceil().min(MOST as f64) as i64).max(2);
    Ok((0..n).map(|i| at(2 * i + 1 - n, n)).collect())
}

/// The longest way any of some points goes: `places` has all of them at one moment after the other.
pub(crate) fn longest(places: &[[(f64, f64); 4]]) -> f64 {
    let way = |i: usize| places.windows(2).map(|w| (w[1][i].0 - w[0][i].0).hypot(w[1][i].1 - w[0][i].1)).sum::<f64>();
    (0..4).map(way).fold(0.0, f64::max)
}

/// `t`, or where time stops for this lane on the way there from `own`, the
/// frame's time: at a jump. That is two keys no more than a frame apart between
/// which it goes far faster than on either side of them, as from one shot to the
/// next. Keys on every frame of one movement are none. `frame`: how long one lasts.
/// A key it is held up to is a jump too, at that key, however long it stood.
pub(crate) fn this_side(keys: &[Keyframe], own: Time, t: Time, frame: Time) -> Time {
    let (from, to) = (own.min(t), own.max(t));
    let first = keys.partition_point(|k| k.at <= from).max(1);
    let mut t = t;
    for i in first..keys.len() {
        let (a, b) = (keys[i - 1].at, keys[i].at);
        // From `a` on it is what it is at `b`: a jump at `a`, whose own time is behind it.
        if keys[i].ease == KeyEase::Jump && a <= to {
            let before = || a.minus(Time::new(1, 1_000_000).expect("a time")).unwrap_or(a);
            t = if own >= a { t.max(a) } else { t.min(own.max(before())) };
            continue;
        }
        if a >= to {
            break;
        }
        if held(keys, i) {
            t = if own >= b { t.max(b) } else { t.min(own.max(a)) };
        } else if b.minus(a).is_ok_and(|long| long <= frame) && speed(keys, i) > JUMP * speed(keys, i - 1).max(speed(keys, i + 1)) {
            if own >= b {
                t = t.max(b);
            } else if own <= a {
                t = t.min(a);
            } else {
                return own;
            }
        }
    }
    t
}

/// Whether the key before `i` holds until `i` and then gives way at once. Asked of
/// the values themselves, whatever the ease is called.
fn held(keys: &[Keyframe], i: usize) -> bool {
    let (Some(two), Ok(long)) = (keys.get(i - 1..=i), keys[i].at.minus(keys[i - 1].at)) else { return false };
    let stands = |part: i64| long.times(Time::new(part, 1000).expect("a time")).and_then(|t| two[0].at.plus(t)).and_then(|t| value_at(two, t)).is_ok_and(|v| v == two[0].value);
    two[0].value != two[1].value && stands(500) && stands(999)
}

/// How fast it goes to key `i` from the one before it. Outside the keys it stands, and where one is held.
fn speed(keys: &[Keyframe], i: usize) -> f64 {
    if i > 0 && i < keys.len() && (keys[i].ease == KeyEase::Jump || held(keys, i)) {
        return 0.0;
    }
    let (Some(a), Some(b)) = (i.checked_sub(1).and_then(|i| keys.get(i)), keys.get(i)) else { return 0.0 };
    let both = |v: KeyValue| match v {
        KeyValue::Number(v) => (v, v),
        KeyValue::Point { x, y } => (x, y),
        KeyValue::Color(_) | KeyValue::Space(_) | KeyValue::Name(_) => (0.0, 0.0),
    };
    let ((x0, y0), (x1, y1)) = (both(a.value), both(b.value));
    (x1 - x0).hypot(y1 - y0) / (b.at.as_f64() - a.at.as_f64())
}

/// The maps from the canvas back to where a thing lies at the frame's own time, one for each
/// moment: `at` is how it lies then, `own` at the frame's time, and `corners` say how far it goes.
pub(crate) fn maps(frame: i64, rate: Time, shutter: u32, corners: [(f64, f64); 4], own: Affine, at: impl Fn(&Time) -> Affine) -> Result<Vec<Affine>> {
    let times = moments(frame, rate, shutter, |looks| {
        let places: Vec<[(f64, f64); 4]> = looks.iter().map(|t| { let m = at(t); corners.map(|(x, y)| svg::point(m, x, y)) }).collect();
        Ok(longest(&places))
    })?;
    // Scaled to nothing it is nowhere: every pixel comes from far outside it.
    let gone = [0.0, 0.0, 0.0, 0.0, -1.0e7, -1.0e7];
    Ok(times.iter().map(|t| inverse(at(t)).map_or(gone, |back| svg::compose(own, back))).collect())
}

/// Where a clip is `at` seconds into it, in a frame whose own time there is `own`.
fn place(c: &Clip, own: Time, at: Time, frame: Time) -> Result<Move> {
    let t = c.transform.unwrap_or(Transform::NONE);
    let mut m = Move { x: t.x, y: t.y, scale: t.scale, rotation: t.rotation };
    for lane in c.keyframes.iter().filter(|l| moves(l.property)) {
        match (lane.property, value_at(&lane.keys, this_side(&lane.keys, own, at, frame))?) {
            (Animated::Position, KeyValue::Point { x, y }) => (m.x, m.y) = (x, y),
            (Animated::Scale, KeyValue::Number(v)) => m.scale = v.clamp(MIN_SCALE, MAX_SCALE),
            (Animated::Rotation, KeyValue::Number(v)) => m.rotation = v,
            _ => return Err(Error::new(Code::Corrupt, format!("clip {:?} has a {:?} key of the wrong form", c.id, lane.property))),
        }
    }
    Ok(m)
}

/// How long the shutter is open for a clip: as it says itself, or the innermost group round it that does.
pub(crate) fn for_clip(tl: &Timeline, c: &Clip) -> Option<u32> {
    c.shutter.or_else(|| whole::round(tl, c).find_map(|g| g.shutter))
}

/// Where a clip, `size` large as it is framed, is drawn in output frame `k`.
/// Empty: only where it is then, without blur. The groups it is in carry it along, but
/// for those in `carried`, whose whole picture is blurred.
pub fn of_clip(tl: &Timeline, c: &Clip, size: (f64, f64), k: i64, carried: &[String]) -> Result<Vec<Move>> {
    let rate = tl.frame_rate;
    let goes = |lanes: &[Keyframes]| lanes.iter().any(|l| moves(l.property));
    let goes = goes(&c.keyframes) || whole::round(tl, c).any(|g| !carried.contains(&g.group) && goes(&g.keyframes));
    let Some(shutter) = for_clip(tl, c).filter(|_| goes) else { return Ok(Vec::new()) };
    let time = Time::int(k).over(rate)?;
    let own = Time::int(k).over(rate)?.minus(c.start)?;
    let frame = Time::int(1).over(rate)?;
    let at = |t: &Time| -> Result<Move> {
        let m = place(c, own, t.minus(c.start).unwrap_or(own), frame)?;
        let mut lies = Transform { x: m.x, y: m.y, scale: m.scale, rotation: m.rotation, ..Transform::NONE };
        for g in whole::round(tl, c) {
            let t = if carried.contains(&g.group) { time } else { *t };
            whole::moved_by(g, |keys| if t == time { t } else { this_side(keys, time, t, frame) }, &mut lies)?;
        }
        Ok(Move { x: lies.x, y: lies.y, scale: lies.scale, rotation: lies.rotation })
    };
    let (hw, hh) = (size.0 / 2.0, size.1 / 2.0);
    let corners = [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)];
    let times = moments(k, rate, shutter, |looks| {
        let places = looks.iter().map(|t| at(t).map(|m| corners.map(|c| m.point(c)))).collect::<Result<Vec<_>>>()?;
        Ok(longest(&places))
    })?;
    times.iter().map(at).collect()
}

/// The map that takes back what `m` does. `None`: it makes a line or a point of everything.
pub(crate) fn inverse(m: Affine) -> Option<Affine> {
    let [a, b, c, d, e, f] = m;
    let det = a * d - b * c;
    (det.is_finite() && det.abs() > 1.0e-12).then(|| [d / det, -b / det, -c / det, a / det, (c * f - d * e) / det, (b * e - a * f) / det])
}

/// Apply `set_shutter`.
pub(crate) fn apply(state: &mut State, op: &Op) -> Result<Option<(Op, Op)>> {
    let Op::SetShutter { clip, layer, group, shutter } = op else { return Ok(None) };
    if *shutter > WIDEST {
        return Err(invalid(format!("shutter is from 0 to {WIDEST} degrees: 180 blurs as a film camera does, 0 not at all")));
    }
    let new = Some(*shutter).filter(|s| *s > 0);
    let was = match (clip, layer, group) {
        (Some(id), None, None) => {
            let c = state.timeline.iter_mut().flat_map(|tl| &mut tl.clips).find(|c| c.id == *id).ok_or_else(|| invalid(format!("no clip with id {id:?}")))?;
            if c.stream != Stream::Video {
                return Err(invalid(format!("clip {id:?} is an audio clip; motion blur is for what is seen")));
            }
            std::mem::replace(&mut c.shutter, new)
        }
        (None, Some(id), None) => {
            let l = state.layers.iter_mut().find(|l| l.id() == id).ok_or_else(|| invalid(format!("no layer with id {id:?}")))?;
            let s = l.staging_mut().ok_or_else(|| invalid(format!("layer {id:?} is a title, which has no keys to move it; use add_text")))?;
            std::mem::replace(&mut s.shutter, new)
        }
        (None, None, Some(path)) => crate::groups::set_shutter(state, path, new)?,
        _ => return Err(invalid("set_shutter is for one thing: give clip, layer or group")),
    };
    if was == new {
        return Err(invalid("set_shutter changes nothing"));
    }
    let of = |shutter: u32| Op::SetShutter { clip: clip.clone(), layer: layer.clone(), group: group.clone(), shutter };
    Ok(Some((of(*shutter), of(was.unwrap_or(0)))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_is_taken_back() {
        let m = [1.5, 0.5, -0.25, 2.0, 40.0, -7.0];
        let back = crate::svg::compose(inverse(m).unwrap(), m);
        assert!(back.iter().zip([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]).all(|(a, b)| (a - b).abs() < 1e-12), "{back:?}");
        assert!(inverse([1.0, 2.0, 2.0, 4.0, 0.0, 0.0]).is_none());
    }

    #[test]
    fn a_jump_is_not_crossed_and_a_movement_is() {
        let t = |n: i64, d: i64| Time::new(n, d).unwrap();
        let lane = |keys: &[(i64, f64)]| -> Vec<Keyframe> { keys.iter().map(|(k, v)| Keyframe { at: t(*k, 30), value: KeyValue::Number(*v), ease: Default::default(), on: None }).collect() };
        let frame = t(1, 30);
        // It drifts, is somewhere else one frame later, and drifts on.
        let cut = lane(&[(0, 0.0), (10, 20.0), (11, 900.0), (30, 930.0)]);
        let side = |keys: &[Keyframe], own: (i64, i64), at: (i64, i64)| this_side(keys, t(own.0, own.1), t(at.0, at.1), frame);
        // The last frame before it and the first after it, each asked for the other side.
        assert_eq!((side(&cut, (10, 30), (21, 60)), side(&cut, (11, 30), (21, 60))), (t(10, 30), t(11, 30)));
        // Away from it, and a frame that lies in it.
        assert_eq!((side(&cut, (10, 30), (19, 60)), side(&cut, (11, 30), (23, 60)), side(&cut, (21, 60), (22, 60))), (t(19, 60), t(23, 60), t(21, 60)));
        // Keys on every frame, from a stand into a fast movement and out of it.
        let baked = lane(&[(0, 0.0), (1, 0.0), (2, 90.0), (3, 180.0), (4, 270.0), (5, 270.0)]);
        for (own, at) in [((2, 30), (3, 60)), ((3, 30), (7, 60)), ((4, 30), (7, 60))] {
            assert_eq!(side(&baked, own, at), t(at.0, at.1));
        }
        // Nothing before it and nothing behind it is a stand too.
        let bare = lane(&[(10, 0.0), (11, 500.0)]);
        assert_eq!((side(&bare, (11, 30), (0, 1)), side(&bare, (10, 30), (1, 1))), (t(11, 30), t(10, 30)));
    }

    /// Every ease a key can have. One that holds the value up to its key makes that key a
    /// cut, which the shutter must not cross: a new ease has to be added here, and
    /// passes when [`this_side`] sees it for what it is.
    #[test]
    fn a_held_key_is_a_cut() {
        use crate::contract::KeyEase::{self, *};
        let after = |ease: KeyEase| match ease {
            Linear => Some(EaseIn),
            EaseIn => Some(EaseOut),
            EaseOut => Some(Smooth),
            Smooth => Some(Back),
            Back => Some(Spring),
            Spring => Some(CubicBezier(0.9, 0.0, 1.0, 0.0)),
            CubicBezier(..) => Some(Hold),
            Hold => Some(Jump),
            Jump => None,
        };
        let t = |n: i64| Time::new(n, 60).unwrap();
        for ease in std::iter::successors(Some(Linear), |e| after(*e)) {
            // A second long, so that nothing but the ease can make a jump of it.
            let keys = [(0, 0.0, Linear), (60, 100.0, ease), (120, 100.0, Linear)].map(|(k, v, ease)| Keyframe { at: t(k), value: KeyValue::Number(v), ease, on: None });
            let holds = value_at(&keys, t(59)).unwrap() == keys[0].value;
            // From the frame before the key past it, and from the key's own frame back.
            for (own, at) in [(58, 61), (60, 59), (62, 59)] {
                let seen = value_at(&keys, this_side(&keys, t(own), t(at), t(2))).unwrap();
                if holds {
                    assert_eq!(seen, value_at(&keys, t(own)).unwrap(), "{ease:?} from {own} to {at}");
                } else {
                    assert_eq!(seen, value_at(&keys, t(at)).unwrap(), "{ease:?} from {own} to {at}");
                }
            }
        }
    }

    /// The same cut in a clip that plays backwards, where the key before it is the jump.
    #[test]
    fn a_jump_after_a_key_is_a_cut() {
        let t = |n: i64| Time::new(n, 60).unwrap();
        // It moves to 100, is at 0 from there on, and moves away again.
        let keys = [(0, 90.0, KeyEase::Linear), (60, 100.0, KeyEase::Linear), (120, 0.0, KeyEase::Jump), (180, 60.0, KeyEase::Linear)].map(|(k, v, ease)| Keyframe { at: t(k), value: KeyValue::Number(v), ease, on: None });
        let seen = |own: i64, at: i64| match value_at(&keys, this_side(&keys, t(own), t(at), t(2))).unwrap() {
            KeyValue::Number(v) => v,
            _ => panic!("a number"),
        };
        for at in [60, 61, 90] {
            assert!((seen(58, at) - 100.0).abs() < 1e-3, "{}", seen(58, at));
        }
        assert_eq!((seen(60, 59), seen(62, 0), seen(58, 59), seen(119, 121)), (0.0, 0.0, 90.0 + 59.0 / 6.0, 1.0));
    }

    #[test]
    fn moments_lie_evenly_round_the_frame() {
        let of = |shutter, long: f64| moments(30, Time::int(30), shutter, |_| Ok(long)).unwrap();
        assert!(of(180, 0.4).is_empty() && of(180, f64::NAN).is_empty());
        // Half a frame long, round 1 s: a quarter of a frame to each side, and two in the middles of its halves.
        assert_eq!(of(180, 0.6), [Time::new(239, 240).unwrap(), Time::new(241, 240).unwrap()]);
        assert_eq!((of(360, 5.0).len(), of(360, 5.0)[2], of(360, 1e9).len()), (5, Time::int(1), MOST));
    }
}
