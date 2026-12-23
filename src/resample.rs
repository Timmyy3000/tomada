//! Sample rate conversion for sources that are not at the timeline's rate.
//!
//! A band-limited windowed sinc, written here so that the same input gives
//! the same bits on every machine. Nothing in it comes from the platform's
//! maths library: sines, the window and the sums use only IEEE addition,
//! multiplication, division and square root, which every platform rounds the
//! same way, in a fixed order.
//!
//! Resampled sample `m` is the source at `m / to` seconds from the source's
//! first sample. Each is a function of its own index alone, so any range of
//! a resampled stream equals the same samples of the whole.
//!
//! The filter: a sinc cut off at 0.95 of the lower of the two Nyquist
//! frequencies, under a Kaiser window (beta 10) that reaches 64 zero
//! crossings of the lower rate to each side. It is flat to about 0.9 of the
//! lower Nyquist frequency (19.8 kHz from 44.1 kHz) and about 100 dB down
//! from that Nyquist frequency on. Each phase is scaled to sum to exactly
//! one, so a steady level stays where it was.

/// Names the filter and its version. It is stored on every clip that is
/// resampled and is part of the cache key of resampled sound, so a change to
/// the filter changes this.
pub const ID: &str = "tomada-sinc 1";

/// Source rates that can be resampled, in Hz.
pub const RATES: (u32, u32) = (8000, 192_000);

const ZEROS: i64 = 64;
const BETA: f64 = 10.0;
/// The cutoff as a fraction of the lower Nyquist frequency.
const CUT: (i64, i64) = (19, 20);
/// Rate pairs with at most this many phases keep their coefficients.
const TABLE: i64 = 4096;

const PI: f64 = std::f64::consts::PI;

pub struct Resampler {
    /// Output samples per `m` source samples, in lowest terms.
    l: i64,
    m: i64,
    /// The larger of the two: the filter is as wide as the lower rate needs.
    d: i64,
    /// Source samples read to each side of an output sample.
    half: i64,
    table: Vec<Option<Box<[f64]>>>,
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// `sin(x)` for `|x| <= pi/4`.
fn sin_small(x: f64) -> f64 {
    let x2 = x * x;
    let mut s = 0.0;
    for n in [17.0, 15.0, 13.0, 11.0, 9.0, 7.0, 5.0, 3.0] {
        s = (1.0 - s) * x2 / (n * (n - 1.0));
    }
    x * (1.0 - s)
}

/// `cos(x)` for `|x| <= pi/4`.
fn cos_small(x: f64) -> f64 {
    let x2 = x * x;
    let mut s = 0.0;
    for n in [18.0, 16.0, 14.0, 12.0, 10.0, 8.0, 6.0, 4.0, 2.0] {
        s = (1.0 - s) * x2 / (n * (n - 1.0));
    }
    1.0 - s
}

/// `sin(pi * n / p)` for any integer `n` and positive `p`. The angle is
/// brought into the first eighth of a turn with whole numbers, so no
/// precision is lost on the way.
pub(crate) fn sin_pi(n: i64, p: i64) -> f64 {
    let mut r = n.rem_euclid(2 * p);
    let mut sign = 1.0;
    if r >= p {
        r -= p;
        sign = -1.0;
    }
    if 2 * r > p {
        r = p - r;
    }
    sign * if 4 * r <= p { sin_small(PI * (r as f64 / p as f64)) } else { cos_small(PI * ((p - 2 * r) as f64 / (2 * p) as f64)) }
}

/// The modified Bessel function of the first kind, order zero, for `0 <= x <= BETA`.
pub(crate) fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    let half = x / 2.0;
    for n in 1..=64 {
        let f = half / n as f64;
        term *= f * f;
        sum += term;
    }
    sum
}

impl Resampler {
    /// From `from` Hz to `to` Hz. The two differ.
    pub fn new(from: u32, to: u32) -> Resampler {
        let g = gcd(from as i64, to as i64);
        let (l, m) = (to as i64 / g, from as i64 / g);
        let d = l.max(m);
        let half = (ZEROS * d + l - 1) / l;
        let table = if l <= TABLE { vec![None; l as usize] } else { Vec::new() };
        Resampler { l, m, d, half, table }
    }

    /// The source samples `first .. end` that resampled samples
    /// `first .. end` are made from. It can start before zero and end past
    /// the end of the source; those samples are silence.
    pub fn needs(&self, first: i64, end: i64) -> (i64, i64) {
        if end <= first {
            return (0, 0);
        }
        ((first * self.m).div_euclid(self.l) - self.half + 1, ((end - 1) * self.m).div_euclid(self.l) + self.half + 1)
    }

    /// The weights of the `2 * half` source samples around an output sample
    /// that falls `k / l` of a source sample after the one at index
    /// `half - 1`.
    fn phase(&self, k: i64) -> Box<[f64]> {
        let (width, p) = (ZEROS * self.d, CUT.1 * self.d);
        let mut out = Vec::with_capacity(2 * self.half as usize);
        let mut sum = 0.0;
        for j in -self.half + 1..=self.half {
            // The source sample is q / l source samples from the output one.
            let q = j * self.l - k;
            let w = if q.abs() >= width {
                0.0
            } else {
                let n = CUT.0 * q;
                let sinc = if q == 0 { 1.0 } else { sin_pi(n, p) / (PI * (n as f64 / p as f64)) };
                let u = q as f64 / width as f64;
                sinc * bessel_i0(BETA * (1.0 - u * u).sqrt())
            };
            sum += w;
            out.push(w);
        }
        for w in &mut out {
            *w /= sum;
        }
        out.into_boxed_slice()
    }

    /// Resampled samples `first .. end` as interleaved stereo, from `source`:
    /// interleaved stereo source samples starting at source sample
    /// `source_first`, covering at least [`needs`](Self::needs). What is
    /// missing from it counts as silence.
    pub fn run(&mut self, source: &[f32], source_first: i64, first: i64, end: i64) -> Vec<f32> {
        let frames = (source.len() / 2) as i64;
        let mut out = Vec::with_capacity((end - first).max(0) as usize * 2);
        for n in first..end {
            let at = n * self.m;
            let (i, k) = (at.div_euclid(self.l), at.rem_euclid(self.l));
            let computed;
            let weights: &[f64] = if self.table.is_empty() {
                computed = self.phase(k);
                &computed
            } else {
                if self.table[k as usize].is_none() {
                    self.table[k as usize] = Some(self.phase(k));
                }
                self.table[k as usize].as_deref().expect("just made")
            };
            let base = i - self.half + 1 - source_first;
            let (mut left, mut right) = (0.0f64, 0.0f64);
            for (t, w) in weights.iter().enumerate() {
                let s = base + t as i64;
                if s >= 0 && s < frames {
                    left += w * source[s as usize * 2] as f64;
                    right += w * source[s as usize * 2 + 1] as f64;
                }
            }
            out.extend([left as f32, right as f32]);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sine_agrees_with_the_library_everywhere() {
        for p in [1, 2, 3, 7, 160, 2940, 3_840_000] {
            for n in (-3 * p..=3 * p).step_by((p as usize / 500).max(1)) {
                let (ours, theirs) = (sin_pi(n, p), (PI * n as f64 / p as f64).sin());
                // The library is given an angle already rounded, up to three turns out.
                assert!((ours - theirs).abs() < 4e-15, "sin(pi * {n} / {p}): {ours} and {theirs}");
            }
        }
        assert_eq!(sin_pi(5, 5), 0.0);
        assert_eq!(sin_pi(1, 2), 1.0);
        assert_eq!(sin_pi(3, 2), -1.0);
    }

    #[test]
    fn the_bessel_function_matches_its_table() {
        // Abramowitz and Stegun, table 9.8 and 9.11.
        for (x, want) in [(0.0, 1.0), (1.0, 1.266_065_877_752_008_4), (5.0, 27.239_871_823_604_44), (10.0, 2_815.716_628_466_254)] {
            let got = bessel_i0(x);
            assert!((got / want - 1.0).abs() < 1e-14, "I0({x}) = {got}, not {want}");
        }
    }

    fn tone(rate: u32, hz: f64, first: i64, end: i64) -> Vec<f32> {
        (first..end).flat_map(|n| if n < 0 { [0.0; 2] } else { [(2.0 * PI * hz * n as f64 / rate as f64).sin() as f32; 2] }).collect()
    }

    /// The worst error, in decibels below full scale, of a tone resampled
    /// between two rates, away from the start of the source.
    fn error_db(from: u32, to: u32, hz: f64) -> f64 {
        let mut r = Resampler::new(from, to);
        let (first, end) = (to as i64, to as i64 + 4096);
        let (a, b) = r.needs(first, end);
        let out = r.run(&tone(from, hz, a, b), a, first, end);
        let want = tone(to, hz, first, end);
        let worst = out.iter().zip(&want).map(|(x, y)| (x - y).abs() as f64).fold(0.0, f64::max);
        20.0 * worst.max(1e-12).log10()
    }

    #[test]
    fn a_tone_in_the_pass_band_comes_through_at_any_pair_of_rates() {
        for (from, to) in [(44_100, 48_000), (96_000, 48_000), (8_000, 48_000), (192_000, 44_100), (48_000, 44_100), (22_050, 48_000), (47_999, 48_000), (11_025, 8_000)] {
            let top = from.min(to) as f64 / 2.0;
            for part in [0.02, 0.5, 0.88] {
                let db = error_db(from, to, top * part);
                assert!(db < -90.0, "{from} to {to} Hz at {part} of the band: error {db:.1} dB");
            }
        }
    }

    #[test]
    fn a_tone_above_the_new_band_is_removed() {
        for (from, to, hz) in [(96_000, 48_000, 24_500.0), (96_000, 48_000, 40_000.0), (192_000, 44_100, 23_000.0), (48_000, 44_100, 22_500.0)] {
            let mut r = Resampler::new(from, to);
            let (first, end) = (to as i64, to as i64 + 4096);
            let (a, b) = r.needs(first, end);
            let out = r.run(&tone(from, hz, a, b), a, first, end);
            let db = 20.0 * out.iter().map(|x| x.abs() as f64).fold(0.0, f64::max).max(1e-12).log10();
            assert!(db < -95.0, "{hz} Hz from {from} to {to} Hz is left at {db:.1} dB");
        }
    }

    #[test]
    fn a_steady_level_stays_exactly_where_it_was() {
        let mut r = Resampler::new(44_100, 48_000);
        let (a, b) = r.needs(10_000, 10_400);
        let out = r.run(&vec![0.5f32; (b - a) as usize * 2], a, 10_000, 10_400);
        assert!(out.iter().all(|x| (x - 0.5).abs() <= f32::EPSILON), "a constant comes out constant");
    }

    #[test]
    fn any_range_equals_the_same_samples_of_the_whole() {
        let source = tone(44_100, 997.0, 0, 30_000);
        let mut r = Resampler::new(44_100, 48_000);
        let whole = r.run(&source, 0, -200, 33_000);
        for (first, end) in [(-200, -100), (0, 1), (777, 2_048), (32_500, 33_000)] {
            let (a, b) = r.needs(first, end);
            let part: Vec<f32> = (a..b).flat_map(|n| if n < 0 || n >= 30_000 { [0.0; 2] } else { [source[n as usize * 2]; 2] }).collect();
            let got = Resampler::new(44_100, 48_000).run(&part, a, first, end);
            let want = &whole[(first + 200) as usize * 2..(end + 200) as usize * 2];
            assert!(got.iter().zip(want).all(|(x, y)| x.to_bits() == y.to_bits()), "samples {first}..{end} differ from the whole");
        }
    }

    /// The bits of one resampled second, so a change to the filter or to
    /// the arithmetic under it cannot pass unnoticed on any platform.
    #[test]
    fn the_bits_are_pinned() {
        let source: Vec<f32> = (0..4_410i64).flat_map(|n| [((n * 7919) % 2001 - 1000) as f32 / 1000.0, ((n * 104_729) % 2001 - 1000) as f32 / 1000.0]).collect();
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for (from, to) in [(44_100, 48_000), (96_000, 48_000), (47_999, 48_000)] {
            let out = Resampler::new(from, to).run(&source, 0, -64, 4_800);
            for x in out {
                for b in x.to_bits().to_le_bytes() {
                    hash = (hash ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
                }
            }
        }
        assert_eq!(hash, PINNED, "the resampler's output changed: {hash:#018x}. If that is meant, change ID as well");
    }

    const PINNED: u64 = 0x8aa4_7e55_dba0_b5a3;
}
