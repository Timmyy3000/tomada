//! Linear and radial gradients: what an SVG says of one, and the same as it
//! lies on the canvas. Between two stops each of red, green, blue and opacity
//! goes evenly on the encoded values, as browsers have it.

use std::sync::Arc;

use super::{compose, point, Affine};
use crate::contract::Rect;

/// Most stops of one gradient.
pub const MAX_STOPS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spread {
    Pad,
    Reflect,
    Repeat,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// From one point to another.
    Linear([(f64, f64); 2]),
    /// From a circle, mostly a point, to the circle round it: centres and radii.
    Radial([((f64, f64), f64); 2]),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    /// Its id in the file.
    pub id: String,
    pub kind: Kind,
    /// Its numbers are parts of the box round the path, not user units.
    pub of_box: bool,
    pub transform: Affine,
    pub spread: Spread,
    /// Each from 0 to 1, none before the one before it: red, green, blue and opacity.
    pub stops: Arc<Vec<(f64, [f32; 4])>>,
}

/// A gradient where it lies: `back` goes from the canvas to its own numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct Brush {
    pub gradient: Arc<Gradient>,
    pub back: Affine,
}

impl Gradient {
    /// For a path that `m` puts on the canvas, with `bounds` in its own units.
    /// `None`: it paints nothing, as on a path without a width.
    pub fn on(self: &Arc<Gradient>, bounds: Rect, m: Affine) -> Option<Brush> {
        let (w, h) = (bounds.x1 - bounds.x0, bounds.y1 - bounds.y0);
        let own = if !self.of_box {
            m
        } else if w > 0.0 && h > 0.0 {
            compose(m, [w, 0.0, 0.0, h, bounds.x0, bounds.y0])
        } else {
            return None;
        };
        Some(Brush { gradient: self.clone(), back: inverse(compose(own, self.transform))? })
    }

    /// The colour at `t`, whatever is before 0 and past 1.
    fn at(&self, t: f64) -> [f32; 4] {
        let t = match self.spread {
            Spread::Pad => t.clamp(0.0, 1.0),
            Spread::Repeat => t - t.floor(),
            Spread::Reflect => 1.0 - (t - 2.0 * (t * 0.5).floor() - 1.0).abs(),
        };
        let next = self.stops.partition_point(|s| s.0 <= t);
        let Some(b) = self.stops.get(next) else { return self.stops[next - 1].1 };
        let Some(a) = next.checked_sub(1).map(|i| self.stops[i]) else { return b.1 };
        let part = ((t - a.0) / (b.0 - a.0)) as f32;
        std::array::from_fn(|i| a.1[i] + (b.1[i] - a.1[i]) * part)
    }
}

impl Brush {
    /// The same moved along with its path.
    pub fn moved(&self, by: Affine) -> Brush {
        Brush { gradient: self.gradient.clone(), back: inverse(by).map_or(self.back, |by| compose(self.back, by)) }
    }

    /// How opaque it is at a point of the canvas.
    pub fn opacity(&self, x: f64, y: f64) -> f64 {
        let (x, y) = point(self.back, x, y);
        self.along(x, y).map_or(0.0, |t| self.gradient.at(t)[3] as f64)
    }

    /// How far along it a point in its own numbers is. `None`: no circle reaches it.
    fn along(&self, x: f64, y: f64) -> Option<f64> {
        match self.gradient.kind {
            Kind::Linear([a, b]) => {
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                Some(((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy))
            }
            Kind::Radial([(c0, r0), (c1, r1)]) => {
                // The largest t whose circle, on the way from the first to the second, goes through it.
                let (px, py, dx, dy, dr) = (x - c0.0, y - c0.1, c1.0 - c0.0, c1.1 - c0.1, r1 - r0);
                let (a, b, c) = (dx * dx + dy * dy - dr * dr, px * dx + py * dy + r0 * dr, px * px + py * py - r0 * r0);
                let fits = |t: f64| (r0 + t * dr >= 0.0).then_some(t);
                if a.abs() < 1.0e-9 * dr * dr {
                    return (b != 0.0).then(|| c / (2.0 * b)).and_then(fits);
                }
                let root = b * b - a * c;
                if root < 0.0 {
                    return None;
                }
                let (one, two) = ((b + root.sqrt()) / a, (b - root.sqrt()) / a);
                fits(one.max(two)).or_else(|| fits(one.min(two)))
            }
        }
    }

    /// What the shader takes, four numbers at a time, counted from a corner of
    /// the canvas: small numbers there, however far out the picture is.
    pub fn texels(&self, corner: (f64, f64)) -> Vec<[f32; 4]> {
        let g = &self.gradient;
        let [a, b, c, d, ..] = self.back;
        let (e, f) = point(self.back, corner.0, corner.1);
        // As parts of its own length, so that 32 bits do for any units.
        let (from, r0, to, r1, size) = match g.kind {
            Kind::Linear([p, q]) => (p, 0.0, q, 0.0, (q.0 - p.0).hypot(q.1 - p.1)),
            Kind::Radial([(p, r0), (q, r1)]) => (p, r0, q, r1, r1),
        };
        let row = |x: f64, y: f64, at: f64, from: f64, last: f64| [(x / size) as f32, (y / size) as f32, ((at - from) / size) as f32, last as f32];
        let mut out = vec![
            row(a, c, e, from.0, matches!(g.kind, Kind::Radial(_)) as u8 as f64),
            row(b, d, f, from.1, g.spread as u8 as f64),
            [((to.0 - from.0) / size) as f32, ((to.1 - from.1) / size) as f32, (r0 / size) as f32, (r1 / size) as f32],
            [g.stops.len() as f32, 0.0, 0.0, 0.0],
        ];
        for (at, color) in g.stops.iter() {
            out.push([*at as f32, 0.0, 0.0, 0.0]);
            out.push(*color);
        }
        out
    }

    /// Everything that decides what it paints, for a cache key.
    pub fn bits(&self) -> Vec<u8> {
        self.texels((0.0, 0.0)).iter().flatten().flat_map(|v| v.to_le_bytes()).chain(self.back.iter().flat_map(|v| v.to_le_bytes())).collect()
    }
}

fn inverse(m: Affine) -> Option<Affine> {
    let det = m[0] * m[3] - m[1] * m[2];
    let size = (m[0].abs() + m[1].abs()) * (m[2].abs() + m[3].abs());
    // Of any units: a box of a millionth is one too.
    if !det.is_finite() || det.abs() <= 1.0e-12 * size {
        return None;
    }
    let [a, b, c, d, e, f] = m;
    Some([d / det, -b / det, -c / det, a / det, (c * f - d * e) / det, (b * e - a * f) / det]).filter(|m: &Affine| m.iter().all(|v| v.is_finite()))
}
