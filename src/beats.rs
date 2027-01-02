//! The beats of a piece of music, and where they are sure.
//!
//! Each hundredth of a second gets how much louder every range of pitch has
//! become. Which distances repeat in that says the speed, second by second,
//! and the likeliest row of beats is then looked for in one pass over the
//! whole piece. The same is done with the low, the middle and the high part
//! alone. Ten seconds are sure when the parts find the same beats, and when
//! the beats are clearly stronger than what lies half way between them, or
//! when the beats are as even for a minute as only a machine keeps them.
//!
//! The sound is listened to as it is decoded and is not kept.

use std::f32::consts::PI;

use crate::contract::Result;

/// Version of what is found. Part of the cache key, so a change here never
/// reads beats found the old way.
pub const VERSION: u8 = 1;
/// No more than so much of a file is listened to, in seconds.
pub const LONGEST: usize = 1800;
/// How many seconds are judged at a time.
pub const PART: usize = 10;

/// Steps a second: a beat is known to one of them.
pub const STEPS: usize = 100;
/// Steps between two beats: from 214 to 45 beats a minute.
const NEAR: usize = 28;
const FAR: usize = 133;
const LENGTHS: usize = FAR - NEAR + 1;
/// Ranges of pitch, eight to the octave from 40 Hz.
const BANDS: usize = 64;
const NOTES: usize = 12;
/// Those that a bass drum is in, to 113 Hz.
const DEEP: usize = 12;
/// A sound that begins is louder than so many steps before.
const BEFORE: usize = 3;
/// The usual speed, and how far from it others are, in octaves.
const USUAL: f32 = 105.0;
const SPREAD: f32 = 0.6;
/// Above this speed every second beat is taken.
const FASTEST: f32 = 150.0;
/// How far two rows of beats may be apart and be the same, in steps.
const SAME: usize = 7;

/// What was heard in one [`PART`].
struct Heard {
    /// How much of the beats the parts of the sound have in common, from 0 to 1.
    agree: f32,
    /// How much stronger the beats are than what is between them: in all of the sound, and in the bass drum.
    clear: f32,
    drum: f32,
    beats: Vec<usize>,
}

impl Heard {
    /// By itself. The numbers here and in [`machine`] are from music whose beats were marked by people or known from its notes.
    fn sure(&self) -> bool {
        self.agree >= 0.95 && self.clear >= 1.5 && self.drum >= 0.5
    }

    /// Something in it goes with the beats: a break without any is not sure, however even what is around it.
    fn fits(&self) -> bool {
        self.agree >= 0.5 && self.clear.max(self.drum) >= 0.3
    }
}

/// Whether the parts around one are as even as only a machine or a click keeps them. Then less is enough: no wrong row of
/// beats falls on what is heard so evenly for a minute. A loud drum may stand for all of the sound, where the cymbals lie between.
fn machine(around: &[Heard]) -> bool {
    let mean = |of: fn(&Heard) -> f32| around.iter().map(of).sum::<f32>() / around.len().max(1) as f32;
    let drum = mean(|h| h.drum);
    mean(|h| h.agree) >= 0.5 && drum >= 0.4 && (mean(|h| h.clear) >= 0.3 || drum >= 1.5) && uneven(&around.iter().flat_map(|h| h.beats.iter().copied()).collect::<Vec<_>>()) <= 1.2
}

/// How far beats lie from a row that is quite even, in steps.
fn uneven(beats: &[usize]) -> f64 {
    let mut apart: Vec<usize> = beats.windows(2).map(|w| w[1] - w[0]).collect();
    apart.sort_unstable();
    let Some(usual) = apart.get(apart.len() / 2).filter(|_| beats.len() >= 12) else { return f64::INFINITY };
    // Which beat of the even row each is, then the line through them.
    let mut row = vec![(0.0, beats[0] as f64)];
    for w in beats.windows(2) {
        row.push((row[row.len() - 1].0 + ((w[1] - w[0]) as f64 / *usual as f64).round().max(1.0), w[1] as f64));
    }
    let n = row.len() as f64;
    let (x, y) = (row.iter().map(|p| p.0).sum::<f64>() / n, row.iter().map(|p| p.1).sum::<f64>() / n);
    let slope = row.iter().map(|p| (p.0 - x) * (p.1 - y)).sum::<f64>() / row.iter().map(|p| (p.0 - x).powi(2)).sum::<f64>();
    (row.iter().map(|p| (p.1 - y - slope * (p.0 - x)).powi(2)).sum::<f64>() / n).sqrt()
}

/// What was found in a sound.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// The beats, in steps from the first sample.
    pub beats: Vec<u32>,
    /// Of each [`PART`]: whether the beats in it are sure.
    pub sure: Vec<bool>,
    /// How much was listened to, in steps.
    pub steps: u32,
}

impl Found {
    /// As the cache keeps it: how much was listened to, the count of beats, the beats, then the parts, each number in two halves.
    pub fn kept(&self) -> Vec<i16> {
        let halves = |n: u32| [(n >> 15) as i16, (n & 0x7fff) as i16];
        [self.steps, self.beats.len() as u32].into_iter().chain(self.beats.iter().copied()).flat_map(halves).chain(self.sure.iter().map(|s| *s as i16)).collect()
    }

    pub fn of_kept(kept: &[i16]) -> Option<Found> {
        let whole = |h: &[i16]| (h[0] as u32) << 15 | h[1] as u32;
        let (steps, count) = (whole(kept.get(..2)?), whole(kept.get(2..4)?) as usize);
        let beats = kept.get(4..4 + count * 2)?.chunks_exact(2).map(whole).collect();
        Some(Found { beats, sure: kept[4 + count * 2..].iter().map(|s| *s != 0).collect(), steps })
    }
}

/// A Fourier transform of a length that is a power of two.
struct Fourier {
    turns: Vec<(f32, f32)>,
}

impl Fourier {
    fn new(n: usize) -> Fourier {
        Fourier { turns: (0..n / 2).map(|i| { let a = -2.0 * PI * i as f32 / n as f32; (a.cos(), a.sin()) }).collect() }
    }

    fn run(&self, x: &mut [(f32, f32)]) {
        let n = x.len();
        let mut j = 0;
        for i in 1..n {
            let mut bit = n >> 1;
            while j & bit != 0 {
                j ^= bit;
                bit >>= 1;
            }
            j ^= bit;
            if i < j {
                x.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= n {
            for part in x.chunks_exact_mut(len) {
                let (low, high) = part.split_at_mut(len / 2);
                for (m, (a, b)) in low.iter_mut().zip(high).enumerate() {
                    let w = self.turns[m * (n / len)];
                    let t = (b.0 * w.0 - b.1 * w.1, b.0 * w.1 + b.1 * w.0);
                    *b = (a.0 - t.0, a.1 - t.1);
                    *a = (a.0 + t.0, a.1 + t.1);
                }
            }
            len *= 2;
        }
    }
}

/// Listens to interleaved float samples fed in order.
pub struct Listener {
    rate: usize,
    channels: usize,
    window: Vec<f32>,
    fourier: Fourier,
    /// Which bins of the transform a band is made of: the first, and the share of each.
    bands: Vec<(usize, Vec<f32>)>,
    /// Which of the twelve notes a bin is.
    notes: Vec<Option<usize>>,
    /// Mono sound still needed, and the number of its first sample, counted from half a window before the sound.
    sound: Vec<f32>,
    from: usize,
    fed: usize,
    loudest: f32,
    /// How strong each band and note is, step by step.
    levels: Vec<[f32; BANDS]>,
    tones: Vec<[f32; NOTES]>,
}

impl Listener {
    pub fn new(rate: u32, channels: u32) -> Listener {
        let rate = rate.max(1) as usize;
        // About a tenth of a second, at any rate.
        let n = 1usize << ((rate as f32 / 10.77).log2().round() as u32).clamp(8, 16);
        let hz = rate as f32 / n as f32;
        let edge = |i: usize| 40.0 * 2f32.powf(i as f32 / 8.0) / hz;
        let bands = (0..BANDS).map(|b| {
            let (low, middle, high) = (edge(b), edge(b + 1), edge(b + 2));
            let first = low.floor().max(1.0) as usize;
            let last = (high.ceil() as usize).min(n / 2 - 1);
            let mut shares: Vec<f32> = (first..=last).map(|k| { let k = k as f32; (if k < middle { (k - low) / (middle - low) } else { (high - k) / (high - middle) }).max(0.0) }).collect();
            let all: f32 = shares.iter().sum();
            if all < 0.3 {
                // Narrower than a bin: the nearest. Above what the rate can hold there is nothing.
                let near = middle.round() as usize;
                return if near < n / 2 { (near, vec![1.0]) } else { (0, Vec::new()) };
            }
            shares.iter_mut().for_each(|s| *s /= all);
            (first, shares)
        }).collect();
        let notes = (0..n / 2).map(|k| { let f = k as f32 * hz; (100.0..=2500.0).contains(&f).then(|| ((12.0 * (f / 440.0).log2()).round() as i32).rem_euclid(NOTES as i32) as usize) }).collect();
        Listener {
            rate,
            channels: channels.max(1) as usize,
            window: (0..n).map(|i| (0.5 - 0.5 * (2.0 * PI * i as f32 / n as f32).cos()) * 2048.0 / n as f32).collect(),
            fourier: Fourier::new(n),
            bands,
            notes,
            sound: vec![0.0; n / 2],
            from: 0,
            fed: 0,
            loudest: 0.0,
            levels: Vec::new(),
            tones: Vec::new(),
        }
    }

    /// How many samples have been fed.
    pub fn samples(&self) -> usize {
        self.fed
    }

    /// Whole samples of `channels` interleaved floats.
    pub fn feed(&mut self, interleaved: &[f32]) {
        let scale = 1.0 / self.channels as f32;
        for one in interleaved.chunks_exact(self.channels) {
            // A damaged sample is silence, and one far too loud no louder than sound can be.
            let mono = Some(one.iter().sum::<f32>() * scale).filter(|v| v.is_finite()).unwrap_or(0.0).clamp(-100.0, 100.0);
            self.loudest = self.loudest.max(mono.abs());
            self.sound.push(mono);
            self.fed += 1;
        }
        self.listen(false);
    }

    /// Two steps at a time: one in the real part of the transform, one in the other.
    fn listen(&mut self, all: bool) {
        let n = self.window.len();
        let steps = self.fed * STEPS / self.rate;
        let mut x = vec![(0.0, 0.0); n];
        loop {
            let step = self.levels.len();
            let (a, b) = (step * self.rate / STEPS - self.from, (step + 1) * self.rate / STEPS - self.from);
            if step >= steps || (!all && self.sound.len() < b + n) {
                break;
            }
            let at = |i: usize| self.sound.get(i).copied().unwrap_or(0.0);
            for (k, (x, w)) in x.iter_mut().zip(&self.window).enumerate() {
                *x = (at(a + k) * w, at(b + k) * w);
            }
            self.fourier.run(&mut x);
            for second in [false, true].into_iter().take(steps - step) {
                let size: Vec<f32> = (0..n / 2).map(|k| {
                    let (p, q) = (x[k], x[(n - k) % n]);
                    let (r, i) = if second { ((p.1 + q.1) / 2.0, (q.0 - p.0) / 2.0) } else { ((p.0 + q.0) / 2.0, (p.1 - q.1) / 2.0) };
                    (r * r + i * i).sqrt()
                }).collect();
                self.levels.push(std::array::from_fn(|b| { let (first, shares) = &self.bands[b]; shares.iter().zip(&size[*first..]).map(|(s, v)| s * v).sum() }));
                let mut tones = [0.0; NOTES];
                for (k, note) in self.notes.iter().enumerate().skip(1) {
                    if let Some(note) = note {
                        tones[*note] += size[k];
                    }
                }
                self.tones.push(tones);
            }
        }
        // What no later step needs goes, now and then.
        let done = (self.levels.len() * self.rate / STEPS).saturating_sub(self.from).min(self.sound.len());
        if done > self.rate {
            self.sound.drain(..done);
            self.from += done;
        }
    }

    /// The beats of what was fed. `check` is asked often, and ends it by failing.
    pub fn finish(mut self, check: &dyn Fn(f64) -> Result<()>) -> Result<Found> {
        self.listen(true);
        let Listener { mut levels, tones, loudest, .. } = self;
        let steps = levels.len();
        let parts = steps.div_ceil(PART * STEPS);
        if steps < 2 * PART * STEPS / 5 || loudest <= 0.0 {
            return Ok(Found { beats: Vec::new(), sure: vec![false; parts], steps: steps as u32 });
        }
        // The drum that carries the beat, as loud as it is: in the levels below, a loud one counts little more than a soft one.
        let deep: Vec<f32> = levels.iter().map(|l| l[..DEEP].iter().sum()).collect();
        let drum = even(&(0..steps).map(|t| if t < BEFORE { 0.0 } else { (deep[t] - deep[t - BEFORE]).max(0.0) }).collect::<Vec<f32>>());
        for v in levels.iter_mut().flatten() {
            *v = (1.0 + 20.0 * *v / loudest).ln();
        }
        // All of it, then the low, the middle and the high part.
        let rises = [(0, 64), (0, 16), (16, 40), (40, 64)].map(|(low, high)| even(&rise(&levels, low, high)));
        drop(levels);
        let rows = {
            let mut rows = Vec::new();
            for (i, r) in rises.iter().enumerate() {
                let fits = speeds(r, &|f| check((i as f64 + 0.3 * f) / 4.0))?;
                rows.push(track(r, &fits, &|f| check((i as f64 + 0.3 + 0.7 * f) / 4.0))?);
            }
            rows
        };
        let mut beats = rows[0].clone();
        let mut between = halves(&beats);
        if beats.len() > 16 {
            if speed(&beats) > FASTEST {
                let w = weight(&beats, &rises[1], &tones);
                let sum = |odd: usize| w[..w.len() - 1].iter().skip(odd).step_by(2).sum::<f32>();
                beats = beats.into_iter().skip((sum(1) > sum(0)) as usize).step_by(2).collect();
                between = halves(&beats);
            }
            // They may lie between the beats that carry the low notes and the changes of harmony.
            let both: Vec<usize> = beats.iter().zip(&between).flat_map(|(a, b)| [*a, *b]).collect();
            let w = weight(&both, &rises[1], &tones);
            let mean = |odd: usize| w.iter().skip(odd).step_by(2).sum::<f32>() / between.len() as f32;
            // Or a soft drum is under loud cymbals that do.
            if mean(1) - mean(0) > 0.3 || strong(&drum, &between) - strong(&drum, &beats) > 0.5 {
                beats = between;
                between = halves(&beats);
            }
        }
        let of = |row: &[usize], p: usize| row[row.partition_point(|t| *t < p * PART * STEPS)..row.partition_point(|t| *t < (p + 1) * PART * STEPS)].to_vec();
        let heard: Vec<Heard> = (0..parts).map(|p| {
            let mine = of(&rows[0], p);
            let mut agree = [1, 2, 3].map(|i| same(&mine, &of(&rows[i], p)));
            agree.sort_by(|a, b| b.total_cmp(a));
            let (on, off) = (of(&beats, p), of(&between, p));
            Heard {
                agree: (agree[0] + agree[1]) / 2.0,
                clear: strong(&rises[0], &on) - strong(&rises[0], &off),
                drum: strong(&drum, &on) - strong(&drum, &off),
                beats: on,
            }
        }).collect();
        let sure = (0..parts).map(|p| heard[p].beats.len() > 3 && (heard[p].sure() || heard[p].fits() && machine(&heard[p.saturating_sub(3)..(p + 4).min(parts)]))).collect();
        Ok(Found { beats: beats.into_iter().map(|t| t as u32).collect(), sure, steps: steps as u32 })
    }
}

/// How much louder the bands got, each against its loudest neighbour a moment before: a note that slides is no beat.
fn rise(levels: &[[f32; BANDS]], low: usize, high: usize) -> Vec<f32> {
    (0..levels.len()).map(|t| {
        if t < BEFORE {
            return 0.0;
        }
        let was = &levels[t - BEFORE];
        (low..high).map(|b| (levels[t][b] - was[b.saturating_sub(1)..(b + 2).min(BANDS)].iter().copied().fold(0.0, f32::max)).max(0.0)).sum::<f32>() / (high - low) as f32
    }).collect()
}

/// Each step against what is usual within four seconds of it: a quiet passage counts as much as a loud one.
fn even(x: &[f32]) -> Vec<f32> {
    let (mut sum, mut squares) = (vec![0f64], vec![0f64]);
    for v in x {
        sum.push(sum[sum.len() - 1] + *v as f64);
        squares.push(squares[squares.len() - 1] + (*v as f64).powi(2));
    }
    (0..x.len()).map(|i| {
        let (a, b) = (i.saturating_sub(4 * STEPS), (i + 4 * STEPS).min(x.len()));
        let n = (b - a) as f64;
        let mean = (sum[b] - sum[a]) / n;
        let spread = ((squares[b] - squares[a]) / n - mean * mean).max(0.0).sqrt();
        ((x[i] as f64 - mean) / (spread + 1e-4)) as f32
    }).collect()
}

/// The strongest within four steps.
fn around(x: &[f32], t: usize) -> f32 {
    x[t.saturating_sub(4).min(x.len())..(t + 5).min(x.len())].iter().copied().fold(-1.0, f32::max)
}

/// How strong a row of beats is.
fn strong(x: &[f32], beats: &[usize]) -> f32 {
    beats.iter().map(|t| around(x, *t).clamp(-1.0, 5.0)).sum::<f32>() / beats.len().max(1) as f32
}

/// For each second, how well every distance between beats fits the twelve seconds around it, from 0 to 1.
fn speeds(x: &[f32], check: &dyn Fn(f64) -> Result<()>) -> Result<Vec<[f32; LENGTHS]>> {
    (0..x.len()).step_by(STEPS).map(|c| {
        check(c as f64 / x.len() as f64)?;
        let x = &x[c.saturating_sub(6 * STEPS)..(c + 6 * STEPS).min(x.len())];
        let all = x.iter().map(|v| v * v).sum::<f32>() + 1e-6;
        let again: Vec<f32> = (0..FAR * 4 + 2).map(|l| if l >= NEAR / 2 && x.len() > l + 50 { x.iter().zip(&x[l..]).map(|(a, b)| a * b).sum::<f32>() / all * x.len() as f32 / (x.len() - l) as f32 } else { 0.0 }).collect();
        let near = |l: usize| again[l - 1..(l + 2).min(again.len())].iter().copied().fold(0.0, f32::max);
        let mut fits: [f32; LENGTHS] = std::array::from_fn(|i| {
            let l = NEAR + i;
            let usual = (-0.5 * ((60.0 * STEPS as f32 / l as f32 / USUAL).log2() / SPREAD).powi(2)).exp();
            (near(l) + 0.5 * near(2 * l) + 0.25 * near(3 * l) + 0.25 * near(4 * l)) * usual
        });
        let most = fits.iter().copied().fold(1e-6, f32::max);
        fits.iter_mut().for_each(|f| *f /= most);
        Ok(fits)
    }).collect()
}

/// The likeliest row of beats: every distance and every place within it is followed, and the distance changes only at a beat.
fn track(x: &[f32], speeds: &[[f32; LENGTHS]], check: &dyn Fn(f64) -> Result<()>) -> Result<Vec<usize>> {
    // Of each distance, how likely it is that the last beat was at each of the last steps.
    let mut likely: Vec<Vec<f32>> = (NEAR..=FAR).map(|l| vec![0.0; l]).collect();
    // The distance before each beat there may be.
    let mut before = vec![[0u8; LENGTHS]; x.len()];
    // What a change of distance costs, and those near enough to come from.
    let costs: Vec<(usize, Vec<f32>)> = (NEAR..=FAR).map(|to| {
        let (a, b) = ((to * 3 / 4).max(NEAR), (to * 4 / 3 + 1).min(FAR));
        (a - NEAR, (a..=b).map(|from| 60.0 * (to as f32 / from as f32).ln().abs()).collect())
    }).collect();
    for (t, v) in x.iter().enumerate() {
        if t % 1000 == 0 {
            check(t as f64 / x.len() as f64)?;
        }
        let beat = (1.0 / (1.0 + ((2.0 - v) * 1.2).exp())).clamp(0.02, 0.98);
        let here = beat.ln() - ((1.0 - beat) / 14.0).ln();
        let ends: [f32; LENGTHS] = std::array::from_fn(|i| likely[i][t % (NEAR + i)]);
        let fits = &speeds[(t / STEPS).min(speeds.len() - 1)];
        let mut most = f32::MIN;
        for i in 0..LENGTHS {
            let (first, costs) = &costs[i];
            let (from, best) = costs.iter().enumerate().map(|(k, c)| (first + k, ends[first + k] - c)).fold((0, f32::MIN), |a, b| if b.1 > a.1 { b } else { a });
            before[t][i] = from as u8;
            let len = NEAR + i;
            likely[i][t % len] = best + 1.5 * (fits[i] + 0.02).ln() + here;
            likely[i][(t + len - 1) % len] += here * 0.6;
            most = most.max(likely[i][t % len]);
        }
        if t % 64 == 0 {
            likely.iter_mut().flatten().for_each(|v| *v -= most);
        }
    }
    let last = x.len() - 1;
    let ends = (0..LENGTHS).flat_map(|i| (0..NEAR + i).filter(|age| *age <= last).map(move |age| (i, last - age)));
    let (mut i, mut t) = ends.max_by(|a, b| likely[a.0][a.1 % (NEAR + a.0)].total_cmp(&likely[b.0][b.1 % (NEAR + b.0)])).unwrap_or((0, 0));
    let mut out = Vec::new();
    loop {
        // On the strongest step near it.
        out.push((t.saturating_sub(2)..(t + 3).min(x.len())).max_by(|a, b| x[*a].total_cmp(&x[*b])).unwrap_or(t));
        i = before[t][i] as usize;
        if t < NEAR + i {
            break;
        }
        t -= NEAR + i;
    }
    out.reverse();
    Ok(out)
}

/// The middles between beats.
fn halves(beats: &[usize]) -> Vec<usize> {
    beats.windows(2).map(|w| (w[0] + w[1]) / 2).collect()
}

/// Beats a minute, of a row of them.
fn speed(beats: &[usize]) -> f32 {
    let mut apart: Vec<usize> = beats.windows(2).map(|w| w[1] - w[0]).collect();
    apart.sort_unstable();
    apart.get(apart.len() / 2).map_or(0.0, |d| 60.0 * STEPS as f32 / *d as f32)
}

/// How much of two rows is the same, from 0 to 1.
fn same(a: &[usize], b: &[usize]) -> f32 {
    let met = |a: &[usize], b: &[usize]| a.iter().filter(|t| { let i = b.partition_point(|v| v + SAME < **t); b.get(i).is_some_and(|v| *v <= **t + SAME) }).count();
    if a.is_empty() || b.is_empty() { 0.0 } else { 2.0 * met(a, b).min(met(b, a)) as f32 / (a.len() + b.len()) as f32 }
}

/// How much each beat carries: low notes, and other notes than the one before.
fn weight(beats: &[usize], low: &[f32], tones: &[[f32; NOTES]]) -> Vec<f32> {
    let even = |v: Vec<f32>| -> Vec<f32> {
        let n = v.len() as f32;
        let mean = v.iter().sum::<f32>() / n;
        let spread = (v.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / n).sqrt() + 1e-6;
        v.into_iter().map(|x| ((x - mean) / spread).clamp(-3.0, 3.0)).collect()
    };
    let chords: Vec<[f32; NOTES]> = beats.iter().enumerate().map(|(i, from)| {
        let mut all = [1e-6f32; NOTES];
        for step in &tones[*from..beats.get(i + 1).copied().unwrap_or(tones.len())] {
            all.iter_mut().zip(step).for_each(|(a, v)| *a += (1.0 + v).ln());
        }
        let size = all.iter().map(|v| v * v).sum::<f32>().sqrt();
        all.map(|v| v / size)
    }).collect();
    let other = even((0..beats.len()).map(|i| if i == 0 { 0.0 } else { 1.0 - chords[i].iter().zip(&chords[i - 1]).map(|(a, b)| a * b).sum::<f32>() }).collect());
    let low = even(beats.iter().map(|t| around(low, *t)).collect());
    other.iter().zip(low).map(|(a, b)| a + b).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: usize = 44100;

    /// A drum on each beat and a quieter tick half way, with a note under them.
    fn music(bpm: f64, secs: usize, rate: usize) -> Vec<f32> {
        let mut noise = 1u32;
        (0..secs * rate).map(|n| {
            let t = n as f64 / rate as f64;
            let beat = (t - 0.2).rem_euclid(60.0 / bpm);
            let tick = (t - 0.2 + 30.0 / bpm).rem_euclid(60.0 / bpm);
            noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
            let hiss = noise as f64 / u32::MAX as f64 - 0.5;
            ((2.0 * std::f64::consts::PI * 60.0 * beat).sin() * (-beat * 12.0).exp() * 0.6 + hiss * ((-beat * 60.0).exp() * 0.5 + (-tick * 90.0).exp() * 0.1) + (t * 220.0 * std::f64::consts::TAU).sin() * 0.05) as f32
        }).collect()
    }

    fn found(sound: &[f32], rate: usize, channels: usize) -> Found {
        let mut l = Listener::new(rate as u32, channels as u32);
        for part in sound.chunks(5000 * channels) {
            l.feed(part);
        }
        assert_eq!(l.samples(), sound.len() / channels);
        l.finish(&|_| Ok(())).unwrap()
    }

    #[test]
    fn steady_drums_have_their_beats_at_any_rate() {
        for rate in [8000, RATE, 96000] {
            let f = found(&music(120.0, 40, rate), rate, 1);
            assert_eq!(f.sure, vec![true; 4], "{rate}");
            assert!((78..=81).contains(&f.beats.len()), "{rate}: {}", f.beats.len());
            for t in &f.beats {
                let off = (*t as f64 / 100.0 - 0.2).rem_euclid(0.5);
                assert!(off.min(0.5 - off) <= 0.031, "{rate}: a beat at step {t}");
            }
        }
        // Both sides together are what one side is.
        let one = music(100.0, 30, RATE);
        let two: Vec<f32> = one.iter().flat_map(|v| [*v, *v]).collect();
        assert_eq!(found(&one, RATE, 1), found(&two, RATE, 2));
    }

    #[test]
    fn what_has_no_beat_is_not_sure() {
        let mut n = 7u32;
        let hiss: Vec<f32> = (0..RATE * 40).map(|_| { n = n.wrapping_mul(1664525).wrapping_add(1013904223); (n as f64 / u32::MAX as f64 - 0.5) as f32 }).collect();
        let tone: Vec<f32> = (0..RATE * 40).map(|n| (n as f32 * 0.05).sin() * 0.5).collect();
        for sound in [hiss, tone, vec![0.0; RATE * 40], vec![f32::NAN; RATE * 20], vec![f32::MAX; RATE * 20], music(120.0, 1, RATE), Vec::new()] {
            assert!(found(&sound, RATE, 1).sure.iter().all(|s| !s));
        }
    }

    /// A bass drum on the beat and a louder cymbal between: the beat is where the drum is.
    #[test]
    fn the_beat_is_on_the_drum_and_not_on_the_cymbal() {
        let mut noise = 1u32;
        let sound: Vec<f32> = (0..60 * RATE).map(|n| {
            let t = n as f64 / RATE as f64;
            let (drum, cymbal) = ((t - 0.2).rem_euclid(0.5), (t - 0.45).rem_euclid(0.5));
            noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
            let hiss = noise as f64 / u32::MAX as f64 - 0.5;
            ((2.0 * std::f64::consts::PI * 55.0 * drum).sin() * (-drum * 10.0).exp() * 0.5 + hiss * (-cymbal * 40.0).exp() * 0.5) as f32
        }).collect();
        let f = found(&sound, RATE, 1);
        assert_eq!(f.sure, [true; 6]);
        let off = f.beats.iter().filter(|t| { let off = (**t as f64 / 100.0 - 0.2).rem_euclid(0.5); off.min(0.5 - off) > 0.04 }).count();
        assert!(off <= 1, "{off} of {}", f.beats.len());
    }

    #[test]
    fn how_even_a_row_is() {
        let even: Vec<usize> = (0..40).map(|i| (i as f64 * 47.3).round() as usize).filter(|t| t % 7 != 0).collect();
        assert!(uneven(&even) < 0.4);
        let free: Vec<usize> = (0..40).map(|i| i * 47 + (i * i) % 11).collect();
        assert!(uneven(&free) > 2.0 && uneven(&even[..5]).is_infinite());
    }

    /// One part of it without music: the others stay sure.
    #[test]
    fn each_stretch_is_judged_for_itself() {
        let mut sound = music(120.0, 60, RATE);
        sound[RATE * 20..RATE * 40].fill(0.0);
        assert_eq!(found(&sound, RATE, 1).sure, [true, true, false, false, true, true]);
    }

    #[test]
    fn it_is_kept_and_read_back_and_can_be_stopped() {
        let f = Found { beats: vec![0, 51, 32767, 32768, 179_999], sure: vec![true, false, true], steps: 180_000 };
        assert_eq!(Found::of_kept(&f.kept()), Some(f));
        assert_eq!(Found::of_kept(&[]), None);
        assert_eq!(Found::of_kept(&[0, 9, 0, 5, 1]), None);
        let mut l = Listener::new(8000, 1);
        l.feed(&music(120.0, 30, 8000));
        assert!(l.finish(&|_| Err(crate::Error::new(crate::Code::Cancelled, ""))).is_err());
    }
}
