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

/// Starts for `words` one after the other from `from` on, until `until`: each as long as it is written.
fn spread(words: &[&str], from: Time, until: Time) -> Result<Vec<Time>> {
    let all: i64 = words.iter().map(|w| weight(w)).sum();
    let mut gone = 0;
    words
        .iter()
        .map(|w| {
            let at = from.plus(until.minus(from)?.times(part(gone, all.max(1))?)?)?;
            gone += weight(w);
            // On a thousandth of a second: a guess needs no finer one, and its fraction stays small.
            part(at.times(Time::int(1000))?.floor(), 1000)
        })
        .collect()
}

/// When each word of a cue is spoken, from its start. Where the cue does not
/// know, a guess by how long the words are.
pub fn starts(cue: &Cue) -> Result<Vec<Time>> {
    if knows(cue) {
        return Ok(cue.words.clone());
    }
    spread(&cue.text.split_whitespace().collect::<Vec<_>>(), Time::ZERO, cue.end.minus(cue.start)?)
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
    if cue.words[0].is_negative() || !cue.words.is_sorted() || cue.words.iter().any(|w| w.den() > 1_000_000 || *w > Time::int(1_000_000)) {
        return Err(invalid(format!("the word times of cue {:?} are seconds from its start, 0 or later and in order", cue.id)));
    }
    Ok(())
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
    let back = old[front..].iter().rev().zip(new[front..].iter().rev()).take_while(|(a, b)| a == b).count();
    let length = cue.end.minus(cue.start)?;
    // From the first word that is otherwise, or where the last that stays has been said.
    let until = old.len().checked_sub(back).filter(|i| *i < old.len()).map_or(Ok(length.max(cue.words[old.len() - 1])), |i| Ok::<_, Error>(cue.words[i]))?;
    let from = match front {
        n if n < old.len() - back => cue.words[n],
        0 => Time::ZERO,
        // Nothing went, something came in: the word before it gives half of its time.
        n => cue.words[n - 1].plus(until.minus(cue.words[n - 1])?.times(part(1, 2)?)?)?,
    };
    let mut words = cue.words[..front].to_vec();
    words.extend(spread(&new[front..new.len() - back], from, until.max(from))?);
    words.extend(&cue.words[old.len() - back..]);
    cue.words = words;
    Ok(())
}

/// The cue at another time. Moved as it is, its words go along; with an edge trimmed they stay on the speech.
pub fn retimed(cue: &mut Cue, start: Time, end: Time) -> Result<()> {
    let by = start.minus(cue.start)?;
    if !by.is_zero() && end.minus(start)? != cue.end.minus(cue.start)? {
        for w in &mut cue.words {
            *w = w.minus(by)?.max(Time::ZERO);
        }
    }
    (cue.start, cue.end) = (start, end);
    Ok(())
}

/// What to say when captions that follow the voice do not know when their words are spoken.
pub fn note(before: &State, after: &State) -> Option<String> {
    let guessed = |s: &State| -> usize {
        let Some(track) = s.timeline.as_ref().and_then(|t| t.captions.as_ref()) else { return 0 };
        track.cues.iter().filter(|c| crate::captions::style_of(&track.style, c).look.is_some() && !knows(c) && count(&c.text) > 1).count()
    };
    let n = guessed(after);
    (n > guessed(before)).then(|| format!("{n} captions do not know when their words are spoken: the look goes by how long the words are, which can be a few tenths of a second off. captions_make with replace gives them the times of the speech"))
}

// ------------------------------------------------------------------ the picture

struct Word {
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
    pub fn of(look: CaptionLook, highlight: Option<[u8; 3]>, texts: &[String], laid: &Laid, outline: impl Fn(&crate::shape::Glyph) -> Option<Shape>) -> Words {
        let mut words: Vec<Word> = Vec::new();
        for (text, line) in texts.iter().zip(&laid.lines) {
            // Which word each character is of: a line that runs to the left begins on the right.
            let (mut of, mut n, mut within) = (Vec::new(), words.len(), false);
            for c in text.chars() {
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
            words.resize_with(last, || Word { letters: Vec::new(), outline: Vec::new(), shadow: Vec::new(), x0: f64::INFINITY, x1: f64::NEG_INFINITY, base: 0.0 });
            for k in &line.clusters {
                let Some(w) = of.get(k.start as usize).copied().flatten().map(|n| &mut words[n]) else { continue };
                (w.x0, w.x1) = (w.x0.min(k.x0), w.x1.max(k.x1));
                for g in &line.glyphs[k.glyphs.clone()] {
                    w.base = g.origin.1 + g.up;
                    if g.shape.is_empty() {
                        continue;
                    }
                    let around = outline(g);
                    w.shadow.push(crate::outline::moved(around.as_ref().unwrap_or(&g.shape), 0.0, laid.drop));
                    w.outline.extend(around);
                    w.letters.push(g.shape.clone());
                }
            }
        }
        let lit = highlight.unwrap_or(if look == CaptionLook::Pop { laid.color } else { HIGHLIGHT });
        Words { look, words, size: laid.size, drop: laid.drop, color: laid.color, outline_color: laid.outline_color, lit, backed: laid.backing.is_some() }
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
        for (i, w) in self.words.iter().enumerate() {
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
            ("so we can drink the water", "0 0 1 2 3 4"),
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
    }

    #[test]
    fn a_guess_goes_by_the_length_of_the_words() {
        let all = starts(&cue("a considerable time", 2, &[])).unwrap();
        assert!(all[0] == Time::ZERO && all[1] < Time::new(1, 2).unwrap() && all[2] > Time::int(1), "{all:?}");
    }
}
