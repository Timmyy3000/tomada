//! Captions that follow the voice: when each word of a cue is spoken, and how
//! the word that is spoken now is shown. The line is laid out once, whole, so
//! nothing moves when the next word comes.

use crate::captions::Laid;
use crate::contract::{CaptionLook, Code, Cue, Error, Rect, Result, State, Time};
use crate::text::{Shape, Xf};

/// Of the spoken word, when the style names no other: `#ffd60a`.
pub const HIGHLIGHT: [u8; 3] = [0xff, 0xd6, 0x0a];
/// Seconds a word takes to pop in, and of those the ones it fades in.
const POP: f64 = 0.2;
const FADE: f64 = 0.08;
/// The finest a time is kept.
const MAX_DEN: i64 = 1_000_000;

fn part(n: i64, of: i64) -> Result<Time> {
    Time::int(n).over(Time::int(of))
}

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

pub fn count(text: &str) -> usize {
    text.split_whitespace().count()
}

/// How long a word takes to say, as far as its letters tell.
fn weight(word: &str) -> i64 {
    2 * word.chars().filter(|c| c.is_alphanumeric()).count() as i64 + 3
}

/// Whole thousandths of a second: what a guess is made in. A fraction of any kind has some.
fn ms(t: Time) -> i64 {
    (t.as_f64() * 1000.0).floor() as i64
}

/// Starts for `words` one after the other from `from` on, until `until`: each as long as it is written.
fn spread(words: &[&str], from: i64, until: i64) -> Result<Vec<Time>> {
    let all: i64 = words.iter().map(|w| weight(w)).sum();
    let mut gone = 0;
    words
        .iter()
        .map(|w| {
            let at = from + ((until - from).max(0) as f64 * gone as f64 / all.max(1) as f64) as i64;
            gone += weight(w);
            part(at, 1000)
        })
        .collect()
}

/// Times that were worked out, as they are kept: none before the cue or the word in front of it, and no finer than they may be.
fn settled(words: &mut [Time]) -> Result<()> {
    let mut last = Time::ZERO;
    for w in words {
        if w.den() > MAX_DEN {
            *w = part(ms(*w), 1000)?;
        }
        *w = (*w).max(last);
        last = *w;
    }
    Ok(())
}

/// When each word of a cue is spoken, from its start. Where the cue does not
/// know, a guess by how long the words are.
pub fn starts(cue: &Cue) -> Result<Vec<Time>> {
    if knows(cue) {
        return Ok(cue.words.clone());
    }
    spread(&cue.text.split_whitespace().collect::<Vec<_>>(), 0, length(cue))
}

/// How long a cue stays, in thousandths of a second.
fn length(cue: &Cue) -> i64 {
    ((cue.end.as_f64() - cue.start.as_f64()) * 1000.0).floor() as i64
}

/// Whether a cue has a time for each of its words.
pub fn knows(cue: &Cue) -> bool {
    !cue.words.is_empty() && cue.words.len() == count(&cue.text)
}

/// The rules of a cue's word times.
pub fn valid(cue: &Cue) -> Result<()> {
    if cue.words.is_empty() {
        return Ok(());
    }
    if cue.words.len() != count(&cue.text) {
        return Err(invalid(format!("cue {:?} has {} words and {} times in words: give one for each, in seconds from the cue's start", cue.id, count(&cue.text), cue.words.len())));
    }
    if cue.words[0].is_negative() || !cue.words.is_sorted() || cue.words.iter().any(|w| w.den() > MAX_DEN || *w > Time::int(1_000_000)) {
        return Err(invalid(format!("the word times of cue {:?} are seconds from its start, 0 or later, in order, as fractions whose denominator is at most {MAX_DEN}", cue.id)));
    }
    Ok(())
}

/// Whether a word is spoken when its cue is over.
fn late(cue: &Cue, word: Time) -> bool {
    match cue.start.plus(word) {
        Ok(at) => at >= cue.end,
        Err(_) => word.as_f64() >= cue.end.as_f64() - cue.start.as_f64(),
    }
}

/// Whether one text can be the other put right: it begins or ends with the same word.
pub fn akin(a: &str, b: &str) -> bool {
    let (mut a, mut b) = (a.split_whitespace(), b.split_whitespace());
    a.next() == b.next() || a.next_back().is_some_and(|w| b.next_back() == Some(w))
}

/// Word times somebody gives: each while the cue is there.
pub fn given(cue: &Cue) -> Result<()> {
    valid(cue)?;
    match cue.words.last() {
        Some(last) if late(cue, *last) => Err(invalid(format!("a word of cue {:?} would be spoken {last} s after the cue's start, and it is over then: words count from the cue's start, not from the film's", cue.id))),
        _ => Ok(()),
    }
}

/// The cue with other words: those that stay keep their times, and what is new between them shares the time there is.
pub fn reworded(cue: &mut Cue, text: &str) -> Result<()> {
    let known = knows(cue);
    let was = std::mem::replace(&mut cue.text, text.to_string());
    if !known {
        cue.words.clear();
        return Ok(());
    }
    let (old, new): (Vec<&str>, Vec<&str>) = (was.split_whitespace().collect(), text.split_whitespace().collect());
    if old.len() == new.len() || new.is_empty() {
        return Ok(());
    }
    let front = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let mut back = old[front..].iter().rev().zip(new[front..].iter().rev()).take_while(|(a, b)| a == b).count();
    if front == 0 && back == old.len() {
        // What comes in before the first word takes some of its time: there is none before it.
        back -= 1;
    }
    let until = if back == 0 { length(cue) } else { ms(cue.words[old.len() - back]) };
    let from = match front {
        n if n < old.len() - back => ms(cue.words[n]),
        0 => 0,
        // Nothing went, something came in: the word before it gives half of its time.
        n => ms(cue.words[n - 1]).saturating_add(until) / 2,
    };
    // A word that began when the cue is over by now makes no room for others.
    let from = if from < until { from } else { front.checked_sub(1).map_or(0, |n| ms(cue.words[n])).saturating_add(until) / 2 };
    let mut words = cue.words[..front].to_vec();
    words.extend(spread(&new[front..new.len() - back], from, until)?);
    // Exact where it stays the time of a word there was.
    if let (Some(w), Some(old)) = (words.get_mut(front), cue.words.get(front).filter(|w| front < old.len() - back && ms(**w) == from)) {
        *w = *old;
    }
    words.extend(&cue.words[old.len() - back..]);
    cue.words = words;
    settled(&mut cue.words)
}

/// The cue at another time. Moved as it is, its words go along; with an edge
/// trimmed, or both apart from or to each other, they stay on the speech. Moved
/// and made longer or shorter at once, they take their share of the new length.
pub fn retimed(cue: &mut Cue, start: Time, end: Time) -> Result<()> {
    // Both edges the same way: it went somewhere else.
    let apart = start > cue.start && end > cue.end || start < cue.start && end < cue.end;
    let was = length(cue);
    let by = start.as_f64() - cue.start.as_f64();
    let same = match (end.minus(start), cue.end.minus(cue.start)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    let from = cue.start;
    (cue.start, cue.end) = (start, end);
    if start == from || same || cue.words.is_empty() {
        return Ok(());
    }
    let now = length(cue);
    for w in &mut cue.words {
        *w = if apart {
            part((ms(*w) as f64 * now as f64 / was.max(1) as f64) as i64, 1000)?
        } else {
            // Exact where that fits.
            match start.minus(from).and_then(|by| w.minus(by)) {
                Ok(w) => w,
                Err(_) => part(((w.as_f64() - by) * 1000.0).floor().max(0.0) as i64, 1000)?,
            }
        };
    }
    settled(&mut cue.words)
}

/// The words of a cue in a film that lost time: `now` says where a moment of it has gone.
pub fn shortened(cue: &mut Cue, now: impl Fn(Time) -> Result<Time>) -> Result<()> {
    let start = now(cue.start)?;
    for w in &mut cue.words {
        // Exact where that fits.
        *w = match cue.start.plus(*w).and_then(&now).and_then(|at| at.minus(start)) {
            Ok(w) => w,
            Err(_) => part((ms(now(part(ms(cue.start) + ms(*w), 1000)?)?) - ms(start)).max(0), 1000)?,
        };
    }
    (cue.start, cue.end) = (start, now(cue.end)?);
    settled(&mut cue.words)
}

/// The frame a word is spoken from.
pub fn frame(cue: &Cue, word: Time, rate: Time) -> i64 {
    let exact = cue.start.plus(word).and_then(|at| at.times(rate)).map(|at| at.ceil());
    exact.unwrap_or_else(|_| ((cue.start.as_f64() + word.as_f64()) * rate.as_f64()).ceil() as i64)
}

/// What to say when captions that follow the voice do not know when their
/// words are spoken, or have words that come when they are over.
pub fn notes(before: &State, after: &State) -> Vec<String> {
    let of = |s: &State, is: &dyn Fn(&Cue) -> bool| -> usize {
        let Some(track) = s.timeline.as_ref().and_then(|t| t.captions.as_ref()).filter(|t| !t.hidden) else { return 0 };
        track.cues.iter().filter(|c| crate::captions::look(&crate::captions::style_of(&track.style, c)).is_some() && is(c)).count()
    };
    let guessed = |c: &Cue| !knows(c) && count(&c.text) > 1;
    let over = |c: &Cue| knows(c) && c.words.last().is_some_and(|w| late(c, *w));
    let cues = |s: &State| s.timeline.as_ref().and_then(|t| t.captions.as_ref()).map(|t| t.cues.clone()).unwrap_or_default();
    let old: std::collections::HashSet<String> = if of(before, &over) == 0 { Default::default() } else { cues(before).into_iter().filter(|c| over(c)).map(|c| c.id).collect() };
    let mut out = Vec::new();
    let many = |n: usize| if n == 1 { "1 caption has".to_string() } else { format!("{n} captions have") };
    // Said when there are some, and not again for each one more.
    let n = of(after, &guessed);
    if n > 0 && of(before, &guessed) == 0 {
        out.push(format!("{} no times for their words: the look goes by how long the words are, which can be a few tenths of a second off. captions_make with replace gives them the times of the speech", many(n)));
    }
    let n = of(after, &|c| over(c) && !old.contains(&c.id));
    if n > 0 {
        out.push(format!("{} words that are spoken after it ends, and never light up: give it a later end, or take them out of its text", many(n)));
    }
    out
}

// ------------------------------------------------------------------ the picture

struct Word {
    /// Which word of the cue it is: one that is broken over lines has a piece in each.
    nth: usize,
    letters: Vec<Shape>,
    outline: Vec<Shape>,
    /// What its shadow is of, where that falls.
    shadow: Vec<Shape>,
    x0: f64,
    x1: f64,
    base: f64,
}

/// A cue whose words are drawn one by one.
pub struct Words {
    look: CaptionLook,
    words: Vec<Word>,
    size: f64,
    drop: f64,
    color: [u8; 3],
    outline_color: [u8; 3],
    lit: [u8; 3],
    /// With a backing of its own there is no shadow.
    backed: bool,
}

/// Shapes in one colour: those of the cue as they lie, or made for a frame.
pub enum Inks<'a> {
    Lying(Vec<&'a Shape>, [f32; 4]),
    Made(Vec<Shape>, [f32; 4]),
}

/// What a frame shows: the shadow, black and to be faded as one, and all else in order.
#[derive(Default)]
pub struct Shown<'a> {
    pub shadow: Vec<Inks<'a>>,
    pub ink: Vec<Inks<'a>>,
}

fn rgba(rgb: [u8; 3], a: f64) -> [f32; 4] {
    [rgb[0] as f32 / 255.0, rgb[1] as f32 / 255.0, rgb[2] as f32 / 255.0, a as f32]
}

/// Black or white, whichever is read better on it.
fn on(rgb: [u8; 3]) -> [u8; 3] {
    let bright = 0.299 * rgb[0] as f64 + 0.587 * rgb[1] as f64 + 0.114 * rgb[2] as f64;
    if bright > 140.0 { [0x11; 3] } else { [0xff; 3] }
}

/// `s` times as large about a point.
fn sized(shape: &Shape, s: f64, (cx, cy): (f64, f64)) -> Shape {
    let (x, y) = (|v: f64| cx + (v - cx) * s, |v: f64| cy + (v - cy) * s);
    let b = shape.bounds;
    Shape { segs: shape.segs.iter().map(|g| [x(g[0]), y(g[1]), x(g[2]), y(g[3])]).collect(), bounds: Rect { x0: x(b.x0), y0: y(b.y0), x1: x(b.x1), y1: y(b.y1) } }
}

impl Words {
    /// `texts` are the lines as wrapped, `outline` makes a letter's outline.
    pub(crate) fn of(look: CaptionLook, highlight: Option<[u8; 3]>, texts: &[crate::captions::Row], laid: &Laid, mut outline: impl FnMut(usize, &crate::shape::Glyph) -> Result<Option<Shape>>) -> Result<Words> {
        let mut words: Vec<Word> = Vec::new();
        for (row, line) in texts.iter().zip(&laid.lines) {
            // A word that goes on here is another piece of the one before, and spoken with it.
            let first = words.len();
            let begins = words.last().map_or(0, |w: &Word| if row.goes_on { w.nth } else { w.nth + 1 });
            // Which word each character is of: a line that runs to the left begins on the right.
            let (mut of, mut n, mut within) = (Vec::new(), words.len(), false);
            for c in row.text.chars() {
                if c.is_whitespace() {
                    n += within as usize;
                    within = false;
                    of.push(None);
                } else {
                    within = true;
                    of.push(Some(n));
                }
            }
            let last = n + within as usize;
            words.extend((first..last).map(|i| Word { nth: begins + i - first, letters: Vec::new(), outline: Vec::new(), shadow: Vec::new(), x0: f64::INFINITY, x1: f64::NEG_INFINITY, base: 0.0 }));
            for k in &line.clusters {
                // A mark over a space is of the word that follows.
                let Some(w) = of.iter().skip(k.start as usize).copied().find_map(|n| n).or(last.checked_sub(1)).filter(|_| !line.glyphs[k.glyphs.clone()].iter().all(|g| g.shape.is_empty())).map(|n| &mut words[n]) else { continue };
                (w.x0, w.x1) = (w.x0.min(k.x0), w.x1.max(k.x1));
                for g in &line.glyphs[k.glyphs.clone()] {
                    w.base = g.origin.1 + g.up;
                    if g.shape.is_empty() {
                        continue;
                    }
                    let around = outline(k.font, g)?;
                    w.shadow.push(crate::outline::moved(around.as_ref().unwrap_or(&g.shape), 0.0, laid.drop));
                    w.outline.extend(around);
                    w.letters.push(g.shape.clone());
                }
            }
        }
        let lit = highlight.unwrap_or(if look == CaptionLook::Pop { laid.color } else { HIGHLIGHT });
        Ok(Words { look, words, size: laid.size, drop: laid.drop, color: laid.color, outline_color: laid.outline_color, lit, backed: laid.backing.is_some() })
    }

    pub fn bytes(&self) -> usize {
        self.words.iter().flat_map(|w| w.letters.iter().chain(&w.outline).chain(&w.shadow)).map(|s| std::mem::size_of_val(&s.segs[..]) + std::mem::size_of::<Shape>()).sum()
    }

    /// What decides how it looks at a frame: the word that is spoken, and how
    /// long ago those that still pop in began. `starts` are frames.
    pub fn state(&self, starts: &[i64], frame: i64, rate: f64) -> Vec<i64> {
        let now = starts.iter().rposition(|s| *s <= frame).map_or(-1, |i| i as i64);
        let mut out = vec![now];
        if self.look == CaptionLook::Pop {
            out.extend(starts.iter().map(|s| frame - s).filter(|age| (0..(POP * rate).ceil() as i64).contains(age)));
        }
        out
    }

    pub fn at(&self, starts: &[i64], frame: i64, rate: f64) -> Shown<'_> {
        let now = starts.iter().rposition(|s| *s <= frame);
        let boxed = self.look == CaptionLook::Box;
        let (white, black) = (rgba(self.color, 1.0), [0.0, 0.0, 0.0, 1.0]);
        let (mut shadow, mut outline, mut letters) = (Vec::new(), Vec::new(), Vec::new());
        let mut out = Shown::default();
        let (mut under, mut over) = (Vec::new(), Vec::new());
        for w in &self.words {
            let i = w.nth;
            let lit = now == Some(i);
            // How long it has been there, this frame counted.
            let age = (frame - starts.get(i).copied().unwrap_or(0) + 1) as f64 / rate;
            if self.look == CaptionLook::Pop && age <= 0.0 {
                continue;
            }
            if self.look == CaptionLook::Pop && age < POP {
                // Past its size and back.
                let u = age / POP - 1.0;
                let (s, a) = (0.5 + 0.5 * (1.0 + 3.2 * u * u * u + 2.2 * u * u), (age / FADE).min(1.0));
                let about = ((w.x0 + w.x1) / 2.0, w.base - 0.35 * self.size);
                let made = |all: &[Shape]| all.iter().map(|g| sized(g, s, about)).collect::<Vec<_>>();
                if !self.backed {
                    out.shadow.push(Inks::Made(made(&w.shadow), [0.0, 0.0, 0.0, a as f32]));
                }
                under.push(Inks::Made(made(&w.outline), rgba(self.outline_color, a)));
                over.push(Inks::Made(made(&w.letters), rgba(if lit { self.lit } else { self.color }, a)));
                continue;
            }
            if boxed && lit && !w.letters.is_empty() {
                let (beside, up, down) = (0.12 * self.size, 0.86 * self.size, 0.30 * self.size);
                let mut plate = Shape::new();
                plate.add_outline(&crate::captions::rounded_rect(w.x0 - beside, w.base - up, w.x1 + beside, w.base + down, 0.16 * self.size), Xf { sx: 1.0, sy: 1.0, tx: 0.0, ty: 0.0 });
                if !self.backed {
                    out.shadow.push(Inks::Made(vec![crate::outline::moved(&plate, 0.0, self.drop)], black));
                }
                under.push(Inks::Made(vec![plate], rgba(self.lit, 1.0)));
                over.push(Inks::Lying(w.letters.iter().collect(), rgba(on(self.lit), 1.0)));
                continue;
            }
            shadow.extend(&w.shadow);
            outline.extend(&w.outline);
            if lit && !boxed {
                over.push(Inks::Lying(w.letters.iter().collect(), rgba(self.lit, 1.0)));
            } else {
                letters.extend(&w.letters);
            }
        }
        if !self.backed && !shadow.is_empty() {
            out.shadow.push(Inks::Lying(shadow, black));
        }
        if !outline.is_empty() {
            out.ink.push(Inks::Lying(outline, rgba(self.outline_color, 1.0)));
        }
        out.ink.extend(under);
        if !letters.is_empty() {
            out.ink.push(Inks::Lying(letters, white));
        }
        out.ink.extend(over);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(text: &str, end: i64, words: &[(i64, i64)]) -> Cue {
        Cue { id: "c".into(), start: Time::int(10), end: Time::int(10 + end), text: text.into(), heard: None, style: None, group: None, words: words.iter().map(|(n, d)| Time::new(*n, *d).unwrap()).collect() }
    }

    fn times(c: &Cue) -> String {
        c.words.iter().map(|w| w.to_string()).collect::<Vec<_>>().join(" ")
    }

    /// A word that is broken over lines is one word: the ones after it keep their number.
    #[test]
    fn a_broken_word_is_spoken_once() {
        use crate::contract::{Canvas, CaptionStyle};
        let text = format!("one {} two", "é".repeat(600));
        let style = CaptionStyle { look: Some(CaptionLook::Color), ..Default::default() };
        let laid = crate::captions::lay(&crate::captions::bundled(600), &cue(&text, 9, &[]), &style, Canvas { width: 640, height: 360 }).unwrap();
        let words = &laid.spoken.as_ref().unwrap().words;
        let nths: Vec<usize> = words.iter().map(|w| w.nth).collect();
        assert!(nths.len() > 6 && nths[0] == 0 && *nths.last().unwrap() == 2 && nths[1..nths.len() - 1].iter().all(|n| *n == 1), "{nths:?}");
        assert_eq!(starts(&cue(&text, 9, &[])).unwrap().len(), 3);
        assert_eq!(words.iter().map(|w| w.letters.len()).sum::<usize>(), text.chars().filter(|c| *c != ' ').count(), "every letter is drawn once");
        assert!(laid.lines.iter().all(|l| l.width <= 0.9 * 640.0));
    }

    #[test]
    fn words_keep_their_times_when_others_change() {
        let was = cue("we can drink the water", 5, &[(0, 1), (1, 1), (2, 1), (3, 1), (4, 1)]);
        for (text, want) in [
            // As many: a word put right stays where it is.
            ("we could drink the water", "0 1 2 3 4"),
            // Fewer, and more at the front, in the middle and at the end.
            ("we drink the water", "0 2 3 4"),
            ("the water", "3 4"),
            ("we can really drink the water", "0 1 3/2 2 3 4"),
            ("we can drink the clean water", "0 1 2 3 7/2 4"),
            ("so we can drink the water", "0 1/2 1 2 3 4"),
        ] {
            let mut c = was.clone();
            reworded(&mut c, text).unwrap();
            assert_eq!(times(&c), want, "{text}");
            valid(&c).unwrap();
        }
        let mut more = was.clone();
        reworded(&mut more, "we can drink the water now").unwrap();
        assert!(knows(&more) && times(&more).starts_with("0 1 2 3 4 9/2"), "{}", times(&more));
        let mut none = cue("typed by hand", 3, &[]);
        reworded(&mut none, "typed").unwrap();
        assert!(none.words.is_empty() && starts(&none).unwrap() == [Time::ZERO]);
    }

    #[test]
    fn a_moved_cue_takes_its_words_and_a_trimmed_one_leaves_them() {
        let mut c = cue("one two three", 3, &[(0, 1), (1, 1), (2, 1)]);
        retimed(&mut c, Time::int(20), Time::int(23)).unwrap();
        assert_eq!(times(&c), "0 1 2");
        retimed(&mut c, Time::new(41, 2).unwrap(), Time::int(23)).unwrap();
        assert_eq!(times(&c), "0 1/2 3/2");
        // Elsewhere and twice as long.
        let mut c = cue("one two three", 3, &[(0, 1), (1, 1), (2, 1)]);
        retimed(&mut c, Time::int(1), Time::int(7)).unwrap();
        assert_eq!(times(&c), "0 2 4");
        // Later and longer, over where it was.
        let mut c = cue("one two three", 3, &[(0, 1), (1, 1), (2, 1)]);
        retimed(&mut c, Time::int(12), Time::int(18)).unwrap();
        assert_eq!(times(&c), "0 2 4");
        // Fractions that would grow too fine are kept to a thousandth.
        let mut c = Cue { start: Time::new(1_333_333, 1_000_000).unwrap(), ..cue("one two", 0, &[(0, 1), (1, 1)]) };
        (c.start, c.end) = (Time::new(1_333_333, 1_000_000).unwrap(), Time::int(5));
        retimed(&mut c, Time::new(5, 3).unwrap(), Time::int(5)).unwrap();
        valid(&c).unwrap();
        assert_eq!(times(&c), "0 333/500");
    }

    #[test]
    fn words_are_in_order_and_while_the_cue_is_there() {
        let mut c = Cue { end: Time::new(32, 3).unwrap(), ..cue("a b c", 1, &[(0, 1), (1, 3), (2, 3)]) };
        reworded(&mut c, "a b c d").unwrap();
        valid(&c).unwrap();
        let mut c = cue("we can drink the water", 3, &[(0, 1), (1, 1), (2, 1), (3, 1), (4, 1)]);
        reworded(&mut c, "we can drink cola").unwrap();
        assert!(knows(&c) && given(&c).is_ok(), "{}", times(&c));
        assert!(given(&cue("one two", 2, &[(100, 1), (101, 1)])).unwrap_err().message.contains("not from the film's"));
        let edge = Cue { start: Time::new(1, 10).unwrap(), end: Time::new(2, 5).unwrap(), ..cue("one two", 1, &[(0, 1), (3, 10)]) };
        assert!(given(&edge).is_err());
        assert!(akin("we can go", "we could go") && !akin("Hello there", "Completely different"));
        // Times no exact sum fits are no reason to fail.
        let c = Cue { start: Time::new(1, 999_983).unwrap(), end: Time::new(999_979_001, 999_979).unwrap(), ..cue("typed by hand", 1, &[]) };
        assert!(starts(&c).unwrap().iter().all(|w| frame(&c, *w, Time::new(24_000, 1001).unwrap()) >= 0));
    }

    #[test]
    fn a_guess_goes_by_the_length_of_the_words() {
        let all = starts(&cue("a considerable time", 2, &[])).unwrap();
        assert!(all[0] == Time::ZERO && all[1] < Time::new(1, 2).unwrap() && all[2] > Time::int(1), "{all:?}");
    }
}
