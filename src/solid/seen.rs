//! How large the parts of a scene are seen at most, wherever keys take them and the camera. What is made
//! for a scene is as fine as that asks for. It is decided once for all of the layer's time, so nothing
//! changes its shape on the way.

use crate::contract::{Animated, Keyframes, KeyValue, Time};
use crate::timeline::value_at;

use super::math::{dot, sine, cosine, sub, V3};
use super::Space;

/// A curve is made of straight pieces that stay this near to it, in pixels.
const OFF: f64 = 0.15;
/// What easings that run past their keys may add.
const SPARE: f64 = 1.1;
/// Between two keys so many times are looked at, and so many in all.
const BETWEEN: i64 = 8;
const TIMES: usize = 4096;

/// How fine a shape is made: how far, in lengths of its own, its surface may lie from the true one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fine(pub f64);

impl Fine {
    /// As fine as a shape is ever made.
    pub const FULL: Fine = Fine(0.0);

    /// Straight pieces for a bend of so many degrees round `radius`: at most `most`, which is what it was
    /// always made of.
    pub fn bend(self, radius: f64, degrees: f64, least: usize, most: usize) -> usize {
        if self.0 <= 0.0 {
            return most;
        }
        if self.0 >= radius {
            return least;
        }
        let each = 2.0 * (2.0 * self.0 / radius).sqrt();
        ((degrees * std::f64::consts::PI / 180.0 / each).ceil() as usize).clamp(least, most)
    }

    /// The coarsest that still gives a bend of so many degrees round `radius` its `most` pieces.
    pub fn whole(radius: f64, degrees: f64, most: usize) -> f64 {
        let each = degrees * std::f64::consts::PI / 180.0 / most as f64;
        radius * each * each / 8.0
    }

    /// The same for a curve that bends by `by` at most: the length of its second derivative.
    pub fn curve(self, by: f64, most: usize) -> usize {
        if self.0 <= 0.0 {
            return most;
        }
        ((by / (8.0 * self.0)).sqrt().ceil() as usize).clamp(1, most)
    }

    /// For something made at this size and then so many times as large.
    pub fn within(self, larger: f64) -> Fine {
        Fine(self.0 / larger.max(1e-12))
    }
    pub fn coarser(self, by: f64) -> Fine {
        Fine(self.0 * by)
    }
}

/// The picture a scene is made for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Canvas {
    /// Pixels from top to bottom, times the most that the layer is enlarged.
    pub high: f64,
    /// So many times as wide.
    pub wide: f64,
}

impl Canvas {
    /// For a scene of which it isn't known how large it will be seen.
    pub const LARGE: Canvas = Canvas { high: 2160.0, wide: 16.0 / 9.0 };
}

/// Where the camera is at each time that is looked at: its place, and pixels for a length of 1 at 1 away.
pub struct Seen<'a> {
    lanes: &'a [Keyframes],
    times: Vec<Time>,
    camera: Vec<(V3, f64)>,
}

fn of(lanes: &[Keyframes], param: &str, t: Time) -> Option<KeyValue> {
    let lane = lanes.iter().find(|l| l.param.as_ref().is_some_and(|p| p.as_str() == param))?;
    value_at(&lane.keys, t).ok()
}

impl<'a> Seen<'a> {
    /// `stands`: where a camera that nobody placed stands, for its angle.
    pub fn new(scene: &Space, lanes: &'a [Keyframes], canvas: Canvas, stands: impl Fn(V3, f64) -> V3, middle: V3) -> Seen<'a> {
        let mut keys: Vec<Time> = lanes.iter().filter(|l| l.property == Animated::Scene).flat_map(|l| &l.keys).map(|k| k.at).collect();
        keys.sort_unstable();
        keys.dedup();
        let between = (TIMES / keys.len().max(1)).clamp(1, BETWEEN as usize) as i64;
        let mut times = Vec::new();
        for w in keys.windows(2) {
            times.push(w[0]);
            let long = w[1].minus(w[0]);
            times.extend((1..between).filter_map(|k| w[0].plus(long.clone().ok()?.times(Time::new(k, between)?).ok()?).ok()));
        }
        times.push(keys.last().copied().unwrap_or(Time::ZERO));
        let three = |v: Option<KeyValue>| if let Some(KeyValue::Space(v)) = v { Some(v) } else { None };
        let camera = times.iter().map(|t| {
            let c = &scene.camera;
            let fov = match of(lanes, "camera.fov", *t) { Some(KeyValue::Number(v)) => v, _ => c.fov }.clamp(1.0, 120.0);
            let at = three(of(lanes, "camera.at", *t)).or(c.at).unwrap_or(middle);
            let eye = three(of(lanes, "camera.eye", *t)).or(c.eye).unwrap_or_else(|| stands(at, fov));
            let slope = sine(fov / 2.0) / cosine(fov / 2.0);
            // Towards the corners of the picture things are drawn longer than in its middle.
            let corner = 1.0 + slope * slope * (1.0 + canvas.wide * canvas.wide);
            (eye, canvas.high * SPARE * corner / (2.0 * slope))
        });
        Seen { lanes, camera: camera.collect(), times }
    }

    /// Pixels that a length of 1 of the part `name` has at most, where it is nearest. `reach`: how far from
    /// where it turns any of it is, and `larger` how much larger its largest copy is than itself.
    pub fn most(&self, scene: &Space, name: &str, reach: f64, larger: f64) -> f64 {
        let p = &scene.parts[name];
        let (at, scale) = (format!("{name}.at"), format!("{name}.scale"));
        let keyed = |param: &str| self.lanes.iter().any(|l| l.param.as_ref().is_some_and(|p| p.as_str() == param));
        let (moves, grows) = (keyed(&at), keyed(&scale));
        // From the part to the camera, how large it is, and the lens.
        let looks: Vec<(V3, f64, f64)> = self.times.iter().zip(&self.camera).map(|(t, (eye, lens))| {
            let at = match moves.then(|| of(self.lanes, &at, *t)).flatten() { Some(KeyValue::Space(v)) => v, _ => p.at };
            let size = match grows.then(|| of(self.lanes, &scale, *t)).flatten() { Some(KeyValue::Number(v)) => v, _ => p.scale }.max(0.0);
            (sub(*eye, at), size, *lens)
        }).collect();
        // Between two of them it is as near as the way from the one to the other comes: a camera may fly past.
        let ways = looks.windows(2).map(|w| (w[0], w[1])).chain(looks.last().map(|l| (*l, *l)));
        ways.map(|((a, small, near), (b, large, wide))| {
            let way = sub(b, a);
            let along = (-dot(a, way) / dot(way, way).max(1e-30)).clamp(0.0, 1.0);
            let nearest: V3 = std::array::from_fn(|i| a[i] + way[i] * along);
            let size = small.max(large);
            near.max(wide) * size * larger / (dot(nearest, nearest).sqrt() - reach * size).max(1e-6)
        }).fold(0.0, f64::max)
    }
}

/// For a shape of which a length of 1 has so many pixels.
pub fn fine(pixels: f64) -> Fine {
    Fine(OFF / pixels.max(1e-9))
}
