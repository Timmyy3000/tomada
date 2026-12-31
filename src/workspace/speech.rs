//! What is said in the project's media, and where that is on its timeline.

use super::*;
use crate::contract::{Agreed, Heard as Row, Mark, Said, SpeechOrder, Transcript};
use crate::cueing::ends;
use crate::speech::{self, words::Word, Ear, Listener};
use crate::store::transcripts;

/// Words in one reply. The rest is asked for from where they end.
const MOST_WORDS: usize = 500;

/// A word with its place in seconds, in the file or on the timeline.
#[derive(Clone)]
pub(super) struct Placed {
    pub start: Time,
    pub end: Time,
    pub text: String,
    pub sure: f32,
    pub mark: Option<Mark>,
    /// Said, and not written in captions: a filler or a broken word, also one that a clip plays a part of.
    pub left_out: bool,
    /// In its file it begins a sentence with a filler or a broken word before it, so it may have no capital.
    pub opens: bool,
    /// In its file it ends a sentence whose dot a filler or a broken word after it has.
    pub closes: bool,
    /// Which of the clips or files says it.
    pub of: usize,
}

/// What the clips of a timeline say.
#[derive(Default)]
pub(super) struct Spoken<'t> {
    /// By time, each with its clip by number.
    pub words: Vec<Placed>,
    pub clips: Vec<&'t Clip>,
    /// Files that were not listened to yet, by name.
    pub missing: Vec<String>,
}

impl Workspace {
    /// The words of a media file with their times, or those the timeline
    /// plays: see [`Request::Transcribe`]. A file is listened to once, on this
    /// machine, and what was heard is kept in the project. The models are
    /// downloaded only when `order.download` says the user agreed.
    pub fn transcribe(&mut self, project: &str, order: &SpeechOrder) -> Result<Transcript> {
        let out = self.transcribe_staged(project, order, None);
        self.job.stage(0.0, 1.0);
        out
    }

    /// [`Workspace::transcribe`] with a stand-in for the models. For tests.
    #[doc(hidden)]
    pub fn transcribe_with(&mut self, project: &str, order: &SpeechOrder, ear: &mut dyn Ear) -> Result<Transcript> {
        let out = self.transcribe_staged(project, order, Some(ear));
        self.job.stage(0.0, 1.0);
        out
    }

    fn transcribe_staged(&mut self, project: &str, order: &SpeechOrder, ear: Option<&mut dyn Ear>) -> Result<Transcript> {
        let invalid = |m: String| Error::new(Code::InvalidRequest, m);
        if order.media.is_some() && (order.clip.is_some() || order.revision.is_some()) {
            return Err(invalid("give media for a whole file, or clip, with revision, for what the timeline plays of one, not both".into()));
        }
        let conn = self.open(project)?;
        let library = self.library(&conn)?;
        let mut out = Transcript { summary: String::new(), said: Vec::new(), next_start: None, not_transcribed: Vec::new(), reused: true, credit: speech::CREDIT.into() };
        let mut words: Vec<Placed> = Vec::new();
        let mut beside = String::new();
        if let Some(media) = &order.media {
            let info = Self::media_named(&library, media)?;
            let kept = self.heard_in(&conn, &info, &order.download, ear, &mut out.reused)?;
            words.extend(in_seconds(&kept, &info)?);
            out.said.push(Said { media: info.hash, name: info.name, clip: None, track: None, words: Vec::new() });
        } else {
            let (_, state, _) = self.film(&conn, order.revision)?;
            let tl = timeline::of(&state)?;
            if let Some(id) = &order.clip {
                let info = Self::media_named(&library, &sound_of(tl, id)?.media)?;
                self.heard_in(&conn, &info, &order.download, ear, &mut out.reused).map_err(|e| Error::new(e.code, format!("clip {id:?}: {}", e.message)))?;
            }
            beside = in_scenes(&state, order.clip.as_deref());
            let spoken = self.spoken(&conn, &state, &library, order.clip.as_deref())?;
            for clip in spoken.clips {
                let info = Self::media_named(&library, &clip.media)?;
                out.said.push(Said { media: info.hash, name: info.name, clip: Some(clip.id.clone()), track: Some(clip.track), words: Vec::new() });
            }
            (words, out.not_transcribed) = (spoken.words, spoken.missing);
        }
        let any = !words.is_empty();
        words.retain(|w| order.start.is_none_or(|t| w.start >= t) && order.end.is_none_or(|t| w.start < t));
        words.sort_by(|a, b| (a.start, a.of).cmp(&(b.start, b.of)));
        let of = |mark: Mark| words.iter().filter(|w| w.mark == Some(mark)).count();
        let marked: Vec<String> = [(Mark::Filler, "filler words"), (Mark::Repeat, "repeats"), (Mark::BrokenOff, "broken off")].into_iter().filter(|(m, _)| of(*m) > 0).map(|(m, name)| format!("{name}: {}", of(m))).collect();
        out.summary = match (words.first(), words.last()) {
            (Some(a), Some(b)) => format!("{} words from {:.3} s to {:.3} s{}{}", words.len(), a.start.as_f64(), b.end.as_f64(), if marked.is_empty() { "" } else { "; " }, marked.join(", ")),
            _ if !out.not_transcribed.is_empty() => "No words: nothing heard here was transcribed yet. Transcribe each of not_transcribed that has speech, with media".into(),
            _ if any => "No words in this range. start and end are seconds, and the times of the words thousandths of one".into(),
            _ => "No speech was found".into(),
        };
        if words.len() > MOST_WORDS {
            out.next_start = Some(words[MOST_WORDS].start);
            words.truncate(MOST_WORDS);
            out.summary.push_str(&format!(". The first {MOST_WORDS} are here"));
        }
        out.summary.push_str(&beside);
        for w in words {
            let (start, end) = (ms(w.start)?, ms(w.end)?);
            let (end, sure) = (end.max(start + 1), (w.sure.clamp(0.0, 1.0) * 100.0).round() as u8);
            out.said[w.of].words.push(match w.mark {
                Some(mark) => Row::Marked(w.text, start, end, sure, mark),
                None => Row::Plain(w.text, start, end, sure),
            });
        }
        if out.said.len() > 1 {
            out.said.retain(|s| !s.words.is_empty());
        }
        Ok(out)
    }

    /// The words kept of what clip `only` plays, or every clip that is heard.
    pub(super) fn spoken<'t>(&self, conn: &Connection, state: &'t State, library: &Library, only: Option<&str>) -> Result<Spoken<'t>> {
        let tl = timeline::of(state)?;
        let clips: Vec<&Clip> = match only {
            Some(id) => vec![sound_of(tl, id)?],
            None => {
                let samples = timeline::duration(state)?.times(Time::int(tl.audio_rate as i64))?.ceil();
                let heard = Self::heard(tl, library, 0, samples, None)?;
                let mut clips: Vec<&Clip> = tl.clips.iter().filter(|c| c.stream == Stream::Audio && c.sound.is_none() && c.sequence().is_none() && heard.spans.iter().any(|s| s.clip == c.id)).collect();
                clips.sort_by(|a, b| (a.start, a.track, &a.id).cmp(&(b.start, b.track, &b.id)));
                clips
            }
        };
        let mut out = Spoken::default();
        let mut files: HashMap<&str, Option<Vec<Placed>>> = HashMap::new();
        for clip in clips {
            let info = Self::media_named(library, &clip.media)?;
            if !files.contains_key(clip.media.as_str()) {
                self.may_read(&info)?;
                let kept = transcripts::of(conn, &info.hash, speech::RECIPE);
                files.insert(&clip.media, if kept.done { Some(in_seconds(&kept.words, &info)?) } else { None });
            }
            let Some(file) = &files[clip.media.as_str()] else {
                if !out.missing.contains(&info.name) {
                    out.missing.push(info.name);
                }
                continue;
            };
            out.words.extend(played(tl, clip, file, out.clips.len())?);
            out.clips.push(clip);
        }
        out.words.sort_by(|a, b| (a.start, a.of).cmp(&(b.start, b.of)));
        Ok(out)
    }

    /// The words of a file: those kept, or listened for, from where an
    /// earlier call was stopped. Each piece is kept as soon as it is heard.
    fn heard_in(&mut self, conn: &Connection, info: &MediaInfo, download: &Agreed, ear: Option<&mut dyn Ear>, reused: &mut bool) -> Result<Vec<Word>> {
        let audio = info.audio.clone().ok_or_else(|| Error::new(Code::InvalidRequest, format!("{:?} has no sound", info.name)))?;
        self.may_read(info)?;
        let mut kept = transcripts::of(conn, &info.hash, speech::RECIPE);
        if kept.done {
            return Ok(kept.words);
        }
        let (low, high) = crate::resample::RATES;
        if !(low..=high).contains(&audio.sample_rate) {
            return Err(Error::new(Code::Unsupported, format!("the sound of {:?} is at {} Hz; between {low} and {high} Hz can be listened to", info.name, audio.sample_rate)));
        }
        *reused = false;
        let file = self.locate(info)?;
        let whole = self.job.clone();
        let cancelled = || whole.is_cancelled();
        let mut real;
        let ear: &mut dyn Ear = match ear {
            Some(ear) => ear,
            None => {
                self.job.stage(0.0, 0.3);
                // The cutouts' models, kept for a minute, take more than the speech model needs.
                *self.cutout_models.lock().unwrap_or_else(|e| e.into_inner()) = None;
                let (stage, loaded) = (self.job.clone(), std::cell::Cell::new(false));
                real = speech::Real::open(download, &|f| {
                    loaded.set(true);
                    stage.progress(f, "downloading the speech model");
                }, &cancelled)?;
                // Listening is the rest of the call, or all of it when nothing had to be downloaded.
                self.job.stage(if loaded.get() { 0.3 } else { 0.0 }, 1.0);
                &mut real
            }
        };
        let total = (audio.samples as f64 / audio.sample_rate as f64 * speech::RATE as f64).max(1.0);
        let job = self.job.clone();
        job.progress(kept.until as f64 / total, "listening");
        let mut keep = |first: i64, until: i64, words: Vec<Word>| -> Result<()> {
            transcripts::keep(conn, &info.hash, speech::RECIPE, (first, until, false), &words)?;
            job.progress(until as f64 / total, "listening");
            kept.words.extend(words);
            Ok(())
        };
        let mut listener = Listener::new(ear, audio.sample_rate, audio.channels, kept.until);
        media::stream_audio(&file, audio.channels, |pcm| {
            job.check()?;
            listener.feed(pcm, &cancelled, &mut keep)
        })?;
        listener.end(&cancelled, &mut keep)?;
        // Also for a file with no sample in it.
        if transcripts::of(conn, &info.hash, speech::RECIPE).until == 0 {
            transcripts::keep(conn, &info.hash, speech::RECIPE, (0, 0, true), &[])?;
        }
        transcripts::finish(conn, &info.hash, speech::RECIPE)?;
        Ok(kept.words)
    }
}

/// A time to the nearest thousandth of a second.
pub(super) fn ms(t: Time) -> Result<i64> {
    Ok(t.times(Time::int(2000))?.plus(Time::int(1))?.floor().div_euclid(2))
}

/// A file's words on its own clock.
fn in_seconds(words: &[Word], info: &MediaInfo) -> Result<Vec<Placed>> {
    let from = info.audio.as_ref().map_or(Time::ZERO, |a| a.start);
    let at = |n: usize| from.plus(Time::int(n as i64).over(Time::int(speech::RATE as i64))?);
    let mut out = Vec::new();
    for (w, mark) in words.iter().zip(speech::marks(words)) {
        out.push(Placed { start: at(w.start)?, end: at(w.end)?, text: w.text.clone(), sure: w.sure, mark, left_out: matches!(mark, Some(Mark::Filler | Mark::BrokenOff)), opens: false, closes: false, of: 0 });
    }
    sentences(&mut out);
    Ok(out)
}

/// See where sentences begin and end round what captions leave out, while all of it is there: a clip may not play it.
fn sentences(words: &mut [Placed]) {
    // Thinking, not the end: "the uh... lighthouse".
    let trails = |w: &Placed| w.text.ends_with('…') || w.text.ends_with("...");
    let stops = |w: &Placed| ends(&w.text) && !trails(w);
    // A dot can be a part of the word, as in p.m., etc. or 3. in German: then a small filler after it begins nothing.
    let surely = |w: &Placed| {
        let bare = w.text.trim_end_matches('.');
        stops(w) && !(w.text.ends_with('.') && (bare.contains('.') || bare.ends_with(|c: char| c.is_ascii_digit()) || ["etc", "ca", "bzw"].contains(&bare.to_lowercase().as_str())))
    };
    let mut before: Option<usize> = None;
    for i in 0..words.len() {
        if words[i].left_out {
            continue;
        }
        let between = &words[before.map_or(0, |b| b + 1)..i];
        let ended = between.iter().any(stops);
        // A broken word can have a capital of its own, as I has.
        let began = between.iter().any(|w| w.mark == Some(Mark::Filler) && w.text.starts_with(char::is_uppercase));
        words[i].opens = !between.is_empty() && (ended || began || before.is_none_or(|b| surely(&words[b])));
        if let Some(b) = before {
            words[b].closes = ended;
        }
        before = Some(i);
    }
    if let Some(b) = before {
        words[b].closes = words[b + 1..].iter().any(stops);
    }
}

/// The words a clip plays, where the timeline plays them: at its speed, and
/// from the end when it goes backwards. A word an edge of the clip goes
/// through belongs to it when it plays half of it or more.
fn played(tl: &Timeline, clip: &Clip, file: &[Placed], of: usize) -> Result<Vec<Placed>> {
    let (from, until) = timeline::source_range(tl, clip)?;
    let mut out = Vec::new();
    for w in file.iter().filter(|w| w.end > from && w.start < until) {
        let (start, end) = (w.start.max(from), w.end.min(until));
        let (heard, all) = (end.minus(start)?, w.end.minus(w.start)?);
        if heard.plus(heard)? < all {
            continue;
        }
        let (a, b) = (clip.shows_at(start)?, clip.shows_at(end)?);
        let mark = if heard < all { Some(Mark::Cut) } else { w.mark };
        out.push(Placed { start: a.min(b), end: a.max(b), text: w.text.clone(), sure: w.sure, mark, left_out: w.left_out, opens: w.opens, closes: w.closes, of });
    }
    Ok(out)
}

/// What to add when a call was for all that is said and the film plays scenes: their words are with them.
pub(super) fn in_scenes(state: &State, only: Option<&str>) -> String {
    let ids: std::collections::BTreeSet<&str> = state.timeline.iter().flat_map(|tl| &tl.clips).filter(|c| c.stream == Stream::Audio && only.is_none()).filter_map(Clip::sequence).collect();
    if ids.is_empty() {
        return String::new();
    }
    format!(". What is said in the scenes of the film is not in this: call it for each with sequence, {}", ids.iter().map(|id| format!("{id:?}")).collect::<Vec<_>>().join(", "))
}

/// The sound clip `id`, or the one linked with the picture `id`.
pub(super) fn sound_of<'a>(tl: &'a Timeline, id: &str) -> Result<&'a Clip> {
    let clip = tl.clips.iter().find(|c| c.id == id).ok_or_else(|| Error::new(Code::NotFound, format!("no clip {id:?} at this revision")))?;
    crate::sequence::is_file(clip)?;
    if clip.stream == Stream::Audio {
        return Ok(clip);
    }
    let linked = tl.clips.iter().find(|c| c.stream == Stream::Audio && c.link.is_some() && c.link == clip.link);
    linked.ok_or_else(|| Error::new(Code::InvalidRequest, format!("clip {id:?} is picture alone: give the clip of its sound, or media for its file")))
}
