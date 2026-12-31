//! `timeline_inspect` with `find`: the layers, captions and 3D words that hold a text, and when they show, so
//! that nobody has to read a whole film to change a word in it.

use crate::contract::{Code, Error, FoundKind, FoundText, FoundTexts, Layer, Result, State, Stream, Time};
use crate::{groups, pose, timeline};

/// Most characters asked for, and most places said at once.
const MAX_FIND: usize = 200;
const MOST: usize = 50;
/// How much is shown of a text on either side of what was found in it.
const AROUND: usize = 60;

/// A text as it is compared: small letters, straight quotes, and one space for any white space. With each
/// letter goes the place it has in the text as it is shown.
struct Plain {
    shown: Vec<char>,
    letters: Vec<(char, usize)>,
}

impl Plain {
    fn new(text: &str) -> Plain {
        let shown: Vec<char> = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect();
        let straight = |c: char| match c {
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201c}' | '\u{201d}' => '"',
            c => c,
        };
        let letters = shown.iter().enumerate().flat_map(|(i, c)| straight(*c).to_lowercase().map(move |l| (l, i))).collect();
        Plain { shown, letters }
    }

    /// Where `what` stands from letter `from` on, in letters.
    fn find(&self, what: &Plain, from: usize) -> Option<usize> {
        let n = what.letters.len();
        (from..(self.letters.len() + 1).saturating_sub(n)).find(|i| self.letters[*i..i + n].iter().zip(&what.letters).all(|(a, b)| a.0 == b.0))
    }

    /// The text round `n` letters from `at` on, all of it when it is short.
    fn round(&self, at: usize, n: usize) -> String {
        let (a, b) = (self.letters[at].1, self.letters[at + n - 1].1 + 1);
        let (from, to) = if self.shown.len() <= 2 * AROUND { (0, self.shown.len()) } else { (a.saturating_sub(AROUND), (b + AROUND).min(self.shown.len())) };
        let cut = |yes: bool| if yes { "…" } else { "" };
        format!("{}{}{}", cut(from > 0), self.shown[from..to].iter().collect::<String>(), cut(to < self.shown.len()))
    }
}

/// Everything in a film that holds `find` and shows on a frame of `range`, by when it shows first, in its scenes too:
/// each where a clip shows it, and one that none does by the clock of its scene, as hidden.
pub(crate) fn find(film: &State, find: &str, revision: i64, range: Option<(i64, i64)>) -> Result<FoundTexts> {
    let mut found = of(film, find, range)?;
    let tl = timeline::of(film)?;
    for s in &film.sequences {
        for f in of(&crate::sequence::inside(film, &s.id)?, find, None)? {
            let f = FoundText { sequence: Some(s.id.clone()), ..f };
            let mut seen = false;
            for c in tl.clips.iter().filter(|c| c.stream == Stream::Video && c.sequence() == Some(&s.id)) {
                let (by, until) = (c.start.minus(c.source_in)?, c.start.plus(c.duration)?);
                let (start, end) = (f.start.plus(by)?.max(c.start), f.end.map_or(Ok(until), |e| e.plus(by))?.min(until));
                if start >= end {
                    continue;
                }
                seen = true;
                let first_frame = timeline::frame_at_or_after(tl, start)?;
                if range.is_none_or(|(a, b)| first_frame < b && timeline::frame_at_or_after(tl, end).is_ok_and(|e| e > a)) {
                    let shut = crate::footage::hidden(film, &c.group) || tl.video_tracks.iter().any(|t| t.track == c.track && t.hidden);
                    found.push(FoundText { start, end: Some(end), first_frame, hidden: f.hidden || shut, ..f.clone() });
                }
            }
            if !seen && range.is_none() {
                found.push(FoundText { hidden: true, ..f });
            }
        }
    }
    found.sort_by_key(|f| f.start);
    let total = found.len();
    found.truncate(MOST);
    Ok(FoundTexts { revision, found, total })
}

/// What of it is in `state` itself, in no order.
fn of(state: &State, find: &str, range: Option<(i64, i64)>) -> Result<Vec<FoundText>> {
    let what = Plain::new(find);
    if what.letters.is_empty() || what.shown.len() > MAX_FIND {
        return Err(Error::new(Code::InvalidRequest, format!("find is the words to look for, 1 to {MAX_FIND} characters")));
    }
    let tl = timeline::of(state)?;
    let mut found = Vec::new();
    let mut add = |kind, id: &str, part: Option<&str>, until: Option<&str>, text: String, (start, end): (Time, Option<Time>), hidden: bool| -> Result<()> {
        found.push(FoundText { kind, sequence: None, id: id.into(), part: part.map(Into::into), until: until.map(Into::into), text, start, end, first_frame: timeline::frame_at_or_after(tl, start)?, hidden });
        Ok(())
    };
    let shows = |a: i64, b: Option<i64>| range.is_none_or(|(first, end)| a < end && b.is_none_or(|b| b > first));
    for layer in &state.layers {
        let texts: Vec<(FoundKind, Option<&str>, &str)> = match layer {
            Layer::Title(t) => vec![(FoundKind::Text, None, &t.text)],
            Layer::Text(t) => vec![(FoundKind::Text, None, &t.text)],
            Layer::Scene(s) => s.scene.parts.iter().filter_map(|(name, p)| Some((FoundKind::Word, Some(name.as_str()), p.word.as_deref()?))).collect(),
            Layer::Vector(_) => continue,
        };
        if pose::span(layer, tl.frame_rate)?.is_some_and(|s| !shows(s.first, s.end)) {
            continue;
        }
        let time = match layer.time() {
            Some((start, duration)) => (start, duration.map(|d| start.plus(d)).transpose()?),
            None => (Time::ZERO, None),
        };
        for (kind, part, text) in texts {
            let text = Plain::new(text);
            if let Some(at) = text.find(&what, 0) {
                add(kind, layer.id(), part, None, text.round(at, what.letters.len()), time, groups::hidden(state, layer))?;
            }
        }
    }
    if let Some(track) = &tl.captions {
        // What is said may go on from one caption to the next.
        let mut cues: Vec<_> = track.cues.iter().collect();
        cues.sort_by_key(|c| c.start);
        let (mut all, mut begins) = (Plain { shown: Vec::new(), letters: Vec::new() }, Vec::with_capacity(cues.len()));
        for cue in &cues {
            if !all.shown.is_empty() {
                all.letters.push((' ', all.shown.len()));
                all.shown.push(' ');
            }
            begins.push(all.letters.len());
            let (text, before) = (Plain::new(&cue.text), all.shown.len());
            all.letters.extend(text.letters.iter().map(|(c, i)| (*c, i + before)));
            all.shown.extend(text.shown);
        }
        let of = |letter: usize| begins.partition_point(|b| *b <= letter) - 1;
        let mut from = 0;
        while let Some(at) = all.find(&what, from) {
            let (first, last) = (of(at), of(at + what.letters.len() - 1));
            // Each caption is named once, however often it says it.
            from = begins.get(first + 1).copied().unwrap_or(all.letters.len());
            let (a, b) = (cues[first], cues[last]);
            if !shows(timeline::frame_at_or_after(tl, a.start)?, Some(timeline::frame_at_or_after(tl, b.end)?)) {
                continue;
            }
            let text = cues[first..=last].iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join(" ");
            let text = Plain::new(&text);
            let round = text.find(&what, 0).map_or_else(String::new, |at| text.round(at, what.letters.len()));
            let hidden = track.hidden || cues[first..=last].iter().any(|c| crate::footage::hidden(state, &c.group));
            add(FoundKind::Caption, &a.id, None, (last > first).then_some(b.id.as_str()), round, (a.start, Some(b.end)), hidden)?;
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::Plain;

    fn at(text: &str, what: &str) -> Option<String> {
        let (text, what) = (Plain::new(text), Plain::new(what));
        text.find(&what, 0).map(|at| text.round(at, what.letters.len()))
    }

    #[test]
    fn words_are_found_however_they_are_written() {
        assert_eq!(at("Every\nPenny  counts", "every penny").as_deref(), Some("Every Penny counts"));
        assert_eq!(at("It\u{2019}s here", "IT'S").as_deref(), Some("It\u{2019}s here"));
        assert_eq!(at("STRASSE", "straße"), None);
        assert_eq!(at("İstanbul", "stanbul").as_deref(), Some("İstanbul"));
        assert_eq!(at("abc", "abcd"), None);
        assert_eq!(at("", "a"), None);
    }

    #[test]
    fn of_a_long_text_only_what_is_round_it_is_shown() {
        let said = at(&format!("{} needle {}", "a".repeat(200), "b".repeat(200)), "needle").unwrap();
        assert!(said.starts_with("…a") && said.ends_with("b…") && said.contains(" needle ") && said.chars().count() == 6 + 2 * 60 + 2, "{said}");
    }
}
