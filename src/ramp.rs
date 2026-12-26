//! A clip that goes from one speed to another, and its sound.
//!
//! Where it is in its source at any time is worked out in whole numbers, one
//! way for picture and sound. Each ramp says from which source time it begins,
//! so a part of a cut clip that keeps its ramps comes to the very same places
//! as the whole did.
//!
//! Over a ramp the speed goes from one to the other along `3x² - 2x³`, which
//! starts and ends level. What it covers of the source is half way between
//! what either speed would have.

use std::sync::OnceLock;

use crate::contract::{Clip, Code, Error, Ramp, Result, Time};
use crate::resample::{bessel_i0, sin_pi};

/// Bits behind the point of a source time or place, and of the way through a ramp.
pub const BITS: u32 = 60;
const ONE: i128 = 1 << BITS;

fn far() -> Error {
    Error::new(Code::InvalidOp, "the times of a speed ramp cannot be worked out exactly; give rounder ones, such as whole frames")
}

/// `n / d` as a fixed number, rounded down.
fn fixed(n: i128, d: i128) -> Result<i128> {
    let (whole, mut rest) = (n.div_euclid(d), n.rem_euclid(d));
    let behind = match rest.checked_mul(ONE) {
        Some(rest) => rest / d,
        // A bit at a time where the numbers are large.
        None => (0..BITS).fold(0, |bits, _| {
            // Twice the rest, which is less than d, without going past what a number can be.
            let one = rest >= d - rest;
            rest = if one { rest - (d - rest) } else { rest * 2 };
            bits << 1 | i128::from(one)
        }),
    };
    whole.checked_mul(ONE).and_then(|w| w.checked_add(behind)).ok_or_else(far)
}

/// `by` times a fixed number.
fn part(by: Time, of: i128) -> Result<i128> {
    (by.num() as i128).checked_mul(of).map(|n| n.div_euclid(by.den() as i128)).ok_or_else(far)
}

/// Where a clip is in its source, in seconds with [`BITS`] behind the point, and how fast it goes there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub at: i128,
    pub speed: f64,
}

/// A ramp with what is the same all through it worked out once.
struct Leg {
    at: Time,
    duration: Time,
    /// The speeds before and after it.
    before: Time,
    to: Time,
    /// Where it begins and where it ends.
    from: i128,
    until: i128,
    begins: Time,
    ends: Time,
    /// What it would cover at the speed before it, and how much more at the other.
    even: Time,
    more: Time,
}

/// The way of a clip through its source.
pub struct Way(Vec<Leg>);

/// Inside a ramp a source time is a whole number of these to a second: a frame or a sample at any usual rate lasts many.
const SOURCE_TICKS: i64 = 705_600_000;
/// And the time at which a ramp comes to a place in the source, of these.
pub const TICKS: i64 = 1_000_000;

impl Way {
    /// Of a clip that begins at `speed`. It has one ramp at least.
    pub fn new(speed: Time, ramps: &[Ramp]) -> Result<Way> {
        let mut before = speed;
        let legs = ramps.iter().map(|r| {
            let (even, more) = (r.duration.times(before)?, r.duration.times(r.to.minus(before)?)?);
            let until = r.from.plus(even)?.plus(more.over(Time::int(2))?)?;
            let of = |t: Time| fixed(t.num() as i128, t.den() as i128);
            let leg = Leg { at: r.at, duration: r.duration, before, to: r.to, from: of(r.from)?, until: of(until)?, begins: r.from, ends: until, even, more };
            before = r.to;
            Ok(leg)
        });
        legs.collect::<Result<_>>().map(Way)
    }

    /// The source time `into` seconds after the clip's start: exactly where the speed stays the same, and
    /// to the nearest tick inside a ramp, so that the edge of a frame is one there too.
    pub fn source(&self, into: Time) -> Result<Time> {
        let r = self.0.iter().rfind(|r| r.at <= into).unwrap_or(&self.0[0]);
        let straight = || {
            let since = into.minus(r.at)?;
            if since.is_negative() || since.is_zero() {
                return r.begins.plus(since.times(r.before)?).map(Some);
            }
            let past = since.minus(r.duration)?;
            if past.is_negative() { Ok(None) } else { r.ends.plus(past.times(r.to)?).map(Some) }
        };
        match straight() {
            Ok(Some(at)) => Ok(at),
            _ => {
                let ticks = self.place(into)?.at.checked_mul(SOURCE_TICKS as i128).and_then(|n| n.checked_add(ONE / 2)).ok_or_else(far)? >> BITS;
                Time::new(i64::try_from(ticks).map_err(|_| far())?, SOURCE_TICKS).ok_or_else(far)
            }
        }
    }

    /// When it comes to source time `at`, in seconds after the clip's start: rounded down inside a ramp, and never past `at`.
    pub fn when(&self, at: Time) -> Result<Time> {
        let r = self.0.iter().rfind(|r| r.begins <= at).unwrap_or(&self.0[0]);
        if at <= r.begins {
            return r.at.plus(at.minus(r.begins)?.over(r.before)?);
        }
        if at >= r.ends {
            return r.at.plus(r.duration)?.plus(at.minus(r.ends)?.over(r.to)?);
        }
        let then = |ticks: i64| r.at.plus(Time::new(ticks, TICKS).ok_or_else(far)?);
        let (mut low, mut high) = (0, r.duration.times(Time::int(TICKS))?.ceil());
        while high - low > 1 {
            let middle = low + (high - low) / 2;
            if self.source(then(middle)?)? <= at { low = middle } else { high = middle }
        }
        then(low)
    }

    /// The slowest and the fastest it goes from one time to another.
    pub fn speeds(&self, from: Time, until: Time) -> Result<(Time, Time)> {
        // It is one of these: a speed goes only up or only down over a ramp. Inside one, both its ends count.
        let mut all = Vec::new();
        for (i, r) in self.0.iter().enumerate() {
            let next = self.0.get(i + 1).map(|n| n.at);
            if i == 0 && from < r.at || r.at < until && from < r.at.plus(r.duration)? {
                all.push(r.before);
            }
            if r.at < until && next.is_none_or(|n| from < n) {
                all.push(r.to);
            }
        }
        let first = all.first().copied().unwrap_or(self.0[0].before);
        Ok(all.into_iter().fold((first, first), |(low, high), v| (low.min(v), high.max(v))))
    }

    /// The place `into` seconds after the clip's start.
    pub fn place(&self, into: Time) -> Result<Place> {
        let r = self.0.iter().rfind(|r| r.at <= into).unwrap_or(&self.0[0]);
        // Seconds since the ramp began, as n / d.
        let d = into.den() as i128 * r.at.den() as i128;
        let n = into.num() as i128 * r.at.den() as i128 - r.at.num() as i128 * into.den() as i128;
        if n < 0 {
            return Ok(Place { at: r.from + part(r.before, fixed(n, d)?)?, speed: r.before.as_f64() });
        }
        // The way through it, from 0 to 1, is over / whole.
        let lasts = d.checked_mul(r.duration.den() as i128).ok_or_else(far)?;
        let (over, whole) = (n.checked_mul(r.duration.den() as i128).ok_or_else(far)?, d.checked_mul(r.duration.num() as i128).ok_or_else(far)?);
        if over >= whole {
            return Ok(Place { at: r.until + part(r.to, fixed(over - whole, lasts)?)?, speed: r.to.as_f64() });
        }
        let x = fixed(over, whole)?;
        let times = |a: i128, b: i128| (a * b) >> BITS;
        let square = times(x, x);
        let cube = times(square, x);
        let at = r.from + part(r.even, x)? + part(r.more, cube - times(square, square) / 2)?;
        let gone = (3 * square - 2 * cube) as f64 / ONE as f64;
        Ok(Place { at, speed: r.before.as_f64() + (r.to.as_f64() - r.before.as_f64()) * gone })
    }
}

/// The filter the sound of a clip with ramps is made with, by name and version.
pub const ID: &str = "tomada-ramp 1";

/// What makes the sound of a clip from a file at `source` samples a second for a film at `rate`, when anything has to.
pub fn resampler(c: &Clip, source: u32, rate: u32) -> Option<&'static str> {
    if c.ramped() { Some(ID) } else { (source != rate || c.paced()).then_some(crate::resample::ID) }
}

/// Zero crossings to each side, and the cutoff, as in [`crate::resample`].
const ZEROS: usize = 64;
const BETA: f64 = 10.0;
const CUT: (i64, i64) = (19, 20);
/// Values of the filter from one crossing to the next. Between two it is a straight line.
const STEPS: usize = 2048;

/// The filter from its middle out, and nothing behind its end.
fn filter() -> &'static [f64] {
    static FILTER: OnceLock<Vec<f64>> = OnceLock::new();
    FILTER.get_or_init(|| {
        let (all, p) = ((ZEROS * STEPS) as i64, CUT.1 * STEPS as i64);
        let value = |i: i64| {
            let n = CUT.0 * i;
            let sinc = if i == 0 { 1.0 } else { sin_pi(n, p) / (std::f64::consts::PI * (n as f64 / p as f64)) };
            let u = i as f64 / all as f64;
            sinc * bessel_i0(BETA * (1.0 - u * u).sqrt())
        };
        (0..all).map(value).chain([0.0, 0.0]).collect()
    })
}

/// The sum of what `of` makes of each weight and its stereo sample, in four sums that are added up last.
#[inline(always)]
fn in_fours(weights: &[f64], of: impl Fn(f64, [f32; 2]) -> f64, source: &[f32]) -> f64 {
    let mut sums = [0.0f64; 4];
    if source.is_empty() {
        weights.chunks(4).for_each(|w| w.iter().zip(&mut sums).for_each(|(w, sum)| *sum += of(*w, [0.0; 2])));
    } else {
        for (w, s) in weights.chunks_exact(4).zip(source.chunks_exact(8)) {
            for i in 0..4 {
                sums[i] += of(w[i], [s[i * 2], s[i * 2 + 1]]);
            }
        }
        let done = weights.len() / 4 * 4;
        for i in done..weights.len() {
            sums[i - done] += of(weights[i], [source[i * 2], source[i * 2 + 1]]);
        }
    }
    (sums[0] + sums[1]) + (sums[2] + sums[3])
}

/// How the sound of a clip with ramps is read from its source, both at their own rate.
pub struct Reader<'a> {
    pub way: &'a Way,
    /// Source samples a second, and the time of the first.
    pub source_rate: u32,
    pub source_start: Time,
    pub rate: u32,
}

impl Reader<'_> {
    /// The place in source samples `into` the clip, and the source samples from one output sample to the next, one at least.
    fn sample(&self, into: Time) -> Result<(i128, f64)> {
        let p = self.way.place(into)?;
        let start = fixed(self.source_start.num() as i128, self.source_start.den() as i128)?;
        Ok(((p.at - start) * self.source_rate as i128, (p.speed * self.source_rate as f64 / self.rate as f64).max(1.0)))
    }

    /// The most source samples from one output sample to the next, one at least.
    pub fn fastest(&self) -> f64 {
        let fastest = self.way.0.iter().map(|r| r.before.max(r.to)).fold(Time::ZERO, Time::max).as_f64();
        (fastest * self.source_rate as f64 / self.rate as f64).max(1.0)
    }

    /// The source samples that output samples from one time to another are made from. Those outside the source are silence.
    pub fn needs(&self, from: Time, until: Time) -> Result<(i64, i64)> {
        let reach = (ZEROS as f64 * self.fastest()).ceil() as i64 + 2;
        Ok(((self.sample(from)?.0 >> BITS) as i64 - reach, (self.sample(until)?.0 >> BITS) as i64 + reach))
    }

    /// The output samples at `times`, interleaved stereo, from `source`, which is so too and begins at source sample `first`.
    pub fn run(&self, source: &[f32], first: i64, times: impl Iterator<Item = Result<Time>>) -> Result<Vec<f32>> {
        let (filter, frames, mut out) = (filter(), (source.len() / 2) as i64, Vec::new());
        let filter: &[f64; ZEROS * STEPS + 2] = filter.try_into().expect("as long as it is made");
        let mut weights: Vec<f64> = Vec::new();
        for into in times {
            let (at, step) = self.sample(into?)?;
            let (whole, over) = ((at >> BITS) as i64, (at & (ONE - 1)) as f64 / ONE as f64);
            let half = (ZEROS as f64 * step).ceil() as i64;
            let narrow = STEPS as f64 / step;
            // The weights by themselves, and then the sums in four parts side by side: always in this order, for the same bits everywhere.
            weights.clear();
            weights.resize(2 * half as usize, 0.0);
            let (before, after) = weights.split_at_mut(half as usize);
            let weigh = |y: f64| {
                let i = (y as i32 as usize).min(ZEROS * STEPS);
                filter[i] + (filter[i + 1] - filter[i]) * (y - i as f64)
            };
            for (j, w) in before.iter_mut().rev().enumerate() {
                *w = weigh((over + j as f64) * narrow);
            }
            for (j, w) in after.iter_mut().enumerate() {
                *w = weigh((1.0 + j as f64 - over) * narrow);
            }
            let all: f64 = in_fours(&weights, |w, _| w, &[]);
            // What of them lies on the source.
            let begin = whole + 1 - half - first;
            let (a, b) = ((-begin).clamp(0, 2 * half), (frames - begin).clamp(0, 2 * half));
            if a >= b {
                out.extend([0.0; 2]);
                continue;
            }
            let heard = &source[(begin + a) as usize * 2..(begin + b) as usize * 2];
            let own = &weights[a as usize..b as usize];
            let (left, right) = (in_fours(own, |w, s| w * s[0] as f64, heard), in_fours(own, |w, s| w * s[1] as f64, heard));
            out.extend([(left / all) as f32, (right / all) as f32]);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    fn t(n: i64, d: i64) -> Time {
        Time::new(n, d).unwrap()
    }

    /// Ramps one after the other: when, how long, to what.
    fn ramps(start: Time, speed: Time, all: &[(Time, Time, Time)]) -> Vec<Ramp> {
        let (mut out, mut from, mut now, mut since) = (Vec::new(), start, speed, Time::ZERO);
        for &(at, duration, to) in all {
            from = from.plus(at.minus(since).unwrap().times(now).unwrap()).unwrap();
            out.push(Ramp { at, duration, to, from });
            from = from.plus(duration.times(now.plus(to).unwrap()).unwrap().over(Time::int(2)).unwrap()).unwrap();
            (now, since) = (to, at.plus(duration).unwrap());
        }
        out
    }

    fn db(v: f64) -> f64 {
        20.0 * v.max(1e-12).log10()
    }

    /// Seconds of the source, from the formula in another way: over a ramp in doubles, elsewhere straight.
    fn expected(speed: f64, r: &[Ramp], at: f64) -> f64 {
        let mut v = speed;
        let mut place = r[0].from.as_f64() - v * r[0].at.as_f64();
        let mut last = 0.0;
        for r in r {
            let (a, d, to) = (r.at.as_f64(), r.duration.as_f64(), r.to.as_f64());
            if at <= a {
                break;
            }
            place += v * (a - last);
            let x = ((at - a) / d).min(1.0);
            place += d * (v * x + (to - v) * (x.powi(3) - x.powi(4) / 2.0));
            (last, v) = (a + d * x, to);
        }
        place + v * (at - last).max(0.0)
    }

    fn slow_and_fast() -> Vec<Ramp> {
        ramps(t(1, 3), Time::int(1), &[(t(1, 1), t(1, 2), t(1, 4)), (t(2, 1), t(1, 2), Time::int(4)), (t(3, 1), t(1, 30), t(1, 100)), (t(7, 2), t(1, 2), Time::int(1))])
    }

    fn way(r: &[Ramp]) -> Way {
        Way::new(Time::int(1), r).unwrap()
    }

    fn reader(way: &Way, source_rate: u32) -> Reader<'_> {
        Reader { way, source_rate, source_start: Time::ZERO, rate: 48_000 }
    }

    fn at(first: i64, end: i64) -> impl Iterator<Item = Result<Time>> {
        (first..end).map(|n| Ok(t(n, 48_000)))
    }

    fn tone(hz: f64, rate: u32, seconds: f64) -> Vec<f32> {
        (0..(seconds * rate as f64) as i64).flat_map(|n| [(2.0 * PI * hz * n as f64 / rate as f64).sin() as f32 * 0.5; 2]).collect()
    }

    #[test]
    fn the_place_goes_on_evenly_and_ends_where_it_should() {
        let r = slow_and_fast();
        let w = way(&r);
        let mut last = w.place(Time::ZERO).unwrap();
        for n in 1..5 * 48_000 {
            let now = w.place(t(n, 48_000)).unwrap();
            let gone = (now.at - last.at) as f64 / ONE as f64 * 48_000.0;
            // As much as the speed says, at the ends of a ramp too.
            assert!((gone - (now.speed + last.speed) / 2.0).abs() < 1e-5, "{n}: {gone} {} {}", last.speed, now.speed);
            assert!((now.at as f64 / ONE as f64 - expected(1.0, &r, n as f64 / 48_000.0)).abs() < 1e-11);
            last = now;
        }
    }

    #[test]
    fn a_tone_comes_out_clean_over_every_ramp() {
        let r = slow_and_fast();
        for (rate, hz) in [(48_000, 997.0), (44_100, 440.0), (48_000, 4_000.0)] {
            let got = reader(&way(&r), rate).run(&tone(hz, rate, 8.0), 0, at(9_600, 5 * 48_000)).unwrap();
            // Against the tone itself at the place the clip is at.
            let off = got.iter().step_by(2).enumerate().map(|(i, v)| {
                let s = expected(1.0, &r, (i as i64 + 9_600) as f64 / 48_000.0);
                (*v as f64 - (2.0 * PI * hz * s).sin() * 0.5).abs() / 0.5
            });
            let (n, worst) = off.enumerate().fold((0, 0.0), |m, (i, e)| if e > m.1 { (i, e) } else { m });
            println!("{hz} Hz at {rate}: {:.1} dB at most, at {:.4} s", db(worst), n as f64 / 48_000.0 + 0.2);
            assert!(db(worst) < -90.0);
        }
    }

    #[test]
    fn what_would_be_too_high_to_hear_is_left_out() {
        let r = ramps(Time::ZERO, Time::int(1), &[(t(1, 2), t(1, 1), Time::int(4))]);
        // 10 kHz at four times the speed is 40 kHz, and would come back as 8 kHz.
        let got = reader(&way(&r), 48_000).run(&tone(10_000.0, 48_000, 6.0), 0, at(72_000, 96_000)).unwrap();
        let most = got.iter().fold(0f32, |m, v| m.max(v.abs())) as f64 / 0.5;
        println!("10 kHz at speed 4: {:.1} dB", db(most));
        assert!(db(most) < -90.0);
    }

    #[test]
    fn windows_and_parts_of_a_cut_clip_have_the_samples_of_the_whole() {
        let r = slow_and_fast();
        let noise: Vec<f32> = (0..8 * 44_100 * 2u64).map(|i| ((i.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) as f32 / (1u64 << 24) as f32) - 0.5).collect();
        let whole = reader(&way(&r), 44_100).run(&noise, 0, at(0, 4 * 48_000)).unwrap();
        for (a, b) in [(0, 700), (52_800, 60_001), (100_003, 101_000), (143_999, 146_000)] {
            let (from, until) = reader(&way(&r), 44_100).needs(t(a, 48_000), t(b, 48_000)).unwrap();
            let from = from.max(0);
            let some = &noise[from as usize * 2..until as usize * 2];
            assert!(reader(&way(&r), 44_100).run(some, from, at(a, b)).unwrap() == whole[a as usize * 2..b as usize * 2], "{a} .. {b}");
        }
        // Cut in each ramp, at frames of 29.97, and in a part without one: the later part begins at the cut.
        for cut in [t(1001 * 37, 30_000), t(1001 * 67, 30_000), t(91, 30), t(1001 * 80, 30_000)] {
            let later: Vec<Ramp> = r.iter().map(|r| Ramp { at: r.at.minus(cut).unwrap(), ..*r }).collect();
            let first = cut.times(Time::int(48_000)).unwrap().ceil();
            let times = (first..first + 2_000).map(|n| t(n, 48_000).minus(cut));
            assert!(reader(&way(&later), 44_100).run(&noise, 0, times).unwrap() == whole[first as usize * 2..(first as usize + 2_000) * 2], "cut at {cut}");
        }
    }

    #[test]
    fn a_long_clip_with_many_ramps_stays_in_step() {
        // Two hours, up and down every five seconds.
        let all: Vec<_> = (0..1_440).map(|i| (t(5 * i + 1, 1), t(7, 10), if i % 2 == 0 { t(3, 2) } else { t(2, 3) })).collect();
        let r = ramps(Time::ZERO, Time::int(1), &all);
        let (w, end) = (way(&r), 7_190);
        let p = w.place(Time::int(end)).unwrap();
        // Added up in small steps, which knows nothing of where a ramp begins.
        let sum: f64 = (0..end * 1_000).map(|n| w.place(t(2 * n + 1, 2_000)).unwrap().speed / 1_000.0).sum();
        println!("after {end} s: {:.9} s, added up {sum:.9} s", p.at as f64 / ONE as f64);
        assert!((p.at as f64 / ONE as f64 - sum).abs() < 1e-5);
    }

    /// What another player of the same project has to come to: slow at 3 s, back up at 6 s. Exact where the speed stays the
    /// same, and inside a ramp rounded to a 705600000th of a second.
    #[test]
    fn the_places_of_the_example_are_these() {
        let r = ramps(Time::ZERO, Time::int(1), &[(t(3, 1), t(1, 1), t(1, 4)), (t(6, 1), t(1, 1), t(1, 1))]);
        assert_eq!((r[0].from, r[1].from), (t(3, 1), t(33, 8)));
        let w = way(&r);
        let table = [
            ((0, 1), (0, 1)),
            ((3, 2), (3, 2)),
            ((3, 1), (3, 1)),
            ((31, 10), (247943, 80000)),
            ((7, 2), (439, 128)),
            ((39, 10), (287943, 80000)),
            ((4, 1), (29, 8)),
            ((5, 1), (31, 8)),
            ((6, 1), (33, 8)),
            ((25, 4), (740483789, 176400000)),
            ((13, 2), (553, 128)),
            ((7, 1), (19, 4)),
            ((8, 1), (23, 4)),
            ((33, 4), (6, 1)),
        ];
        for ((n, d), (source, parts)) in table {
            let (into, source) = (t(n, d), t(source, parts));
            assert_eq!(w.source(into).unwrap(), source, "at {into}");
            // And back, to the microsecond before it at most.
            let back = into.minus(w.when(source).unwrap()).unwrap();
            assert!(!back.is_negative() && back <= t(1, 500_000), "{into}: {back} off");
        }
        assert_eq!(w.speeds(Time::ZERO, Time::int(3)).unwrap(), (t(1, 1), t(1, 1)));
        assert_eq!(w.speeds(t(9, 2), t(5, 1)).unwrap(), (t(1, 4), t(1, 4)));
        assert_eq!(w.speeds(Time::ZERO, t(33, 4)).unwrap(), (t(1, 4), t(1, 1)));
    }

    /// Numbers too large for the short way are divided to the same bits.
    #[test]
    fn large_fractions_are_worked_out_a_bit_at_a_time() {
        for (n, d) in [(1i128, 3i128), (-7, 9), (22, 7), (5, 8)] {
            let by = 1i128 << 90;
            assert_eq!(fixed(n * by, d * by).unwrap(), fixed(n, d).unwrap(), "{n} / {d}");
        }
    }

    /// What a minute costs: `cargo test --release ramp -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn time_of_a_minute() {
        let source = tone(440.0, 48_000, 250.0);
        for (name, to) in [("1/4", t(1, 4)), ("3/2", t(3, 2)), ("4", Time::int(4))] {
            let r = ramps(Time::ZERO, Time::int(1), &[(t(1, 1), t(1, 1), to)]);
            let start = std::time::Instant::now();
            reader(&way(&r), 48_000).run(&source, 0, at(0, 50 * 48_000)).unwrap();
            let all = start.elapsed().as_secs_f64();
            let (w, start) = (way(&r), std::time::Instant::now());
            let sum: f64 = at(0, 50 * 48_000).map(|t| w.place(t.unwrap()).unwrap().speed).sum();
            println!("50 s to speed {name}: {all:.2} s, of it the places {:.2} s ({sum:.0})", start.elapsed().as_secs_f64());
        }
    }
}
