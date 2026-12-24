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

/// The least and the most an easing comes to on its way from 0 to 1.
pub fn reach(ease: KeyEase) -> (f64, f64) {
    match ease {
        KeyEase::Back => (0.0, 1.101),
        // At its first swing past the end; a little over what it is.
        KeyEase::Spring => (0.0, 1.18),
        KeyEase::CubicBezier(_, y1, _, y2) => {
            // Where the curve's height turns: the roots of its slope, a t² + b t + c.
            let (a, b, c) = (3.0 * y1 - 3.0 * y2 + 1.0, 2.0 * (y2 - 2.0 * y1), y1);
            let root = (b * b - 4.0 * a * c).max(0.0).sqrt();
            let turns = [(-b + root) / (2.0 * a), (-b - root) / (2.0 * a), -c / b];
            let height = |t: f64| 3.0 * (1.0 - t) * (1.0 - t) * t * y1 + 3.0 * (1.0 - t) * t * t * y2 + t * t * t;
            let heights = turns.into_iter().filter(|t| (0.0..=1.0).contains(t)).map(height);
            heights.fold((0.0, 1.0), |(low, high), y| (low.min(y), high.max(y)))
        }
        _ => (0.0, 1.0),
    }
}

/// The way an easing goes from `p` to `q` as an easing of its own, from 0 to 1.
/// `None`: none does that.
pub fn part(ease: KeyEase, p: f64, q: f64) -> Option<KeyEase> {
    if p <= 0.0 && q >= 1.0 || matches!(ease, KeyEase::Linear | KeyEase::Jump) {
        return Some(ease);
    }
    if ease == KeyEase::Hold {
        // Only its end jumps.
        return Some(if q >= 1.0 { KeyEase::Hold } else { KeyEase::Linear });
    }
    let (from, to) = (ease.weight(p), ease.weight(q));
    let (rise, run) = (to - from, q - p);
    if rise.abs() < 1e-6 || run <= 0.0 {
        return None;
    }
    // A curve of the third degree is a Bézier whose x is the time, known by its slope at both ends.
    let cubic = |slope: &dyn Fn(f64) -> f64| (1.0 / 3.0, run * slope(p) / (3.0 * rise), 2.0 / 3.0, 1.0 - run * slope(q) / (3.0 * rise));
    let (x1, y1, x2, y2) = match ease {
        KeyEase::EaseIn => cubic(&|t| 2.0 * t),
        KeyEase::EaseOut => cubic(&|t| 2.0 * (1.0 - t)),
        KeyEase::Smooth => cubic(&|t| 6.0 * t * (1.0 - t)),
        KeyEase::Back => cubic(&|t| (1.0 - t) * (3.0 * (BACK + 1.0) * (1.0 - t) - 2.0 * BACK)),
        KeyEase::CubicBezier(x1, y1, x2, y2) => {
            let along = |a: f64, b: f64, t: f64| 3.0 * (1.0 - t) * (1.0 - t) * t * a + 3.0 * (1.0 - t) * t * t * b + t * t * t;
            let slope = |a: f64, b: f64, t: f64| 3.0 * (1.0 - t) * (1.0 - t) * a + 6.0 * (1.0 - t) * t * (b - a) + 3.0 * t * t * (1.0 - b);
            let at = |x: f64| {
                let (mut lo, mut hi) = (0.0, 1.0);
                for _ in 0..54 {
                    let mid = 0.5 * (lo + hi);
                    if along(x1, x2, mid) < x { lo = mid } else { hi = mid }
                }
                0.5 * (lo + hi)
            };
            let (s, t) = (if p <= 0.0 { 0.0 } else { at(p) }, if q >= 1.0 { 1.0 } else { at(q) });
            let third = (t - s) / 3.0;
            (third * slope(x1, x2, s) / run, third * slope(y1, y2, s) / rise, 1.0 - third * slope(x1, x2, t) / run, 1.0 - third * slope(y1, y2, t) / rise)
        }
        _ => return None,
    };
    // Where time bends too much near an end, no curve that may be given does it.
    if [x1, x2].iter().any(|x| !(-1e-9..=1.0 + 1e-9).contains(x)) {
        return None;
    }
    let made = KeyEase::CubicBezier(x1.clamp(0.0, 1.0), y1, x2.clamp(0.0, 1.0), y2);
    valid_ease(made).is_ok().then_some(made)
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
    fn a_part_of_an_easing_is_that_part() {
        let eases = [KeyEase::EaseIn, KeyEase::EaseOut, KeyEase::Smooth, KeyEase::Back, KeyEase::Linear, KeyEase::CubicBezier(0.42, 0.0, 0.58, 1.0), KeyEase::CubicBezier(0.0, 1.4, 1.0, -0.4), KeyEase::CubicBezier(0.9, 0.0, 0.1, 1.0)];
        let mut found = 0;
        for ease in eases {
            for (p, q) in [(0.0, 0.3), (0.2, 0.5), (0.45, 0.9), (0.7, 1.0), (0.0, 1.0)] {
                let Some(made) = part(ease, p, q) else { continue };
                found += 1;
                let (from, to) = (ease.weight(p), ease.weight(q));
                for i in 0..=50 {
                    let t = i as f64 / 50.0;
                    let (is, was) = (from + (to - from) * made.weight(t), ease.weight(p + (q - p) * t));
                    assert!((is - was).abs() < 1e-6, "{ease:?} {p}..{q} at {t}: {is} for {was}");
                }
            }
        }
        assert!(found >= 30, "{found}");
        assert_eq!(part(KeyEase::Spring, 0.1, 0.5), None);
    }

    /// No easing passes what [`reach`] says, and it says little more than they reach.
    #[test]
    fn an_easing_stays_in_its_reach() {
        let beziers = [
            (0.3, 5.0, 0.2, -4.0),
            (0.0, 10.0, 1.0, 10.0),
            (0.5, -10.0, 0.5, -10.0),
            (0.2, 1.4, 0.4, 1.0),
            (0.1, 0.0, 0.9, 1.0),
            (0.4, 1.0, 0.6, 4.0 / 3.0),
            (0.3, 1.0, 0.7, 2.0),
        ];
        let all =
            beziers
                .map(|(a, b, c, d)| KeyEase::CubicBezier(a, b, c, d))
                .into_iter()
                .chain([KeyEase::Linear, KeyEase::Smooth, KeyEase::Back, KeyEase::Spring]);
        for ease in all {
            let (low, high) = reach(ease);
            let seen = (0..=20_000)
                .map(|i| ease.weight(i as f64 / 20_000.0))
                .fold((0.0f64, 1.0f64), |(l, h), w| (l.min(w), h.max(w)));
            assert!(low <= seen.0 + 1e-9 && high >= seen.1 - 1e-9, "{ease:?}: {seen:?} in {low}, {high}");
            assert!(seen.0 - low < 0.02 && high - seen.1 < 0.02, "{ease:?}: {seen:?} near {low}, {high}");
        }
    }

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
