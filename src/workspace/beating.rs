//! Where the beats of a piece of music are: what `media_beats` answers.

use super::*;
use crate::beats::{self, Found, Listener, LONGEST, PART, STEPS};

/// Beats in one reply at most.
const MOST: usize = 64;
/// Stretches that are put in words at most.
const SAID: usize = 6;
const UNSURE: &str = "ask the person for the times of two beats there, or cut by ear and by the waveform (media_peaks)";

fn field_key(hash: &str, decoder: &str) -> Key {
    let mut h = Sha256::new();
    field(&mut h, "tomada beats", &[beats::VERSION]);
    field(&mut h, "decoder", decoder.as_bytes());
    field(&mut h, "media", hash.as_bytes());
    h.finalize().into()
}

/// Beats a minute of a row of them, to a tenth.
fn speed(beats: &[u32]) -> Option<f64> {
    let (first, last) = (beats.first()?, beats.last()?);
    (beats.len() > 3).then(|| (600.0 * STEPS as f64 * (beats.len() - 1) as f64 / (last - first) as f64).round() / 10.0)
}

fn between(beats: &[u32], from: u32, until: u32) -> &[u32] {
    &beats[beats.partition_point(|b| *b < from)..beats.partition_point(|b| *b < until)]
}

/// Parts in a row that are as sure and as fast, in steps from the first sample.
fn stretches(found: &Found) -> Vec<(u32, u32, bool)> {
    let part = (PART * STEPS) as u32;
    let mut out: Vec<(u32, u32, bool)> = Vec::new();
    for (i, sure) in found.sure.iter().enumerate() {
        let (from, until) = (i as u32 * part, ((i as u32 + 1) * part).min(found.steps));
        let same = |last: &(u32, u32, bool)| last.2 == *sure && (!sure || match (speed(between(&found.beats, last.0, last.1)), speed(between(&found.beats, from, until))) {
            (Some(a), Some(b)) => (a / b - 1.0).abs() < 0.04,
            _ => true,
        });
        match out.last_mut().filter(|l| same(l)) {
            Some(last) => last.1 = until,
            None => out.push((from, until, *sure)),
        }
    }
    out
}

impl Workspace {
    /// The beats of a media file's sound, and whether they were already found. Kept as its peaks are.
    fn beats_of(&mut self, info: &MediaInfo, audio: &AudioInfo) -> Result<(Arc<Found>, bool)> {
        self.may_read(info)?;
        let key = field_key(&info.hash, &self.decoder_noted()?);
        if let Some((_, found)) = self.beats_memo.as_ref().filter(|(k, _)| *k == key) {
            return Ok((found.clone(), true));
        }
        if let Some(found) = self.cache.as_mut().and_then(|c| c.get_peaks(&key)).and_then(|kept| Found::of_kept(&kept)) {
            let found = Arc::new(found);
            self.beats_memo = Some((key, found.clone()));
            return Ok((found, true));
        }
        let job = self.job.clone();
        let rate = audio.sample_rate.max(1) as usize;
        let made = crate::sounds::file::known(&info.hash).map(|(_, plan)| plan);
        // Of one that is made and goes on without end, a minute.
        let most = (LONGEST * rate).min(audio.samples as usize).min(made.as_ref().map_or(usize::MAX, |plan| (plan.length().max(0) as usize).max(60 * rate)));
        let mut listener = Listener::new(audio.sample_rate, audio.channels);
        job.check()?;
        job.progress(0.0, "listening for beats");
        let mut hear = |pcm: &[f32]| -> Result<bool> {
            job.check()?;
            let left = (most - listener.samples()) * audio.channels.max(1) as usize;
            listener.feed(&pcm[..pcm.len().min(left)]);
            job.progress(0.6 * listener.samples() as f64 / most.max(1) as f64, "listening for beats");
            Ok(listener.samples() < most)
        };
        let key = if let Some(plan) = made {
            for at in (0..most as i64).step_by(BLOCK) {
                hear(&plan.run(at, (at + BLOCK as i64).min(most as i64)))?;
            }
            key
        } else {
            let file = self.locate(info)?;
            // About to decode: the decoder names itself, not a note of it.
            let key = field_key(&info.hash, &self.decoder_id()?);
            // The decode is ended by failing once enough was heard.
            let mut enough = false;
            let heard = media::stream_audio(&file, audio.channels, |pcm| {
                enough = !hear(pcm)? && (audio.samples as usize) > most;
                if enough { Err(Error::new(Code::Cancelled, "enough was heard")) } else { Ok(()) }
            });
            if !enough {
                heard?;
            }
            key
        };
        let found = Arc::new(listener.finish(&|f| {
            job.progress(0.6 + 0.4 * f, "listening for beats");
            job.check()
        })?);
        if let Some(cache) = self.cache.as_mut() {
            cache.put_peaks(&key, &found.kept());
        }
        self.beats_memo = Some((key, found.clone()));
        Ok((found, false))
    }

    /// How fast the music of a media file is, and in which stretches its
    /// beats are sure. With `start` or `end`, the beats in that range too, at
    /// most 64. Times are seconds of the file. Reads only.
    pub fn media_beats(&mut self, project: &str, media: &str, start: Option<Time>, end: Option<Time>) -> Result<MediaBeats> {
        if start.is_some_and(Time::is_negative) || end.is_some_and(|e| e <= start.unwrap_or(Time::ZERO)) {
            return Err(Error::new(Code::InvalidRequest, "start and end are seconds of the file: start at least 0, and end after it"));
        }
        let conn = self.open(project)?;
        let library = self.library(&conn)?;
        drop(conn);
        let info = Self::media_named(&library, media)?;
        let mut out = MediaBeats { media: info.hash.clone(), name: info.name.clone(), has_audio: false, summary: format!("{} has no sound, only picture", info.name), stretches: Vec::new(), next_start: None, cached: false };
        let Some(audio) = info.audio.clone() else { return Ok(out) };
        let (found, cached) = self.beats_of(&info, &audio)?;
        (out.has_audio, out.cached) = (true, cached);
        let time = |step: u32| -> Result<Time> { Time::new(step as i64, STEPS as i64).unwrap_or(Time::ZERO).plus(audio.start) };
        let steps = found.steps;
        let asked = start.is_some() || end.is_some();
        let step = |t: Time| -> Result<u32> { Ok(t.minus(audio.start)?.times(Time::int(STEPS as i64))?.ceil().clamp(0, steps as i64) as u32) };
        let (first, last) = (start.map_or(Ok(0), step)?, end.map_or(Ok(steps), step)?);
        if asked && first >= last {
            return Err(Error::new(Code::InvalidRequest, format!("between start and end is nothing that was listened to: that goes from {:.2} to {:.2} s of the file, in hundredths of a second", audio.start.as_f64(), time(steps)?.as_f64())));
        }
        let mut room = MOST;
        for (from, until, sure) in stretches(&found) {
            let bpm = speed(between(&found.beats, from, until));
            let (from, until) = (from.max(first), until.min(last));
            if from >= until || out.next_start.is_some() {
                continue;
            }
            // Full at the end of a stretch: the next reply begins with the next beat.
            if let Some(next) = between(&found.beats, from, last).first().filter(|_| asked && room == 0) {
                out.next_start = Some(time(*next)?);
                break;
            }
            let all = between(&found.beats, from, until);
            let given = &all[..all.len().min(room)];
            if asked && given.len() < all.len() {
                out.next_start = Some(time(all[given.len()])?);
            }
            room -= given.len().min(room) * asked as usize;
            let beats = asked.then(|| given.iter().map(|b| time(*b)).collect::<Result<Vec<_>>>()).transpose()?;
            out.stretches.push(BeatStretch { start: time(from)?, end: out.next_start.map_or_else(|| time(until), Ok)?, sure, bpm, beats });
        }
        // Less than a step is not told.
        let more = audio.samples as f64 / audio.sample_rate.max(1) as f64 - steps as f64 / STEPS as f64 > 1.0;
        out.summary = self::summary(&out, asked, more.then_some(steps));
        Ok(out)
    }
}

/// What was found, in words.
/// `cut`: only so many steps were listened to, and there is more.
fn summary(out: &MediaBeats, asked: bool, cut: Option<u32>) -> String {
    let long = |s: &BeatStretch| s.end.as_f64() - s.start.as_f64();
    let places = |sure: bool| {
        let all: Vec<String> = out.stretches.iter().filter(|s| s.sure == sure).map(|s| format!("{:.0}–{:.0} s", s.start.as_f64(), s.end.as_f64())).collect();
        let more = all.len().saturating_sub(SAID);
        (!all.is_empty()).then(|| all[..all.len() - more].join(", ") + &if more > 0 { format!(" and {more} more") } else { String::new() })
    };
    let mut said = match (out.stretches.iter().filter(|s| s.sure).max_by(|a, b| long(a).total_cmp(&long(b))).and_then(|s| s.bpm), places(true)) {
        (Some(bpm), Some(sure)) => format!("About {bpm:.0} beats a minute. It may really be half or double that: take every second beat if that fits better. Sure: {sure}."),
        _ => "No beat here is sure.".to_string(),
    };
    if let Some(unsure) = places(false) {
        said += &format!(" Not sure: {unsure}. There {UNSURE}.");
    }
    if asked {
        said += " set_moment with clip and one of these times as source names a beat.";
        if out.next_start.is_some() {
            said += " There are more: go on with next_start as start.";
        }
    } else if !out.stretches.is_empty() {
        said += " Give start and end for the times of the beats.";
    }
    if let Some(steps) = cut {
        said += &format!(" Only the first {} s were listened to.", steps / STEPS as u32);
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_as_sure_and_as_fast_are_one_stretch() {
        let mut beats: Vec<u32> = (0..60).map(|i| i * 50).collect(); // 120 a minute for 30 s
        beats.extend((0..25).map(|i| 3000 + i * 40)); // then 150
        let found = Found { beats, sure: vec![false, true, true, true, false], steps: 4500 };
        assert_eq!(stretches(&found), [(0, 1000, false), (1000, 3000, true), (3000, 4000, true), (4000, 4500, false)]);
        assert_eq!((speed(&found.beats[..60]), speed(&found.beats[60..]), speed(&[1, 2])), (Some(120.0), Some(150.0), None));
    }
}
