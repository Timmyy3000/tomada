//! Text that changes with time while it stays one line to edit: a number that
//! counts, and words that each appear at a time of their own.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::contract::{Animated, Canvas, Code, Error, KeyValue, Keyframe, Motion, Result, Separator, Text, TextNumber, TextRange, Time};
use crate::motion::rig::{Span, TextRig};
use crate::shape::{self, Font, Line};
use crate::timeline::value_at;

/// Where the number stands in a layer's text.
pub const NUMBER: &str = "{number}";
/// Most decimals of a number, and the largest it may be either way.
pub const MAX_DECIMALS: u32 = 6;
pub const MAX_NUMBER: f64 = 1e12;
/// How long a word takes to appear, from its time on.
const FADE: f64 = 0.1;
/// The same, exactly.
pub(crate) fn fade() -> Time {
    Time::new(1, 10).expect("a tenth")
}
/// Most times of words, and the latest.
const MAX_WORDS: usize = 512;
const MAX_SECONDS: i64 = 86_400;

fn invalid(m: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, m)
}

/// The rules of what changes with time, whatever made the layer.
pub(crate) fn check(t: &Text) -> Result<()> {
    if let Some(n) = &t.number {
        if t.text.matches(NUMBER).count() != 1 {
            return Err(invalid(format!("a text with number holds {NUMBER} once, where it is to stand, such as \"{NUMBER} %\"; this one is {:?}", t.text)));
        }
        if n.decimals > MAX_DECIMALS || !n.value.is_finite() || n.value.abs() > MAX_NUMBER {
            return Err(invalid(format!("number takes 0 to {MAX_DECIMALS} decimals and a value within ±{MAX_NUMBER}")));
        }
    }
    if t.word_times.len() > MAX_WORDS || t.word_times.iter().any(|w| w.is_negative() || *w > Time::int(MAX_SECONDS) || w.den() > 1_000_000) {
        return Err(invalid(format!("word_times has at most {MAX_WORDS} times, each in seconds from the moment the layer appears, 0 or later, as a fraction whose denominator is at most 1000000")));
    }
    Ok(())
}

/// What a new edit is told that an old project is not.
pub(crate) fn check_new(t: &Text) -> Result<()> {
    if t.number.is_none() && t.text.contains(NUMBER) {
        return Err(invalid(format!("the text holds {NUMBER} and the layer has no number: give number, such as {{ \"decimals\": 0 }}, and count with keys of property number")));
    }
    // What a camera looks at is there at every frame, and what the number shows is not.
    let target = t.motion.as_ref().and_then(|m| m.camera.as_ref()).map(|c| &c.target);
    if let (Some(n), Some(target), Some(byte)) = (&t.number, target, t.text.find(NUMBER)) {
        let at = t.text[..byte].chars().count() as u32;
        let range = target.range.as_ref().and_then(|id| t.ranges.iter().find(|r| r.id == *id));
        let counted = longest(n);
        if target.cluster.is_some() || target.text.as_ref().is_some_and(|text| text.contains(|c| counted.contains(c))) || range.is_some_and(|r| r.start < at + NUMBER.len() as u32 && r.end > at) {
            return Err(invalid("motion.camera.target: the number changes, so its characters and their count do too. Look at a letter of the words beside it, by text or by a range over it"));
        }
    }
    Ok(())
}

/// The number as it is written.
fn written(value: f64, n: &TextNumber) -> String {
    let s = format!("{value:.*}", n.decimals as usize);
    // Nothing is not less than nothing.
    let s = if s.starts_with('-') && !s.contains(|c: char| ('1'..='9').contains(&c)) { &s[1..] } else { &s[..] };
    let Some(separator) = n.separator else { return s.to_string() };
    let (between, point) = match separator {
        Separator::Comma => (',', '.'),
        Separator::Point => ('.', ','),
        // One that holds what is beside it together, so that the number is one word.
        Separator::Space => ('\u{a0}', '.'),
    };
    let (whole, decimals) = s.split_once('.').map_or((s, None), |(whole, decimals)| (whole, Some(decimals)));
    let digits = whole.trim_start_matches('-');
    let mut out = whole[..whole.len() - digits.len()].to_string();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(between);
        }
        out.push(digit);
    }
    if let Some(decimals) = decimals {
        out.push(point);
        out.push_str(decimals);
    }
    out
}

/// The longest a number can come to, which has every character it can.
fn longest(n: &TextNumber) -> String {
    written(-1_234_567_890_123.0, n)
}

/// The text with `number` in its place, its ranges where that leaves them.
fn with_number(t: &Text, number: &str) -> Text {
    let Some(byte) = t.text.find(NUMBER) else { return t.clone() };
    let at = t.text[..byte].chars().count() as u32;
    let (held, new) = (NUMBER.chars().count() as u32, number.chars().count() as u32);
    let moved = |edge: u32, end: bool| match edge {
        e if e <= at => e,
        e if e >= at + held => e - held + new,
        _ if end => at + new,
        _ => at,
    };
    let ranges = t.ranges.iter().map(|r| TextRange { id: r.id.clone(), start: moved(r.start, false), end: moved(r.end, true) }).filter(|r| r.start < r.end).collect();
    Text { text: t.text.replacen(NUMBER, number, 1), ranges, ..t.clone() }
}

/// Characters `start .. end` of `shown`, which is `t` with its number in it,
/// as places in the text that is stored: there the number is all of [`NUMBER`].
pub fn stored(t: &Text, shown: &Text, start: u32, end: u32) -> (u32, u32) {
    let Some(byte) = t.text.find(NUMBER).filter(|_| t.number.is_some()) else { return (start, end) };
    let count = |s: &str| s.chars().count() as u32;
    let (at, held) = (count(&t.text[..byte]), count(NUMBER));
    let new = count(&shown.text) + held - count(&t.text);
    let place = |edge: u32, inside: u32| match edge {
        e if e <= at => e,
        e if e >= at + new => e - new + held,
        _ => inside,
    };
    (place(start, at), place(end, at + held))
}

/// The text as it reads at rest: with the number its keys end at, or its own.
pub fn at_rest(t: &Text) -> Text {
    let Some(n) = &t.number else { return t.clone() };
    let end = keys(t).and_then(|k| k.last()).map_or(n.value, |k| if let KeyValue::Number(v) = k.value { v } else { n.value });
    with_number(t, &written(end, n))
}

/// The text with the longest number it can show, to see that its fonts have
/// every character and that there is room for it.
pub fn with_every_digit(t: &Text) -> Text {
    t.number.as_ref().map_or_else(|| t.clone(), |n| with_number(t, &longest(n)))
}

/// The last frame of a layer is a little before its end, and a count that ends
/// with the layer would stop short of its last number there: that frame shows
/// it. Gives the frame's time, in seconds from the moment the layer appears,
/// when the last key lies after it and no later than the end. `end` is when a
/// layer without an end of its own leaves, on the timeline.
pub(crate) fn arrives(t: &Text, time: Option<(Time, Option<Time>)>, end: Time, rate: Time) -> Result<Option<Time>> {
    let Some(last) = keys(t).and_then(|k| k.last()).filter(|_| t.number.is_some()) else { return Ok(None) };
    let (start, lasts) = time.unwrap_or((Time::ZERO, None));
    let lasts = lasts.map_or_else(|| end.minus(start), Ok)?;
    let frame = start.plus(lasts)?.times(rate)?.ceil() - 1;
    let at = Time::int(frame).over(rate)?.minus(start)?;
    Ok((!at.is_negative() && last.at > at && last.at <= lasts).then_some(at))
}

fn keys(t: &Text) -> Option<&[Keyframe]> {
    t.staging.keyframes.iter().find(|l| l.property == Animated::Number).map(|l| &l.keys[..])
}

/// Whether a word ends at `c`. A no-break space is part of one, as in 1 250.
fn parts(c: char) -> bool {
    c.is_whitespace() && !matches!(c, '\u{a0}' | '\u{202f}')
}

/// How many words a text has, its number one of them.
pub(crate) fn count_words(text: &str) -> usize {
    text.split(parts).filter(|w| !w.is_empty()).count()
}

/// The word each cluster of a line belongs to, in the order they are read.
fn words(text: &str, line: &Line) -> Vec<usize> {
    let (mut word, mut inside) = (0usize, false);
    let mut of = Vec::with_capacity(text.len());
    for c in text.chars() {
        if parts(c) {
            word += inside as usize;
        }
        inside = !parts(c);
        of.push(word);
    }
    line.clusters.iter().map(|c| of.get(c.start as usize).copied().unwrap_or(0)).collect()
}

/// A line as it reads at one moment.
pub struct Version {
    /// With the number in it.
    pub text: Text,
    pub line: Line,
    pub rig: Option<TextRig>,
    words: Vec<usize>,
}

/// What a layer's text comes to over time.
pub struct Telling {
    text: Text,
    fonts: Vec<Font>,
    /// The motion, when it is on screen and the canvas it is for.
    rig: Option<(Motion, Span, Canvas, Time)>,
    /// From when on it shows the number its keys end at.
    arrives: Option<Time>,
    /// Each reading, laid out when a frame first shows it.
    kept: Mutex<HashMap<String, Arc<Version>>>,
}

/// One frame of it.
pub struct Reading {
    pub version: Arc<Version>,
    /// How strongly each cluster shows. `None`: all of them whole.
    pub shown: Option<Vec<f64>>,
    /// What decides it, for the cache.
    pub name: Vec<u8>,
}

impl Telling {
    /// `None` for a layer that reads the same at every frame.
    pub fn new(t: &Text, fonts: Vec<Font>, rig: Option<(Motion, Span, Canvas, Time)>, arrives: Option<Time>) -> Option<Telling> {
        (t.number.is_some() || !t.word_times.is_empty()).then(|| Telling { text: t.clone(), fonts, rig, arrives, kept: Default::default() })
    }

    /// How it reads `at` seconds after the layer appears.
    pub fn at(&self, at: Time) -> Result<Reading> {
        let number = match &self.text.number {
            None => String::new(),
            Some(n) => {
                let value = match keys(&self.text) {
                    Some([.., last]) if self.arrives.is_some_and(|from| at >= from) => last.value,
                    Some(keys) => value_at(keys, at)?,
                    None => KeyValue::Number(n.value),
                };
                let KeyValue::Number(v) = value else { return Err(Error::new(Code::Corrupt, "a number has a key that is none")) };
                written(v.clamp(-MAX_NUMBER, MAX_NUMBER), n)
            }
        };
        let version = self.version(&number)?;
        let times = &self.text.word_times;
        let shown = (!times.is_empty()).then(|| {
            let now = at.as_f64();
            // Words there is no time for appear with the last that has one.
            let weight = |word: usize| ((now - times[word.min(times.len() - 1)].as_f64()) / FADE).clamp(0.0, 1.0);
            version.words.iter().map(|w| weight(*w)).collect::<Vec<f64>>()
        });
        let shown = shown.filter(|s| s.iter().any(|v| *v < 1.0));
        let mut name = number.into_bytes();
        for v in shown.iter().flatten() {
            name.push(b' ');
            name.extend(v.to_bits().to_le_bytes());
        }
        Ok(Reading { version, shown, name })
    }

    fn version(&self, number: &str) -> Result<Arc<Version>> {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(version) = kept.get(number) {
            return Ok(version.clone());
        }
        let text = with_number(&self.text, number);
        let line = shape::layout_with(&self.fonts, &text)?;
        let rig = match &self.rig {
            Some((motion, span, canvas, rate)) => Some(TextRig::new(&line, &text, motion, *span, *canvas, *rate)?),
            None => None,
        };
        let words = words(&text.text, &line);
        let made = Arc::new(Version { text, line, rig, words });
        // A count of thousands is gone through once; what is shown next is laid out again.
        // Nor are more of them kept than a few letters with millions of edges.
        let edges: usize = kept.values().flat_map(|v| &v.line.glyphs).map(|g| g.shape.segs.len() + g.outline.len()).sum();
        if kept.len() >= 256 || edges > 4_000_000 {
            kept.clear();
        }
        kept.insert(number.to_string(), made.clone());
        Ok(made)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_written_plainly() {
        for (value, decimals, want) in [(0.0, 0, "0"), (99.6, 0, "100"), (-0.4, 0, "0"), (-0.04, 1, "0.0"), (-3.25, 1, "-3.2"), (1234567.0, 0, "1234567"), (2.0, 2, "2.00")] {
            assert_eq!(written(value, &TextNumber { decimals, ..Default::default() }), want);
        }
        let all = |value: f64, decimals: u32| [Separator::Comma, Separator::Point, Separator::Space].map(|s| written(value, &TextNumber { decimals, value: 0.0, separator: Some(s) }));
        assert_eq!(all(999.0, 0), ["999"; 3]);
        assert_eq!(all(999.6, 0), ["1,000", "1.000", "1\u{a0}000"]);
        assert_eq!(all(-999.0, 0), ["-999"; 3]);
        assert_eq!(all(-1250.5, 2), ["-1,250.50", "-1.250,50", "-1\u{a0}250.50"]);
        assert_eq!(all(0.1234, 4), ["0.1234", "0,1234", "0.1234"], "only before the decimals");
        assert_eq!(all(-1e12, 0)[0], "-1,000,000,000,000");
        let n = TextNumber { decimals: 6, value: 0.0, separator: Some(Separator::Comma) };
        assert!(longest(&n).len() >= written(-MAX_NUMBER, &n).len() && ('0'..='9').all(|d| longest(&n).contains(d)));
        assert_eq!(count_words("over 1\u{a0}250 films"), 3);
    }

    #[test]
    fn ranges_keep_to_their_words_round_a_number() {
        let range = |id: &str, start, end| TextRange { id: id.into(), start, end };
        let mut t: Text = crate::captions::text_at("up {number} % now", 20.0, 0.0, 0.0);
        t.ranges = vec![range("all", 0, 17), range("before", 0, 2), range("cut", 5, 13), range("in", 4, 6), range("now", 14, 17), range("whole", 3, 11)];
        let got = with_number(&t, "42");
        assert_eq!(got.text, "up 42 % now");
        assert_eq!(got.ranges, [range("all", 0, 11), range("before", 0, 2), range("cut", 3, 7), range("in", 3, 5), range("now", 8, 11), range("whole", 3, 5)]);
    }
}
