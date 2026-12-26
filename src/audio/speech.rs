//! An optional tap on the mix. Keep two blocks of PCM and a pair of K-weighted
//! energies per 100 ms. Neither the master gain nor a common trim changes their ratio.
use super::{lufs, Loudness};
use crate::contract::{Role, SpeechPassage, SpeechReview, SpeechStatus, Time, Timeline};
use crate::listen::{tidy, Trace};
use std::collections::{BTreeSet, HashMap};

const LIMIT: usize = 8;
const WINDOW: usize = 4;
const VOICE: usize = 0;
const BED: usize = 1;

pub(crate) struct Meter {
    rate: u32,
    first: i64,
    roles: HashMap<u32, Role>,
    pcm: [Vec<f32>; 2],
    meters: [Loudness; 2],
    // Per-clip pre-gain K-weighted energy, relative to the first step touched by this clip.
    sources: HashMap<String, (usize, Loudness)>,
}

// Silence following a sound leaves a decaying filter state. Clear negligible
// residuals at step boundaries before they become subnormal. This only touches
// the optional analysis, never the existing loudness measurement.
fn push(meter: &mut Loudness, mut pcm: &[f32]) {
    while !pcm.is_empty() {
        let n = pcm.len().min((meter.step - meter.into) * 2);
        meter.push(&pcm[..n]);
        if meter.into == 0 {
            for f in meter.filters.iter_mut().flatten() {
                for state in f.x.iter_mut().chain(&mut f.y) {
                    if state.abs() < 1e-100 {
                        *state = 0.;
                    }
                }
            }
        }
        pcm = &pcm[n..];
    }
}

struct Span {
    start: usize,
    end: usize,
    worst: usize,
    margin: f64,
}

impl Meter {
    pub fn new(tl: &Timeline, first: i64) -> Self {
        Self {
            rate: tl.audio_rate,
            first,
            roles: tl.audio_tracks.iter().map(|t| (t.track, t.role)).collect(),
            pcm: Default::default(),
            meters: std::array::from_fn(|_| Loudness::new(tl.audio_rate)),
            sources: HashMap::new(),
        }
    }

    fn bus(&self, track: u32) -> Option<usize> {
        match self.roles.get(&track)? {
            Role::Dialogue | Role::Voiceover => Some(VOICE),
            Role::Music | Role::Effects => Some(BED),
            Role::Audio => None,
        }
    }

    pub fn begin(&mut self, frames: usize) {
        for buf in &mut self.pcm {
            buf.clear();
            buf.resize(frames * 2, 0.);
        }
    }

    // Before fades, level changes or ducking. A voice turned down by
    // the editor should still be eligible for a comparison.
    pub fn source(&mut self, track: u32, clip: &str, start: i64, pcm: &[f32]) {
        if self.bus(track) != Some(VOICE) {
            return;
        }
        let sample = (start - self.first) as usize;
        let step = self.meters[VOICE].step;
        let (_, meter) = self.sources.entry(clip.to_owned()).or_insert_with(|| {
            let mut raw = Loudness::new(self.rate);
            raw.into = sample % step;
            (sample / step, raw)
        });
        push(meter, pcm);
    }

    pub fn add(&mut self, track: u32, at: usize, pcm: &[f32]) {
        if let Some(bus) = self.bus(track) {
            for (dest, &v) in self.pcm[bus][at * 2..].iter_mut().zip(pcm) {
                *dest += v;
            }
        }
    }

    pub fn finish_block(&mut self) {
        for (meter, pcm) in self.meters.iter_mut().zip(&self.pcm) {
            push(meter, pcm)
        }
    }

    fn activity(&self) -> Vec<bool> {
        let mut active = vec![false; self.meters[VOICE].steps.len()];
        for (base, source) in self.sources.values() {
            // Ignore quiet room tone before estimating a typical loud syllable.
            // A single transient should not set the gate for a whole conversation.
            let absolute = source.step as f64 * 10f64.powf(-4.2);
            let bins = source.steps.iter().copied().chain([source.energy]);
            let mut loud: Vec<_> = bins.clone().filter(|&e| e >= absolute).collect();
            let floor = if loud.is_empty() {
                absolute
            } else {
                let rank = (loud.len() - 1) * 4 / 5;
                let reference = *loud.select_nth_unstable_by(rank, f64::total_cmp).1;
                absolute.max(reference * 10f64.powf(-2.5))
            };
            for (i, e) in bins.enumerate().take(active.len().saturating_sub(*base)) {
                let idx = *base + i;
                // Very quiet recordings can be boosted to a usable level in the mix.
                active[idx] |= e >= floor || (e < absolute && self.meters[VOICE].steps[idx] >= absolute);
            }
        }
        active
    }

    pub fn report(self, traces: &[Trace], factor: f64, tracks: Option<&[u32]>) -> SpeechReview {
        let step = self.meters[VOICE].step;
        let mut out = SpeechReview {
            status: SpeechStatus::Unknown,
            note: String::new(),
            windows: self.meters[VOICE].steps.len().saturating_sub(WINDOW - 1),
            compared: 0,
            low_voice_windows: 0,
            selected_tracks: tracks.map(|t| t.iter().copied().collect::<BTreeSet<_>>().into_iter().collect()),
            minimum_margin_lu: None,
            passages: vec![],
            more_passages: 0,
        };
        let unknown: BTreeSet<_> = traces.iter().filter(|t| self.bus(t.track).is_none()).map(|t| t.track).collect();
        if !unknown.is_empty() {
            out.note = format!("Set roles for audio tracks {unknown:?} with set_track. Use separate dialogue/voiceover and music/effects tracks.");
            return out;
        }
        if out.windows == 0 {
            out.note = "Measure at least 400 ms.".into();
            return out;
        }
        let active = self.activity();
        let mut spans: Vec<Span> = vec![];
        let [voice, bed] = &self.meters;
        let floor = step as f64 * 1e-7;
        for i in 0..out.windows {
            let mut low = 0;
            let (mut n, mut v, mut b, mut below) = (0, 0., 0., 0);
            for (j, &on) in active[i..i + WINDOW].iter().enumerate() {
                if !on {
                    continue;
                }
                let (speech, other) = (voice.steps[i + j], bed.steps[i + j]);
                if other * factor * factor < floor {
                    continue;
                }
                if speech * factor * factor < floor {
                    low += 1;
                    continue;
                }
                n += 1;
                v += speech;
                b += other;
                below += usize::from(speech < other);
            }
            if n < 3 {
                if n + low >= 3 {
                    out.low_voice_windows += 1;
                }
                continue;
            }
            // A completely silent voice has no finite LU margin.
            if v <= 0. || !v.is_finite() || !b.is_finite() {
                continue;
            }
            out.compared += 1;
            let margin = tidy(lufs(v) - lufs(b));
            out.minimum_margin_lu = Some(out.minimum_margin_lu.map_or(margin, |old| old.min(margin)));
            if margin >= 0. || below < 3 {
                continue;
            }
            if let Some(last) = spans.last_mut().filter(|s| i <= s.end) {
                last.end = i + WINDOW;
                if margin < last.margin {
                    last.margin = margin;
                    last.worst = i;
                }
            } else {
                spans.push(Span {
                    start: i,
                    end: i + WINDOW,
                    worst: i,
                    margin,
                });
            }
        }
        if out.compared == 0 {
            out.note = "No sustained overlap above the activity floor. Check roles, levels, mutes and range. Premixed speech needs separate tracks.".into();
        } else {
            out.status = if spans.is_empty() { SpeechStatus::Measured } else { SpeechStatus::Review };
            out.note = "Negative LU means the background is louder. Levels cannot establish intelligibility or separate overlapping speakers.".into();
        }
        if out.low_voice_windows > 0 {
            out.note
                .push_str(" Some active voice was too low in the mix to compare. Check gains and fades.");
        }
        if tracks.is_some() {
            out.note.push_str(" Only the selected tracks were checked.");
        }
        spans.sort_by(|a, b| a.margin.total_cmp(&b.margin));
        out.more_passages = spans.len().saturating_sub(LIMIT);
        spans.truncate(LIMIT);
        spans.sort_by_key(|s| s.start);
        let sample = |i: usize| self.first + (i * step) as i64;
        let time = |i| Time::new(sample(i), self.rate as i64).unwrap();
        for s in spans {
            let names = |bus| {
                let mut clips: Vec<_> = traces
                    .iter()
                    .filter(|t| self.bus(t.track) == Some(bus))
                    .filter_map(|t| {
                        let peak = t.peak_in(sample(s.worst), sample(s.worst + WINDOW), self.rate);
                        (peak > 0.).then_some((peak, &t.clip))
                    })
                    .collect();
                clips.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(b.1)));
                let min = clips.first().map_or(0., |c| c.0 * 0.1);
                clips.into_iter().take_while(|c| c.0 >= min).take(4).map(|(_, id)| id.clone()).collect()
            };
            out.passages.push(SpeechPassage {
                start: time(s.start),
                end: time(s.end),
                worst_start: time(s.worst),
                margin_lu: s.margin,
                active_voice: names(VOICE),
                active_background: names(BED),
            });
        }
        out
    }
}
