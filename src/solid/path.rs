//! Which way up the camera holds its picture, all along its way.
//!
//! Nearly everywhere that is plain: the world's up is the picture's. Straight above or below what it
//! looks at there is no such direction, and close by it swings round with the smallest step to the side.
//! So there the picture is carried along the way the keys make: it turns with the camera at the edge of
//! that region and less the nearer the camera comes to its middle, and is level again where the camera
//! leaves it. What comes out on the far side is upside down, as with a camera that goes over the top.
//!
//! It is worked out from the keys and the time alone, never from the frame before.

use super::math::{cosine, degrees, sine, sub, unit, V3};
use super::Space;
use crate::contract::{Animated, KeyValue, Keyframes, Time};
use crate::timeline::value_at;

const UP: V3 = [0.0, 1.0, 0.0];
/// Up in the picture of a camera that only ever looks straight down: the world's front.
const FRONT: V3 = [0.0, 0.0, 1.0];
/// Beyond this height of a direction one unit long, about 8 degrees from upright, the world's up is no guide.
pub const STEEP: f64 = 0.99;
/// The same as its length along the ground.
const EDGE: f64 = 0.141_067_359_796_658_84;
/// Steps of the way in a second, and most of them in all.
const STEPS: i64 = 120;
const MOST: i64 = 20_000;
/// A camera that turns so far in one step, as a cosine, has been put elsewhere: a new way begins there.
const JUMP: f64 = 0.94;

/// The camera's own keys, and how it holds its picture wherever they take it past upright.
pub struct Path {
    eye: V3,
    at: V3,
    eyes: Option<Keyframes>,
    ats: Option<Keyframes>,
    /// The first step's time, and the time from one to the next.
    from: Time,
    step: Time,
    /// The steps with the way they are part of: none while the camera is never near upright.
    steps: Vec<Step>,
}

#[derive(Clone, Copy)]
struct Step {
    back: V3,
    hold: Hold,
}

#[derive(Clone, Copy, PartialEq)]
enum Hold {
    /// The world's up, or down for a camera that went over the top.
    Level { over: bool },
    /// Degrees its picture is turned on the ground there, and how much of `ease` is still to come off, from
    /// step `first` to step `last`.
    Carried { turn: f64, ease: f64, first: usize, last: usize },
    /// All of the way is close to upright.
    Fixed,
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

/// To the nearest half turn, as what is left over.
fn left_over(turn: f64) -> f64 {
    turn - (turn / 180.0).round() * 180.0
}

fn jumps(a: V3, b: V3) -> bool {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2] < JUMP
}

impl Path {
    /// `at` is where a camera looks that nobody pointed.
    pub fn new(scene: &Space, lanes: &[Keyframes], at: V3) -> Path {
        let lane = |name: &str| lanes.iter().find(|l| l.property == Animated::Scene && l.param.as_ref().is_some_and(|p| p.as_str() == name) && !l.keys.is_empty()).cloned();
        let (eyes, ats) = (lane("camera.eye"), lane("camera.at"));
        // A camera nobody placed looks from a slant, always.
        let placed = scene.camera.eye.is_some() || eyes.is_some();
        let mut path = Path { eye: scene.camera.eye.unwrap_or_default(), at: scene.camera.at.unwrap_or(at), eyes, ats, from: Time::ZERO, step: Time::ZERO, steps: Vec::new() };
        if placed {
            path.walk();
        }
        path
    }

    /// From what it looks at to the camera, one long.
    fn back(&self, t: Time) -> V3 {
        let place = |lane: &Option<Keyframes>, rest: V3| match lane.as_ref().map(|l| value_at(&l.keys, t)) {
            Some(Ok(KeyValue::Space(v))) => v,
            _ => rest,
        };
        unit(sub(place(&self.eyes, self.eye), place(&self.ats, self.at)))
    }

    fn walk(&mut self) {
        let times = || self.eyes.iter().chain(&self.ats).flat_map(|l| &l.keys).map(|k| k.at);
        let (Some(from), Some(to)) = (times().min(), times().max()) else { return };
        let long = to.as_f64() - from.as_f64();
        let count = ((long * STEPS as f64).ceil() as i64).clamp(1, MOST);
        // Steps of a whole number of 1/120 s, so that the times stay short fractions.
        let each = (long * STEPS as f64 / count as f64).ceil().max(1.0) as i64;
        let Some(step) = Time::new(each, STEPS) else { return };
        let time = |i: i64| Time::int(i).times(step).and_then(|t| from.plus(t)).unwrap_or(to).min(to);
        let backs: Vec<V3> = (0..=count).map(|i| self.back(time(i))).collect();
        if !backs.iter().any(|b| steep(*b)) {
            return;
        }
        let mut steps = Vec::with_capacity(backs.len());
        for way in backs.chunk_by(|a, b| !jumps(*a, *b)) {
            hold(way, &mut steps);
        }
        (self.from, self.step, self.steps) = (from, step, steps);
    }

    /// The direction that is up in the picture of a camera at `t` that looks back along `back`.
    pub fn up(&self, t: Time, back: V3) -> V3 {
        let Some(last) = self.steps.len().checked_sub(1) else {
            return if steep(back) { FRONT } else { UP };
        };
        let into = t.minus(self.from).and_then(|t| t.over(self.step)).map_or_else(|_| (t.as_f64() - self.from.as_f64()) / self.step.as_f64(), Time::as_f64).clamp(0.0, last as f64);
        let mut i = into.floor() as usize;
        let mut part = into - i as f64;
        // Put elsewhere since that step: what comes next is what counts.
        if i < last && jumps(self.steps[i].back, back) {
            (i, part) = (i + 1, 0.0);
        }
        let step = self.steps[i];
        let next = self.steps.get(i + 1).filter(|n| !jumps(step.back, n.back)).map(|n| n.hold);
        // The picture's turn at the step, and the way through the region that this moment is on.
        let (turn, ease, first, end) = match (step.hold, next) {
            (Hold::Fixed, _) => return if steep(back) { FRONT } else { UP },
            (Hold::Carried { turn, ease, first, last }, _) => (turn, ease, first, last),
            (Hold::Level { over }, Some(Hold::Carried { ease, first, last, .. })) => (degrees(step.back[0], step.back[2]) + if over { 180.0 } else { 0.0 }, ease, first, last),
            (Hold::Level { over }, _) => (degrees(step.back[0], step.back[2]) + if over { 180.0 } else { 0.0 }, 0.0, i, i),
        };
        let turn = turn + carried(step.back, back) - ease * eased(i as f64 + part, first, end);
        if !steep(back) {
            // As level as the side it is on: the same bits as for a camera that was never up there.
            let over = degrees(sine(turn - degrees(back[0], back[2])), cosine(turn - degrees(back[0], back[2]))).abs() > 90.0;
            return if over { [0.0, -1.0, 0.0] } else { UP };
        }
        let side = if back[1] > 0.0 { -1.0 } else { 1.0 };
        [side * sine(turn), 0.0, side * cosine(turn)]
    }
}

/// How much of a way through the region is behind step `at`, beginning and ending gently.
fn eased(at: f64, first: usize, last: usize) -> f64 {
    let part = ((at - first as f64) / (last - first).max(1) as f64).clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

/// How the picture is held at each step of one way.
fn hold(way: &[V3], out: &mut Vec<Step>) {
    let begun = out.len();
    let mut over = false;
    let mut i = 0;
    while i < way.len() {
        if !steep(way[i]) {
            out.push(Step { back: way[i], hold: Hold::Level { over } });
            i += 1;
            continue;
        }
        let end = (i..way.len()).find(|k| !steep(way[*k])).unwrap_or(way.len());
        let entered = i > 0;
        let left = end < way.len();
        if !entered && !left {
            out.extend(way.iter().map(|back| Step { back: *back, hold: Hold::Fixed }));
            return;
        }
        // From the last level step, or from no turn at all when the way begins up here.
        let mut turn = if entered { degrees(way[i - 1][0], way[i - 1][2]) + if over { 180.0 } else { 0.0 } } else { 0.0 };
        let mut turns = Vec::with_capacity(end - i);
        for k in i..end {
            if k > 0 {
                turn += carried(way[k - 1], way[k]);
            }
            turns.push(turn);
        }
        let mut ease = 0.0;
        if left {
            let leaves = degrees(way[end][0], way[end][2]);
            turn += carried(way[end - 1], way[end]);
            if entered {
                ease = left_over(turn - leaves);
                over = ((turn - ease - leaves) / 180.0).round() as i64 % 2 != 0;
            } else {
                turns.iter_mut().for_each(|t| *t += leaves - turn);
            }
        }
        let (first, last) = (begun + i.saturating_sub(1), begun + end.min(way.len() - 1));
        out.extend(turns.iter().zip(&way[i..end]).map(|(turn, back)| Step { back: *back, hold: Hold::Carried { turn: *turn, ease, first, last } }));
        i = end;
    }
}
