//! What a motion says: channels built from timed tracks. Plain data, no state.
//!
//! Times are in frames, local to the start of the clip that carries the
//! motion. They may be fractional.

use super::math::{powi, sin_turns};
use super::{MotionError, Result};

/// How a track's progress `p` in `[0, 1]` becomes a weight.
#[derive(Clone, Copy, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ease {
    /// `p`
    Linear,
    /// `p^n`: starts slowly.
    In(u32),
    /// `1 - (1-p)^n`: ends slowly.
    Out(u32),
    /// `In` for the first half, `Out` for the second.
    InOut(u32),
    /// `sin(2π·cycles·p)·(1-p)`: a decaying swing that starts and ends at
    /// zero, so the channel returns to where it was.
    Wobble { cycles: f64 },
}

impl Ease {
    pub fn weight(self, p: f64) -> f64 {
        match self {
            Ease::Linear => p,
            Ease::In(n) => powi(p, n),
            Ease::Out(n) => 1.0 - powi(1.0 - p, n),
            Ease::InOut(n) => {
                if p < 0.5 {
                    0.5 * powi(2.0 * p, n)
                } else {
                    1.0 - 0.5 * powi(2.0 * (1.0 - p), n)
                }
            }
            Ease::Wobble { cycles } => sin_turns(cycles * p) * (1.0 - p),
        }
    }
}

/// One timed change. It adds `amount · ease(p)` to its channel, where
/// `p = clamp((t - start - stagger·ordinal) / duration, 0, 1)`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Track {
    pub amount: f64,
    pub start: f64,
    /// Zero makes a step at `start`.
    pub duration: f64,
    /// Extra delay per element, by its position in the line. Ignored by
    /// channels that belong to the whole line.
    #[serde(default)]
    pub stagger: f64,
    pub ease: Ease,
}

impl Track {
    pub fn progress(&self, t: f64, ordinal: usize) -> f64 {
        let local = t - self.start - self.stagger * ordinal as f64;
        if self.duration > 0.0 {
            (local / self.duration).clamp(0.0, 1.0)
        } else if local >= 0.0 {
            1.0
        } else {
            0.0
        }
    }
}

/// A value over time: `base` plus every track, added in order.
#[derive(Clone, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Channel {
    pub base: f64,
    #[serde(default)]
    pub tracks: Vec<Track>,
}

impl Channel {
    pub fn constant(base: f64) -> Channel {
        Channel { base, tracks: Vec::new() }
    }

    pub fn track(mut self, track: Track) -> Channel {
        self.tracks.push(track);
        self
    }

    /// The value at time `t` for the element at `ordinal`. A pure function:
    /// no call depends on an earlier one.
    pub fn at(&self, t: f64, ordinal: usize) -> f64 {
        let mut v = self.base;
        for track in &self.tracks {
            v += track.amount * track.ease.weight(track.progress(t, ordinal));
        }
        v
    }

    pub(crate) fn check(&self, name: &'static str) -> Result<()> {
        let mut ok = self.base.is_finite();
        for t in &self.tracks {
            ok &= t.amount.is_finite() && t.start.is_finite() && t.stagger.is_finite() && t.duration.is_finite() && t.duration >= 0.0;
            if let Ease::Wobble { cycles } = t.ease {
                ok &= cycles.is_finite();
            }
        }
        if ok {
            Ok(())
        } else {
            Err(MotionError::BadChannel(name))
        }
    }
}

/// Picks one anchor of a line.
#[derive(Clone, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Selector {
    /// The anchor with this identity. Follows the anchor through edits for as
    /// long as layout keeps the identity.
    Id(u64),
    /// The anchor at this position in the line.
    Ordinal(usize),
    /// The `nth` anchor (from zero) whose text equals `text`.
    Text { text: String, nth: usize },
}

/// A zoom applied to the whole line about one anchor's resting ink centre.
#[derive(Clone, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Camera {
    pub scale: Channel,
    pub target: Selector,
}

/// Depth moves an element toward the vanishing point by `focal / (focal + depth)`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Projection {
    pub vanish_x: f64,
    pub vanish_y: f64,
    pub focal: f64,
}

/// Motion of one line of text.
#[derive(Clone, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct LineMotion {
    /// Pixels behind the picture plane, per element.
    pub depth: Channel,
    /// Per element. Clamped to `[0, 1]`.
    pub opacity: Channel,
    /// Vertical scale about the centre of each element's advance on the baseline, per element.
    pub squash: Channel,
    /// Extra pixels between neighbours. The line stays aligned as it widens.
    pub tracking: Channel,
    pub projection: Projection,
    #[serde(default)]
    pub camera: Option<Camera>,
}

/// Motion of a set of measured paths.
#[derive(Clone, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct PathMotion {
    /// Fraction of each path's length that is drawn, from its start. Clamped to `[0, 1]`.
    pub trim: Channel,
}
