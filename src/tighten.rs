//! Where a talk can be made shorter without losing a word: at fillers with the
//! voice down on both sides, and in long pauses. Only times are worked out here;
//! what cuts them out is [`crate::shorten`].
//!
//! A word is known by its times and the sound by how loud it is, and both have
//! to agree: a cut begins and ends where the voice is down, never in it, and a
//! sound that no word was heard for stays.

use crate::contract::{Result, Time};

/// Loudness is looked at in steps of this many milliseconds.
pub const STEP: i64 = 10;
/// Quiet left beside a word at least.
const BY_WORD: i64 = 10;
/// Less than this over the longest pause is not worth a cut.
const WORTH: i64 = 100;
/// How sure the model has to be of a filler, and how long one can be.
const SURE: f32 = 0.6;
const LONGEST: i64 = 2000;
/// A sound this short with quiet round it is a click.
const CLICK: i64 = 50;
/// A sound without voice this near a word is part of it, such as an s or a t:
/// the model's times often leave it out.
const SOFT: i64 = 250;
/// How long a filler takes to fade in or out.
const FADE: i64 = 60;
/// How far the sound of a filler may reach past the times the model gave it:
/// they are those of a short word, and an um is drawn out.
const EARLY: i64 = 100;
const LATE: i64 = 400;
/// Words before and after a filler whose times have to be right for it to go, and how near they are at most.
const BESIDE: (usize, usize) = (3, 2);
const NEAR: i64 = 1500;

/// A word on the timeline, in milliseconds.
#[derive(Clone, Debug)]
pub struct Word {
    pub start: i64,
    pub end: i64,
    pub sure: f32,
    /// It is to go, if that can be done.
    pub goes: bool,
}

/// A stretch to take out.
#[derive(Clone, Debug, PartialEq)]
pub struct Cut {
    pub start: Time,
    pub end: Time,
    /// The words that go with it, by number. None: only quiet.
    pub words: Vec<usize>,
}

/// Why something was left in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Unsure,
    Joined,
    /// A sound in a long pause that no word was heard for.
    Sound,
}

#[derive(Debug, PartialEq)]
pub struct Left {
    pub start: i64,
    pub end: i64,
    /// The word, by number.
    pub word: Option<usize>,
    pub why: Why,
}

/// The loudness of each step in decibels, from peaks of one millisecond.
fn levels(peaks: &[i16]) -> Vec<f32> {
    let one = |p: &[i16]| 20.0 * (p.iter().copied().max().unwrap_or(0).max(1) as f32 / 32767.0).log10();
    peaks.chunks(STEP as usize).map(one).collect()
}

/// How loud a step is beside the ten seconds on both sides of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Loud {
    /// Near the quietest there is, or far below the loudest.
    Quiet,
    /// Well below the voice: where one word ends and the next has not begun,
    /// or a soft sound. A cut may be there, and takes no more of it than it has to.
    Low,
    Voice,
}

/// How loud each step of a sound is.
pub fn loudness(peaks: &[i16]) -> Vec<Loud> {
    let db = levels(peaks);
    let (second, round) = (1000 / STEP as usize, 10_000 / STEP as usize);
    let mut out = Vec::with_capacity(db.len());
    for (i, steps) in db.chunks(second).enumerate() {
        let at = i * second;
        let mut near = db[at.saturating_sub(round)..(at + second + round).min(db.len())].to_vec();
        near.sort_by(f32::total_cmp);
        let (low, high) = (near[near.len() / 20], near[near.len() - 1 - near.len() / 50]);
        // Where speech is hardly louder than what is under it, nothing is quiet.
        let limit = (low + 10.0).max(high - 30.0).min(high - 15.0);
        out.extend(steps.iter().map(|v| if *v < limit { Loud::Quiet } else if *v < high - 22.0 { Loud::Low } else { Loud::Voice }));
    }
    out
}

/// Runs louder than `over` in `from .. to`, a gap of one step in it passed over.
fn sounds(loud: &dyn Fn(i64) -> Loud, over: Loud, from: i64, to: i64) -> Vec<(i64, i64)> {
    let mut out: Vec<(i64, i64)> = Vec::new();
    let mut at = from;
    while at < to {
        let next = (at.div_euclid(STEP) + 1) * STEP;
        let until = next.min(to);
        if loud(at) > over {
            match out.last_mut().filter(|l| at - l.1 <= STEP) {
                Some(last) => last.1 = until,
                None => out.push((at, until)),
            }
        }
        at = until;
    }
    out
}

/// A stretch of the timeline that is one recording: `start .. end`.
pub type Part = (i64, i64);

/// What can go of `words`, which are in order of time, in `parts`, with every
/// cut in `range`: what lies past it is looked at all the same. `pause` is
/// the longest pause to leave; a cut takes out whole frames of `frame`
/// seconds where there is room, so that what comes after stays on them.
pub fn find(words: &[Word], parts: &[Part], range: Part, loud: &dyn Fn(i64) -> Loud, pause: i64, frame: Time) -> Result<(Vec<Cut>, Vec<Left>)> {
    let (mut cuts, mut left) = (Vec::new(), Vec::new());
    for &(from, to) in parts {
        let inside: Vec<usize> = (0..words.len()).filter(|i| words[*i].start < to && words[*i].end > from).collect();
        let stays: Vec<usize> = inside.iter().copied().filter(|i| !words[*i].goes || words[*i].sure < SURE || words[*i].end - words[*i].start > LONGEST).collect();
        left.extend(stays.iter().filter(|i| words[**i].goes).map(|i| Left { start: words[*i].start, end: words[*i].end, word: Some(*i), why: Why::Unsure }));
        let going: Vec<usize> = inside.iter().copied().filter(|i| !stays.contains(i)).collect();
        // Between each two words that stay, and before the first and after the last.
        let mut before = from;
        let mut first = true;
        for (nth, next) in stays.iter().map(|i| Some(&words[*i])).chain([None]).enumerate() {
            let until = next.map_or(to, |w| w.start.clamp(from, to));
            if until > before {
                let gap = Gap { from: before, to: until, opens: first, closes: next.is_none(), range };
                let here: Vec<usize> = going.iter().copied().filter(|i| words[*i].start < until && words[*i].end > before).collect();
                let round: Vec<usize> = stays[nth.saturating_sub(BESIDE.0)..(nth + BESIDE.1).min(stays.len())].to_vec();
                gap.find(words, (&here, &round), loud, pause, frame, &mut cuts, &mut left)?;
            }
            before = before.max(next.map_or(to, |w| w.end.min(to)));
            first = false;
        }
        let known = |i: usize, cuts: &[Cut], left: &[Left]| cuts.iter().any(|c| c.words.contains(&i)) || left.iter().any(|l| l.word == Some(i));
        for i in inside.iter().copied().filter(|i| words[*i].goes) {
            if !known(i, &cuts, &left) {
                left.push(Left { start: words[i].start, end: words[i].end, word: Some(i), why: Why::Joined });
            }
        }
    }
    left.retain(|l| l.start < range.1 && l.end > range.0);
    left.sort_by_key(|l| (l.start, l.end));
    left.dedup();
    Ok((cuts, left))
}

/// What lies between two words that stay.
struct Gap {
    from: i64,
    to: i64,
    /// Nothing is said before it in this part, or after it.
    opens: bool,
    closes: bool,
    /// Where a cut may be.
    range: Part,
}

impl Gap {
    #[allow(clippy::too_many_arguments)]
    fn find(&self, words: &[Word], (here, round): (&[usize], &[usize]), loud: &dyn Fn(i64) -> Loud, pause: i64, frame: Time, cuts: &mut Vec<Cut>, left: &mut Vec<Left>) -> Result<()> {
        // Each filler with the quiet round it, those in a row as one.
        let mut go: Vec<Filler> = Vec::new();
        for f in here.iter().filter_map(|i| self.filler(words, *i, loud)).filter(|f| in_place(words, round, f, loud)) {
            match go.last_mut().filter(|l| f.sound.0 < l.sound.1 || f.room.0 <= l.room.1) {
                Some(l) => {
                    (l.sound.1, l.room.1, l.edge.1) = (l.sound.1.max(f.sound.1), l.room.1.max(f.room.1), f.edge.1);
                    l.words.extend(f.words);
                }
                None => go.push(f),
            }
        }
        for f in &go {
            cuts.push(f.cut(pause, frame)?);
        }

        // The quiet between all other sounds. What is just after the word before and is no voice is the end of it, such
        // as an s, and what is just before the next word the beginning of that.
        let mut sound: Vec<(i64, i64)> = Vec::new();
        for (a, b) in sounds(loud, Loud::Quiet, self.from, self.to) {
            let soft = b - a <= CLICK || sounds(loud, Loud::Low, a, b).is_empty();
            let of_word = soft && (!self.opens && a - self.from < SOFT || !self.closes && self.to - b < SOFT) || a == self.from || b == self.to;
            let of_filler = here.iter().any(|i| a < words[*i].end + 2 * EARLY && b > words[*i].start - 2 * EARLY);
            if !of_word && !of_filler {
                if b - a <= CLICK {
                    continue;
                }
                if self.to - self.from > pause {
                    left.push(Left { start: a, end: b, word: None, why: Why::Sound });
                }
            }
            sound.push((a, b));
        }
        let ends = std::iter::once(self.from).chain(sound.iter().map(|s| s.1));
        let starts = sound.iter().map(|s| s.0).chain([self.to]);
        for (from, to) in ends.zip(starts) {
            // How somebody begins or ends a recording is not a pause between words.
            let edge = self.opens && from == self.from || self.closes && to == self.to;
            if edge || to - from < pause + WORTH || go.iter().any(|f| f.room.0 < to && f.room.1 > from) {
                continue;
            }
            let n = frames(to - from - pause, frame);
            let ms = |n: i64| n as f64 * 1000.0 * frame.as_f64();
            let start = from + (((to - from) as f64 - ms(n)) / 2.0) as i64;
            // Of that what is in the range that was asked for.
            let (a, b) = (start.max(self.range.0), (start as f64 + ms(n)).min(self.range.1 as f64));
            let n = if a == start && b < self.range.1 as f64 { n } else { frames(b.floor() as i64 - a, frame) };
            if n > 0 {
                let start = thousandths(a)?;
                cuts.push(Cut { start, end: start.plus(frame.times(Time::int(n))?)?, words: Vec::new() });
            }
        }
        Ok(())
    }

    /// The sound of filler `i`. `None`: it runs on into a word at full voice.
    fn filler(&self, words: &[Word], i: usize, loud: &dyn Fn(i64) -> Loud) -> Option<Filler> {
        let w = &words[i];
        let of = |over: Loud| {
            let all = sounds(loud, over, self.from, self.to);
            let mut mine = all.into_iter().filter(|(a, b)| *a < w.end && *b > w.start);
            let first = mine.next()?;
            Some((first.0, mine.last().map_or(first.1, |l| l.1)))
        };
        // One that was only breathed has no voice.
        let sound = of(Loud::Low).or_else(|| of(Loud::Quiet))?;
        let free = (self.opens || sound.0 - self.from >= BY_WORD) && (self.closes || self.to - sound.1 >= BY_WORD);
        let asked = sound.0 >= self.range.0 && sound.1 <= self.range.1;
        if !free || !asked || sound.0 < w.start - EARLY || sound.1 > w.end + LATE {
            return None;
        }
        // It may fade out, and then there may be quiet. A soft sound that goes on for longer is the next word's, or the
        // last one's: then the cut is where the voice ends.
        let quiet = |t: i64| loud(t) == Loud::Quiet;
        let mut end = sound.1;
        while end < self.to && end - sound.1 < FADE && loud(end) == Loud::Low {
            end = next(end).min(self.to);
        }
        let mut after = end;
        while after < self.to && quiet(after) {
            after = next(after).min(self.to);
        }
        let mut start = sound.0;
        while start > self.from && sound.0 - start < FADE && loud(last(start)) == Loud::Low {
            start = last(start).max(self.from);
        }
        let mut before = start;
        while before > self.from && quiet(last(before)) {
            before = last(before).max(self.from);
        }
        let (start, before) = if before < start { (start, before) } else { (sound.0, sound.0) };
        let (end, after) = if after > end { (end, after) } else { (sound.1, sound.1) };
        // Nothing past the range goes, not even quiet.
        let (start, end) = (start.max(self.range.0), end.min(self.range.1));
        let room = (before.max(self.range.0), after.min(self.range.1));
        let edge = (self.opens && before == self.from && room.0 == before, self.closes && after == self.to && room.1 == after);
        Some(Filler { sound: (start, end), room, edge, words: vec![i] })
    }
}

/// Whether each of the words `round` a filler has a voice where the model says
/// it is. It can set a word too early, in the quiet, and then what sounds where
/// the filler should be is that word.
fn in_place(words: &[Word], round: &[usize], f: &Filler, loud: &dyn Fn(i64) -> Loud) -> bool {
    round.iter().all(|&i| {
        let w = &words[i];
        if w.end < f.sound.0 - NEAR || w.start > f.sound.1 + NEAR {
            return true;
        }
        // Up to the next word: the model gives some only a moment.
        let until = words.get(i + 1).map_or(w.end, |n| w.end.max(n.start.min(w.end + SOFT)));
        sounds(loud, Loud::Low, w.start, until).iter().any(|(a, b)| *b <= f.sound.0 || *a >= f.sound.1 || *a < f.sound.0 && *b > f.sound.1)
    })
}

fn next(at: i64) -> i64 {
    (at.div_euclid(STEP) + 1) * STEP
}

fn last(at: i64) -> i64 {
    (at - 1).div_euclid(STEP) * STEP
}

fn frames(ms: i64, frame: Time) -> i64 {
    (ms as f64 / (1000.0 * frame.as_f64()) + 1e-9).floor() as i64
}

/// A filler that can go: from when to when it sounds, and with the quiet round it.
struct Filler {
    sound: (i64, i64),
    room: (i64, i64),
    /// Nothing is said before it, or after it.
    edge: (bool, bool),
    words: Vec<usize>,
}

impl Filler {
    /// All of its sound, and of the quiet round it what is more than a pause may be.
    fn cut(&self, pause: i64, frame: Time) -> Result<Cut> {
        let ((start, end), (from, to)) = (self.sound, self.room);
        let (ahead, behind) = (start - from, to - end);
        let mut h = ahead.min(pause / 2);
        let t = if self.edge.1 { behind } else { behind.min(pause - h) };
        h = if self.edge.0 { ahead } else { ahead.min((pause - t).max(0)) };
        // Where the cut may begin and end at most.
        let a = if self.edge.0 { from } else { (from + BY_WORD).min(start) };
        let b = if self.edge.1 { to } else { (to - BY_WORD).max(end) };
        let ms = |n: i64| n as f64 * 1000.0 * frame.as_f64();
        let mut n = frames((to - t) - (from + h), frame);
        if ms(n) < (end - start) as f64 {
            n += 1;
        }
        // The start nearest to the one wanted from which it covers the sound and touches nothing else.
        let earliest = (end as f64 - ms(n)).ceil().max(a as f64) as i64;
        let latest = (b as f64 - ms(n)).floor().min(start as f64) as i64;
        let words = self.words.clone();
        if n >= 1 && earliest <= latest {
            let start = thousandths((from + h).clamp(earliest, latest))?;
            return Ok(Cut { start, end: start.plus(frame.times(Time::int(n))?)?, words });
        }
        // No room for whole frames: to the thousandth.
        Ok(Cut { start: thousandths((from + h).max(a).min(start))?, end: thousandths((to - t).min(b).max(end))?, words })
    }
}

fn thousandths(ms: i64) -> Result<Time> {
    Time::int(ms).over(Time::int(1000))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sound where a word is, and in `more`.
    fn of(words: &[(i64, i64, bool)], more: &[(i64, i64)], len: i64, pause: i64) -> (Vec<(i64, i64, Vec<usize>)>, Vec<Left>) {
        let loud = |t: i64| words.iter().map(|w| (w.0, w.1)).chain(more.iter().copied()).any(|(a, b)| t + STEP > a && t < b);
        let words: Vec<Word> = words.iter().map(|w| Word { start: w.0, end: w.1, sure: 1.0, goes: w.2 }).collect();
        let (cuts, left) = find(&words, &[(0, len)], (0, len), &|t| if loud(t) { Loud::Voice } else { Loud::Quiet }, pause, Time::new(1, 25).unwrap()).unwrap();
        let ms = |t: Time| (t.as_f64() * 1000.0).round() as i64;
        for c in &cuts {
            for (i, w) in words.iter().enumerate() {
                let (a, b) = (ms(c.start), ms(c.end));
                assert!(if c.words.contains(&i) { a <= w.start && b >= w.end } else { b <= w.start || a >= w.end }, "{c:?} and {w:?}");
            }
            let quiet_beside = ms(c.end) - ms(c.start);
            assert!(quiet_beside % 40 == 0 || quiet_beside < 400, "whole frames where there is room");
        }
        (cuts.iter().map(|c| (ms(c.start), ms(c.end), c.words.clone())).collect(), left)
    }

    #[test]
    fn a_filler_goes_with_the_quiet_that_is_too_much() {
        let (cuts, left) = of(&[(500, 900, false), (1200, 1500, true), (2000, 2400, false)], &[], 3000, 500);
        assert_eq!((cuts.len(), left.len()), (1, 0));
        let gap = 2000 - 900 - (cuts[0].1 - cuts[0].0);
        assert!((500..540).contains(&gap), "{cuts:?} leaves {gap}");
        // With less quiet than that, it keeps all there is.
        let (cuts, _) = of(&[(500, 900, false), (1000, 1300, true), (1400, 1800, false)], &[], 3000, 500);
        let gap = 1400 - 900 - (cuts[0].1 - cuts[0].0);
        assert!((140..=180).contains(&gap), "{cuts:?} leaves {gap}");
    }

    #[test]
    fn a_filler_that_runs_into_a_word_stays() {
        for beside in [[(500, 900, false), (900, 1300, true), (1500, 1800, false)], [(500, 900, false), (1100, 1500, true), (1500, 1800, false)]] {
            let (cuts, left) = of(&beside, &[], 3000, 500);
            assert_eq!((cuts.len(), left[0].why, left[0].word), (0, Why::Joined, Some(1)), "{beside:?}");
        }
    }

    #[test]
    fn a_long_pause_is_cut_in_its_middle_and_one_at_the_edge_is_left() {
        let (cuts, _) = of(&[(1500, 1900, false), (4000, 4300, false)], &[], 8000, 500);
        assert_eq!(cuts.len(), 1);
        let (before, after) = (cuts[0].0 - 1900, 4000 - cuts[0].1);
        assert!((before - after).abs() <= 1 && (500..540).contains(&(before + after)), "{cuts:?}");
        assert_eq!(of(&[(500, 900, false), (1450, 1800, false)], &[], 2000, 500).0, [], "a little over is no reason to cut");
    }

    #[test]
    fn a_sound_nobody_understood_stays_and_is_told_of() {
        let (cuts, left) = of(&[(500, 900, false), (4000, 4300, false)], &[(2000, 2400)], 5000, 500);
        assert_eq!(left, [Left { start: 2000, end: 2400, word: None, why: Why::Sound }]);
        assert!(cuts.len() == 2 && cuts.iter().all(|c| c.1 <= 2000 || c.0 >= 2400), "{cuts:?}");
        // A click is no reason, nor is the t a word ends with a word of its own.
        assert_eq!(of(&[(500, 900, false), (4000, 4300, false)], &[(2000, 2030)], 5000, 500).0.len(), 1);
        let (cuts, left) = of(&[(500, 900, false), (4000, 4300, false)], &[(980, 1010)], 5000, 500);
        assert!(left.is_empty() && cuts[0].0 >= 1010 + 200, "{cuts:?}");
    }

    #[test]
    fn a_filler_at_the_very_start_goes_and_two_in_a_row_go_as_one() {
        let (cuts, _) = of(&[(0, 300, true), (500, 900, false)], &[], 1000, 500);
        assert!(cuts[0].0 == 0 && cuts[0].1 >= 300 && cuts[0].1 <= 480, "{cuts:?}");
        let (cuts, _) = of(&[(500, 900, false), (1100, 1300, true), (1500, 1700, true), (1900, 2200, false)], &[], 3000, 500);
        assert_eq!((cuts.len(), cuts[0].2.clone()), (1, vec![1, 2]));
    }

    #[test]
    fn one_the_model_was_not_sure_of_stays() {
        let words = [Word { start: 500, end: 800, sure: 0.4, goes: true }];
        let (cuts, left) = find(&words, &[(0, 2000)], (0, 2000), &|t| if (500..800).contains(&t) { Loud::Voice } else { Loud::Quiet }, 500, Time::new(1, 25).unwrap()).unwrap();
        assert_eq!((cuts.len(), left[0].why), (0, Why::Unsure));
    }

    #[test]
    fn quiet_is_known_beside_speech_and_not_under_music() {
        // Half a second of each in turn: a tone at a fifth, and a little noise or a lot.
        let of = |under: i16| (0..20_000).map(|t| if t / 500 % 2 == 0 { 6500 } else { under }).collect::<Vec<i16>>();
        let q = loudness(&of(40));
        assert_eq!([q[10], q[60], q[110], q[160]], [Loud::Voice, Loud::Quiet, Loud::Voice, Loud::Quiet]);
        assert!(loudness(&of(4000)).iter().all(|q| *q == Loud::Voice), "a third under the voice is not quiet");
    }

    /// "But uh": the model has the but in the quiet before it, and both sound as one.
    #[test]
    fn a_filler_stays_where_a_word_is_not_where_it_should_be() {
        let of = |but: (i64, i64)| {
            let words = [(500, 800, false), (but.0, but.1, false), (1300, 1600, true), (2000, 2300, false)].map(|w| Word { start: w.0, end: w.1, sure: 1.0, goes: w.2 });
            let loud = |t: i64| if [(500, 800), (1000, 1100), (1220, 1600), (2000, 2300)].iter().any(|(a, b)| (*a..*b).contains(&t)) { Loud::Voice } else { Loud::Quiet };
            find(&words, &[(0, 3000)], (0, 3000), &loud, 500, Time::new(1, 25).unwrap()).unwrap()
        };
        assert_eq!(of((1000, 1100)).0.len(), 1);
        let (cuts, left) = of((1120, 1200));
        assert_eq!((cuts, left[0].why), (vec![], Why::Joined));
    }

    /// "Souh", asked for from the middle on: what is before is still looked at.
    #[test]
    fn the_edge_of_what_is_asked_for_is_no_edge_of_the_sound() {
        let words = [(1000, 1300, false), (1300, 1600, true), (3000, 3300, false), (3300, 3600, false)].map(|w| Word { start: w.0, end: w.1, sure: 1.0, goes: w.2 });
        let loud = |t: i64| if (1000..1600).contains(&t) || (3000..3600).contains(&t) { Loud::Voice } else { Loud::Quiet };
        let find = |range| find(&words, &[(0, 5000)], range, &loud, 500, Time::new(1, 25).unwrap()).unwrap();
        for from in [1200, 1282, 1300, 1310] {
            let (cuts, left) = find((from, 5000));
            assert!(cuts.iter().all(|c| c.start >= Time::new(1600, 1000).unwrap() && c.words.is_empty()), "{from}: {cuts:?}");
            assert_eq!((left[0].word, left[0].why), (Some(1), Why::Joined));
        }
        // Of a pause only the part that was asked for goes.
        let (cuts, _) = find((2200, 5000));
        assert!(cuts.len() == 1 && cuts[0].start >= Time::new(2200, 1000).unwrap(), "{cuts:?}");
        let (cuts, _) = find((0, 2200));
        assert!(cuts.len() == 1 && cuts[0].end <= Time::new(2200, 1000).unwrap(), "{cuts:?}");
    }

    /// "Uh space": the s is soft, and the model says that the word begins after it.
    #[test]
    fn a_soft_beginning_stays_with_its_word() {
        let words = [(500, 800, false), (1000, 1300, true), (1700, 2000, false)].map(|w| Word { start: w.0, end: w.1, sure: 1.0, goes: w.2 });
        let loud = |low: (i64, i64)| move |t: i64| if (low.0..low.1).contains(&t) { Loud::Low } else if words_at(t) { Loud::Voice } else { Loud::Quiet };
        fn words_at(t: i64) -> bool {
            (500..800).contains(&t) || (1000..1300).contains(&t) || (1700..2000).contains(&t)
        }
        for low in [(1520, 1640), (1300, 1640)] {
            let (cuts, _) = find(&words, &[(0, 3000)], (0, 3000), &loud(low), 500, Time::new(1, 25).unwrap()).unwrap();
            assert!(cuts.len() == 1 && cuts[0].end <= Time::new(low.0, 1000).unwrap(), "{low:?}: {cuts:?}");
        }
    }

    /// "Is uh from": the voice sinks between them and is never still.
    #[test]
    fn a_filler_between_two_low_places_goes_and_takes_nothing_with_it() {
        let words = [(500, 800, false), (830, 1100, true), (1150, 1500, false)].map(|w| Word { start: w.0, end: w.1, sure: 1.0, goes: w.2 });
        let loud = |low: [(i64, i64); 2]| move |t: i64| if low.iter().any(|(a, b)| (*a..*b).contains(&t)) { Loud::Low } else { Loud::Voice };
        let find = |low| find(&words, &[(0, 2000)], (0, 2000), &loud(low), 500, Time::new(1, 25).unwrap()).unwrap();
        let (cuts, left) = find([(790, 830), (1100, 1160)]);
        assert_eq!((cuts, left), (vec![Cut { start: Time::new(830, 1000).unwrap(), end: Time::new(1100, 1000).unwrap(), words: vec![1] }], vec![]));
        // With one on one side alone it stays.
        assert_eq!(find([(790, 830), (1500, 1600)]).0, []);
    }
}
