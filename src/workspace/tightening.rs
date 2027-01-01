//! A talk made shorter: its fillers and long pauses taken out as one edit.

use super::speech::{ms, sound_of, Placed};
use super::*;
use crate::contract::{Mark, Role, TightenOrder, Tightened};
use crate::speech;
use crate::tighten::{self, Loud, Part, Why, Word};
use crate::{peaks, shorten};

/// Seconds of quiet that are left between two words, unless told otherwise.
const PAUSE: f64 = 0.5;
/// Rows of what went, and of what is still in: a reply that is much longer is not read to its end.
const MOST_ROWS: usize = 100;
const NOTE: &str = "Only what the model wrote down as a filler was looked for: some it does not hear, in German most of them, and those are still in. Have the person listen to the cuts. Words such as like, so or you know stay unless the person names them, in words.";

/// A word without its signs and capitals.
fn bare(text: &str) -> String {
    text.to_lowercase().trim_matches(|c: char| !c.is_alphanumeric()).replace('’', "'")
}

/// What to say of captions and titles, where there are any that a cut moves.
fn moved(state: &State, words: &[Placed], place: &shorten::Gone, list: bool) -> Result<String> {
    let other = |start: Time, end: Option<Time>| -> Result<bool> { Ok(place.now(start)? != start || end.map_or(Ok(false), |e| Ok::<_, Error>(place.now(e)? != e))?) };
    let mut captions = false;
    for q in state.timeline.iter().filter_map(|tl| tl.captions.as_ref()).flat_map(|c| &c.cues) {
        captions |= other(q.start, Some(q.end))?;
    }
    // Titles over what is said, those over nothing that is said, and those that stay.
    let (mut over, mut silent, mut stay) = (0, 0, 0);
    for l in &state.layers {
        let (start, lasts) = l.time().unwrap_or((Time::ZERO, None));
        let end = lasts.map(|d| start.plus(d)).transpose()?;
        match other(start, end)? {
            false => stay += 1,
            true if words.iter().any(|w| w.start < end.unwrap_or(w.end) && w.end > start) => over += 1,
            true => silent += 1,
        }
    }
    let what = match (captions, over > 0) {
        (true, true) => "Captions and titles",
        (true, false) => "Captions",
        (false, true) => "Titles",
        (false, false) => "",
    };
    let mut out = String::new();
    if !what.is_empty() {
        out.push_str(&format!("{what} {} with their words. ", if list { "will move" } else { "moved" }));
    }
    if silent > 0 {
        out.push_str(&format!("{silent} with nothing said under them {} with the picture. ", if list { "will move" } else { "moved" }));
    }
    if stay > 0 && !out.is_empty() {
        out.push_str(&format!("{stay} titles or graphics {}. ", if list { "will stay where they are" } else { "stayed where they were" }));
    }
    Ok(out)
}

/// The sound of a clip, by where the timeline plays it.
struct Sounds {
    start: f64,
    end: f64,
    /// Milliseconds into the file's sound at the clip's start, and how fast it goes.
    from: f64,
    pace: f64,
    /// For a clip with speed ramps, which that does not say: the clip, and where its file's sound begins.
    ramped: Option<(Clip, Time)>,
    loud: Arc<Vec<Loud>>,
}

impl Sounds {
    fn loud(&self, at: i64) -> Loud {
        let at = at as f64;
        if at + tighten::STEP as f64 <= self.start || at >= self.end {
            return Loud::Quiet;
        }
        let even = |t: f64| self.from + (t - self.start) * self.pace;
        let place = |t: f64| match &self.ramped {
            Some((c, start)) => Time::new(t as i64, 1000).and_then(|t| Some(c.source_at(t.minus(c.start).ok()?).ok()?.minus(*start).ok()?.as_f64() * 1000.0)).unwrap_or(even(t)),
            None => even(t),
        };
        let step = |t: f64| (place(t.clamp(self.start, self.end)) / tighten::STEP as f64).floor() as i64;
        let (a, b) = (step(at), step(at + tighten::STEP as f64 - 1.0));
        (a.min(b)..=a.max(b)).filter_map(|i| self.loud.get(usize::try_from(i).ok()?).copied()).max().unwrap_or(Loud::Quiet)
    }
}

impl Workspace {
    /// Fillers and long pauses taken out of what is said, as one edit on `main`: see [`Request::SpeechTighten`].
    pub fn speech_tighten(&mut self, project: &str, expected_revision: i64, order: &TightenOrder) -> Result<Tightened> {
        self.speech_tighten_on(project, store::MAIN, expected_revision, order)
    }

    /// [`Workspace::speech_tighten`] at the tip of a branch.
    pub fn speech_tighten_on(&mut self, project: &str, branch: &str, expected_revision: i64, order: &TightenOrder) -> Result<Tightened> {
        let invalid = |m: String| Error::new(Code::InvalidRequest, m);
        let pause = order.pause.unwrap_or(PAUSE);
        if !(0.1..=3600.0).contains(&pause) {
            return Err(invalid("pause is the longest pause to leave, in seconds, 0.1 or more. To leave all pauses as they are, give 3600".into()));
        }
        let named: Vec<Vec<String>> = order.words.iter().map(|w| w.split_whitespace().map(bare).filter(|w| !w.is_empty()).collect()).collect();
        if named.iter().any(Vec::is_empty) {
            return Err(invalid("words are further words to take out, such as \"like\" or \"you know\"".into()));
        }
        let conn = self.open(project)?;
        let library = self.library(&conn)?;
        let (_, state, _) = self.film(&conn, Some(expected_revision))?;
        let tl = timeline::of(&state)?;
        let only = order.clip.as_deref().map(|id| sound_of(tl, id)).transpose()?;
        // All that is said, also by others: nobody is cut off by another's pause.
        let spoken = self.spoken(&conn, &state, &library, None)?;
        let moving = shorten::moving(&state, &store::asset_check(&conn))?;
        drop(conn);
        let music = |c: &Clip| tl.audio_tracks.iter().any(|t| t.track == c.track && t.role == Role::Music);
        let (from, until) = (order.start.map_or(Ok(0), ms)?, order.end.map_or(Ok(i64::MAX), ms)?);
        if until <= from {
            return Err(invalid("end must be after start".into()));
        }
        // A part taken out of a ramp would be a jump in speed.
        let speaks = |c: &Clip| spoken.words.iter().any(|w| spoken.clips[w.of].id == c.id);
        let asked = |c: &Clip| c.start.plus(c.duration).and_then(ms).is_ok_and(|e| e > from) && ms(c.start).is_ok_and(|s| s < until);
        if let Some(c) = spoken.clips.iter().find(|c| c.ramps_inside() && !music(c) && asked(c) && only.map_or_else(|| speaks(c), |o| o.id == c.id)) {
            return Err(invalid(format!("clip {:?} has speed ramps, and speech_tighten cannot take pauses out of such a clip yet: it would cut into the ramps. Tighten first and set the ramps after, give it one speed with set_speed and no at, or name another clip with clip, or a stretch beside it with start and end", c.id)));
        }
        let about: Vec<bool> = spoken.clips.iter().map(|c| only.is_none_or(|o| o.id == c.id) && !music(c) && !c.backwards()).collect();
        if !about.contains(&true) {
            return Err(invalid(match only {
                Some(c) if c.backwards() => format!("clip {:?} is played backwards: there are no words to go by", c.id),
                Some(c) if spoken.clips.iter().any(|s| s.id == c.id) => format!("clip {:?} is on a music track", c.id),
                Some(c) => format!("clip {:?} was not transcribed yet, or is not heard: call transcribe with this clip, and then again", c.id),
                None if !spoken.missing.is_empty() => format!("nothing here was transcribed yet: {}. Call transcribe with media for each that has speech, and then again", spoken.missing.join(", ")),
                None => "nobody says anything on this timeline".into(),
            }));
        }

        let said: Vec<&Placed> = spoken.words.iter().filter(|w| !music(spoken.clips[w.of])).collect();
        let (mut words, mut fillers_go) = (Vec::new(), Vec::new());
        for w in &said {
            let (start, end) = (ms(w.start)?, ms(w.end)?);
            let kept = order.keep.iter().any(|t| (start - 50..=end + 50).contains(&((t * 1000.0) as i64)));
            let goes = order.fillers.unwrap_or(true) && w.mark == Some(Mark::Filler) && about[w.of] && !kept && start >= from && end <= until;
            words.push(Word { start, end, sure: w.sure, goes });
            fillers_go.push(goes);
        }
        let mut phrases: Vec<Vec<usize>> = Vec::new();
        for phrase in &named {
            // One after the other in one clip, whatever is said over them in another.
            for of in (0..spoken.clips.len()).filter(|i| about[*i]) {
                let mine: Vec<usize> = (0..said.len()).filter(|i| said[*i].of == of && said[*i].mark != Some(Mark::Cut)).collect();
                for run in mine.windows(phrase.len()).filter(|run| run.iter().zip(phrase).all(|(i, p)| bare(&said[*i].text) == *p)) {
                    let (start, end) = (words[run[0]].start, words[run[run.len() - 1]].end);
                    let kept = order.keep.iter().any(|t| (start - 50..=end + 50).contains(&((t * 1000.0) as i64)));
                    if !kept && start >= from && end <= until {
                        phrases.push(run.to_vec());
                    }
                }
            }
        }

        // The stretches that are one recording: over a cut to another nothing is taken for a pause.
        let mut parts: Vec<(Part, &str)> = Vec::new();
        for (clip, _) in spoken.clips.iter().zip(&about).filter(|(_, a)| **a) {
            let (a, b) = (ms(clip.start)?, ms(clip.start.plus(clip.duration)?)?);
            match parts.last_mut().filter(|(p, media)| a < p.1 || a == p.1 && *media == clip.media) {
                Some((p, _)) => p.1 = p.1.max(b),
                None => parts.push(((a, b), &clip.media)),
            }
        }
        let parts: Vec<Part> = parts.iter().map(|(p, _)| *p).filter(|p| p.0 < until && p.1 > from).collect();

        let mut files: HashMap<&str, Arc<Vec<Loud>>> = HashMap::new();
        let mut sounds = Vec::new();
        for clip in spoken.clips.iter().filter(|c| !music(c)) {
            let info = Self::media_named(&library, &clip.media)?;
            let audio = info.audio.clone().ok_or_else(|| invalid(format!("{:?} has no sound", info.name)))?;
            if !files.contains_key(clip.media.as_str()) {
                let until = tl.clips.iter().filter(|c| c.media == clip.media).filter_map(|c| Some(c.source_at(c.duration).ok()?.max(c.source_in).as_f64())).fold(0.0, f64::max);
                files.insert(&clip.media, Arc::new(tighten::loudness(&self.peaks_of(&info, &audio, Some(until))?.0)));
            }
            let thousand = peaks::BINS_PER_SECOND as f64;
            sounds.push(Sounds {
                start: clip.start.as_f64() * thousand,
                end: clip.start.plus(clip.duration)?.as_f64() * thousand,
                from: clip.source_in.minus(audio.start)?.as_f64() * thousand,
                pace: clip.pace().as_f64(),
                ramped: clip.ramped().then(|| ((*clip).clone(), audio.start)),
                loud: files[clip.media.as_str()].clone(),
            });
        }
        let loud = |t: i64| sounds.iter().map(|s| s.loud(t)).max().unwrap_or(Loud::Quiet);
        let text = |ids: &[usize]| ids.iter().map(|i| said[*i].text.as_str()).collect::<Vec<_>>().join(" ");
        let row = |c: &tighten::Cut, why: String| -> Result<_> { Ok((if c.words.is_empty() { "pause".into() } else { text(&c.words) }, ms(c.start)?, ms(c.end)?, why)) };
        let why = |why: Why| match why {
            Why::Unsure => "the model was not sure",
            Why::Joined => "runs into the word beside it, or that is hard to tell",
            Why::Sound => "no word: a breath, a laugh or unclear",
        };
        // Those that are cut, and what else on the timeline may stand in the way.
        let clips: Vec<String> = spoken.clips.iter().filter(|c| !music(c)).map(|c| c.id.clone()).collect();
        let through = shorten::through(tl, &clips)?;
        let mut short: Vec<(Time, Time, &str)> = Vec::new();
        for c in tl.clips.iter().filter(|c| through.contains(&c.id)) {
            short.push((c.start, c.start.plus(c.duration)?, &c.id));
        }
        let (mut going, mut kept): (Vec<tighten::Cut>, Vec<(String, i64, i64, String)>);
        // Phrases of which some of the words would stay, and why.
        let mut halves: Vec<(String, i64, i64, String)> = Vec::new();
        loop {
            for (i, w) in words.iter_mut().enumerate() {
                w.goes = fillers_go[i] || phrases.iter().any(|p| p.contains(&i));
            }
            let (mut cuts, left) = tighten::find(&words, &parts, (from, until), &loud, (pause * 1000.0).round() as i64, Time::int(1).over(tl.frame_rate)?)?;
            cuts.sort_by_key(|c| c.start);
            (going, kept) = (Vec::new(), left.iter().map(|l| (l.word.map_or("sound".into(), |i| text(&[i])), l.start, l.end, why(l.why).to_string())).collect());
            // Why a word stays, where that is known; none is given for what the person wants to keep.
            let mut stays: HashMap<usize, Option<String>> = left.iter().filter_map(|l| Some((l.word?, Some(why(l.why).to_string())))).collect();
            for c in cuts {
                if order.keep.iter().any(|t| (c.start.as_f64()..=c.end.as_f64()).contains(t)) {
                    stays.extend(c.words.iter().map(|i| (*i, None)));
                    continue;
                }
                let caption = tl.captions.iter().flat_map(|t| &t.cues).find(|q| q.start >= c.start && q.end <= c.end && q.text.split_whitespace().map(bare).any(|w| !w.is_empty() && !c.words.iter().any(|i| bare(&said[*i].text) == w)));
                let only = short.iter().find(|s| s.0 >= c.start && s.1 <= c.end).map(|s| format!("clip {:?} is shown or heard only there", s.2));
                match only.or(shorten::in_the_way(&state, &through, &moving, &[c.start, c.end])?).or(caption.map(|q| format!("caption {:?} is on screen only there", q.id))) {
                    Some(why) => {
                        stays.extend(c.words.iter().map(|i| (*i, Some(why.clone()))));
                        kept.push(row(&c, why)?);
                    }
                    None => going.push(c),
                }
            }
            // What the person named goes whole, or none of it.
            let goes: HashSet<usize> = going.iter().flat_map(|c| c.words.iter().copied()).collect();
            let (whole, half): (Vec<_>, Vec<_>) = phrases.into_iter().partition(|p| p.iter().all(|i| goes.contains(i)));
            phrases = whole;
            if half.is_empty() {
                break;
            }
            for p in half {
                if let Some(why) = p.iter().find_map(|i| stays.get(i)).cloned().unwrap_or(Some(why(Why::Joined).into())) {
                    halves.push((text(&p), words[p[0]].start, words[p[p.len() - 1]].end, why));
                }
            }
        }
        kept.extend(halves);
        kept.sort_by_key(|r| (r.1, r.2));

        let gone: Vec<[Time; 2]> = going.iter().map(|c| [c.start, c.end]).collect();
        let place = shorten::Gone::new(&gone)?;
        let (mut out, mut saved, mut fillers) = (Vec::new(), Time::ZERO, 0);
        for c in &going {
            let (what, start, end, _) = row(c, String::new())?;
            out.push((what, start, end, ms(place.now(c.start)?)?));
            saved = saved.plus(c.end.minus(c.start)?)?;
            fillers += usize::from(!c.words.is_empty());
        }
        let film = timeline::duration(&state)?;
        let words_left = kept.iter().filter(|r| r.0 != "sound" && r.0 != "pause").count();
        let mut summary = match (going.is_empty(), order.list) {
            (true, _) => "Nothing to take out: no filler that can go without the word beside it, and no pause that is too long".to_string(),
            (false, list) => format!(
                "{}{} cuts, {fillers} at fillers and {} at pauses, {:.1} s in all: the film {} {:.1} s long instead of {:.1} s",
                if list { "Nothing was changed. It would be " } else { "" },
                going.len(),
                going.len() - fillers,
                saved.as_f64(),
                if list { "would be" } else { "is" },
                film.minus(saved)?.as_f64(),
                film.as_f64()
            ),
        };
        if order.list && words_left > 0 && !gone.is_empty() {
            summary.push_str(&format!("; {words_left} ums would stay in, because a cut could clip the word beside them: once this is done, the reply says how to take out one by one those the person wants gone"));
        }
        let mut made = Tightened {
            revision: expected_revision,
            state_hash: None,
            summary,
            more: (out.len() + kept.len()).saturating_sub(out.len().min(MOST_ROWS) + kept.len().min(MOST_ROWS)),
            out,
            left: Vec::new(),
            not_transcribed: spoken.missing.clone(),
            notes: Vec::new(),
            note: moved(&state, &spoken.words, &place, order.list)? + NOTE,
            credit: speech::CREDIT.into(),
        };
        made.out.truncate(MOST_ROWS);
        // The words first, when there is no room for every sound.
        let mut sounds = MOST_ROWS.saturating_sub(kept.iter().filter(|r| r.0 != "sound").count());
        kept.retain(|r| {
            let room = r.0 != "sound" || sounds > 0;
            sounds = sounds.saturating_sub(usize::from(r.0 == "sound"));
            room
        });
        kept.truncate(MOST_ROWS);
        if !gone.is_empty() {
            let op = [Op::TakeOut { stretches: gone.clone(), clips }];
            if order.list {
                // Everything short of making it, so that the list says what the cut would.
                match store::rehearse(&mut self.open(project)?, branch, self.sequence.as_deref(), expected_revision, &op) {
                    Ok(commit) => made.notes = commit.notes,
                    Err(e) if e.code == Code::StaleRevision => return Err(e),
                    Err(e) => {
                        let why = e.message.trim_start_matches("ops[0]: ").split(". Nothing was committed").next().unwrap_or_default().to_string();
                        made.summary = format!("As things are, the cut would be refused: {why}. {}", made.summary);
                        made.notes.push(format!("the cut would be refused: {why}"));
                    }
                }
            } else {
                let label = if fillers == 0 { "Shorten pauses" } else { "Take out fillers and long pauses" };
                let commit = self.edit_apply_on(project, branch, expected_revision, &op, None, Some(label))?;
                (made.revision, made.state_hash, made.notes) = (commit.revision, Some(commit.state_hash), commit.notes);
            }
        }
        // Where that is now, in which clip: what the next edit needs.
        let changed = made.state_hash.is_some();
        let after = if changed { Some(self.film(&self.open(project)?, Some(made.revision))?.1) } else { None };
        let tl = timeline::of(after.as_ref().unwrap_or(&state))?;
        let at = |t: i64| -> Result<i64> {
            let t = Time::int(t).over(Time::int(1000))?;
            ms(if changed { place.now(t)? } else { t })
        };
        for (what, start, end, why) in kept {
            let (start, end) = (at(start)?, at(end)?);
            let middle = Time::int(start + end).over(Time::int(2000))?;
            let there = |c: &&Clip| c.stream == Stream::Audio && files.contains_key(c.media.as_str()) && !tl.audio_tracks.iter().any(|t| t.track == c.track && t.role == Role::Music) && c.start <= middle && c.start.plus(c.duration).is_ok_and(|e| middle < e);
            let clip = tl.clips.iter().find(there).map(|c| c.id.clone()).unwrap_or_default();
            made.left.push((what, start, end, why, clip));
        }
        let first = made.left.iter().find(|r| r.0 != "sound" && r.0 != "pause");
        if let Some((_, start, end, _, clip)) = first.filter(|_| changed || made.out.is_empty()) {
            let op = serde_json::json!({ "op": "take_out", "stretches": [[format!("{start}/1000"), format!("{end}/1000")]], "clips": [clip] });
            made.summary.push_str(&format!("; {words_left} ums are still in, because a cut could clip the word beside them: have the person listen to those in left. Whoever cuts one that was not listened to names it afterwards as cut without having been heard, with its time, so that the person can check it. Each goes with edit_apply{}, the last one first, such as {op}", self.sequence.as_ref().map_or(String::new(), |id| format!(" and sequence {id:?}"))));
        }
        made.summary.push_str(&super::speech::in_scenes(&state, order.clip.as_deref()));
        Ok(made)
    }
}
