//! Which way up the camera holds its picture, all along its way.
//!
//! Nearly everywhere that is plain: the world's up is the picture's. Straight above or below what it
//! looks at there is no such direction, and close by it swings round with the smallest step to the side.
//! So there the picture is carried along the way the keys make: it turns with the camera at the edge of
//! that region and less the nearer the camera comes to its middle. On its way out it is turned level again,
//! by as much as the camera moves. What comes down on the far side is upside down, as with a camera that
//! goes over the top.
//!
//! It is worked out from the keys and the time alone, never from the frame before.

use super::math::{cosine, degrees, sine, sub, unit, V3};
use super::Space;
use crate::contract::{Animated, KeyValue, Keyframe, Keyframes, Time};
use crate::timeline::value_at;

const UP: V3 = [0.0, 1.0, 0.0];
const DOWN: V3 = [0.0, -1.0, 0.0];
/// Up in the picture of a camera that only ever looks straight down: the world's front.
const FRONT: V3 = [0.0, 0.0, 1.0];
/// Beyond this height of a direction one unit long, about 8 degrees from upright, the world's up is no guide.
pub const STEEP: f64 = 0.99;
/// The same as its length along the ground.
const EDGE: f64 = 0.141_067_359_796_658_84;
/// On its way out the picture is level by here, 40 degrees from upright, or where the camera comes to rest.
const WIDE: f64 = 0.766;
/// A picture left farther from level than this many degrees is turned to upside down, not to level: one that
/// leaves to the side is always the right way up in the end.
const OVER: f64 = 120.0;
/// Steps of the way in a second, at most.
const STEPS: i64 = 120;
/// Steps of all stretches between keys together before any is looked at more closely, and after that.
const EVEN: usize = 20_000;
const MOST: usize = 60_000;
/// How far the camera turns in a step, as a cosine: a longer one is parted, if there is time between.
const FINE: f64 = 0.9986;
/// A camera that turns so far in a step that can't be parted has been put elsewhere: a new way begins there.
const JUMP: f64 = 0.94;

/// The camera's own keys, and how it holds its picture wherever they take it past upright.
pub struct Path {
    /// The steps with the way they are part of: none while the camera is never near upright.
    steps: Vec<Step>,
}

#[derive(Clone, Copy)]
struct Step {
    at: Time,
    back: V3,
    /// Degrees its picture is turned on the ground there, and how much of that comes on the way to the next step
    /// besides what the camera's own way does. `None`: all of the way is close to upright.
    turn: Option<(f64, f64)>,
}

fn flat(back: V3) -> [f64; 2] {
    [back[0], back[2]]
}

fn square(a: [f64; 2]) -> f64 {
    a[0] * a[0] + a[1] * a[1]
}

/// Degrees from one direction on the ground to another.
fn between(a: [f64; 2], b: [f64; 2]) -> f64 {
    if square(a) < 1e-18 || square(b) < 1e-18 {
        return 0.0;
    }
    degrees(a[1] * b[0] - a[0] * b[1], a[0] * b[0] + a[1] * b[1])
}

/// How far the picture turns on the ground as the camera goes from `a` to `b`: with it at the edge, and not at
/// all where the way leads through the middle.
fn carried(a: V3, b: V3) -> f64 {
    let (a, b) = (flat(a), flat(b));
    let along = [b[0] - a[0], b[1] - a[1]];
    let long = square(along);
    let part = if long > 0.0 { (-(a[0] * along[0] + a[1] * along[1]) / long).clamp(0.0, 1.0) } else { 0.0 };
    let near = [a[0] + along[0] * part, a[1] + along[1] * part];
    let out = (square(near).sqrt() / EDGE).min(1.0);
    between(a, b) * out * out * (3.0 - 2.0 * out)
}

fn steep(back: V3) -> bool {
    back[1].abs() > STEEP
}

/// Without its whole turns.
fn within_a_turn(turn: f64) -> f64 {
    turn - (turn / 360.0).round() * 360.0
}

/// How far a picture turned by `turn` is from level, for a camera that looks back along `back`.
fn off_level(turn: f64, back: V3) -> f64 {
    within_a_turn(turn - degrees(back[0], back[2]))
}

fn alike(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn jumps(a: V3, b: V3) -> bool {
    alike(a, b) < JUMP
}

fn far(a: V3, b: V3) -> f64 {
    let d = sub(a, b);
    alike(d, d).sqrt()
}

/// One value of the camera: its keys, or where it stays.
struct Lane<'a> {
    keys: &'a [Keyframe],
    rest: V3,
}

impl<'a> Lane<'a> {
    fn new(lanes: &'a [Keyframes], name: &str, rest: V3) -> Lane<'a> {
        let lane = lanes.iter().find(|l| l.property == Animated::Scene && l.param.as_ref().is_some_and(|p| p.as_str() == name));
        Lane { keys: lane.map_or(&[], |l| &l.keys), rest }
    }

    /// Only the keys that count from `t` to the next key of any lane.
    fn from(&self, t: Time) -> Lane<'a> {
        let next = self.keys.partition_point(|k| k.at <= t);
        Lane { keys: &self.keys[next.saturating_sub(1)..(next + 1).min(self.keys.len())], rest: self.rest }
    }

    fn stands(&self) -> bool {
        self.keys.windows(2).all(|k| k[0].value == k[1].value || k[1].ease.stands(k[0].value, k[1].value).is_some())
    }

    fn value(&self, t: Time) -> V3 {
        match value_at(self.keys, t) {
            Ok(KeyValue::Space(v)) => v,
            _ => self.rest,
        }
    }
}

impl Path {
    /// `at` is where a camera looks that nobody pointed.
    pub fn new(scene: &Space, lanes: &[Keyframes], at: V3) -> Path {
        let eye = Lane::new(lanes, "camera.eye", scene.camera.eye.unwrap_or_default());
        let at = Lane::new(lanes, "camera.at", scene.camera.at.unwrap_or(at));
        // A camera nobody placed looks from a slant, always.
        if scene.camera.eye.is_none() && eye.keys.is_empty() {
            return Path { steps: Vec::new() };
        }
        let way = walk(&eye, &at);
        if !way.iter().any(|(_, back)| steep(*back)) {
            return Path { steps: Vec::new() };
        }
        let mut steps = Vec::with_capacity(way.len());
        for part in way.chunk_by(|a, b| !jumps(a.1, b.1)) {
            hold(part, &mut steps);
        }
        Path { steps }
    }

    /// The direction that is up in the picture of a camera at `t` that looks back along `back`.
    pub fn up(&self, t: Time, back: V3) -> V3 {
        let old = if steep(back) { FRONT } else { UP };
        let mut i = self.steps.partition_point(|s| s.at <= t).saturating_sub(1);
        let Some(mut step) = self.steps.get(i) else { return old };
        // Put elsewhere since that step: what comes next is what counts.
        if let Some(next) = self.steps.get(i + 1).filter(|_| jumps(step.back, back)) {
            (i, step) = (i + 1, next);
        }
        let Some((turn, more)) = step.turn else { return old };
        let long = self.steps.get(i + 1).map_or(0.0, |n| far(step.back, n.back));
        let part = if more != 0.0 && long > 0.0 { (far(step.back, back) / long).min(1.0) } else { 0.0 };
        let turn = turn + carried(step.back, back) + more * part;
        if !steep(back) {
            // As level as the side it is on: the same bits as for a camera that was never up there.
            let off = off_level(turn, back).abs();
            if off < 1e-6 {
                return UP;
            }
            if off > 180.0 - 1e-6 {
                return DOWN;
            }
        }
        let side = if back[1] > 0.0 { -1.0 } else { 1.0 };
        [side * sine(turn), 0.0, side * cosine(turn)]
    }

    /// When its picture is first upside down past the top, and still is at the end of that stretch or at `end`.
    /// `roll` is what its picture is turned by besides.
    pub fn upside_down(&self, roll: impl Fn(Time) -> f64, end: Time) -> Option<Time> {
        let over = |s: &Step| !steep(s.back) && s.turn.is_some_and(|(turn, _)| off_level(turn, s.back).abs() > OVER);
        let mut rest = &self.steps[..self.steps.partition_point(|s| s.at < end)];
        while let Some(first) = rest.iter().position(over) {
            let past = rest[first..].iter().position(|s| !over(s)).map(|n| first + n);
            // After its last key it stays as it is.
            if cosine(roll(past.map_or(end, |n| rest[n - 1].at))) > 0.0 {
                return Some(rest[first].at);
            }
            rest = &rest[past?..];
        }
        None
    }
}

/// Where the camera looks back to at each step from its first key to its last, close enough to follow it.
fn walk(eye: &Lane, at: &Lane) -> Vec<(Time, V3)> {
    let mut times: Vec<Time> = eye.keys.iter().chain(at.keys).map(|k| k.at).collect();
    times.sort_unstable();
    times.dedup();
    let even = (EVEN / times.len().max(1)).clamp(4, 2048) as i64;
    let mut out: Vec<(Time, V3)> = Vec::new();
    for (i, from) in times.iter().enumerate() {
        let (eye, at) = (eye.from(*from), at.from(*from));
        let back = |t: Time| unit(sub(eye.value(t), at.value(t)));
        out.push((*from, back(*from)));
        let Some(to) = times.get(i + 1).filter(|_| !(eye.stands() && at.stands())) else { continue };
        // Whole numbers of 1/120 s after the key, so that the times stay short fractions.
        let all = ((to.as_f64() - from.as_f64()) * STEPS as f64).ceil() as i64;
        let count = all.min(even);
        let step = |n: i64| Some((n, Time::new(n, STEPS).and_then(|t| from.plus(t).ok()).filter(|t| t < to)?)).map(|(n, t)| (n, t, back(t)));
        let mut last = (0, *from, back(*from));
        for k in 1..=count {
            // The key at the end has its own step, and this is only how the way comes there.
            let Some(next) = step((all as i128 * k as i128 / count as i128) as i64).or((k == count).then_some((all, *to, back(*to)))) else { continue };
            let mut open = vec![next];
            while let Some(next) = open.last().copied() {
                let middle = last.0 + (next.0 - last.0) / 2;
                if alike(last.2, next.2) < FINE && middle > last.0 && out.len() + open.len() < MOST {
                    if let Some(m) = step(middle) {
                        open.push(m);
                        continue;
                    }
                }
                open.pop();
                if next.1 < *to {
                    out.push((next.1, next.2));
                }
                last = next;
            }
        }
    }
    out
}

/// How the picture is held at each step of one way.
fn hold(way: &[(Time, V3)], out: &mut Vec<Step>) {
    let backs: Vec<V3> = way.iter().map(|(_, back)| *back).collect();
    let Some(level) = backs.iter().position(|b| !steep(*b)) else {
        return out.extend(way.iter().map(|(at, back)| Step { at: *at, back: *back, turn: None }));
    };
    // As the way alone carries it, level where it first can be.
    let mut turns = vec![0.0; backs.len()];
    for k in 1..backs.len() {
        turns[k] = turns[k - 1] + carried(backs[k - 1], backs[k]);
    }
    let begins = degrees(backs[level][0], backs[level][2]) - turns[level];
    turns.iter_mut().for_each(|t| *t += begins);
    // What is left over each time it leaves the region comes off between where it was nearest the middle, and last
    // there, and where it is well outside, stops or goes back in.
    let mut off = 0.0;
    let mut extra = vec![0.0; backs.len()];
    let mut i = level;
    while let Some(inside) = (i..backs.len()).find(|k| steep(backs[*k])) {
        let Some(leaves) = (inside..backs.len()).find(|k| !steep(backs[*k])) else {
            extra[inside..].fill(off);
            break;
        };
        let nearest = (inside..leaves).fold(inside, |n, k| if square(flat(backs[k])) <= square(flat(backs[n])) + 1e-12 { k } else { n });
        let mut done = leaves;
        while backs[done][1].abs() > WIDE && done + 1 < backs.len() && !steep(backs[done + 1]) && far(backs[done], backs[done + 1]) > 1e-9 {
            done += 1;
        }
        let left = off_level(turns[leaves] + off, backs[leaves]);
        let by = if left.abs() > OVER { left.signum() * 180.0 - left } else { -left };
        let mut gone = vec![0.0; done - nearest + 1];
        for k in nearest + 1..=done {
            gone[k - nearest] = gone[k - nearest - 1] + far(backs[k - 1], backs[k]);
        }
        let all = gone[done - nearest];
        extra[i..nearest].fill(off);
        for k in nearest..=done {
            let part = if all > 0.0 { gone[k - nearest] / all } else { 1.0 };
            extra[k] = off + by * part * part * (3.0 - 2.0 * part);
        }
        off += by;
        extra[done..].fill(off);
        i = done + 1;
    }
    let turned = |k: usize| turns[k] + extra[k];
    out.extend(way.iter().enumerate().map(|(k, (at, back))| Step { at: *at, back: *back, turn: Some((turned(k), extra.get(k + 1).map_or(0.0, |e| e - extra[k]))) }));
}
