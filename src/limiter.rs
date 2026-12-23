//! The true-peak limiter of a finished mix.
//!
//! It brings a mix to a loudness and takes down only the moments that would
//! pass the ceiling. The level is found by trying it: each try limits the
//! whole mix and measures what came out.
//!
//! How far a sample is taken down depends on the peaks near it: a peak is
//! held for [`HOLD`] after it and let go over [`RELEASE`], and the way down is
//! smoothed over the [`AHEAD`] before it, so that it is all the way down when
//! the peak comes. Both sides of the stereo picture move together.
//!
//! The same mix gives the same bits on every machine: peaks are found with
//! weights made from `+ - * /` and the square root alone, how far a sample is
//! taken down is counted in whole numbers, and the level is a whole number
//! of hundredths of a decibel.

use std::collections::VecDeque;

use crate::audio::{decibels, integrated_lufs, scaled};
use crate::contract::Levels;
use crate::resample::{bessel_i0, sin_pi};

/// How long before a peak the level starts down, how long it is held after,
/// and how fast it then comes back, in thousandths of a second.
const AHEAD: usize = 5;
const HOLD: usize = 10;
const RELEASE: usize = 100;
/// The most a moment is taken down, and the most on average over 400 ms, in
/// decibels. Past either the limiter itself is heard, so it stops there.
pub const DEEPEST_DB: f64 = 12.0;
pub const SUSTAINED_DB: f64 = 4.0;
/// How near the loudness comes to the target, in LU.
const NEAR: f64 = 0.05;

/// Samples on each side of a point that its level is worked out from.
const REACH: usize = 24;
/// Samples passed over at once where nothing can reach the floor.
const STRETCH: usize = 64;
/// All of a sample, in the whole numbers a reduction is counted in.
const ONE: u64 = 1 << 30;
/// Thousandths of a second in one of the steps the whole is summed up by.
const STEP: usize = 100;

/// Decibels to an amplitude factor, the same bits on every machine.
pub fn amplitude(db: f64) -> f64 {
    let x = db / 20.0 * std::f64::consts::LOG2_10;
    let whole = x.floor().clamp(-1000.0, 1000.0);
    let y = (x - whole) * std::f64::consts::LN_2;
    let (mut term, mut sum) = (1.0, 1.0);
    for n in 1..=20 {
        term *= y / n as f64;
        sum += term;
    }
    sum * f64::from_bits(((1023 + whole as i64) as u64) << 52)
}

/// The level of a mix at its samples and at three points between each two,
/// as [`crate::audio::peaks`] estimates it.
pub struct Meter {
    weights: [[f64; 2 * REACH]; 3],
    /// The most a point can be, for a loudest sample of 1.
    most: f64,
}

impl Meter {
    pub fn new() -> Meter {
        let beta = 8.0;
        let mut weights = [[0f64; 2 * REACH]; 3];
        for (phase, row) in weights.iter_mut().enumerate() {
            for (tap, weight) in row.iter_mut().enumerate() {
                // Quarters of a sample from the point to the sample this tap reads.
                let q = phase as i64 + 1 - 4 * (tap as i64 - (REACH as i64 - 1));
                let x = q as f64 / 4.0;
                let position = x / REACH as f64;
                let window = if position.abs() >= 1.0 { 0.0 } else { bessel_i0(beta * (1.0 - position * position).sqrt()) };
                *weight = sin_pi(q, 4) / (std::f64::consts::PI * x) * window;
            }
            let sum: f64 = row.iter().sum();
            row.iter_mut().for_each(|w| *w /= sum);
        }
        let most = weights.iter().map(|row| row.iter().map(|w| w.abs()).sum::<f64>()).fold(1.0, f64::max);
        Meter { weights, most }
    }

    /// The samples from which the way to the next one goes over `floor` on
    /// either side, in order, and how high.
    pub fn over(&self, pcm: &[f32], floor: f64) -> Vec<(u32, f64)> {
        let frames = pcm.len() / 2;
        let pcm = &pcm[..frames * 2];
        let loudest: Vec<f32> = pcm.chunks(STRETCH * 2).map(|c| c.iter().fold(0f32, |m, v| m.max(v.abs()))).collect();
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
        let share = loudest.len().div_ceil(workers).max(1);
        let loudest = &loudest;
        let scan = |first: usize| {
            let mut out = Vec::new();
            // The stretch and the samples its points read on both sides, silence past the ends.
            let mut near = [[0f64; STRETCH + 2 * REACH]; 2];
            for stretch in first..(first + share).min(loudest.len()) {
                let beside = |i: Option<usize>| i.and_then(|i| loudest.get(i)).copied().unwrap_or(0.0);
                let around = loudest[stretch].max(beside(stretch.checked_sub(1))).max(beside(Some(stretch + 1)));
                if around as f64 * self.most <= floor {
                    continue;
                }
                let from = stretch * STRETCH;
                for (side, near) in near.iter_mut().enumerate() {
                    for (i, v) in near.iter_mut().enumerate() {
                        *v = (from + i).checked_sub(REACH).and_then(|n| pcm.get(n * 2 + side)).map_or(0.0, |v| *v as f64);
                    }
                }
                for i in 0..STRETCH.min(frames - from) {
                    let mut high = 0f64;
                    for near in &near {
                        high = high.max(near[REACH + i].abs());
                        let taps = &near[i + 1..i + 1 + 2 * REACH];
                        for row in &self.weights {
                            high = high.max(row.iter().zip(taps).map(|(w, v)| w * v).sum::<f64>().abs());
                        }
                    }
                    if high > floor {
                        out.push(((from + i) as u32, high));
                    }
                }
            }
            out
        };
        let scan = &scan;
        std::thread::scope(|scope| {
            let running: Vec<_> = (0..loudest.len()).step_by(share).map(|first| scope.spawn(move || scan(first))).collect();
            running.into_iter().flat_map(|thread| thread.join().expect("a peak worker does not panic")).collect()
        })
    }

    /// The highest level of a mix, as an amplitude.
    pub fn highest(&self, pcm: &[f32]) -> f64 {
        let sample = highest_sample(pcm);
        self.over(pcm, sample).iter().fold(sample, |m, (_, v)| m.max(*v))
    }
}

fn highest_sample(pcm: &[f32]) -> f64 {
    pcm.iter().fold(0f32, |m, v| m.max(v.abs())) as f64
}

/// How far down each sample goes, for `each(sample, of ONE)`, those that stay
/// as they are left out. `over` holds every point that can pass `ceiling` at
/// `gain`.
fn reductions(over: &[(u32, f64)], gain: f64, ceiling: f64, frames: usize, rate: u32, mut each: impl FnMut(usize, u64)) {
    let ms = |n: usize| n * rate as usize / 1000;
    // Smoothing is two running means one after the other, `width` samples each.
    let width = (ms(AHEAD) / 2).max(1);
    let (tail, hold, release) = (2 * width - 2, ms(HOLD).max(2 * width - 2), ms(RELEASE).max(1) as u64);
    let need = |level: f64| ((1.0 - ceiling / (gain * level)).max(0.0) * ONE as f64).ceil() as u64;
    let (mut held, mut level): (VecDeque<(usize, u64)>, u64) = (VecDeque::new(), 0);
    let (mut once, mut twice) = ((vec![0u64; width], 0u64), (vec![0u64; width], 0u64));
    let (mut next, mut before, mut m) = (0, 0, 0);
    while m < frames + tail {
        // A point between two samples takes both down.
        let here = match over.get(next) {
            Some((at, high)) if *at as usize == m => {
                next += 1;
                need(*high)
            }
            _ => 0,
        };
        let wanted = here.max(before);
        before = here;
        if held.front().is_some_and(|(at, _)| at + hold < m) {
            held.pop_front();
        }
        if wanted > 0 {
            while held.back().is_some_and(|(_, w)| *w <= wanted) {
                held.pop_back();
            }
            held.push_back((m, wanted));
        }
        level = level.saturating_sub((level + ONE / 50) / release + 1).max(held.front().map_or(0, |(_, w)| *w));
        once.1 = once.1 + level - std::mem::replace(&mut once.0[m % width], level);
        twice.1 = twice.1 + once.1 - std::mem::replace(&mut twice.0[m % width], once.1);
        if twice.1 > 0 && m >= tail && m - tail < frames {
            each(m - tail, twice.1.div_ceil((width * width) as u64));
        }
        m += 1;
        if level == 0 && twice.1 == 0 && once.1 == 0 && before == 0 && held.is_empty() {
            match over.get(next) {
                Some((at, _)) => m = m.max(*at as usize),
                None => break,
            }
        }
    }
}

/// A moment the limiter took down: the sample where it went furthest near
/// there, and by how many decibels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub sample: usize,
    pub reduction_db: f64,
}

/// What one try at a level did.
struct Tried {
    lufs: Option<f64>,
    /// For each step of the whole: the sum of the reductions in it, and the
    /// furthest one with its sample.
    steps: Vec<(u64, u64, usize)>,
    step: usize,
}

fn down(reduction: f64) -> f64 {
    -decibels(1.0 - reduction).unwrap_or(f64::NEG_INFINITY)
}

impl Tried {
    /// Where the limiter does more than is let pass, the worst such moment.
    fn heard(&self) -> Option<Place> {
        let worst = self.worst(1).into_iter().next().filter(|p| p.reduction_db > DEEPEST_DB);
        let long = self.steps.windows(4).max_by_key(|w| w.iter().map(|s| s.0).sum::<u64>()).and_then(|w| {
            let mean = w.iter().map(|s| s.0).sum::<u64>() as f64 / (4 * self.step) as f64 / ONE as f64;
            let sample = w.iter().max_by_key(|s| s.1)?.2;
            Some(Place { sample, reduction_db: down(mean) }).filter(|p| p.reduction_db > SUSTAINED_DB)
        });
        worst.or(long)
    }

    /// The moments taken down furthest, half a second or more apart.
    fn worst(&self, most: usize) -> Vec<Place> {
        let mut steps: Vec<_> = self.steps.iter().filter(|s| s.1 > 0).collect();
        steps.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)));
        let mut out: Vec<Place> = Vec::new();
        for s in steps {
            if out.iter().all(|p| p.sample.abs_diff(s.2) >= 5 * self.step) {
                out.push(Place { sample: s.2, reduction_db: down(s.1 as f64 / ONE as f64) });
                if out.len() == most {
                    break;
                }
            }
        }
        out
    }
}

/// A mix brought to a loudness under a ceiling.
pub struct Limited {
    pub pcm: Vec<f32>,
    /// The level before limiting, a whole number of hundredths of a decibel.
    pub gain_db: f64,
    pub result: Levels,
    /// The target is reached.
    pub reached: bool,
    /// Where it was taken down furthest, the worst first. None when no peak was over.
    pub places: Vec<Place>,
    /// Seconds taken down by a decibel or more.
    pub seconds: f64,
    /// What a louder try did to a moment that is too much, when that is why
    /// the target is not reached.
    pub stopped_at: Option<Place>,
}

/// Brings `pcm`, which measures `loudness` LUFS and peaks at `peak` dBTP, to
/// `target` LUFS with nothing over `ceiling_db`. `keep_on` is asked before
/// each try, and an error from it ends the work.
pub fn limit<E>(pcm: &[f32], rate: u32, (loudness, peak): (f64, f64), target: f64, ceiling_db: f64, mut keep_on: impl FnMut() -> Result<(), E>) -> Result<Limited, E> {
    let (meter, frames) = (Meter::new(), pcm.len() / 2);
    let step = (rate as usize * STEP / 1000).max(1);
    let ceiling = amplitude(ceiling_db);
    let mut out = vec![0f32; pcm.len()];
    // The points that can go over, found once for a floor and used for every level it serves.
    let mut over: (f64, Vec<(u32, f64)>) = (f64::INFINITY, Vec::new());
    // `held` is the ceiling the peaks are taken to, a hair under the one asked for.
    let mut attempt = |hundredths: i64, held: f64, out: &mut Vec<f32>| -> Tried {
        let gain = amplitude(hundredths as f64 / 100.0);
        if held / gain < over.0 {
            let floor = held / gain * amplitude(-2.0);
            over = (floor, meter.over(pcm, floor));
        }
        out.iter_mut().zip(pcm).for_each(|(o, v)| *o = scaled(*v, gain));
        let mut steps = vec![(0u64, 0u64, 0usize); frames.div_ceil(step)];
        reductions(&over.1, gain, held, frames, rate, |n, by| {
            let factor = gain * ((ONE - by.min(ONE)) as f64 / ONE as f64);
            out[n * 2] = scaled(pcm[n * 2], factor);
            out[n * 2 + 1] = scaled(pcm[n * 2 + 1], factor);
            let s = &mut steps[n / step];
            s.0 += by;
            if by > s.1 {
                (s.1, s.2) = (by, n);
            }
        });
        Tried { lufs: integrated_lufs(out, rate), steps, step }
    };
    let held = ceiling * (1.0 - 1e-6);
    // `low` is a level that does no harm and is not loud enough yet, `high` one that is too much.
    let mut low = ((ceiling_db - peak) * 100.0).floor() as i64;
    let mut high: Option<i64> = None;
    let mut stopped_at = None;
    let mut at = ((target - loudness) * 100.0).round() as i64;
    for _ in 0..32 {
        keep_on()?;
        let tried = attempt(at, held, &mut out);
        let short = target - tried.lufs.unwrap_or(target);
        let heard = tried.heard();
        if heard.is_none() && short.abs() <= NEAR {
            (low, stopped_at) = (at, None);
            break;
        }
        if heard.is_some() || short < 0.0 {
            // The one that is over the target is no harm: what stops it then is not a moment.
            (high, stopped_at) = (Some(at), heard);
        } else {
            low = at;
        }
        at = match high {
            // Within a tenth of a decibel of what is too much is as loud as it gets.
            Some(high) if high - low <= if stopped_at.is_some() { 10 } else { 1 } => break,
            Some(high) => low + (high - low) / 2,
            // Limiting costs loudness, so a level never gives more than it adds.
            None => at + ((short * 100.0).round() as i64).max(1),
        };
    }
    // The way down is smooth but not flat, so a point between samples can
    // still land a hair over: measure what was made and hold it lower until none does.
    let mut held = held;
    let (tried, truth) = loop {
        keep_on()?;
        let tried = attempt(low, held, &mut out);
        let truth = meter.highest(&out);
        if truth <= ceiling {
            break (tried, truth);
        }
        held *= ceiling / truth * (1.0 - 1e-6);
    };
    let places = tried.worst(5);
    let gain = amplitude(low as f64 / 100.0);
    let mut deep = 0u64;
    let decibel = ((1.0 - amplitude(-1.0)) * ONE as f64) as u64;
    reductions(&over.1, gain, held, frames, rate, |_, by| deep += (by >= decibel) as u64);
    let result = Levels { integrated_lufs: tried.lufs, true_peak_dbtp: decibels(truth), sample_peak_dbfs: decibels(highest_sample(&out)) };
    let reached = tried.lufs.is_some_and(|l| target - l <= 0.1);
    Ok(Limited { gain_db: low as f64 / 100.0, result, reached, places, seconds: deep as f64 / rate as f64, stopped_at: stopped_at.filter(|_| !reached), pcm: out })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{levels, peaks};

    /// A voice of a sort: syllables of a low tone and its overtones, with a
    /// short burst far over the rest at each of `spikes`, in seconds.
    fn voice(seconds: usize, rate: u32, spikes: &[(f64, f64)]) -> Vec<f32> {
        let pi = std::f64::consts::PI;
        (0..seconds * rate as usize)
            .flat_map(|n| {
                let t = n as f64 / rate as f64;
                let word = (0.5 - 0.5 * (2.0 * pi * 3.0 * t).cos()) * if t % 4.0 < 3.2 { 1.0 } else { 0.0 };
                let tone = (2.0 * pi * 140.0 * t).sin() + 0.6 * (2.0 * pi * 280.0 * t + 0.4).sin() + 0.4 * (2.0 * pi * 1130.0 * t).sin();
                let burst: f64 = spikes.iter().map(|(at, high)| if (0.0..0.01).contains(&(t - at)) { high * (pi * (t - at) / 0.01).sin() * (2.0 * pi * 900.0 * t).sin() } else { 0.0 }).sum();
                [(0.08 * word * tone + burst) as f32, (0.07 * word * tone + burst) as f32]
            })
            .collect()
    }

    fn bring(pcm: &[f32], rate: u32, target: f64, ceiling: f64) -> Limited {
        let m = levels(pcm, rate);
        limit::<()>(pcm, rate, (m.integrated_lufs.unwrap(), m.true_peak_dbtp.unwrap()), target, ceiling, || Ok(())).unwrap()
    }

    #[test]
    fn the_exact_amplitude_is_the_amplitude() {
        for db in [-120.0, -14.37, -1.0, 0.0, 0.01, 6.0, 23.99] {
            assert!((amplitude(db) / crate::audio::amplitude(db) - 1.0).abs() < 1e-14, "{db}");
        }
        assert_eq!(amplitude(0.0), 1.0);
    }

    /// The limiter reads the same peaks as the measurement that is reported.
    #[test]
    fn the_meter_agrees_with_the_measurement() {
        let pcm = voice(3, 48000, &[(1.0, 0.9)]);
        assert!((Meter::new().highest(&pcm) / peaks(&pcm).1 - 1.0).abs() < 1e-9);
        assert_eq!(Meter::new().highest(&[]), 0.0);
        // Every point over a floor is found, whatever is passed over.
        let all = Meter::new().over(&pcm, -1.0);
        assert_eq!(all.len(), pcm.len() / 2);
        let some: Vec<_> = all.into_iter().filter(|(_, v)| *v > 0.2).collect();
        assert!(!some.is_empty());
        assert_eq!(Meter::new().over(&pcm, 0.2), some);
    }

    #[test]
    fn a_spiky_voice_reaches_the_target_under_the_ceiling() {
        for rate in [44100, 48000] {
            let pcm = voice(12, rate, &[(2.0, 0.7), (5.5, 0.5), (9.0, 0.6)]);
            let was = levels(&pcm, rate);
            // By level alone it cannot: the bursts are in the way.
            assert!(-1.0 - was.true_peak_dbtp.unwrap() + was.integrated_lufs.unwrap() < -15.0, "{was:?}");
            let made = bring(&pcm, rate, -14.0, -1.0);
            let now = levels(&made.pcm, rate);
            assert!(made.reached && made.stopped_at.is_none(), "{:?} {:?}", made.result, made.places);
            assert!((now.integrated_lufs.unwrap() + 14.0).abs() <= 0.1, "{now:?}");
            assert!(now.true_peak_dbtp.unwrap() <= -1.0 + 1e-9, "{now:?}");
            assert!((made.result.true_peak_dbtp.unwrap() - now.true_peak_dbtp.unwrap()).abs() < 1e-6);
            // The three bursts, the highest first.
            let at: Vec<i64> = made.places.iter().take(3).map(|p| (p.sample as f64 / rate as f64 * 10.0).round() as i64).collect();
            assert_eq!(at, [20, 90, 55], "{:?}", made.places);
            // Far from them it is the source at one level.
            let gain = amplitude(made.gain_db);
            let calm = (rate as usize * 7)..(rate as usize * 8);
            assert!(calm.clone().all(|i| made.pcm[i].to_bits() == scaled(pcm[i], gain).to_bits()));
        }
    }

    /// The way down ends at the peak and starts a few milliseconds before it,
    /// and never moves by more than a little from one sample to the next.
    #[test]
    fn the_level_moves_smoothly_and_only_near_the_peak() {
        let (rate, frames) = (48000, 48000);
        let mut down = vec![0u64; frames];
        reductions(&[(20000, 2.0)], 1.0, 1.0, frames, rate, |n, by| down[n] = by);
        assert_eq!((down[20000], down[20001]), (ONE / 2, ONE / 2));
        let first = down.iter().position(|v| *v > 0).unwrap();
        let last = down.iter().rposition(|v| *v > 0).unwrap();
        assert!((20000 - 240..20000 - 200).contains(&first), "{first}");
        assert!(last < 20000 + 48000 * 45 / 100, "{last}");
        assert!(down.windows(2).all(|w| w[0].abs_diff(w[1]) < ONE / 100));
        // At the very start and end of a mix there is a peak to hold too.
        for at in [0, frames as u32 - 1] {
            let mut there = 0;
            reductions(&[(at, 2.0)], 1.0, 1.0, frames, rate, |n, by| if n == at as usize { there = by });
            assert_eq!(there, ONE / 2);
        }
    }

    /// Asked for more than it can take, it stops where the limiter would be
    /// heard, says where, and still holds the ceiling.
    #[test]
    fn too_much_is_not_done() {
        let pcm = voice(8, 48000, &[(3.0, 1.0)]);
        let made = bring(&pcm, 48000, -5.0, -1.0);
        assert!(!made.reached && made.stopped_at.is_some());
        assert!(made.result.integrated_lufs.unwrap() < -5.1 && made.result.true_peak_dbtp.unwrap() <= -1.0);
        assert!(made.places.iter().all(|p| p.reduction_db <= DEEPEST_DB));
        // And it is louder than level alone gets it.
        let was = levels(&pcm, 48000);
        assert!(made.result.integrated_lufs.unwrap() > was.integrated_lufs.unwrap() - 1.0 - was.true_peak_dbtp.unwrap() + 3.0, "{:?}", made.result);
    }

    /// Bits, not tolerances: the same on every machine. The sound is made
    /// from whole numbers, with no maths library.
    #[test]
    fn the_samples_are_these_bits() {
        let mut seed = 9u32;
        let pcm: Vec<f32> = (0..96000i32)
            .flat_map(|n| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = (seed >> 8) as f32 / (1 << 23) as f32 - 1.0;
                let wave = ((n % 218) - 109).abs() as f32 / 109.0 - 0.5;
                let burst = if n % 24000 < 300 { noise * 0.8 } else { noise * 0.01 };
                [wave * 0.2 + burst, wave * 0.2 - burst * 0.5]
            })
            .collect();
        let made = bring(&pcm, 48000, -18.0, -1.0);
        assert!(made.reached && made.places[0].reduction_db > 3.0, "{:?}", made.places);
        let hash = made.pcm.iter().fold(0xcbf29ce484222325u64, |h, v| (h ^ v.to_bits() as u64).wrapping_mul(0x100000001b3));
        assert_eq!((made.gain_db, hash), (4.34, 14156071407620660630));
    }
}
