//! Word edges snapped to the sound: neither model is cut-accurate, so each
//! start moves to the onset the energy shows, and each end to where the
//! energy falls away, never past the next word.

/// A word on samples of the recognised audio, `start .. end`.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub start: usize,
    pub end: usize,
    /// How sure the model was, 0 to 1.
    pub sure: f32,
}

/// Energy is measured over 10 ms frames.
const FRAME_MS: usize = 10;
/// How far a start or an end may move, in milliseconds.
pub const SNAP_MS: usize = 300;
/// Quiet this long is a pause between words and no stop inside one.
const PAUSE_MS: usize = 150;
/// How far before the model's start an onset is looked for: its starts run
/// early, so little room is needed this way.
const BEFORE_MS: usize = 50;

/// Energy of each 10 ms frame in decibels.
fn energy(audio: &[f32], rate: usize) -> Vec<f32> {
    let n = rate * FRAME_MS / 1000;
    audio.chunks(n).map(|f| 10.0 * ((f.iter().map(|x| x * x).sum::<f32>() / f.len() as f32) + 1e-10).log10()).collect()
}

/// The level that counts as sound around frames `a .. b`: well above the
/// quietest tenth of the stretch, and no more than 35 dB under its peak.
fn threshold(db: &[f32], a: usize, b: usize) -> f32 {
    let mut v: Vec<f32> = db[a.min(db.len())..b.min(db.len())].to_vec();
    if v.is_empty() {
        return f32::INFINITY;
    }
    v.sort_by(|x, y| x.total_cmp(y));
    let (floor, peak) = (v[v.len() / 10], v[v.len() - 1]);
    (floor + 12.0).max(peak - 35.0)
}

/// Snap each word's start to the nearest rise of energy in the 300 ms after
/// it (or just before it), and its end to the last fall of energy before
/// the next word starts. A word whose edge finds no rise or fall keeps the
/// model's. Words stay in order and never overlap.
pub fn snap(words: &mut [Word], audio: &[f32], rate: usize) {
    let db = energy(audio, rate);
    let per = rate * FRAME_MS / 1000;
    let ms = |m: usize| m / FRAME_MS;
    let second = ms(1000);
    // Starts first: an end is bounded by the next word's start. A start
    // moves only within its own word: never past the model's end for it,
    // nor to the next word's start. Starts stay a frame apart.
    let given: Vec<(usize, usize)> = words.iter().map(|w| (w.start, w.end)).collect();
    let mut floor: usize = 0;
    for (i, w) in words.iter_mut().enumerate() {
        let f = w.start / per;
        let reach = given.get(i + 1).map_or(usize::MAX, |n| n.0).min(given[i].1);
        let thr = threshold(&db, f.saturating_sub(second), f + second);
        let lo = f.saturating_sub(ms(BEFORE_MS)).max(floor.div_ceil(per)).max(1);
        let hi = (f + ms(SNAP_MS)).min(reach / per).min(db.len());
        if let Some(on) = (lo..hi).find(|&i| db[i - 1] < thr && db[i] >= thr) {
            w.start = on * per;
        }
        w.start = w.start.max(floor);
        floor = w.start + per;
    }
    let len = audio.len();
    for i in 0..words.len() {
        let next = words.get(i + 1).map_or(len, |n| n.start);
        let w = &mut words[i];
        let f = w.end / per;
        let thr = threshold(&db, (w.start / per).saturating_sub(second), f + second);
        let near = f.saturating_sub(ms(SNAP_MS));
        let lo = w.start / per + 1;
        let hi = (f + ms(SNAP_MS)).min(next / per).min(db.len());
        // The fall with the longest quiet after it. The last one can be that of a
        // faint sound the next word begins with, and one before it a stop inside this word.
        // The model's end can be half a second late: a real pause counts wherever it is
        // after the word's start, a short one, which may be a stop, only near that end.
        let quiet = |i: usize| (i..(next / per).min(db.len())).take_while(|&j| db[j] < thr).count();
        let falls = (lo..hi).filter(|&i| db[i - 1] >= thr && db[i] < thr && (i >= near || quiet(i) >= ms(PAUSE_MS)));
        if let Some(off) = falls.min_by_key(|&i| std::cmp::Reverse(quiet(i))) {
            w.end = off * per;
        }
        w.end = w.end.min(next).max(w.start + 1).min(next.max(w.start + 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: usize = 16_000;

    /// Bursts of tone at `onsets` (ms), each `long` ms, over faint noise.
    fn audio(onsets: &[usize], long: usize, total: usize) -> Vec<f32> {
        let mut a: Vec<f32> = (0..total * RATE / 1000).map(|i| 0.001 * (((i * 7919) % 101) as f32 / 50.0 - 1.0)).collect();
        for &on in onsets {
            for i in on * RATE / 1000..(on + long) * RATE / 1000 {
                a[i] += 0.3 * (i as f32 * 2.0 * std::f32::consts::PI * 220.0 / RATE as f32).sin();
            }
        }
        a
    }

    #[test]
    fn starts_150_ms_early_land_within_a_frame_of_the_onset() {
        // Parakeet's starts run about 150 ms early (decision 0051), and it gives no ends.
        let onsets = [500, 1100, 1700, 2300];
        let a = audio(&onsets, 350, 3000);
        let mut words: Vec<Word> = onsets.iter().map(|&on| Word { text: "w".into(), start: (on - 150) * RATE / 1000, end: (on + 80) * RATE / 1000, sure: 1.0 }).collect();
        snap(&mut words, &a, RATE);
        let frame = RATE / 30;
        for (w, &on) in words.iter().zip(&onsets) {
            let (start, end) = (w.start as i64, w.end as i64);
            let (want_start, want_end) = ((on * RATE / 1000) as i64, ((on + 350) * RATE / 1000) as i64);
            assert!((start - want_start).abs() <= frame as i64, "start {start} for onset {want_start}");
            assert!((end - want_end).abs() <= frame as i64, "end {end} for the sound ending at {want_end}");
        }
    }

    /// "Market, silver": a stop inside the first word, a pause, and a faint
    /// sound before the next word is there.
    #[test]
    fn an_end_is_where_the_longest_pause_begins() {
        let mut a = audio(&[500, 760], 200, 2500);
        for (on, long, high) in [(1200, 30, 0.02), (1300, 300, 0.3)] {
            for i in on * RATE / 1000..(on + long) * RATE / 1000 {
                a[i] += high * (i as f32 * 0.09).sin();
            }
        }
        let word = |start: usize, end: usize| Word { text: "w".into(), start: start * RATE / 1000, end: end * RATE / 1000, sure: 1.0 };
        let mut words = vec![word(480, 1080), word(1290, 1600)];
        snap(&mut words, &a, RATE);
        assert!((words[0].end as i64 * 1000 / RATE as i64 - 960).abs() <= 10, "{words:?}");
    }

    #[test]
    fn an_end_half_a_second_late_is_brought_back_to_the_pause() {
        let a = audio(&[500, 1500], 400, 2500);
        let word = |start: usize, end: usize| Word { text: "w".into(), start: start * RATE / 1000, end: end * RATE / 1000, sure: 1.0 };
        let mut words = vec![word(480, 1460), word(1490, 1900)];
        snap(&mut words, &a, RATE);
        assert!((words[0].end as i64 * 1000 / RATE as i64 - 900).abs() <= 10, "{words:?}");
    }

    #[test]
    fn an_end_never_passes_the_next_start_and_words_never_overlap() {
        // Two words with no silence between them: one burst.
        let a = audio(&[500], 1000, 2000);
        let mut words = vec![Word { text: "a".into(), start: 8000, end: 30000, sure: 1.0 }, Word { text: "b".into(), start: 16000, end: 20000, sure: 1.0 }];
        snap(&mut words, &a, RATE);
        assert!(words[0].end <= words[1].start, "{words:?}");
        assert!(words.iter().all(|w| w.start < w.end));
    }

    #[test]
    fn short_words_in_running_speech_keep_their_own_places() {
        // One long sound; four words the model put inside it, each 120 ms,
        // starting 150 ms early. No onset lies within a word, so none moves
        // onto another.
        let a = audio(&[400], 1200, 2000);
        let starts = [500usize, 620, 740, 860];
        let mut words: Vec<Word> = starts.iter().map(|&s| Word { text: "w".into(), start: s * RATE / 1000, end: (s + 120) * RATE / 1000, sure: 1.0 }).collect();
        snap(&mut words, &a, RATE);
        for (w, &s) in words.iter().zip(&starts) {
            assert_eq!(w.start, s * RATE / 1000, "{words:?}");
        }
        assert!(words.windows(2).all(|p| p[0].end <= p[1].start && p[0].start < p[1].start), "{words:?}");
    }

    #[test]
    fn a_word_in_silence_or_without_an_edge_keeps_the_models_times() {
        let a = vec![0.0f32; 2 * RATE];
        let mut words = vec![Word { text: "a".into(), start: 4000, end: 9000, sure: 1.0 }];
        snap(&mut words, &a, RATE);
        assert_eq!(words, vec![Word { text: "a".into(), start: 4000, end: 9000, sure: 1.0 }]);
    }
}
