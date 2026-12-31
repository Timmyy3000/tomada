//! The colour of a text, and of the fill and the stroke of a drawing, from
//! keys: read at a frame's exact time, as [`crate::pose`] reads how it lies.
//!
//! Between two keys the colour goes straight through OKLab, where equal steps
//! look equal: half way from red to green is a warm yellow and not a dark
//! brown, and a colour on its way to white keeps its hue. An effect's and a 3D
//! scene's colours go through sRGB, as they always have.
//!
//! This uses `+ - * /` and the square root alone, so it is the same to the bit
//! on every computer.

use crate::contract::{Animated, Code, Error, KeyValue, Keyframe, Keyframes, Result, Time};
use crate::effects::Rgb;
use crate::figure::between;

/// Whether keys of a property set a colour of a layer.
pub fn colours(property: Animated) -> bool {
    matches!(property, Animated::Color | Animated::Fill | Animated::Stroke)
}

/// The colours a layer, or a part of it, has at one moment, in place of its own.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Tint {
    /// Of the letters, or of what is filled.
    pub fill: Option<Rgb>,
    pub stroke: Option<Rgb>,
}

impl Tint {
    /// This one, and where it has none the one round it.
    pub fn or(self, outer: Tint) -> Tint {
        Tint { fill: self.fill.or(outer.fill), stroke: self.stroke.or(outer.stroke) }
    }

    /// All that decides it, for a cache key.
    pub fn bits(&self) -> Vec<u8> {
        [self.fill, self.stroke].iter().flat_map(|c| std::iter::once(c.is_some() as u8).chain(c.iter().flat_map(|c| c.0).flat_map(f64::to_le_bytes))).collect()
    }
}

/// What the keys among `lanes` have the colours be at `at`, in the seconds of the keys.
pub fn tint(lanes: &[Keyframes], at: Time) -> Result<Tint> {
    let mut out = Tint::default();
    for lane in lanes.iter().filter(|l| colours(l.property)) {
        let color = Some(colour_at(&lane.keys, at)?);
        match lane.property {
            Animated::Stroke => out.stroke = color,
            _ => out.fill = color,
        }
    }
    Ok(out)
}

/// The colour a lane has at `at`: a key's own on it, before the first and after the last.
pub fn colour_at(keys: &[Keyframe], at: Time) -> Result<Rgb> {
    match between(keys, at)? {
        (KeyValue::Color(a), KeyValue::Color(b), w) => Ok(mix(a, b, w)),
        _ => Err(Error::new(Code::Corrupt, "a colour has a key that is none")),
    }
}

/// Whether the colour a lane has at `at` is one a screen can't show, held to the nearest it can. Between
/// two strong colours the way may go through such, and a key there has no longer what the way goes by.
pub fn beyond(keys: &[Keyframe], at: Time) -> Result<bool> {
    Ok(match between(keys, at)? {
        (KeyValue::Color(a), KeyValue::Color(b), w) if a != b && w != 0.0 && w != 1.0 => lights(on_the_way(a, b, w)).iter().any(|v| !(-1e-6..=1.0 + 1e-6).contains(v)),
        _ => false,
    })
}

/// `w` of the way from one colour to another. An easing may ask for less than nothing or more than all of it.
pub fn mix(a: Rgb, b: Rgb, w: f64) -> Rgb {
    if a == b || w == 0.0 {
        return a;
    }
    if w == 1.0 {
        return b;
    }
    from_lab(on_the_way(a, b, w))
}

fn on_the_way(a: Rgb, b: Rgb, w: f64) -> [f64; 3] {
    let (a, b) = (to_lab(a), to_lab(b));
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * w)
}

/// The `n`th root of `x`, which is from 0 to a little over 1: Newton's steps down from above it.
fn root(x: f64, n: i32) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut y = 1.5;
    for _ in 0..200 {
        let power = (1..n).fold(1.0, |p, _| p * y);
        let next = ((n - 1) as f64 * y + x / power) / n as f64;
        if next >= y {
            break;
        }
        y = next;
    }
    y
}

/// An sRGB channel from 0 to 1 as light.
fn light(v: f64) -> f64 {
    if v <= 0.04045 {
        return v / 12.92;
    }
    let v = (v + 0.055) / 1.055;
    let fifth = root(v, 5);
    v * v * fifth * fifth
}

/// Light as an sRGB channel, held to what one can be.
fn channel(v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.0031308 {
        return v * 12.92;
    }
    1.055 * root(v * v.sqrt().sqrt(), 3) - 0.055
}

fn through(m: [[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    m.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

/// The numbers are Björn Ottosson's: <https://bottosson.github.io/posts/oklab/>.
fn to_lab(c: Rgb) -> [f64; 3] {
    let cones = through([[0.4122214708, 0.5363325363, 0.0514459929], [0.2119034982, 0.6806995451, 0.1073969566], [0.0883024619, 0.2817188376, 0.6299787005]], c.0.map(|v| light(v / 255.0)));
    through([[0.2104542553, 0.7936177850, -0.0040720468], [1.9779984951, -2.4285922050, 0.4505937099], [0.0259040371, 0.7827717662, -0.8086757660]], cones.map(|v| root(v, 3)))
}

/// How much red, green and blue light it is, which a screen has from 0 to 1.
fn lights(lab: [f64; 3]) -> [f64; 3] {
    let cones = through([[1.0, 0.3963377774, 0.2158037573], [1.0, -0.1055613458, -0.0638541728], [1.0, -0.0894841775, -1.2914855480]], lab).map(|v| v * v * v);
    through([[4.0767416621, -3.3077115913, 0.2309699292], [-1.2684380046, 2.6097574011, -0.3413193965], [-0.0041960863, -0.7034186147, 1.7076147010]], cones)
}

fn from_lab(lab: [f64; 3]) -> Rgb {
    Rgb(lights(lab).map(|v| channel(v) * 255.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(s: &str) -> Rgb {
        Rgb::parse(s).unwrap()
    }

    #[test]
    fn the_curves_are_those_of_srgb() {
        for i in 0..=255 {
            let v = i as f64 / 255.0;
            let want = if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            assert!((light(v) - want).abs() < 1e-12, "{i}: {} not {want}", light(v));
            assert!((channel(want) - v).abs() < 1e-7, "{i} and back");
        }
    }

    #[test]
    fn a_colour_goes_there_and_back() {
        for c in ["#000000", "#ffffff", "#ff0000", "#00ff00", "#0000ff", "#808080", "#123456", "#fedcba"] {
            assert_eq!(from_lab(to_lab(rgb(c))).to_string(), c);
        }
    }

    #[test]
    fn half_way_looks_clean() {
        // Published values of OKLab: https://bottosson.github.io/posts/oklab/
        let near = |c: &str, want: [f64; 3]| assert!(to_lab(rgb(c)).iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3), "{c}: {:?}", to_lab(rgb(c)));
        near("#ffffff", [1.0, 0.0, 0.0]);
        near("#ff0000", [0.628, 0.225, 0.126]);
        near("#0000ff", [0.452, -0.032, -0.312]);
        let light = |c: Rgb| to_lab(c)[0];
        for (a, b) in [("#ff0000", "#00ff00"), ("#ff0000", "#0000ff"), ("#e03030", "#20a0ff"), ("#ffffff", "#ff0000")] {
            let (a, b) = (rgb(a), rgb(b));
            let half = mix(a, b, 0.5);
            assert!((light(half) - (light(a) + light(b)) / 2.0).abs() < 0.02, "{a} to {b}: {half} is as light as the two together");
        }
        // Half way to white a grey stays grey.
        let Rgb([r, g, b]) = mix(rgb("#000000"), rgb("#ffffff"), 0.5);
        assert!((r - g).abs() < 0.01 && (g - b).abs() < 0.01);
    }

    #[test]
    fn past_a_key_it_is_still_a_colour() {
        for w in [-0.3, 0.0, 0.2, 1.0, 1.4] {
            let Rgb(c) = mix(rgb("#ff2000"), rgb("#00f0ff"), w);
            assert!(c.iter().all(|v| (0.0..=255.0).contains(v)), "{w}: {c:?}");
        }
        assert_eq!(mix(rgb("#010203"), rgb("#ffffff"), 0.0), rgb("#010203"));
        assert_eq!(mix(rgb("#010203"), rgb("#fefdfc"), 1.0), rgb("#fefdfc"));
    }
}
