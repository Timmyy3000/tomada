//! A text or vector layer as a whole at one frame: its keyframes read at the
//! frame's exact time, and the map that carries its resting outlines there.
//!
//! The order is fixed. The layer's own motion comes first, at the place and
//! size the layer rests at: per-letter channels, tracking and camera, or
//! `trim`. Then the whole is scaled about its anchor, turned about it, and
//! moved. The motion's blur is last, in canvas pixels.
//!
//! Like the motion evaluator, this uses `+ - * /` and its own sine alone.

use crate::contract::{Animated, Code, Error, KeyValue, Keyframes, Layer, PoseInspection, Rect, Result, Time, MAX_SCALE};
use crate::motion::rig::Span;
use crate::motion::sin_turns;
use crate::staging::Anchor;
use crate::svg::{self, Affine, IDENTITY};
use crate::timeline::value_at;

/// What decides how a layer lies as a whole at any frame.
pub struct Poser {
    lanes: Vec<Keyframes>,
    /// Timeline seconds at which the layer appears.
    start: Time,
    rate: Time,
    rest: Pose,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub x: f64,
    pub y: f64,
    pub scale: (f64, f64),
    /// Degrees clockwise.
    pub rotation: f64,
    pub opacity: f64,
    /// From where the layer rests.
    by: (f64, f64),
    pivot: (f64, f64),
}

/// When `layer` is on screen, on the frame grid. `None`: every frame.
pub fn span(layer: &Layer, rate: Time) -> Result<Option<Span>> {
    layer.time().map(|(start, duration)| Span::over(start, duration, rate)).transpose()
}

impl Poser {
    /// `line_box` is the layer's box at rest.
    pub fn new(layer: &Layer, line_box: Rect, rate: Time) -> Poser {
        let (staging, x, y, opacity) = match layer {
            Layer::Title(t) => (None, t.x, t.y, t.opacity),
            Layer::Text(t) => (Some(&t.staging), t.x, t.y, t.opacity),
            Layer::Vector(v) => (Some(&v.staging), v.x, v.y, v.opacity),
        };
        let a = staging.and_then(|s| s.anchor).unwrap_or(Anchor::MIDDLE);
        let pivot = (line_box.x0 + (line_box.x1 - line_box.x0) * a.x, line_box.y0 + (line_box.y1 - line_box.y0) * a.y);
        Poser {
            // Those of its effects are not about how it lies.
            lanes: staging
                .map(|s| s.keyframes.iter().filter(|l| l.property != Animated::Effect).cloned().collect())
                .unwrap_or_default(),
            start: layer.time().map_or(Time::ZERO, |(start, _)| start),
            rate,
            rest: Pose {
                x,
                y,
                scale: (1.0, 1.0),
                rotation: 0.0,
                opacity,
                by: (0.0, 0.0),
                pivot,
            },
        }
    }

    /// Whether the layer has keys that move, turn or fade it. Without any it lies as it rests at every frame.
    pub fn keyed(&self) -> bool {
        !self.lanes.is_empty()
    }

    /// Seconds from the moment the layer appears to output frame `frame`.
    pub fn seconds(&self, frame: i64) -> Result<Time> {
        Time::int(frame).over(self.rate)?.minus(self.start)
    }

    pub fn at(&self, frame: i64) -> Result<Pose> {
        let at = self.seconds(frame)?;
        let mut p = self.rest;
        for lane in &self.lanes {
            // An easing that runs past its key stays inside what the property can be.
            let scale = |v: f64| v.clamp(0.0, MAX_SCALE);
            match (lane.property, value_at(&lane.keys, at)?) {
                (Animated::Position, KeyValue::Point { x, y }) => (p.x, p.y) = (x, y),
                (Animated::Scale, KeyValue::Number(v)) => p.scale = (scale(v), scale(v)),
                (Animated::Scale, KeyValue::Point { x, y }) => p.scale = (scale(x), scale(y)),
                (Animated::Rotation, KeyValue::Number(v)) => p.rotation = v,
                (Animated::Opacity, KeyValue::Number(v)) => p.opacity = v.clamp(0.0, 1.0),
                _ => return Err(Error::new(Code::Corrupt, format!("a layer has a {:?} key of the wrong form", lane.property))),
            }
        }
        p.by = (p.x - self.rest.x, p.y - self.rest.y);
        Ok(p)
    }
}

impl Pose {
    /// Something resting at `rest` with its middle at `pivot`, moved to `to`.
    pub fn moved(rest: (f64, f64), pivot: (f64, f64), to: (f64, f64), scale: (f64, f64), rotation: f64) -> Pose {
        Pose { x: to.0, y: to.1, scale, rotation, opacity: 1.0, by: (to.0 - rest.0, to.1 - rest.1), pivot }
    }

    /// Where a point of the resting layer goes.
    pub fn map(&self) -> Affine {
        self.map_scaled(self.scale)
    }

    /// The same map for outlines already drawn [`Pose::size`] times larger
    /// about the canvas corner: what is left to do is never an enlargement.
    pub fn map_sized(&self) -> Affine {
        let s = self.size();
        let [a, b, c, d, ..] = self.map_scaled((self.scale.0 / s, self.scale.1 / s));
        let [.., e, f] = self.map();
        [a, b, c, d, e, f]
    }

    /// The larger of the two scales.
    pub fn size(&self) -> f64 {
        self.scale.0.max(self.scale.1)
    }

    fn map_scaled(&self, (sx, sy): (f64, f64)) -> Affine {
        let turns = self.rotation / 360.0;
        let (sin, cos) = (sin_turns(turns), sin_turns(turns + 0.25));
        if (sx, sy, sin, cos) == (1.0, 1.0, 0.0, 1.0) {
            // A layer that is only moved is moved exactly.
            return [1.0, 0.0, 0.0, 1.0, self.by.0, self.by.1];
        }
        let (a, b, c, d) = (cos * sx, sin * sx, -sin * sy, cos * sy);
        let (px, py) = self.pivot;
        [a, b, c, d, px + self.by.0 - (a * px + c * py), py + self.by.1 - (b * px + d * py)]
    }

    pub fn at_rest(&self) -> bool {
        self.map() == IDENTITY
    }

    /// Scaled to nothing in some direction.
    pub fn flat(&self) -> bool {
        self.scale.0 <= 0.0 || self.scale.1 <= 0.0
    }

    /// Every number that decides how the layer lies, for a cache key.
    pub fn bits(&self) -> Vec<u8> {
        [self.x, self.y, self.scale.0, self.scale.1, self.rotation, self.opacity]
            .map(f64::to_le_bytes)
            .concat()
    }

    pub fn inspect(&self, frame: i64, seconds: Time, span: Option<Span>) -> PoseInspection {
        PoseInspection {
            frame,
            seconds,
            first_frame: span.map_or(0, |s| s.first),
            end_frame: span.and_then(|s| s.end),
            visible: span.is_none_or(|s| s.covers(frame)),
            position: [self.x, self.y],
            scale: [self.scale.0, self.scale.1],
            rotation: self.rotation,
            opacity: self.opacity,
            anchor: [self.pivot.0 + self.by.0, self.pivot.1 + self.by.1],
        }
    }
}

/// The box round a box carried through `m`.
pub fn map_rect(m: Affine, r: Rect) -> Rect {
    let corners = [(r.x0, r.y0), (r.x1, r.y0), (r.x1, r.y1), (r.x0, r.y1)].map(|(x, y)| svg::point(m, x, y));
    let mut out = Rect {
        x0: f64::INFINITY,
        y0: f64::INFINITY,
        x1: f64::NEG_INFINITY,
        y1: f64::NEG_INFINITY,
    };
    for (x, y) in corners {
        out = Rect {
            x0: out.x0.min(x),
            y0: out.y0.min(y),
            x1: out.x1.max(x),
            y1: out.y1.max(y),
        };
    }
    out
}
