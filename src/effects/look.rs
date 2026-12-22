//! What a clip's effects do to one frame, as the renderer takes it.

use std::collections::HashMap;
use std::sync::Arc;

use sha2::{Digest, Sha256};

use super::file::{File, Input};
use super::types::{EffectKind, EffectParams, ParamValue};
use crate::contract::{Clip, Code, Error, Result, Time, BLUR_RADIUS};
use crate::timeline::value_at;

/// One step of a clip's stack at one frame, in the order they are drawn.
#[derive(Clone, Debug)]
pub enum Step {
    /// A Gaussian of this standard deviation in pixels.
    Blur(f64),
    Look(Look),
}

/// An effect file with the values it has at one frame.
#[derive(Clone, Debug)]
pub struct Look {
    pub file: Arc<File>,
    /// One slot for each parameter, in the manifest's order.
    pub values: Vec<[f32; 4]>,
    /// Seconds, for a file that reads the time; otherwise 0.
    pub time: f32,
    /// From 0 up to 1, for a file that reads the seed; otherwise 0.
    pub seed: f32,
}

impl Look {
    pub fn new(file: Arc<File>, params: &EffectParams, time: f64, id: &str) -> Look {
        let value = |p: &super::file::Param| p.slot(&p.held(params.get(p.name()).cloned().unwrap_or_else(|| p.default())));
        let values = file.manifest.params.iter().map(value).collect();
        let time = if file.manifest.takes(Input::Time) { time as f32 } else { 0.0 };
        let seed = if file.manifest.takes(Input::Seed) { seed_of(id) } else { 0.0 };
        Look { file, values, time, seed }
    }

    /// The uniform the shader reads, for a picture of this size.
    pub fn given(&self, width: u32, height: u32) -> Vec<f32> {
        let mut out = vec![width as f32, height as f32, 0.0, 0.0, self.time, self.seed, 0.0, 0.0];
        out.extend(self.values.iter().flatten());
        out.resize(out.len().max(12), 0.0);
        out
    }
}

/// The same for one effect of a clip however the clip is cut or moved, and
/// different for two effects.
fn seed_of(id: &str) -> f32 {
    let hash = Sha256::digest(id.as_bytes());
    u32::from_le_bytes([hash[0], hash[1], hash[2], 0]) as f32 / 16_777_216.0
}

impl Step {
    /// All that decides what the step draws, as bytes for a cache key.
    pub fn identity(&self) -> Vec<u8> {
        match self {
            Step::Blur(sigma) => sigma.to_le_bytes().to_vec(),
            Step::Look(look) => {
                let mut out = look.file.hash.clone().into_bytes();
                look.values
                    .iter()
                    .flatten()
                    .chain([&look.time, &look.seed])
                    .for_each(|v| out.extend(v.to_le_bytes()));
                out
            }
        }
    }
}

/// Whether any effect file draws on the clip.
pub fn has_looks(clip: &Clip) -> bool {
    clip.effects.iter().any(|e| !e.bypass && e.effect != EffectKind::Blur)
}

/// The clip's stack `at` seconds into the clip. Neighbouring blurs are one.
///
/// The time a file reads is the source's, `source_in + at`: cutting,
/// trimming or moving the clip leaves every picture as it was.
pub fn steps(clip: &Clip, at: Time, files: &HashMap<String, Arc<File>>) -> Result<Vec<Step>> {
    let mut out: Vec<Step> = Vec::new();
    for e in clip.effects.iter().filter(|e| !e.bypass) {
        let mut params = e.params.clone();
        let mut radius = e.radius.unwrap_or(0.0);
        for lane in clip.keyframes.iter().filter(|l| l.effect.as_ref() == Some(&e.id)) {
            let value: ParamValue = value_at(&lane.keys, at)?.into();
            match (&lane.param, value) {
                (Some(_), ParamValue::Number(v)) if e.effect == EffectKind::Blur => radius = v.clamp(BLUR_RADIUS.0, BLUR_RADIUS.1),
                (Some(param), value) => {
                    params.insert(param.as_str().to_string(), value);
                }
                (None, _) => {}
            }
        }
        if e.effect == EffectKind::Blur {
            let sigma = radius / 3.0;
            match out.last_mut() {
                Some(Step::Blur(held)) => *held = held.hypot(sigma),
                _ => out.push(Step::Blur(sigma)),
            }
            continue;
        }
        let hash = e.hash.as_deref().unwrap_or("");
        let file = files
            .get(hash)
            .ok_or_else(|| Error::new(Code::NotFound, format!("effect {:?} of clip {:?} was not read", e.id, clip.id)))?;
        let time = clip.source_in.plus(at).map_or_else(|_| clip.source_in.as_f64() + at.as_f64(), |t| t.as_f64());
        out.push(Step::Look(Look::new(file.clone(), &params, time, &e.id)));
    }
    out.retain(|s| !matches!(s, Step::Blur(sigma) if *sigma <= 0.0));
    Ok(out)
}
