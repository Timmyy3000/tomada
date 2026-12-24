//! Silero VAD: where speech is, so only speech is recognised and silence
//! never turns into text.

use ort::session::Session;
use ort::value::Tensor;

use super::{failed, RATE};
use crate::contract::Result;

/// Samples the model reads per step: 32 ms.
pub const HOP: usize = 512;
/// The end of the step before, read again for context.
const CONTEXT: usize = 64;

/// Speech probability of each 32 ms step of 16 kHz mono `audio`.
pub fn probabilities(session: &mut Session, audio: &[f32], cancelled: &dyn Fn() -> bool) -> Result<Vec<f32>> {
    let mut state = vec![0f32; 2 * 128];
    let mut context = vec![0f32; CONTEXT];
    let mut out = Vec::with_capacity(audio.len() / HOP + 1);
    for (i, chunk) in audio.chunks(HOP).enumerate() {
        if i % 256 == 0 && cancelled() {
            return Err(crate::contract::Error::new(crate::contract::Code::Cancelled, "cancelled: the transcription was stopped"));
        }
        let mut input = Vec::with_capacity(CONTEXT + HOP);
        input.extend_from_slice(&context);
        input.extend_from_slice(chunk);
        input.resize(CONTEXT + HOP, 0.0);
        context.copy_from_slice(&input[HOP..]);
        let inputs = ort::inputs! {
            "input" => Tensor::from_array(([1usize, CONTEXT + HOP], input)).map_err(|e| failed("voice detector input", e))?,
            "state" => Tensor::from_array(([2usize, 1, 128], state.clone())).map_err(|e| failed("voice detector state", e))?,
            "sr" => Tensor::from_array(((), vec![RATE as i64])).map_err(|e| failed("voice detector rate", e))?,
        };
        let outputs = session.run(inputs).map_err(|e| failed("running the voice detector", e))?;
        let (_, p) = outputs["output"].try_extract_tensor::<f32>().map_err(|e| failed("voice detector output", e))?;
        out.push(p[0]);
        let (_, s) = outputs["stateN"].try_extract_tensor::<f32>().map_err(|e| failed("voice detector state", e))?;
        state.copy_from_slice(s);
    }
    Ok(out)
}

/// Rules for turning probabilities into stretches of speech, as Silero's
/// own: in milliseconds unless named.
pub struct Rules {
    pub threshold: f32,
    pub neg_threshold: f32,
    pub min_speech_ms: usize,
    pub min_silence_ms: usize,
    pub pad_ms: usize,
    pub max_speech_ms: usize,
}

impl Default for Rules {
    fn default() -> Rules {
        Rules { threshold: 0.5, neg_threshold: 0.35, min_speech_ms: 250, min_silence_ms: 100, pad_ms: 30, max_speech_ms: 20_000 }
    }
}

/// Stretches of speech as sample ranges `start .. end` of audio `len`
/// samples long, in order and never overlapping, from per-step
/// probabilities. When `more` sound follows, one that is not over is there
/// however short it is still.
pub fn stretches(probs: &[f32], len: usize, rules: &Rules, more: bool) -> Vec<(usize, usize)> {
    let ms = |m: usize| m * RATE as usize / 1000;
    let (min_speech, min_silence, pad, max_speech) = (ms(rules.min_speech_ms), ms(rules.min_silence_ms), ms(rules.pad_ms), ms(rules.max_speech_ms));
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut start: Option<usize> = None;
    let mut quiet: Option<usize> = None;
    for (i, &p) in probs.iter().enumerate() {
        let at = i * HOP;
        if p >= rules.threshold {
            quiet = None;
            if start.is_none() {
                start = Some(at);
            }
        }
        let Some(s) = start else { continue };
        // A stretch too long for the model is cut where the last quarter of
        // it is least like speech, and speech goes on in the next.
        if at - s >= max_speech {
            let from = i - max_speech / HOP / 4;
            let cut = (from..=i).min_by(|a, b| probs[*a].total_cmp(&probs[*b])).unwrap_or(i) * HOP;
            out.push((s, cut));
            start = Some(cut);
            quiet = None;
            continue;
        }
        if p < rules.neg_threshold {
            let q = *quiet.get_or_insert(at);
            if at - q >= min_silence {
                if q - s > min_speech {
                    out.push((s, q));
                }
                start = None;
                quiet = None;
            }
        }
    }
    if let Some(s) = start.filter(|s| more || len - s > min_speech) {
        out.push((s, len));
    }
    // Pad each stretch, never into the one before.
    let mut padded: Vec<(usize, usize)> = Vec::with_capacity(out.len());
    for (s, e) in out {
        let floor = padded.last().map_or(0, |p| p.1);
        padded.push((s.saturating_sub(pad).max(floor), (e + pad).min(len)));
    }
    padded
}

/// Stretches joined into windows no longer than `max` samples from the
/// first start to the last end, so that the model runs once a window rather
/// than once a phrase. Each call has a fixed cost, so a few long calls beat
/// many short ones. A stretch longer than `max` stays a window of its own.
pub fn windows(stretches: &[(usize, usize)], max: usize) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for &(s, e) in stretches {
        match out.last_mut() {
            Some(w) if e - w.0 <= max => w.1 = e,
            _ => out.push((s, e)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stretches_join_into_windows_up_to_the_limit() {
        let s = [(0, 10), (15, 30), (40, 50), (55, 120), (130, 140)];
        assert_eq!(windows(&s, 50), vec![(0, 50), (55, 120), (130, 140)]);
        assert_eq!(windows(&s, 1000), vec![(0, 140)]);
        assert_eq!(windows(&[], 50), vec![]);
    }

    #[test]
    fn speech_with_short_gaps_is_one_stretch_and_short_blips_are_dropped() {
        // 100 steps: speech at 10..40, a 2-step dip (64 ms, under 100 ms) at 25,
        // a 3-step blip (96 ms, under 250 ms) at 60, speech 80..100 to the end.
        let mut p = vec![0.0f32; 100];
        for i in (10..40).chain(60..63).chain(80..100) {
            p[i] = 0.9;
        }
        p[25] = 0.1;
        p[26] = 0.1;
        let len = 100 * HOP;
        let got = stretches(&p, len, &Rules::default(), false);
        let pad = 30 * 16;
        assert_eq!(got, vec![(10 * HOP - pad, 40 * HOP + pad), (80 * HOP - pad, len)]);
    }

    #[test]
    fn a_long_stretch_is_cut_at_the_longest_the_model_takes() {
        let p = vec![0.9f32; 2000];
        let got = stretches(&p, 2000 * HOP, &Rules::default(), false);
        assert!(got.len() >= 3, "{got:?}");
        assert!(got.iter().all(|(s, e)| e - s <= 20 * 16_000 + HOP + 2 * 30 * 16), "{got:?}");
        assert!(got.windows(2).all(|w| w[0].1 <= w[1].0));
    }
}
