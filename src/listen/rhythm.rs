//! Timing evidence from the edit grid and the existing per-clip mix traces.
//! Neither a layer entrance nor a track role proves what a viewer perceives.
use super::{millisecond, Trace};
use crate::contract::*;
use crate::{groups, pose, timeline};

const MAX_ENTRANCES: usize = 32;
const MAX_CHANGES: usize = 10;

// One attack per effects clip. Anchor at half the local peak to reduce
// sensitivity to low-level noise and to later, louder events in the file.
fn attack(t: &Trace, factor: f64) -> Option<i64> {
    let floor = 0.015 / factor;
    let i = t.highs.iter().position(|&v| v as f64 >= floor)?;
    let rise = &t.highs[i..(i + 60).min(t.highs.len())];
    let half = rise.iter().copied().fold(0.0, f32::max) * 0.5;
    Some(t.from + (i + rise.iter().position(|&v| v >= half)?) as i64)
}

fn pictures(state: &State, first: i64, end: i64) -> Result<Vec<PictureEntrance>> {
    let tl = timeline::of(state)?;
    let frames = timeline::frames(state)?;
    let mut out = Vec::new();
    let mut add = |id: &str, a: i64, b: i64| -> Result<()> {
        if a >= b {
            return Ok(());
        }
        let sample = timeline::sample_at_frame(tl, a)?;
        if (first..end).contains(&sample) {
            out.push(PictureEntrance {
                id: id.into(),
                first_frame: a,
                duration_frames: b - a,
                at_ms: millisecond(sample, tl.audio_rate),
                gap_ms: None,
            });
        }
        Ok(())
    };
    for c in tl.clips.iter().filter(|c| c.stream == Stream::Video) {
        if tl.video_tracks.iter().any(|t| t.track == c.track && t.hidden) {
            continue;
        }
        add(
            &c.id,
            timeline::frame_at_or_after(tl, c.start)?,
            timeline::frame_at_or_after(tl, c.start.plus(c.duration)?)?,
        )?;
    }
    for l in &state.layers {
        if groups::hidden(state, l) || !l.staging().is_some_and(|s| s.timed()) {
            continue;
        }
        if let Some(span) = pose::span(l, tl.frame_rate)? {
            add(l.id(), span.first, span.end.unwrap_or(frames).min(frames))?;
        }
    }
    out.sort_unstable_by(|a, b| a.first_frame.cmp(&b.first_frame).then(a.id.cmp(&b.id)));
    for i in 1..out.len() {
        if out[i].first_frame != out[i - 1].first_frame {
            out[i].gap_ms = Some(out[i].at_ms - out[i - 1].at_ms)
        }
    }
    Ok(out)
}

// A mutual nearest neighbour must be clearly closer than alternatives.
// Check only the two closest candidates on either side of the insertion point.
fn nearest<T>(xs: &[T], at: impl Fn(&T) -> i64, t: i64) -> Option<usize> {
    let i = xs.partition_point(|x| at(x) < t);
    let mut best = (i64::MAX, 0);
    let mut second = i64::MAX;
    for j in i.saturating_sub(2)..(i + 2).min(xs.len()) {
        let d = (at(&xs[j]) - t).abs();
        if d < best.0 {
            second = best.0;
            best = (d, j)
        } else {
            second = second.min(d)
        }
    }
    (best.0 <= 210 && second - best.0 >= 40).then_some(best.1)
}

pub(crate) fn review(state: &State, traces: &[Trace], first: i64, end: i64, factor: f64) -> Result<TimingReview> {
    let tl = timeline::of(state)?;
    let mut entrances = pictures(state, first, end)?;
    let mut hits: Vec<_> = traces
        .iter()
        .filter(|t| t.starts >= first && tl.audio_tracks.iter().any(|a| a.track == t.track && a.role == Role::Effects))
        .filter_map(|t| Some((attack(t, factor)?, t)))
        .collect();
    hits.sort_unstable_by_key(|h| h.0);
    let mut moments: Vec<_> = entrances.iter().collect();
    moments.dedup_by_key(|p| p.first_frame);
    let clips: std::collections::HashMap<_, _> = tl.clips.iter().map(|c| (c.id.as_str(), c)).collect();
    let mut offsets = Vec::new();
    let mut attacks: Vec<_> = hits
        .iter()
        .take(MAX_ENTRANCES)
        .map(|(sound, t)| EffectAttack {
            effect: t.clip.clone(),
            sound_ms: *sound,
            picture_ms: None,
        })
        .collect();
    let jitter = Time::int(1000).over(tl.frame_rate)?.ceil().max(35);
    let mut changes = Vec::new();
    let (mut paired, mut checked_pairs, mut more_changes) = (0, 0, 0);
    let mut history = Vec::<i64>::with_capacity(8);
    let mut prev = None;
    for (i, p) in moments.iter().enumerate() {
        let Some(j) = nearest(&hits, |h| h.0, p.at_ms).filter(|&j| nearest(&moments, |p| p.at_ms, hits[j].0) == Some(i)) else {
            history.clear();
            continue;
        };
        let (sound, t) = hits[j];
        paired += 1;
        if let Some(a) = attacks.get_mut(j) {
            a.picture_ms = Some(p.at_ms)
        }
        let clip = clips[t.clip.as_str()];
        // Compare repeated uses of the same sound with the same trim.
        let key = (clip.media.as_str(), clip.source_in);
        if prev != Some((j, key)) {
            history.clear()
        }
        prev = Some((j + 1, key));
        let offset = p.at_ms - sound;
        offsets.push(offset);
        if !history.is_empty() {
            let mut sorted = [0; 8];
            let n = history.len();
            sorted[..n].copy_from_slice(&history);
            sorted[..n].sort_unstable();
            let baseline = sorted[n / 2];
            let shift = offset - baseline;
            if n >= 3 {
                checked_pairs += 1;
                if shift.abs() >= 80 {
                    if changes.len() < MAX_CHANGES {
                        changes.push(TimingChange {
                            picture: p.id.clone(),
                            picture_ms: p.at_ms,
                            effect: t.clip.clone(),
                            effect_start_sample: t.starts,
                            sound_ms: sound,
                            prior_pairs: n,
                            prior_picture_minus_sound_ms: baseline,
                            picture_shift_ms: shift,
                        });
                    } else {
                        more_changes += 1
                    }
                }
            }
            if shift.abs() > jitter {
                history.clear()
            }
        }
        if history.len() == 8 {
            history.remove(0);
        }
        history.push(offset);
    }
    let picture_moments = moments.len();
    let status = if !changes.is_empty() {
        TimingStatus::Review
    } else if checked_pairs == 0 {
        TimingStatus::InsufficientPattern
    } else if paired != picture_moments || paired != hits.len() {
        TimingStatus::PartialCoverage
    } else {
        TimingStatus::Measured
    };
    let more_entrances = entrances.len().saturating_sub(MAX_ENTRANCES);
    entrances.truncate(MAX_ENTRANCES);
    offsets.sort_unstable();
    let picture_minus_sound_ms = (!offsets.is_empty()).then(|| [offsets[0], offsets[offsets.len() / 2], offsets[offsets.len() - 1]]);
    Ok(TimingReview {
        status,
        frame_rate:tl.frame_rate,
        entrances,
        more_entrances,
        picture_moments,
        effect_attacks:hits.len(),
        more_attacks:hits.len()-attacks.len(),
        attacks,
        picture_minus_sound_ms,
        paired,
        checked_pairs,
        changes,
        more_changes,
        note:"Scheduled starts only. Visibility and intent unknown. One attack per effects clip starting in range. Offsets are min/median/max, positive means picture later. Only checked_pairs were compared with 3+ prior uses of the same sound.".into(),
    })
}
