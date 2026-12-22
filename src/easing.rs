//! The keyframe easings that take more than a line. Like the motion
//! evaluator they use `+ - * /` and `floor` alone, so a value is the same
//! bits on every machine. Each goes from exactly 0 at `p` 0 to exactly 1 at 1.

use crate::contract::{Code, Error, KeyEase, Result};
use crate::motion::sin_turns;
use crate::render::exp_neg;

/// How far `back` runs past: the constant of the usual "back out" curve, which
/// peaks at 1.1.
const BACK: f64 = 1.70158;
/// How fast a spring's swing dies away, and how many times it swings.
const DAMPING: f64 = 7.0;
const SWINGS: f64 = 2.0;
/// Farthest the control points of a cubic Bézier lie from 0 to 1 in value.
const MAX_BEZIER_Y: f64 = 10.0;

/// An easing as a key may hold it.
pub fn valid_ease(ease: KeyEase) -> Result<()> {
    let KeyEase::CubicBezier(x1, y1, x2, y2) = ease else { return Ok(()) };
    if [x1, x2].iter().all(|x| (0.0..=1.0).contains(x)) && [y1, y2].iter().all(|y| y.is_finite() && y.abs() <= MAX_BEZIER_Y) {
        return Ok(());
    }
    Err(Error::new(
        Code::InvalidOp,
        format!(
            "cubic_bezier is [x1, y1, x2, y2] with x1 and x2 from 0 to 1 and y1 and y2 from -{MAX_BEZIER_Y} to {MAX_BEZIER_Y}, not [{x1}, {y1}, {x2}, {y2}]"
        ),
    ))
}

/// `1 − (1−p)²·((c+1)(1−p) − c)`: past the end by a tenth, and back.
pub fn back(p: f64) -> f64 {
    if p <= 0.0 || p >= 1.0 {
        return p.clamp(0.0, 1.0);
    }
    let q = 1.0 - p;
    1.0 - q * q * ((BACK + 1.0) * q - BACK)
}

/// A damped spring let go at 0 and pulled to 1. It passes 1 by about a sixth
/// at a quarter of the way, swings back, and has settled by the end. The decay
/// is scaled to reach nothing at the end, so it lands on 1 and not beside it.
pub fn spring(p: f64) -> f64 {
    if p <= 0.0 || p >= 1.0 {
        return p.clamp(0.0, 1.0);
    }
    let rest = exp_neg(DAMPING);
    let decay = (exp_neg(DAMPING * p) - rest) / (1.0 - rest);
    let turns = SWINGS * p;
    let (sin, cos) = (sin_turns(turns), sin_turns(turns + 0.25));
    1.0 - decay * (cos + DAMPING / (std::f64::consts::TAU * SWINGS) * sin)
}

/// The value at `x = p` of the cubic Bézier from (0, 0) to (1, 1) with control
/// points (`x1`, `y1`) and (`x2`, `y2`). `x` never falls along the curve while
/// `x1` and `x2` are in 0..1, so halving finds the one place it is `p`.
pub fn cubic_bezier(x1: f64, y1: f64, x2: f64, y2: f64, p: f64) -> f64 {
    if p <= 0.0 || p >= 1.0 {
        return p.clamp(0.0, 1.0);
    }
    let along = |a: f64, b: f64, t: f64| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..54 {
        let mid = 0.5 * (lo + hi);
        if along(x1, x2, mid) < p {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    along(y1, y2, 0.5 * (lo + hi))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_curve_starts_and_ends_exactly() {
        for f in [back, spring, |p| cubic_bezier(0.42, 0.0, 0.58, 1.0, p)] {
            assert_eq!((f(0.0), f(1.0)), (0.0, 1.0));
            // And gets there without a jump.
            assert!(f(1.0e-6).abs() < 1.0e-4 && (f(1.0 - 1.0e-6) - 1.0).abs() < 1.0e-4);
        }
    }

    #[test]
    fn back_overshoots_once_by_a_tenth() {
        let values: Vec<f64> = (0..=1000).map(|i| back(i as f64 / 1000.0)).collect();
        let top = values.iter().cloned().fold(0.0, f64::max);
        assert!((top - 1.1).abs() < 1.0e-3, "{top}");
        let peak = values.iter().position(|v| *v == top).unwrap();
        assert!(values[..=peak].windows(2).all(|w| w[0] <= w[1]) && values[peak..].windows(2).all(|w| w[0] >= w[1]));
    }

    #[test]
    fn spring_swings_past_and_settles() {
        let at = |i: usize| spring(i as f64 / 1000.0);
        let top = (0..=1000).map(at).fold(0.0, f64::max);
        assert!((1.15..1.18).contains(&top), "{top}");
        assert!((300..700).any(|i| at(i) < 0.98), "it comes back short of the end");
        assert!((800..=1000).all(|i| (at(i) - 1.0).abs() < 0.01), "it has settled");
    }

    /// Against the curve worked out by its own parameter.
    #[test]
    fn a_bezier_gives_y_where_x_is_the_progress() {
        for (x1, y1, x2, y2) in [
            (0.25, 0.1, 0.25, 1.0),
            (0.42, 0.0, 0.58, 1.0),
            (0.34, 1.56, 0.64, 1.0),
            (0.0, 0.0, 1.0, 1.0),
            (1.0, 0.0, 0.0, 1.0),
        ] {
            for i in 1..200 {
                let t = i as f64 / 200.0;
                let on = |a: f64, b: f64| 3.0 * (1.0 - t).powi(2) * t * a + 3.0 * (1.0 - t) * t * t * b + t.powi(3);
                let (x, y) = (on(x1, x2), on(y1, y2));
                // Where the curve is upright the value moves fast; allow for the last bit of x.
                assert!((cubic_bezier(x1, y1, x2, y2, x) - y).abs() < 1.0e-4, "{x1} {y1} {x2} {y2} at {t}");
            }
        }
    }

    /// Bits, not tolerances: the same on every machine.
    #[test]
    fn the_values_are_these_bits() {
        let got = [back(0.3), spring(0.3), cubic_bezier(0.25, 0.1, 0.25, 1.0, 0.3)].map(f64::to_bits);
        assert_eq!(got, [4606345940561499930, 4607805059201649153, 4602798751480642903]);
    }
}
