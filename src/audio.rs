//! Sound arithmetic that needs no file: the level of a sample under a gain,
//! loudness and peak measurement, and the `.wav` a mix is written to.
//!
//! Everything here is a pure function of its samples, so a preview of a few
//! samples and a render of the whole programme agree sample for sample.

use crate::contract::{KeyEase, KeyValue, Keyframe, Levels, Result, Time, GAIN_DB};

/// Decibels to an amplitude factor.
pub fn amplitude(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// Amplitude to decibels. `None` for silence.
pub fn decibels(amplitude: f64) -> Option<f64> {
    (amplitude > 0.0).then(|| 20.0 * amplitude.log10())
}

/// A level change resolved to output samples: `first .. end` at `factor`,
/// reached and left over `ramp` samples. For part of a change a cut divided,
/// `whole` is the samples the whole change covers, which the ramps are
/// measured from; only `first .. end` changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub first: i64,
    pub end: i64,
    pub factor: f64,
    pub ramp: i64,
    pub whole: Option<(i64, i64)>,
}

impl Shape {
    /// What sample `n` is multiplied by. 1 outside `first .. end`.
    ///
    /// With a ramp of `r` samples the weight of the change climbs in `r + 1`
    /// equal steps: the first sample inside is already one step in, and the
    /// last sample inside is one step from leaving. A ramp of 0 is a step.
    pub fn at(&self, n: i64) -> f64 {
        if n < self.first || n >= self.end {
            return 1.0;
        }
        let (first, end) = self.whole.unwrap_or((self.first, self.end));
        let steps = (self.ramp + 1) as f64;
        let weight = (((n - first + 1).min(end - n)) as f64 / steps).min(1.0);
        1.0 + (self.factor - 1.0) * weight
    }
}

/// A clip's fades resolved to output samples: the clip covers `first .. end`,
/// under full level for `fade_in` samples at the start and `fade_out` at the end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fades {
    pub first: i64,
    pub end: i64,
    pub fade_in: i64,
    pub fade_out: i64,
}

impl Fades {
    /// What sample `n` of the clip is multiplied by. A fade of `k` samples
    /// climbs in `k + 1` equal steps, so its first sample is one step up
    /// from silence and the sample after it is at full level.
    pub fn at(&self, n: i64) -> f64 {
        let step = |into: i64, length: i64| if into < length { (into + 1) as f64 / (length + 1) as f64 } else { 1.0 };
        step(n - self.first, self.fade_in) * step(self.end - 1 - n, self.fade_out)
    }

    /// The samples the fades touch: `first .. first + fade_in` and `end - fade_out .. end`.
    pub fn touched(&self) -> [(i64, i64); 2] {
        [(self.first, (self.first + self.fade_in).min(self.end)), ((self.end - self.fade_out).max(self.first), self.end)]
    }
}

/// One clip a track ducks under, resolved to output samples: the track is
/// at `factor` over `first .. end`, falls there over the `attack` samples
/// before and comes back over the `recovery` samples after.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Duck {
    pub first: i64,
    pub end: i64,
    pub factor: f64,
    pub attack: i64,
    pub recovery: i64,
}

impl Duck {
    /// What sample `n` of the ducking track is multiplied by. Exactly 1
    /// outside [`Duck::touched`]. A ramp of `r` samples moves in `r + 1`
    /// equal steps: the last sample of the fall is one step above the
    /// bottom, and the last sample of the return is one step below full.
    pub fn at(&self, n: i64) -> f64 {
        let weight = if n < self.first {
            (n - (self.first - self.attack) + 1).max(0) as f64 / (self.attack + 1) as f64
        } else if n < self.end {
            1.0
        } else {
            (self.end + self.recovery - n).max(0) as f64 / (self.recovery + 1) as f64
        };
        if weight == 0.0 {
            1.0
        } else {
            1.0 + (self.factor - 1.0) * weight
        }
    }

    /// The samples the duck changes: `first - attack .. end + recovery`.
    pub fn touched(&self) -> (i64, i64) {
        (self.first - self.attack, self.end + self.recovery)
    }
}

/// A clip's level keys resolved to output samples. A key can fall between
/// samples; each sample takes the level at its own instant, worked out from
/// its index alone and with `+ - * /`, so it is the same bits in any range,
/// on both sides of a cut and on every machine.
pub struct Envelope {
    /// Where each key is, in samples of the timeline, its decibels and its easing.
    keys: Vec<(f64, f64, KeyEase)>,
}

impl Envelope {
    /// Of a clip that starts at `start`. `None` when there are no keys.
    pub fn new(keys: &[Keyframe], start: Time, rate: u32) -> Result<Option<Envelope>> {
        let keys = keys.iter().filter_map(|k| if let KeyValue::Number(db) = k.value { Some((k, db)) } else { None });
        let keys = keys.map(|(k, db)| Ok((start.plus(k.at)?.times(Time::int(rate as i64))?.as_f64(), db, k.ease))).collect::<Result<Vec<_>>>()?;
        Ok((!keys.is_empty()).then_some(Envelope { keys }))
    }

    /// The level of sample `n` in decibels: held before the first key and
    /// after the last. An easing that runs past a key stays in [`GAIN_DB`].
    pub fn db(&self, n: i64) -> f64 {
        let n = n as f64;
        let after = self.keys.partition_point(|k| k.0 <= n);
        if after == 0 {
            return self.keys[0].1;
        }
        let (at, from, _) = self.keys[after - 1];
        let Some(&(until, to, ease)) = self.keys.get(after) else { return from };
        if from == to && matches!(ease, KeyEase::Linear) {
            return from;
        }
        (from + (to - from) * ease.weight((n - at) / (until - at))).clamp(GAIN_DB.0, GAIN_DB.1)
    }

    /// What samples `first .. end` are multiplied by.
    pub fn factors(&self, first: i64, end: i64) -> Vec<f64> {
        let mut last = (f64::NAN, 1.0);
        (first..end)
            .map(|n| {
                let db = self.db(n);
                if db != last.0 {
                    last = (db, crate::limiter::amplitude(db));
                }
                last.1
            })
            .collect()
    }
}

/// How many samples a ramp of `ramp` seconds takes at `rate`.
pub fn ramp_samples(ramp: Time, rate: u32) -> i64 {
    ramp.times(Time::int(rate as i64)).map(|t| t.floor()).unwrap_or(0).max(0)
}

/// One sample under a factor. A factor of exactly 1 returns the sample itself.
#[inline]
pub fn scaled(sample: f32, factor: f64) -> f32 {
    if factor == 1.0 {
        sample
    } else {
        (sample as f64 * factor) as f32
    }
}

// ------------------------------------------------------------------ measuring

/// A second-order filter section, direct form I, in f64.
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1] - self.a[0] * self.y[0] - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// The two K-weighting sections of ITU-R BS.1770 for any sample rate: a
/// high shelf of about +4 dB above 1.7 kHz and a high-pass at 38 Hz. At
/// 48 kHz these are the coefficients the recommendation prints.
fn k_weighting(rate: f64) -> [Biquad; 2] {
    let pi = std::f64::consts::PI;
    let (f0, gain, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
    let k = (pi * f0 / rate).tan();
    let vh = 10f64.powf(gain / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Biquad { b: [(vh + vb * k / q + k * k) / a0, 2.0 * (k * k - vh) / a0, (vh - vb * k / q + k * k) / a0], a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0], x: [0.0; 2], y: [0.0; 2] };
    let (f0, q) = (38.13547087602444, 0.5003270373238773);
    let k = (pi * f0 / rate).tan();
    let a0 = 1.0 + k / q + k * k;
    let pass = Biquad { b: [1.0, -2.0, 1.0], a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0], x: [0.0; 2], y: [0.0; 2] };
    [shelf, pass]
}

fn lufs(mean_square: f64) -> f64 {
    -0.691 + 10.0 * mean_square.log10()
}

/// Integrated loudness of interleaved stereo, in LUFS: BS.1770-4 with both
/// channels weighted 1. `None` when no 400 ms block passes the gates.
pub fn integrated_lufs(pcm: &[f32], rate: u32) -> Option<f64> {
    let frames = pcm.len() / 2;
    let (block, step) = (rate as usize * 2 / 5, rate as usize / 10);
    if block == 0 || step == 0 || frames < block {
        return None;
    }
    // Energy of both weighted channels per 100 ms step; a block is four of them.
    let mut steps = vec![0f64; frames / step];
    let mut filters = [k_weighting(rate as f64), k_weighting(rate as f64)];
    for (i, frame) in pcm.chunks_exact(2).enumerate().take(steps.len() * step) {
        let mut energy = 0.0;
        for (channel, filter) in filters.iter_mut().enumerate() {
            let shelved = filter[0].run(frame[channel] as f64);
            let y = filter[1].run(shelved);
            energy += y * y;
        }
        steps[i / step] += energy;
    }
    let blocks: Vec<f64> = steps.windows(4).map(|w| w.iter().sum::<f64>() / block as f64).collect();
    let mean = |over: &[f64]| over.iter().sum::<f64>() / over.len() as f64;
    let loud: Vec<f64> = blocks.iter().copied().filter(|z| *z > 0.0 && lufs(*z) > -70.0).collect();
    if loud.is_empty() {
        return None;
    }
    let relative = lufs(mean(&loud)) - 10.0;
    let kept: Vec<f64> = loud.iter().copied().filter(|z| lufs(*z) > relative).collect();
    (!kept.is_empty()).then(|| lufs(mean(&kept)))
}

/// Taps on each side of a point that the peak estimate reads. With the
/// window below, the estimate is flat to within 0.01 dB up to 0.44 of the
/// sample rate (21 kHz at 48 kHz).
const REACH: usize = 24;
/// Samples whose loudest is found once, to pass over quiet stretches.
const STRETCH: usize = 64;

/// The three sets of weights that estimate the signal a quarter, a half and
/// three quarters of the way to the next sample: a sinc under a Kaiser window.
fn between() -> [[f64; 2 * REACH]; 3] {
    let pi = std::f64::consts::PI;
    // Zeroth-order modified Bessel function, by its series.
    let bessel = |x: f64| {
        let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
        while term > 1e-12 * sum {
            term *= (x / (2.0 * k)) * (x / (2.0 * k));
            sum += term;
            k += 1.0;
        }
        sum
    };
    let beta = 8.0;
    let mut out = [[0f64; 2 * REACH]; 3];
    for (phase, weights) in out.iter_mut().enumerate() {
        let fraction = (phase + 1) as f64 / 4.0;
        for (tap, weight) in weights.iter_mut().enumerate() {
            // Tap `tap` reads the sample at offset `tap - (REACH - 1)` from the one before the point.
            let x = fraction - (tap as f64 - (REACH as f64 - 1.0));
            let sinc = if x == 0.0 { 1.0 } else { (pi * x).sin() / (pi * x) };
            let position = x / REACH as f64;
            let window = if position.abs() >= 1.0 { 0.0 } else { bessel(beta * (1.0 - position * position).sqrt()) / bessel(beta) };
            *weight = sinc * window;
        }
        let sum: f64 = weights.iter().sum();
        weights.iter_mut().for_each(|w| *w /= sum);
    }
    out
}

/// The highest sample and the highest level between samples, as amplitudes.
/// Samples before and after the buffer count as silence.
///
/// The level between samples is estimated at four times the sample rate, as
/// ITU-R BS.1770 describes. A stretch is passed over only when no point in
/// it could reach the peak already found: a point is a weighted sum of the
/// samples around it, so it is never more than the sum of the weights'
/// sizes times the loudest of those samples.
pub fn peaks(pcm: &[f32]) -> (f64, f64) {
    let frames = pcm.len() / 2;
    let weights = between();
    let most = weights.iter().map(|phase| phase.iter().map(|w| w.abs()).sum::<f64>()).fold(0f64, f64::max);
    let sample = pcm[..frames * 2].iter().fold(0f64, |m, v| m.max((*v as f64).abs()));
    // The work is shared between threads by stretch. Each starts from the
    // highest sample, which every thread's answer is at least, and the
    // result is the highest any of them found: the same number however the
    // work is shared.
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
    let mut truth = sample;
    // One channel at a time, with silence on both sides so every point has all its taps.
    let mut channel = vec![0f64; frames + 2 * REACH];
    for side in 0..2 {
        for (i, frame) in pcm.chunks_exact(2).enumerate() {
            channel[REACH + i] = frame[side] as f64;
        }
        let loudest: Vec<f64> = channel[REACH..REACH + frames].chunks(STRETCH).map(|c| c.iter().fold(0f64, |m, v| m.max(v.abs()))).collect();
        let (channel, loudest, weights) = (&channel, &loudest, &weights);
        let share = loudest.len().div_ceil(workers).max(1);
        let found = std::thread::scope(|scope| {
            let running: Vec<_> = (0..loudest.len())
                .step_by(share)
                .map(|first| {
                    scope.spawn(move || {
                        let mut truth = sample;
                        for stretch in first..(first + share).min(loudest.len()) {
                            // The taps of a point in this stretch reach no further than the stretches beside it.
                            let around = loudest[stretch].max(if stretch > 0 { loudest[stretch - 1] } else { 0.0 }).max(loudest.get(stretch + 1).copied().unwrap_or(0.0));
                            if around * most <= truth {
                                continue;
                            }
                            for i in stretch * STRETCH..((stretch + 1) * STRETCH).min(frames) {
                                // The point after sample i reads samples i - (REACH - 1) ..= i + REACH.
                                let taps = &channel[i + 1..i + 1 + 2 * REACH];
                                for phase in weights {
                                    let value: f64 = phase.iter().zip(taps).map(|(w, v)| w * v).sum();
                                    truth = truth.max(value.abs());
                                }
                            }
                        }
                        truth
                    })
                })
                .collect();
            running.into_iter().map(|thread| thread.join().expect("a peak worker does not panic")).fold(sample, f64::max)
        });
        truth = truth.max(found);
    }
    (sample, truth)
}

pub fn levels(pcm: &[f32], rate: u32) -> Levels {
    let (sample, truth) = peaks(pcm);
    Levels { integrated_lufs: integrated_lufs(pcm, rate), true_peak_dbtp: decibels(truth), sample_peak_dbfs: decibels(sample) }
}

// ------------------------------------------------------------------ files

/// A 32-bit float stereo WAV file holding `pcm` exactly: a 58-byte header
/// (`fmt ` of 18 bytes, `fact`, `data`) and the samples, little-endian.
/// The samples as interleaved 32-bit little-endian floats: the data of a
/// `.wav` this engine writes, without its header.
pub fn pcm_bytes(pcm: &[f32]) -> Vec<u8> {
    pcm.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// Standard base64 (RFC 4648 section 4), padded, with no line breaks.
pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub fn wav(pcm: &[f32], rate: u32) -> Vec<u8> {
    let data = (pcm.len() * 4) as u32;
    let mut out = Vec::with_capacity(WAV_HEADER + pcm.len() * 4);
    out.extend(b"RIFF");
    out.extend((WAV_HEADER as u32 - 8 + data).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(18u32.to_le_bytes());
    out.extend(3u16.to_le_bytes()); // IEEE float
    out.extend(2u16.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * 8).to_le_bytes());
    out.extend(8u16.to_le_bytes());
    out.extend(32u16.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out.extend(b"fact");
    out.extend(4u32.to_le_bytes());
    out.extend((pcm.len() as u32 / 2).to_le_bytes());
    out.extend(b"data");
    out.extend(data.to_le_bytes());
    for v in pcm {
        out.extend(v.to_le_bytes());
    }
    out
}

/// Bytes before the samples in a file written by [`wav`].
pub const WAV_HEADER: usize = 58;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_is_the_standard_padded_form() {
        // RFC 4648 section 10.
        for (plain, coded) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(plain.as_bytes()), coded);
        }
        assert_eq!(base64(&[0xfb, 0xff, 0xbf]), "+/+/");
        assert_eq!(pcm_bytes(&[1.0, -0.5]), [0, 0, 128, 63, 0, 0, 0, 191]);
    }

    fn tone(frequency: f64, amplitude: f64, seconds: f64, rate: u32) -> Vec<f32> {
        (0..(seconds * rate as f64) as usize).flat_map(|n| [(amplitude * (2.0 * std::f64::consts::PI * frequency * n as f64 / rate as f64).sin()) as f32; 2]).collect()
    }

    /// BS.1770 fixes its own scale: a 997 Hz sine at full scale in one channel
    /// reads -3.01 LKFS, so the same sine in both reads 0.00, at -23 dBFS in
    /// both reads -23.0, and at -23 dBFS in one reads -26.01.
    #[test]
    fn loudness_is_on_the_scale_of_the_recommendation() {
        let stereo = tone(997.0, amplitude(-23.0), 5.0, 48000);
        assert!((integrated_lufs(&stereo, 48000).unwrap() - -23.0).abs() < 0.02, "{:?}", integrated_lufs(&stereo, 48000));
        let left: Vec<f32> = stereo.chunks_exact(2).flat_map(|f| [f[0], 0.0]).collect();
        assert!((integrated_lufs(&left, 48000).unwrap() - (-23.0 - 3.01)).abs() < 0.02);
        // Another sample rate uses other coefficients for the same curve.
        let slower = tone(997.0, amplitude(-23.0), 5.0, 44100);
        assert!((integrated_lufs(&slower, 44100).unwrap() - -23.0).abs() < 0.02);
        // A level shifts loudness by the same number of LU.
        let louder: Vec<f32> = stereo.iter().map(|v| scaled(*v, amplitude(6.0))).collect();
        assert!((integrated_lufs(&louder, 48000).unwrap() - integrated_lufs(&stereo, 48000).unwrap() - 6.0).abs() < 1e-4);
        assert_eq!(integrated_lufs(&vec![0.0; 96000], 48000), None);
        assert_eq!(integrated_lufs(&stereo[..2000], 48000), None, "shorter than one block");
    }

    /// The gates: silence does not dilute a programme, and a passage more
    /// than 10 LU under the rest is left out. The three blocks that straddle
    /// the change are partly loud and pass the gate, which is worth 0.11 LU here.
    #[test]
    fn quiet_passages_are_gated() {
        let loud = tone(997.0, amplitude(-20.0), 6.0, 48000);
        let alone = integrated_lufs(&loud, 48000).unwrap();
        let mut padded = loud.clone();
        padded.extend(vec![0f32; 48000 * 2 * 6]);
        assert!((integrated_lufs(&padded, 48000).unwrap() - alone).abs() < 0.15);
        let mut with_quiet = loud.clone();
        with_quiet.extend(tone(997.0, amplitude(-45.0), 6.0, 48000));
        assert!((integrated_lufs(&with_quiet, 48000).unwrap() - alone).abs() < 0.15);
        // 6 LU under is inside the gate and counts: the mean of the two energies.
        let mut with_softer = loud.clone();
        with_softer.extend(tone(997.0, amplitude(-26.0), 6.0, 48000));
        let expected = alone + 10.0 * ((1.0 + 10f64.powf(-0.6)) / 2.0).log10();
        assert!((integrated_lufs(&with_softer, 48000).unwrap() - expected).abs() < 0.1);
    }

    /// A sine at a quarter of the sample rate, sampled 45 degrees off its
    /// crests, never shows a sample above 0.707 of its height. It swells and
    /// fades, because a tone that starts at full height really does overshoot.
    #[test]
    fn the_true_peak_is_found_between_samples() {
        let swell = |n: i32| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * (n as f64 + 0.5) / 4800.0).cos();
        let pcm: Vec<f32> = (0..4800).flat_map(|n| [(0.5 * swell(n) * (std::f64::consts::PI * (n as f64 / 2.0 + 0.25)).sin()) as f32; 2]).collect();
        let (sample, truth) = peaks(&pcm);
        assert!((sample - 0.5 * 0.5f64.sqrt()).abs() < 1e-4);
        assert!((truth - 0.5).abs() < 0.001, "{truth}");
        let (sample, truth) = peaks(&tone(100.0, 0.25, 0.5, 48000));
        assert!((sample - 0.25).abs() < 1e-4 && (truth - 0.25).abs() < 1e-3, "a slow sine peaks at its samples: {sample} {truth}");
        assert_eq!(peaks(&[]), (0.0, 0.0));
    }

    /// Every point, with nothing passed over, for comparison.
    fn every_point(pcm: &[f32]) -> f64 {
        let (frames, weights, mut truth) = (pcm.len() / 2, between(), 0f64);
        for side in 0..2 {
            let at = |i: isize| if i < 0 || i as usize >= frames { 0.0 } else { pcm[i as usize * 2 + side] as f64 };
            for i in 0..frames as isize {
                truth = truth.max(at(i).abs());
                for phase in &weights {
                    truth = truth.max(phase.iter().enumerate().map(|(tap, w)| w * at(i + tap as isize - (REACH as isize - 1))).sum::<f64>().abs());
                }
            }
        }
        truth
    }

    /// Passing over quiet stretches never loses a peak: a burst near half
    /// the sample rate after a loud low tone, whose crests fall between
    /// samples that are all small, and noise, read the same as every point.
    #[test]
    fn no_peak_is_passed_over() {
        let pi = std::f64::consts::PI;
        let mut pcm = tone(100.0, 0.5, 0.05, 48000);
        pcm.extend((0..2000).flat_map(|n| [(0.9 * (2.0 * pi * 19200.0 * n as f64 / 48000.0 + 0.3).sin() * (pi * n as f64 / 2000.0).sin()) as f32; 2]));
        pcm.extend(tone(23000.0, 0.8, 0.02, 48000));
        let mut seed = 7u32;
        pcm.extend((0..6000).map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / (1 << 23) as f32 - 1.0
        }));
        let (sample, truth) = peaks(&pcm);
        assert_eq!(truth, every_point(&pcm));
        assert!(truth > sample);
        // A tone at 0.41 of the sample rate reads its height to a hundredth of a decibel.
        let steady: Vec<f32> = (0..9600).flat_map(|n| [(0.5 * (2.0 * pi * 0.41 * n as f64 + 0.1).sin() * (0.5 - 0.5 * (2.0 * pi * (n as f64 + 0.5) / 9600.0).cos())) as f32; 2]).collect();
        assert!((decibels(peaks(&steady).1).unwrap() - decibels(0.5).unwrap()).abs() < 0.01, "{:?}", peaks(&steady));
    }

    #[test]
    fn a_gain_shape_is_one_outside_and_ramps_inside() {
        let step = Shape { first: 10, end: 20, factor: 0.5, ramp: 0, whole: None };
        assert_eq!([9, 10, 19, 20].map(|n| step.at(n)), [1.0, 0.5, 0.5, 1.0]);
        let ramped = Shape { first: 10, end: 20, factor: 0.5, ramp: 3, whole: None };
        assert_eq!([9, 10, 11, 12, 13, 15, 16, 17, 18, 19, 20].map(|n| ramped.at(n)), [1.0, 0.875, 0.75, 0.625, 0.5, 0.5, 0.5, 0.625, 0.75, 0.875, 1.0]);
        assert_eq!(scaled(0.3, 1.0).to_bits(), 0.3f32.to_bits());
        assert_eq!(ramp_samples(Time::new(1, 100).unwrap(), 48000), 480);
        let bytes = wav(&[0.5, -0.5, 0.25, 0.0], 48000);
        assert_eq!((bytes.len(), &bytes[..4], &bytes[WAV_HEADER..WAV_HEADER + 4]), (WAV_HEADER + 16, &b"RIFF"[..], &0.5f32.to_le_bytes()[..]));
    }

    #[test]
    fn a_level_moves_in_decibels_from_key_to_key() {
        let t = |n, d| Time::new(n, d).unwrap();
        let key = |at, db, ease| Keyframe { at, value: KeyValue::Number(db), ease };
        let keys = [key(t(1, 100), -20.0, KeyEase::Linear), key(t(3, 100), 0.0, KeyEase::Linear), key(t(5, 100), -120.0, KeyEase::Spring)];
        let e = Envelope::new(&keys, Time::int(2), 1000).unwrap().unwrap();
        assert_eq!([2000, 2010, 2015, 2020, 2030, 2050, 9000].map(|n| e.db(n)), [-20.0, -20.0, -15.0, -10.0, 0.0, -120.0, -120.0]);
        assert!((2030..2050).all(|n| (GAIN_DB.0..=GAIN_DB.1).contains(&e.db(n))));
        let all = e.factors(2000, 2060);
        assert!((all[20] - amplitude(-10.0)).abs() < 1e-15 && all[30] == 1.0);
        assert_eq!(all[17..41], e.factors(2017, 2041));
        // Bits, not tolerances: the same on every machine.
        assert_eq!([all[13], all[37]].map(f64::to_bits), [4594257223138223322, 4517329193108106638]);
        // A key between samples is where it is, not on one of them.
        let between = Envelope::new(&[key(Time::ZERO, 0.0, KeyEase::Linear), key(t(3, 2000), -3.0, KeyEase::Linear)], Time::ZERO, 1000).unwrap().unwrap();
        assert_eq!([0, 1, 2].map(|n| between.db(n)), [0.0, -2.0, -3.0]);
        assert!(Envelope::new(&[], Time::ZERO, 1000).unwrap().is_none());
    }
}
