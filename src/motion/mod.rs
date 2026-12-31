//! Motion over measured anchors.
//!
//! Layout measures a line at rest and hands over its anchors: one per
//! cluster, each with an identity, an advance and ink bounds. A motion is
//! data: channels made of timed tracks. [`evaluate_line`] and
//! [`evaluate_paths`] turn the two plus a time into transforms.
//!
//! Evaluation keeps no state and reads no clock, so a frame is the same
//! whether it is reached by playing, by seeking backwards or after another
//! title was evaluated in between. The arithmetic avoids platform maths
//! functions, so the values are the same bits on every target as well.
//!
//! `math`, `spec` and `eval` draw nothing and know nothing about fonts.
//! [`rig`] is the only part that meets the rest of the engine: it builds the
//! anchors from a shaped line or a placed SVG and turns evaluated frames back
//! into outlines.

mod eval;
mod math;
pub mod rig;
mod spec;

pub use eval::{evaluate_line, evaluate_paths, GlyphState, LineFrame, PathState};
pub use math::{powi, sin_turns};
pub use spec::{Camera, Channel, Ease, LineMotion, PathMotion, Projection, Selector, Track};

use std::fmt;

pub use crate::contract::{Align, Rect};

pub type Result<T> = std::result::Result<T, MotionError>;

#[derive(Clone, Debug, PartialEq)]
pub enum MotionError {
    /// The time asked for is not a finite number.
    BadTime,
    /// A channel holds a non-finite number or a negative duration.
    BadChannel(&'static str),
    /// The focal length is not a positive finite number.
    BadProjection,
    /// The resting layout holds a non-finite number.
    BadLayout,
    /// The camera target matches no anchor in this line.
    NoTarget,
    /// The camera target has no ink to centre on.
    TargetHasNoInk { id: u64 },
    /// The camera scale is zero, negative or not finite at this time.
    BadCameraScale,
    /// An element's depth puts it at or behind the viewer.
    BehindViewer { id: u64 },
    /// A result overflowed.
    Overflow,
}

impl fmt::Display for MotionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MotionError::BadTime => write!(f, "the time is not a finite number"),
            MotionError::BadChannel(name) => write!(f, "the {name} channel has a non-finite number or a negative duration"),
            MotionError::BadProjection => write!(f, "the focal length must be a positive number"),
            MotionError::BadLayout => write!(f, "the resting layout has a non-finite number"),
            MotionError::NoTarget => write!(f, "the camera target matches no anchor in this line"),
            MotionError::TargetHasNoInk { id } => write!(f, "the camera target (anchor {id}) has no ink to centre on"),
            MotionError::BadCameraScale => write!(f, "the camera scale must stay above zero"),
            MotionError::BehindViewer { id } => write!(f, "anchor {id} is at or behind the viewer at this time"),
            MotionError::Overflow => write!(f, "a transform overflowed"),
        }
    }
}

impl std::error::Error for MotionError {}

/// `X = sx·x + tx`, `Y = sy·y + ty`.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Xf {
    pub sx: f64,
    pub sy: f64,
    pub tx: f64,
    pub ty: f64,
}

impl Xf {
    pub fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (self.sx * x + self.tx, self.sy * y + self.ty)
    }

    /// This map followed by a scale about a point.
    pub fn then_scale_about(&self, kx: f64, ky: f64, cx: f64, cy: f64) -> Xf {
        Xf { sx: self.sx * kx, sy: self.sy * ky, tx: cx + (self.tx - cx) * kx, ty: cy + (self.ty - cy) * ky }
    }

    /// The box that holds the image of `r`, also under a flip.
    pub fn map_rect(&self, r: Rect) -> Rect {
        let (ax, ay) = self.apply(r.x0, r.y0);
        let (bx, by) = self.apply(r.x1, r.y1);
        Rect { x0: ax.min(bx), y0: ay.min(by), x1: ax.max(bx), y1: ay.max(by) }
    }
}

/// One measured cluster of a line at rest.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Anchor {
    /// Identity given by layout. An anchor that survives a text edit keeps it.
    pub id: u64,
    /// The source text this anchor draws.
    pub text: String,
    /// Pixels to the next anchor before tracking.
    pub advance: f64,
    /// Ink bounds in pixels relative to the pen position on the baseline, `y` down.
    /// `None` for an anchor that draws nothing, such as a space.
    pub ink: Option<Rect>,
}

/// A measured line at rest, anchors in visual order from the left.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Line {
    pub anchors: Vec<Anchor>,
    /// The x the line is aligned to.
    pub x: f64,
    pub baseline: f64,
    pub align: Align,
    /// Where more than one line is under another: the first anchor of each, and its baseline.
    /// Empty: all anchors are in one, on `baseline`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<(usize, f64)>,
}

/// A measured path.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PathAnchor {
    pub id: u64,
    /// Arc length in pixels.
    pub length: f64,
}

#[cfg(test)]
mod tests;
