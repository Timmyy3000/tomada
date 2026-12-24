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

use std::sync::{Arc, Mutex, OnceLock};

const ZEROS: i64 = 64;
const BETA: f64 = 10.0;
/// The cutoff as a fraction of the lower Nyquist frequency.
const CUT: (i64, i64) = (19, 20);
/// Rate pairs with at most this many phases keep their coefficients.
const TABLE: i64 = 4096;
/// Phases the weights are mixed from otherwise: what that adds is some 118 dB down.
const STEPS: i64 = 1024;
/// Weights to each side that a table of every phase may hold.
const MOST: i64 = 1 << 20;

const PI: f64 = std::f64::consts::PI;

pub struct Resampler {
    /// Output samples per `m` source samples, in lowest terms.
    l: i64,
    m: i64,
    /// The larger of the two: the filter is as wide as the lower rate needs.
    d: i64,
    /// Source samples read to each side of an output sample.
    half: i64,
    table: Vec<OnceLock<Box<[f64]>>>,
    /// Between two of so many phases the weights are mixed, where there are too
    /// many to work each out: of a clip whose speed is any fraction.
    between: Option<i64>,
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
pub(crate) fn sin_pi(n: impl Into<i128>, p: impl Into<i128>) -> f64 {
    let (n, p): (i128, i128) = (n.into(), p.into());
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
        // The terms rise to about half of x and fall from there: from the first that adds nothing on, none does.
        if sum + term == sum && f < 1.0 {
            break;
        }
        sum += term;
    }
    sum
}

impl Resampler {
    /// From `from` Hz to `to` Hz. The two differ.
    pub fn new(from: impl Into<i64>, to: impl Into<i64>) -> Resampler {
        let (from, to) = (from.into(), to.into());
        let g = gcd(from, to);
        let (l, m) = (to / g, from / g);
        let d = l.max(m);
        let half = (ZEROS * d + l - 1) / l;
        let table = if l <= TABLE { vec![OnceLock::new(); l as usize] } else { Vec::new() };
        Resampler { l, m, d, half, table, between: None }
    }

    /// The same for a source that is played faster or slower: `from` is its rate
    /// times that speed, both over one number so that they are whole. A fast one
    /// loses what would be too high to hear at the new rate, as a tape does not.
    pub fn paced(from: i64, to: i64) -> Resampler {
        let mut r = Resampler::new(from, to);
        // Of a file as it is, whatever its rate, every weight is worked out as it always was.
        let own = from.max(to) <= RATES.1 as i64;
        if !own && (r.l > TABLE || r.l * r.half > MOST) {
            // The wider the filter, the slower its weights change from phase to phase.
            let steps = (STEPS as i128 * r.l as i128 / r.d as i128).max(64) as i64;
            (r.between, r.table) = (Some(steps), vec![OnceLock::new(); steps as usize + 1]);
        }
        r
    }

    /// The source samples `first .. end` that resampled samples
    /// `first .. end` are made from. It can start before zero and end past
    /// the end of the source; those samples are silence.
    pub fn needs(&self, first: i64, end: i64) -> (i64, i64) {
        if end <= first {
            return (0, 0);
        }
        let at = |n: i64| (n as i128 * self.m as i128).div_euclid(self.l as i128) as i64;
        (at(first) - self.half + 1, at(end - 1) + self.half + 1)
    }

    /// How many resampled samples are made from about `source` of the source, one at least.
    pub fn made_from(&self, source: i64) -> i64 {
        (source as i128 * self.l as i128 / self.m as i128).clamp(1, i64::MAX as i128) as i64
    }

    /// The weights of the `2 * half` source samples around an output sample
    /// that falls `k / l` of a source sample after the one at index
    /// `half - 1`.
    fn phase(&self, k: i64) -> Box<[f64]> {
        self.phase_of(k, 1)
    }

    /// The same for `k / (l * parts)`.
    fn phase_of(&self, k: i64, parts: i64) -> Box<[f64]> {
        let (k, l, d) = (k as i128, self.l as i128 * parts as i128, self.d as i128 * parts as i128);
        let (width, p) = (ZEROS as i128 * d, CUT.1 as i128 * d);
        let mut out = Vec::with_capacity(2 * self.half as usize);
        let mut sum = 0.0;
        for j in -self.half + 1..=self.half {
            // The source sample is q / l source samples from the output one.
            let q = j as i128 * l - k;
            let w = if q.abs() >= width {
                0.0
            } else {
                let n = CUT.0 as i128 * q;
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

    /// What a table has at `i`, worked out when it is first asked for.
    fn kept(&self, i: i64, make: impl FnOnce() -> Box<[f64]>) -> &[f64] {
        self.table[i as usize].get_or_init(make)
    }

    /// Resampled samples `first .. end` as interleaved stereo, from `source`:
    /// interleaved stereo source samples starting at source sample
    /// `source_first`, covering at least [`needs`](Self::needs). What is
    /// missing from it counts as silence.
    pub fn run(&self, source: &[f32], source_first: i64, first: i64, end: i64) -> Vec<f32> {
        let mut out = Vec::with_capacity((end - first).max(0) as usize * 2);
        for n in first..end {
            let at = n as i128 * self.m as i128;
            let (i, k) = (at.div_euclid(self.l as i128) as i64, at.rem_euclid(self.l as i128) as i64);
            let base = i - self.half + 1 - source_first;
            out.extend(if let Some(steps) = self.between {
                // Between the two of so many phases it lies between.
                let at = k as i128 * steps as i128;
                let (i, part) = ((at / self.l as i128) as i64, (at % self.l as i128) as f64 / self.l as f64);
                let of = |i: i64| self.kept(i, || self.phase_of(i * self.l, steps));
                sum(source, base, of(i).iter().zip(of(i + 1)).map(|(a, b)| a + (b - a) * part))
            } else if self.table.is_empty() {
                sum(source, base, self.phase(k).iter().copied())
            } else {
                sum(source, base, self.kept(k, || self.phase(k)).iter().copied())
            });
        }
        out
    }
}

/// The interleaved stereo samples from `base` on, each times its weight, added up.
fn sum(source: &[f32], base: i64, weights: impl Iterator<Item = f64>) -> [f32; 2] {
    let frames = (source.len() / 2) as i64;
    let (mut left, mut right) = (0.0f64, 0.0f64);
    for (s, w) in (base..).zip(weights) {
        if s >= 0 && s < frames {
            left += w * source[s as usize * 2] as f64;
            right += w * source[s as usize * 2 + 1] as f64;
        }
    }
    [left as f32, right as f32]
}

/// Rate pairs whose weights are kept: the clips of a film that are heard at once, and those just before.
const KEPT: usize = 6;

/// [`Resampler::paced`], the same one again while it is among those used last.
/// A player asks for half a second at a time, and working the weights out can
/// take longer than that sound.
pub fn shared(from: i64, to: i64) -> Arc<Resampler> {
    static LAST: Mutex<Vec<((i64, i64), Arc<Resampler>)>> = Mutex::new(Vec::new());
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let at = last.iter().position(|(rates, _)| *rates == (from, to));
    let one = at.map_or_else(|| ((from, to), Arc::new(Resampler::paced(from, to))), |at| last.remove(at));
    last.push(one.clone());
    if last.len() > KEPT {
        last.remove(0);
    }
    one.1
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

    /// Ending the series early changes no bit of it.
    #[test]
    fn the_bessel_function_is_the_whole_series() {
        for i in 0..=20_000 {
            let x = BETA * i as f64 / 20_000.0;
            let (mut sum, mut term) = (1.0, 1.0);
            for n in 1..=64 {
                let f = x / 2.0 / n as f64;
                term *= f * f;
                sum += term;
            }
            assert_eq!(bessel_i0(x).to_bits(), f64::to_bits(sum), "I0({x})");
        }
    }

    /// A player's windows share one table, whoever asks and in whatever order, and it stays no longer than others need room.
    #[test]
    fn a_shared_resampler_gives_what_a_new_one_does() {
        // Every phase kept, phases mixed, and one phase alone.
        for (from, to) in [(44_100 * 11, 48_000 * 10), (48_000 * 1787, 48_000 * 2400 + 7), (96_000, 48_000)] {
            let source: Vec<f32> = (0..8_000).flat_map(|n| [(n as f32 * 0.37).sin(), (n as f32 * 0.11).cos()]).collect();
            let want = Resampler::paced(from, to).run(&source, 0, 500, 1_500);
            let halves = std::thread::scope(|s| [(500, 1_000), (1_000, 1_500)].map(|(a, b)| { let source = &source; s.spawn(move || shared(from, to).run(source, 0, a, b)) }).map(|t| t.join().unwrap()));
            assert!(halves.concat().iter().map(|v| v.to_bits()).eq(want.iter().map(|v| v.to_bits())), "{from} to {to}");
            assert!(Arc::ptr_eq(&shared(from, to), &shared(from, to)));
        }
        let first = Arc::downgrade(&shared(1_001, 1_000));
        (0..KEPT as i64).for_each(|i| drop(shared(2_001 + i, 2_000)));
        assert!(first.upgrade().is_none());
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
        let r = Resampler::new(from, to);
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
            let r = Resampler::new(from, to);
            let (first, end) = (to as i64, to as i64 + 4096);
            let (a, b) = r.needs(first, end);
            let out = r.run(&tone(from, hz, a, b), a, first, end);
            let db = 20.0 * out.iter().map(|x| x.abs() as f64).fold(0.0, f64::max).max(1e-12).log10();
            assert!(db < -95.0, "{hz} Hz from {from} to {to} Hz is left at {db:.1} dB");
        }
    }

    #[test]
    fn a_steady_level_stays_exactly_where_it_was() {
        let r = Resampler::new(44_100, 48_000);
        let (a, b) = r.needs(10_000, 10_400);
        let out = r.run(&vec![0.5f32; (b - a) as usize * 2], a, 10_000, 10_400);
        assert!(out.iter().all(|x| (x - 0.5).abs() <= f32::EPSILON), "a constant comes out constant");
    }

    #[test]
    fn any_range_equals_the_same_samples_of_the_whole() {
        let source = tone(44_100, 997.0, 0, 30_000);
        let r = Resampler::new(44_100, 48_000);
        let whole = r.run(&source, 0, -200, 33_000);
        for (first, end) in [(-200, -100), (0, 1), (777, 2_048), (32_500, 33_000)] {
            let (a, b) = r.needs(first, end);
            let part: Vec<f32> = (a..b).flat_map(|n| if n < 0 || n >= 30_000 { [0.0; 2] } else { [source[n as usize * 2]; 2] }).collect();
            let got = Resampler::new(44_100, 48_000).run(&part, a, first, end);
            let want = &whole[(first + 200) as usize * 2..(end + 200) as usize * 2];
            assert!(got.iter().zip(want).all(|(x, y)| x.to_bits() == y.to_bits()), "samples {first}..{end} differ from the whole");
        }
    }

    #[test]
    fn a_source_is_played_at_any_speed() {
        // 48 kHz at a speed of 1001 / 750 and of 7919 / 100003, at 48 kHz: tones come out that much higher or lower.
        for (num, den) in [(1001, 750), (7919, 100_003), (2, 1), (1, 2), (99_991, 1_000)] {
            let (from, to, speed) = (48_000 * num, 48_000 * den, num as f64 / den as f64);
            let hz = 0.6 * 24_000.0 / speed.max(1.0);
            let r = Resampler::paced(from, to);
            let (first, end) = (6_000, 6_600);
            let (a, b) = r.needs(first, end);
            let out = r.run(&tone(48_000, hz, a, b), a, first, end);
            let want: Vec<f64> = (first..end).map(|n| (2.0 * PI * hz * speed * n as f64 / 48_000.0).sin()).collect();
            let worst = out.chunks(2).zip(&want).map(|(x, y)| (x[0] as f64 - y).abs()).fold(0.0, f64::max);
            assert!(worst < 3e-5, "at {num} / {den}: {worst}");
            // Any range is that of the whole.
            let (c, d) = r.needs(first + 100, first + 140);
            let part = Resampler::paced(from, to).run(&tone(48_000, hz, c, d), c, first + 100, first + 140);
            assert!(part.iter().zip(&out[200..]).all(|(x, y)| x.to_bits() == y.to_bits()), "at {num} / {den}");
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
