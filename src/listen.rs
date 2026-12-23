//! When a mix is loud and quiet, and which clips make it so.
//!
//! While a mix is made each clip leaves a [`Trace`]: how high it was in each
//! millisecond, as it went into the sum. Later questions, such as what is in
//! a peak, are answered from those without mixing again.

use crate::contract::{ClipLevel, ClipLoudest, Time};
use crate::limiter::Meter;
use crate::peaks;

/// Peaks named at most, and how far apart they are, in seconds (as `1 / n`).
const PEAKS: usize = 5;
const APART: usize = 2;
/// Clips named for one peak at most, and how far under the highest one still counts, in decibels.
const IN_A_PEAK: usize = 4;
const UNDER_DB: f64 = 20.0;
/// What counts as quiet, as `media_silences` has it, and the shortest stretch told, in milliseconds.
const QUIET_DB: f64 = -40.0;
const QUIET_MS: usize = 500;

/// To the hundredth of a decibel, which is all an ear or a meter needs.
pub fn tidy(db: f64) -> f64 {
    (db * 100.0).round() / 100.0 + 0.0
}

/// The millisecond of the timeline sample `n` is in.
pub fn millisecond(n: i64, rate: u32) -> i64 {
    n * 1000 / rate as i64
}

/// A sample as timeline seconds, down to the millisecond.
pub fn time_of(n: i64, rate: u32) -> Time {
    seconds(millisecond(n, rate))
}

fn seconds(ms: i64) -> Time {
    Time::new(ms, 1000).expect("a thousand is not zero")
}

/// How high one clip was in a mix, before the level of the whole.
#[derive(Clone)]
pub struct Trace {
    pub clip: String,
    pub track: u32,
    /// The first sample of the clip on the timeline, whatever range was mixed.
    pub starts: i64,
    /// The first of `highs`, as a millisecond of the timeline.
    from: i64,
    /// The highest sample of each millisecond.
    highs: Vec<f32>,
    /// Its highest sample, and where on the timeline.
    pub top: (f32, i64),
}

impl Trace {
    /// Of interleaved stereo that starts at sample `start` of the timeline.
    pub fn new(clip: &str, track: u32, starts: i64, pcm: &[f32], start: i64, rate: u32) -> Trace {
        let end = start + pcm.len() as i64 / 2;
        let from = millisecond(start, rate);
        let mut highs = vec![0f32; (millisecond((end - 1).max(start), rate) - from + 1) as usize];
        let mut top = (0f32, start);
        let (mut at, mut ms) = (start, from);
        while at < end {
            // Up to the first sample of the next millisecond.
            let next = (((ms + 1) * rate as i64 + 999) / 1000).min(end);
            let run = &pcm[(at - start) as usize * 2..(next - start) as usize * 2];
            let high = run.iter().fold(0f32, |m, v| m.max(v.abs()));
            if high > top.0 {
                let i = run.iter().position(|v| v.abs() == high).expect("it is one of them");
                top = (high, at + i as i64 / 2);
            }
            highs[(ms - from) as usize] = high;
            (at, ms) = (next, ms + 1);
        }
        Trace { clip: clip.into(), track, starts, from, highs, top }
    }

    /// How high it was within a millisecond or so of sample `n`.
    fn near(&self, n: i64, rate: u32) -> f32 {
        let ms = millisecond(n, rate) - self.from;
        (ms - 1..=ms + 1).filter_map(|i| self.highs.get(usize::try_from(i).ok()?)).fold(0f32, |m, v| m.max(*v))
    }
}

fn dbfs(high: f32, factor: f64) -> Option<f64> {
    crate::audio::decibels(high as f64 * factor).map(tidy)
}

/// The clips that make up a moment of a mix at a level of `factor`, the highest first.
pub fn who(traces: &[Trace], n: i64, rate: u32, factor: f64) -> Vec<ClipLevel> {
    let mut out: Vec<ClipLevel> = traces.iter().filter_map(|t| Some(ClipLevel { clip: t.clip.clone(), track: t.track, peak_dbfs: dbfs(t.near(n, rate), factor)? })).collect();
    out.sort_by(|a, b| b.peak_dbfs.total_cmp(&a.peak_dbfs).then_with(|| a.clip.cmp(&b.clip)));
    let floor = out.first().map_or(0.0, |c| c.peak_dbfs - UNDER_DB);
    out.retain(|c| c.peak_dbfs >= floor);
    out.truncate(IN_A_PEAK);
    out
}

/// The loudest moment of each clip that is heard, the highest first.
pub fn loudest(traces: &[Trace], rate: u32, factor: f64) -> Vec<ClipLoudest> {
    let one = |t: &Trace| Some(ClipLoudest { clip: t.clip.clone(), track: t.track, at: time_of(t.top.1, rate), offset: time_of(t.top.1 - t.starts, rate), peak_dbfs: dbfs(t.top.0, factor)? });
    let mut out: Vec<ClipLoudest> = traces.iter().filter_map(one).collect();
    out.sort_by(|a, b| b.peak_dbfs.total_cmp(&a.peak_dbfs).then_with(|| (a.at, &a.clip).cmp(&(b.at, &b.clip))));
    out
}

/// The highest moments of a mix, half a second or more apart, as a sample
/// and an amplitude between samples: the first is the true peak of it all.
pub fn peaks(pcm: &[f32], rate: u32) -> Vec<(usize, f64)> {
    let step = (rate as usize / 100).max(1);
    let pick = |highs: Vec<(usize, f64)>| {
        let mut highs: Vec<(usize, f64)> = highs.into_iter().filter(|h| h.1 > 0.0).collect();
        highs.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut out: Vec<(usize, f64)> = Vec::new();
        for h in highs {
            if out.iter().all(|o| o.0.abs_diff(h.0) >= rate as usize / APART) {
                out.push(h);
                if out.len() == PEAKS {
                    break;
                }
            }
        }
        out
    };
    let samples: Vec<(usize, f64)> = pcm.chunks(step * 2).enumerate().map(|(i, c)| c.iter().enumerate().fold((i * step, 0f64), |m, (j, v)| if v.abs() as f64 > m.1 { (i * step + j / 2, v.abs() as f64) } else { m })).collect();
    let first = pick(samples);
    let (Some(top), Some(last)) = (first.first(), first.last()) else { return first };
    // Between samples nothing under the last of these can take its place;
    // a mix that is quiet but for one moment is not searched to the bottom.
    let floor = last.1.max(top.1 * 1e-3) * (1.0 - 1e-6);
    let mut highs: Vec<(usize, f64)> = first;
    for (n, high) in Meter::new().over(pcm, floor) {
        let n = n as usize;
        match highs.last_mut() {
            Some(last) if last.0 / step == n / step && last.1 >= high => {}
            _ => highs.push((n, high)),
        }
    }
    pick(highs)
}

/// The stretches where a mix that starts at sample `first` of the timeline
/// stays quiet for half a second or more, in order.
pub fn quiet(pcm: &[f32], first: i64, rate: u32) -> Vec<[Time; 2]> {
    let trace = Trace::new("", 0, first, pcm, first, rate);
    let levels: Vec<i16> = trace.highs.iter().map(|v| peaks::level(*v)).collect();
    peaks::silences(&levels, peaks::silent_level(QUIET_DB), QUIET_MS).into_iter().map(|(a, b)| [seconds(trace.from + a as i64), seconds(trace.from + b as i64)]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn silence(ms: usize) -> Vec<f32> {
        vec![0.0; ms * 48 * 2]
    }

    #[test]
    fn a_peak_is_told_with_the_clips_in_it() {
        let mut voice = silence(2000);
        voice[(1500 * 48 + 7) * 2 + 1] = -0.5;
        let mut hum = silence(3000);
        hum.iter_mut().for_each(|v| *v = 0.1);
        let faint = vec![0.001; 3000 * 48 * 2];
        let traces = [Trace::new("hum", 1, 0, &hum, 0, 48000), Trace::new("voice", 0, 1000 * 48, &voice, 1000 * 48, 48000), Trace::new("faint", 2, 0, &faint, 0, 48000)];
        let there = who(&traces, 2500 * 48 + 7, 48000, 1.0);
        assert_eq!(there.iter().map(|c| (c.clip.as_str(), c.track, c.peak_dbfs)).collect::<Vec<_>>(), [("voice", 0, -6.02), ("hum", 1, -20.0)]);
        assert_eq!(who(&traces, 500 * 48, 48000, 2.0)[0].peak_dbfs, -13.98);
        let each = loudest(&traces, 48000, 1.0);
        assert_eq!((each[0].clip.as_str(), each[0].at, each[0].offset), ("voice", Time::new(5, 2).unwrap(), Time::new(3, 2).unwrap()));
        assert_eq!(each.len(), 3);
        // Another rate, from the middle of a millisecond.
        let odd = Trace::new("odd", 0, 0, &[0.1, 0.0, 0.3, -0.4, 0.2, 0.0], 43, 44100);
        assert_eq!((odd.highs.clone(), odd.from, odd.top), (vec![0.4, 0.2], 0, (0.4, 44)));
    }

    #[test]
    fn peaks_are_the_highest_and_apart() {
        let mut pcm = silence(4000);
        for (ms, high) in [(100, 0.4), (300, 0.9), (1000, 0.5), (1100, 0.45), (3000, 0.7)] {
            pcm[ms * 48 * 2] = high;
        }
        let found = super::peaks(&pcm, 48000);
        assert_eq!(found.iter().map(|p| p.0 / 48).collect::<Vec<_>>(), [300, 3000, 1000]);
        assert!((found[0].1 - Meter::new().highest(&pcm)).abs() < 1e-12);
        assert!(super::peaks(&silence(100), 48000).is_empty() && super::peaks(&[], 48000).is_empty());
    }

    #[test]
    fn quiet_is_told_on_the_timeline() {
        let mut pcm = silence(3000);
        pcm[1000 * 48 * 2] = 0.5;
        pcm[1300 * 48 * 2] = 0.5;
        let t = |ms| Time::new(ms, 1000).unwrap();
        assert_eq!(quiet(&pcm, 48000, 48000), [[t(1000), t(2000)], [t(2301), t(4000)]]);
    }
}
