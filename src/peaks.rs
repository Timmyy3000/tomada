//! Peak levels of a media file's sound, for drawing a waveform and for
//! finding pauses: the sound mixed to mono at its own rate, cut into bins of
//! one millisecond, and the largest absolute sample of each bin as a 16-bit
//! level from 0 to 32767.
//!
//! Sample `n` of the stream (counting from its first sample, at `rate` Hz)
//! belongs to bin `floor(n × 1000 / rate)`, so a stream of `samples` samples
//! has `ceil(samples × 1000 / rate)` bins. Mono is the mean of the channels.
//! A level is `round(min(peak, 1) × 32767)`.

/// Bins per second.
pub const BINS_PER_SECOND: i64 = 1000;

/// Version of what a bin holds. Part of the cache key, so a change here
/// never reads peaks made the old way.
pub const VERSION: u8 = 1;

/// How many bins a stream of `samples` samples at `rate` Hz has.
pub fn bin_count(samples: u64, rate: u32) -> usize {
    ((samples as u128 * BINS_PER_SECOND as u128).div_ceil(rate.max(1) as u128)) as usize
}

/// Gathers bins from interleaved float samples fed in order.
pub struct Binner {
    rate: u32,
    channels: usize,
    /// The next sample's number.
    at: u64,
    bins: Vec<i16>,
    /// The bin being filled and its peak so far.
    open: Option<(usize, f32)>,
}

impl Binner {
    /// `expected` bins are reserved; more are added if the stream runs on.
    pub fn new(rate: u32, channels: u32, expected: usize) -> Binner {
        Binner { rate: rate.max(1), channels: channels.max(1) as usize, at: 0, bins: Vec::with_capacity(expected), open: None }
    }

    fn close(&mut self) {
        if let Some((bin, peak)) = self.open.take() {
            if self.bins.len() <= bin {
                self.bins.resize(bin + 1, 0);
            }
            self.bins[bin] = level(peak);
        }
    }

    /// Whole samples of `channels` interleaved floats. A trailing part of a
    /// sample is ignored; feed it again with the rest.
    pub fn feed(&mut self, interleaved: &[f32]) {
        let scale = 1.0 / self.channels as f32;
        for frame in interleaved.chunks_exact(self.channels) {
            let mono = (frame.iter().sum::<f32>() * scale).abs();
            let bin = (self.at as u128 * BINS_PER_SECOND as u128 / self.rate as u128) as usize;
            match &mut self.open {
                Some((b, peak)) if *b == bin => {
                    // NaN never wins, so a damaged sample cannot poison a bin.
                    if mono > *peak {
                        *peak = mono;
                    }
                }
                _ => {
                    self.close();
                    self.open = Some((bin, if mono.is_nan() { 0.0 } else { mono }));
                }
            }
            self.at += 1;
        }
    }

    /// How many samples have been fed.
    pub fn samples(&self) -> u64 {
        self.at
    }

    pub fn finish(mut self) -> Vec<i16> {
        self.close();
        let total = bin_count(self.at, self.rate);
        self.bins.resize(total, 0);
        self.bins
    }
}

/// A peak amplitude as a level from 0 to 32767.
pub fn level(peak: f32) -> i16 {
    (peak.clamp(0.0, 1.0) as f64 * 32767.0).round() as i16
}

/// `columns` values, each the largest of an even share of `bins`: column `i`
/// covers bins `floor(i × n / columns) .. floor((i + 1) × n / columns)`.
/// With as many columns as bins or more, the bins themselves.
pub fn downsample(bins: &[i16], columns: usize) -> Vec<i16> {
    let n = bins.len();
    if columns == 0 || columns >= n {
        return bins.to_vec();
    }
    (0..columns)
        .map(|i| {
            let (a, b) = (i * n / columns, (i + 1) * n / columns);
            bins[a..b].iter().copied().max().unwrap_or(0)
        })
        .collect()
}

/// The highest level that counts as silent under `threshold_db` dBFS.
pub fn silent_level(threshold_db: f64) -> i16 {
    let amplitude = 10f64.powf(threshold_db / 20.0);
    (amplitude * 32767.0).floor().clamp(0.0, 32767.0) as i16
}

/// Runs of at least `min_bins` bins in a row whose level is at most `quiet`,
/// as half-open bin ranges relative to the start of `bins`.
pub fn silences(bins: &[i16], quiet: i16, min_bins: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, &v) in bins.iter().chain(std::iter::once(&i16::MAX)).enumerate() {
        let silent = i < bins.len() && v <= quiet;
        match (silent, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                if i - s >= min_bins.max(1) {
                    out.push((s, i));
                }
                start = None;
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_fall_in_millisecond_bins_and_mono_is_the_mean() {
        // 44.1 kHz: bin 0 is samples 0..=44, bin 1 is 45..=88 (45 × 1000 / 44100 = 1.02).
        let mut b = Binner::new(44100, 2, 0);
        let mut pcm = vec![0.0f32; 89 * 2];
        pcm[44 * 2] = 0.5; // left only: mono 0.25, in bin 0
        pcm[45 * 2] = -1.0; // both sides: mono -1, in bin 1
        pcm[45 * 2 + 1] = -1.0;
        b.feed(&pcm[..100]);
        b.feed(&pcm[100..]);
        assert_eq!(b.samples(), 89);
        assert_eq!(b.finish(), vec![level(0.25), 32767, 0]);
        assert_eq!(bin_count(89, 44100), 3);
        assert_eq!(bin_count(48000 * 60 * 60, 48000), 3_600_000);
        assert_eq!(level(2.0), 32767);
        assert_eq!(level(0.5), 16384);
    }

    #[test]
    fn columns_take_the_largest_of_each_share() {
        let bins = [1, 9, 2, 3, 8, 4, 5];
        assert_eq!(downsample(&bins, 3), vec![9, 3, 8]); // 0..2, 2..4, 4..7
        assert_eq!(downsample(&bins, 1), vec![9]);
        assert_eq!(downsample(&bins, 7), bins.to_vec());
        assert_eq!(downsample(&bins, 100), bins.to_vec());
    }

    #[test]
    fn silences_are_runs_long_enough_under_the_threshold() {
        let quiet = silent_level(-40.0);
        assert_eq!(quiet, 327);
        let loud = 1000;
        let mut bins = vec![0; 5];
        bins.extend(vec![loud; 3]);
        bins.extend(vec![quiet; 2]);
        bins.extend(vec![loud; 1]);
        bins.extend(vec![10; 4]);
        assert_eq!(silences(&bins, quiet, 3), vec![(0, 5), (11, 15)]);
        assert_eq!(silences(&bins, quiet, 2), vec![(0, 5), (8, 10), (11, 15)]);
        assert_eq!(silences(&[], quiet, 1), vec![]);
    }
}
