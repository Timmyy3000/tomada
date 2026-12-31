//! How large the parts of a scene are seen at most, wherever keys take them and the camera. What is made
//! for a scene is as fine as that asks for. It is decided once for all of the layer's time, so nothing
//! changes its shape on the way.

use crate::contract::{Animated, Keyframes, KeyValue, Time};
use crate::timeline::value_at;

use super::math::{dot, sine, cosine, sub, V3};
use super::{Camera, Space};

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

/// Where the camera is all along its keys, and what there is to know how large a part is seen from there.
pub struct Seen<'a> {
    lanes: Vec<&'a Keyframes>,
    camera: [Option<&'a Keyframes>; 3],
    scene: Camera,
    canvas: Canvas,
    middle: V3,
    /// See [`super::stands`].
    radius: f64,
    /// Its place, and pixels for a length of 1 at 1 away, at each time its own keys make worth a look.
    path: Vec<(V3, f64)>,
}

/// The value a lane has then. `None`: there is no lane, or none with keys.
fn of(lane: Option<&Keyframes>, t: Time) -> Option<KeyValue> {
    value_at(&lane?.keys, t).ok()
}

fn three(v: Option<KeyValue>) -> Option<V3> {
    if let Some(KeyValue::Space(v)) = v { Some(v) } else { None }
}

/// The times worth a look for these lanes: their keys, and some between each two while there are few.
fn times(lanes: &[Option<&Keyframes>]) -> Vec<Time> {
    let mut keys: Vec<Time> = lanes.iter().flatten().flat_map(|l| &l.keys).map(|k| k.at).collect();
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
    times
}

impl<'a> Seen<'a> {
    pub fn new(scene: &Space, lanes: &'a [Keyframes], canvas: Canvas, middle: V3, radius: f64) -> Seen<'a> {
        let lanes: Vec<&Keyframes> = lanes.iter().filter(|l| l.property == Animated::Scene && !l.keys.is_empty()).collect();
        let named = |param: &str| lanes.iter().find(|l| l.param.as_ref().is_some_and(|p| p.as_str() == param)).copied();
        let camera = ["camera.eye", "camera.at", "camera.fov"].map(named);
        let mut seen = Seen { lanes, camera, scene: scene.camera.clone(), canvas, middle, radius, path: Vec::new() };
        seen.path = times(&camera).into_iter().map(|t| seen.camera(t)).collect();
        seen
    }

    fn camera(&self, t: Time) -> (V3, f64) {
        let [eye, at, fov] = self.camera.map(|lane| of(lane, t));
        let fov = match fov { Some(KeyValue::Number(v)) => v, _ => self.scene.fov }.clamp(1.0, 120.0);
        let at = three(at).or(self.scene.at).unwrap_or(self.middle);
        let eye = three(eye).or(self.scene.eye).unwrap_or_else(|| super::stands(at, self.radius, fov));
        let slope = sine(fov / 2.0) / cosine(fov / 2.0);
        // Towards the corners of the picture things are drawn longer than in its middle.
        let corner = 1.0 + slope * slope * (1.0 + self.canvas.wide * self.canvas.wide);
        (eye, self.canvas.high * SPARE * corner / (2.0 * slope))
    }

    /// Pixels that a length of 1 of the part `name` has at most, where it is nearest. `reach`: how far from
    /// where it turns any of it is, and `larger` how much larger its largest copy is than itself.
    pub fn most(&self, scene: &Space, name: &str, reach: f64, larger: f64) -> f64 {
        let p = &scene.parts[name];
        let lane = |what: &str| self.lanes.iter().find(|l| l.param.as_ref().and_then(|q| q.as_str().split_once('.')) == Some((name, what))).copied();
        let (places, sizes) = (lane("at"), lane("scale"));
        // From the part to the camera, how large it is, and the lens. A layer may have a hundred thousand keys: only
        // its own and the camera's are gone through for a part.
        let looks: Vec<(V3, f64, f64)> = if places.is_none() && sizes.is_none() {
            self.path.iter().map(|(eye, lens)| (sub(*eye, p.at), p.scale.max(0.0), *lens)).collect()
        } else {
            let [eye, at, fov] = self.camera;
            times(&[eye, at, fov, places, sizes]).into_iter().map(|t| {
                let (eye, lens) = self.camera(t);
                let size = if let Some(KeyValue::Number(v)) = of(sizes, t) { v } else { p.scale };
                (sub(eye, three(of(places, t)).unwrap_or(p.at)), size.max(0.0), lens)
            }).collect()
        };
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
