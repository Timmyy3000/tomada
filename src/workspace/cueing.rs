//! Captions made of what is said on the timeline.

use super::speech::{ms, sound_of};
use super::*;
use crate::contract::{Captions, CaptionOrder, CaptionsMade, Cue};
use crate::cueing::{self, Rules, Word};
use crate::speech;

/// Characters in a line, unless told otherwise or the canvas has less room.
const LINE: usize = 38;
/// How sure the model has to be of a word not to have it looked at.
const SURE: f32 = 0.7;
const MOST_CUES: usize = 60;
const MOST_CHECKS: usize = 20;
const NOTE: &str = "The model wrote these. It mixes the words of people who talk at the same time, and names are often wrong, also where it was sure: have the person who knows them read the captions, the words in check first.";

fn seconds(ms: i64) -> Time {
    Time::new(ms, 1000).expect("a thousand is not zero")
}

impl Workspace {
    /// Captions from words transcribed before, as one edit on `main`: see [`Request::CaptionsMake`].
    pub fn captions_make(&mut self, project: &str, expected_revision: i64, order: &CaptionOrder) -> Result<CaptionsMade> {
        self.captions_make_on(project, store::MAIN, expected_revision, order)
    }

    /// [`Workspace::captions_make`] at the tip of a branch.
    pub fn captions_make_on(&mut self, project: &str, branch: &str, expected_revision: i64, order: &CaptionOrder) -> Result<CaptionsMade> {
        let invalid = |m: String| Error::new(Code::InvalidRequest, m);
        if order.line.is_some_and(|n| !(8..=100).contains(&n)) {
            return Err(invalid("line is how many characters a line may have, 8 to 100".into()));
        }
        if order.words.is_some_and(|n| !(1..=10).contains(&n)) {
            return Err(invalid("words is how many words are shown at a time, 1 to 10".into()));
        }
        let conn = self.open(project)?;
        let library = self.library(&conn)?;
        let (_, state, _) = self.film(&conn, Some(expected_revision))?;
        let tl = timeline::of(&state)?;
        let film = ms(timeline::duration(&state)?)?;
        let spoken = self.spoken(&conn, &state, &library, order.clip.as_deref())?;

        // The stretch: the clip's, and of that what start and end leave.
        let (mut from, mut until) = match &order.clip {
            Some(id) => {
                let clip = sound_of(tl, id)?;
                (clip.start, clip.start.plus(clip.duration)?)
            }
            // All of it, with the cues left past its end when it got shorter.
            None => {
                let last = tl.captions.iter().flat_map(|c| &c.cues).map(|c| c.end).max().unwrap_or(Time::ZERO);
                (Time::ZERO, timeline::duration(&state)?.max(last))
            }
        };
        from = order.start.map_or(from, |t| t.max(from));
        until = order.end.map_or(until, |t| t.min(until));
        if until <= from {
            return Err(invalid(format!("the stretch is empty: it would begin at {from} s and end at {until} s")));
        }
        let (from, until) = (ms(from)?, ms(until)?);

        // What is there: a cue belongs to the stretch its middle is in.
        let mut track = tl.captions.clone().unwrap_or_default();
        let (mut taken, mut replaced) = (Vec::new(), Vec::new());
        let mut kept = Vec::new();
        for cue in std::mem::take(&mut track.cues) {
            let (a, b) = (ms(cue.start)?, ms(cue.end)?);
            let inside = (from..until).contains(&((a + b) / 2));
            if order.replace && inside {
                replaced.push(cue);
                continue;
            }
            // Outwards, so that no cue reaches into one by a rounding.
            taken.push((cue.start.times(Time::int(1000))?.floor(), cue.end.times(Time::int(1000))?.ceil()));
            kept.push((cue, inside));
        }

        // The words, without the sounds between them. Backwards nobody can read along.
        let mut words: Vec<Word> = Vec::new();
        let mut heard = Vec::new();
        let (mut dropped, mut backwards) = (0, false);
        for w in &spoken.words {
            let clip = spoken.clips[w.of];
            let (start, end) = (ms(w.start)?, ms(w.end)?);
            if !(from..until).contains(&start) {
                continue;
            }
            if clip.backwards() {
                backwards = true;
                continue;
            }
            if w.left_out {
                dropped += 1;
                continue;
            }
            let mut text = w.text.clone();
            // Behind what it follows here, which can be from elsewhere. Not iPhone.
            let begins = words.last().is_none_or(|l| w.opens && (cueing::ends(&l.text) || l.text.ends_with('.')));
            if begins && !text.chars().skip(1).any(char::is_uppercase) {
                let mut chars = text.chars();
                text = chars.next().map_or(String::new(), |c| c.to_uppercase().chain(chars).collect());
            }
            // The dot a filler had goes to the word before.
            if w.closes && text.ends_with(char::is_alphanumeric) {
                text.push('.');
            }
            words.push(Word { text, start, end: end.max(start + 1), place: w.of });
            heard.push(w.sure);
        }
        if words.is_empty() {
            let why = match () {
                _ if !spoken.missing.is_empty() => format!("nothing here was transcribed yet: {}. Call transcribe with media for each that has speech, or with this clip, and then again", spoken.missing.join(", ")),
                _ if backwards => "the clip is played backwards, and its words cannot be read along".into(),
                _ => "nobody says anything in this stretch".into(),
            };
            return Err(Error::new(Code::InvalidRequest, format!("no captions to make: {why}")));
        }
        // Clips one after the other in one group, or in none, share cues.
        let mut groups: Vec<&Option<String>> = Vec::new();
        let mut bounds: Vec<Option<(i64, i64)>> = Vec::new();
        for clip in &spoken.clips {
            groups.push(&clip.group);
            bounds.push(None);
        }
        for w in &mut words {
            w.place = groups.iter().position(|g| *g == groups[w.place]).expect("its own is there");
        }
        for clip in spoken.clips.iter().filter(|c| c.group.is_some()) {
            let place = groups.iter().position(|g| **g == clip.group).expect("its own is there");
            let (a, b) = (ms(clip.start)?, ms(clip.start.plus(clip.duration)?)?);
            bounds[place] = Some(bounds[place].map_or((a, b), |(x, y)| (x.min(a), y.max(b))));
        }

        let imported = track.style.font.iter().map(|h| store::asset_bytes(&conn, h)).collect::<Result<Vec<_>>>()?;
        let fonts: Vec<&[u8]> = imported.iter().map(Vec::as_slice).chain(crate::captions::bundled(track.style.weight)).collect();
        let fonts = fonts.iter().map(|b| crate::shape::Font::new(std::sync::Arc::new(b.to_vec()))).collect::<Result<Vec<_>>>()?;
        let mut widths: HashMap<String, f64> = HashMap::new();
        let mut letters = crate::letters::Letters::of_words(words.len());
        let mut measure = |text: &str| *widths.entry(text.to_string()).or_insert_with(|| crate::shape::width(&fonts, &crate::captions::text_at(text, track.style.size, 0.0, 0.0), &mut letters).unwrap_or(0.0));
        // As wide as captions are drawn, and a hair less: words measured one by one are not quite the line.
        let rules = Rules { line: order.line.unwrap_or(LINE), width: 0.9 * 0.99 * state.canvas.width as f64, words: order.words, places: bounds, end: film };
        let made = cueing::make(&words, &taken, &rules, &mut measure);
        if letters.spent() {
            return Err(crate::letters::refused());
        }
        if made.is_empty() {
            return Err(Error::new(Code::InvalidRequest, "no captions to make: there are captions over all that is said here. With replace: true they are taken out and made anew"));
        }

        // What somebody put right in the cues that go is put right in the new ones.
        let (mut fixes, mut lost) = (corrections(&replaced), Vec::new());
        let mut cues = Vec::new();
        for m in &made {
            let text = put_right(&m.text, &mut fixes);
            // One for each word as it is written: a name put right may be two.
            let mut spoken: Vec<Time> = words[m.first..m.until].iter().map(|w| seconds((w.start - m.start).max(0))).collect();
            if spoken.len() != crate::spoken::count(&text) || !spoken.is_sorted() {
                spoken.clear();
            }
            cues.push(Cue { words: spoken, id: String::new(), start: seconds(m.start), end: seconds(m.end), heard: Some(m.text.clone()), text, style: None, group: groups[words[m.first].place].clone() });
        }
        for cue in replaced.iter().filter(|c| c.heard.as_ref() != Some(&c.text)) {
            if cue.heard.is_none() || fixes.iter().any(|f| f.cue == cue.id && !f.used) || corrections(std::slice::from_ref(cue)).is_empty() {
                lost.push(cue.text.replace('\n', " "));
            }
        }
        let styled = replaced.iter().filter(|c| c.style.is_some()).count();
        let before: HashSet<String> = kept.iter().map(|(c, _)| c.id.clone()).collect();
        let kept_here = kept.iter().filter(|(_, inside)| *inside).count();
        let captions = Captions { cues: kept.into_iter().map(|(c, _)| c).chain(cues).collect(), ..track };
        drop(conn);
        let commit = self.edit_apply_on(project, branch, expected_revision, &[Op::SetCaptions { captions: Some(captions) }], None, Some("Captions from speech"))?;

        let Some(Op::SetCaptions { captions: Some(now) }) = commit.ops.first() else {
            return Err(Error::new(Code::Corrupt, "the captions were not stored as they were made"));
        };
        let new: Vec<&Cue> = now.cues.iter().filter(|c| !before.contains(&c.id)).collect();
        let mut check: Vec<(String, i64, u8, String)> = Vec::new();
        for (m, cue) in made.iter().zip(&new) {
            for i in (m.first..m.until).filter(|i| heard[*i] < SURE) {
                check.push((words[i].text.clone(), words[i].start, (heard[i].clamp(0.0, 1.0) * 100.0).round() as u8, cue.id.clone()));
            }
        }
        let unsure = check.len();
        check.sort_by_key(|c| (c.2, c.1));
        check.truncate(MOST_CHECKS);
        let mut summary = format!("{} captions from {:.3} s to {:.3} s", made.len(), made[0].start as f64 / 1000.0, made.last().expect("there is one").end as f64 / 1000.0);
        for (n, what) in [
            (replaced.len(), "that were there were taken out"),
            (kept_here, "that were there were kept, and nothing put over them"),
            (dropped, "fillers and broken words were left out"),
            (unsure, "words the model was less than 70 % sure of"),
            (styled, "of those taken out had a style of their own, which is gone"),
        ] {
            if n > 0 {
                summary.push_str(&format!("; {n} {what}"));
            }
        }
        if backwards {
            summary.push_str("; clips that are played backwards have none");
        }
        summary.push_str(&super::speech::in_scenes(&state, order.clip.as_deref()));
        let row = |c: &&Cue| -> Result<_> { Ok((c.id.clone(), ms(c.start)?, ms(c.end)?, c.text.clone())) };
        Ok(CaptionsMade {
            revision: commit.revision,
            state_hash: commit.state_hash.clone(),
            summary,
            cues: new.iter().take(MOST_CUES).map(row).collect::<Result<_>>()?,
            more_cues: new.len().saturating_sub(MOST_CUES),
            check,
            lost,
            not_transcribed: spoken.missing,
            note: NOTE.into(),
            credit: speech::CREDIT.into(),
        })
    }
}

/// A word somebody changed in a cue: what was heard, with the words beside
/// it, and what it was made.
struct Fix {
    cue: String,
    before: Option<String>,
    heard: String,
    after: Option<String>,
    right: String,
    used: bool,
}

/// The words that were put right in cues, where as many are there as were heard.
fn corrections(cues: &[Cue]) -> Vec<Fix> {
    let mut out = Vec::new();
    for cue in cues {
        let Some(heard) = cue.heard.as_ref().filter(|h| **h != cue.text) else { continue };
        let (was, now): (Vec<&str>, Vec<&str>) = (heard.split_whitespace().collect(), cue.text.split_whitespace().collect());
        if was.len() != now.len() {
            continue;
        }
        for i in (0..was.len()).filter(|i| was[*i] != now[*i]) {
            let beside = |j: Option<usize>| j.and_then(|j| was.get(j)).map(|w| w.to_string());
            out.push(Fix { cue: cue.id.clone(), before: beside(i.checked_sub(1)), heard: was[i].into(), after: beside(Some(i + 1)), right: now[i].into(), used: false });
        }
    }
    out
}

/// A cue's text with the corrections of words heard again beside one of the same words.
fn put_right(text: &str, fixes: &mut [Fix]) -> String {
    if fixes.is_empty() {
        return text.into();
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut at = 0;
    let line = |line: &str, at: &mut usize, fixes: &mut [Fix]| {
        let mut out = Vec::new();
        for word in line.split_whitespace() {
            let (before, after) = (at.checked_sub(1).and_then(|i| words.get(i)), words.get(*at + 1));
            let same = |a: Option<&&str>, b: &Option<String>| a.is_some() && a.map(|w| **w == *b.as_deref().unwrap_or("")).unwrap_or(false);
            // At the edge of a cue there may be no word beside it to compare.
            let alone = |f: &Fix| f.before.is_none() && f.after.is_none() || before.is_none() && after.is_none();
            let fix = fixes.iter_mut().find(|f| f.heard == word && (same(before, &f.before) || same(after, &f.after) || alone(f)));
            out.push(fix.map_or(word.to_string(), |f| {
                f.used = true;
                f.right.clone()
            }));
            *at += 1;
        }
        out.join(" ")
    };
    text.split('\n').map(|l| line(l, &mut at, fixes)).collect::<Vec<_>>().join("\n")
}
