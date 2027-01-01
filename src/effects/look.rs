//! What the effects of a clip or a layer do to one frame, as the renderer takes it.

use std::collections::HashMap;
use std::sync::Arc;

use sha2::{Digest, Sha256};

use super::file::{File, Input, Kind};
use super::types::{EffectKind, EffectParams, ParamValue};
use crate::contract::{Clip, Code, Effect, Error, Keyframes, Rect, Result, Time, Transition, BLUR_RADIUS};
use crate::svg::{compose, Affine, IDENTITY};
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
    /// Seconds, for a file that reads the time, or the progress of a
    /// transition; otherwise 0.
    pub time: f32,
    /// From 0 up to 1, for a file that reads the seed; otherwise 0.
    pub seed: f32,
    /// For a file that takes one.
    pub camera: Option<Camera>,
    /// In a draft a file that is asked at several places of a pixel is asked at one.
    pub quick: bool,
}

/// The camera of a 3D scene at one moment, as an effect file is given it. These numbers are all it learns of
/// the scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub eye: [f64; 3],
    pub at: [f64; 3],
    pub right: [f64; 3],
    pub up: [f64; 3],
    pub forward: [f64; 3],
    /// Degrees from the top of the picture to the bottom.
    pub fov: f64,
}

/// What an effect is tried out with, where there is no scene.
pub const PLAIN: Camera = Camera { eye: [0.0, 1.0, 5.0], at: [0.0, 1.0, 0.0], right: [1.0, 0.0, 0.0], up: [0.0, 1.0, 0.0], forward: [0.0, 0.0, -1.0], fov: 30.0 };

impl Camera {
    fn slots(&self) -> [f32; 20] {
        use crate::solid::math::{cosine, sine};
        let four = |v: [f64; 3], w: f64| [v[0] as f32, v[1] as f32, v[2] as f32, w as f32];
        let half = self.fov / 2.0;
        let all = [four(self.eye, self.fov), four(self.at, sine(half) / cosine(half)), four(self.right, 0.0), four(self.up, 0.0), four(self.forward, 0.0)];
        std::array::from_fn(|i| all[i / 4][i % 4])
    }
}

impl Look {
    pub fn new(file: Arc<File>, params: &EffectParams, time: f64, id: &str) -> Look {
        let value = |p: &super::file::Param| p.slot(&p.held(params.get(p.name()).cloned().unwrap_or_else(|| p.default())));
        let values = file.manifest.params.iter().map(value).collect();
        let time = if file.manifest.takes(Input::Time) || file.manifest.kind == Kind::Transition {
            time as f32
        } else {
            0.0
        };
        let seed = if file.manifest.takes(Input::Seed) { seed_of(id) } else { 0.0 };
        let camera = file.manifest.takes(Input::Camera).then_some(PLAIN);
        Look { file, values, time, seed, camera, quick: false }
    }

    /// How far from what it is made from a pixel can lie, in the picture's own
    /// pixels, when the file says.
    pub fn reach(&self) -> Option<f64> {
        Some(self.file.manifest.reach.as_ref()?.pixels(|name| self.length(name)))
    }

    /// The radius of the softened copy it reads, in the picture's own pixels.
    pub fn soft(&self) -> Option<f64> {
        Some(self.file.manifest.soft.as_ref()?.pixels(|name| self.length(name)))
    }

    /// A parameter's value as a length: of a point, the larger side.
    fn length(&self, name: &str) -> f64 {
        let at = self.file.manifest.params.iter().position(|p| p.name() == name);
        at.map_or(0.0, |i| self.values[i][0].abs().max(self.values[i][1].abs()) as f64)
    }

    /// The same in whole pixels of the texture, and one more: a sample lies
    /// between two pixels.
    pub fn reach_in(&self, place: &Place) -> Option<i64> {
        self.reach().map(|r| (r * place.widest()).ceil().min(1.0e6) as i64 + 1)
    }

    /// The uniform the shader reads, for a texture of this size in which the
    /// picture lies as `place` says.
    pub fn given(&self, width: u32, height: u32, place: &Place) -> Vec<f32> {
        let [a, b, c, d, e, f] = place.there;
        // The way back undoes the turn and the scale; a layer scaled to nothing is never drawn.
        let det = a * d - b * c;
        let back = [d / det, -b / det, -c / det, a / det];
        let mut out: Vec<f32> = [place.size.0, place.size.1, width as f64, height as f64].map(|v| v as f32).to_vec();
        out.extend([self.time, self.seed, place.open as u8 as f32, 0.0]);
        out.extend(
            [a, b, c, d]
                .iter()
                .chain(&back)
                .chain(&[e, f, self.file.turns as f64, self.quick as u8 as f64, place.corner.0, place.corner.1, 0.0, 0.0])
                .map(|v| *v as f32),
        );
        out.extend(self.camera.iter().flat_map(Camera::slots));
        // The shader has room for one value, also where the file has none.
        let least = out.len() + 4;
        out.extend(self.values.iter().flatten());
        out.resize(out.len().max(least), 0.0);
        out
    }
}

/// Where the picture an effect file sees lies in the texture it reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// The picture's own size in pixels, which `uv` runs over.
    pub size: (f64, f64),
    /// From the picture's own pixels to the texture's.
    pub there: Affine,
    /// Where the texture's own corner is, in whole pixels: a layer's texture
    /// is a part of the canvas. What is worked out for a pixel of the picture
    /// does not depend on it.
    pub corner: (f64, f64),
    /// Nothing lies outside the texture. Otherwise its edge goes on.
    pub open: bool,
}

impl Place {
    /// A picture that is the whole texture: a clip's.
    pub fn whole(width: u32, height: u32) -> Place {
        Place {
            size: (width as f64, height as f64),
            there: IDENTITY,
            corner: (0.0, 0.0),
            open: false,
        }
    }

    /// A layer whose box at rest is `bounds`, carried to the canvas by `map`.
    pub fn layer(bounds: Rect, map: Affine) -> Place {
        let size = ((bounds.x1 - bounds.x0).max(1.0), (bounds.y1 - bounds.y0).max(1.0));
        Place {
            size,
            there: compose(map, [1.0, 0.0, 0.0, 1.0, bounds.x0, bounds.y0]),
            corner: (0.0, 0.0),
            open: true,
        }
    }

    /// The same in a texture whose corner is there.
    pub fn from(self, x: i64, y: i64) -> Place {
        Place {
            corner: (x as f64, y as f64),
            ..self
        }
    }

    /// How much larger than at rest a length is drawn: the same in every
    /// direction for a blur, which stays round under an uneven scale.
    pub fn scale(&self) -> f64 {
        let [a, b, c, d, ..] = self.there;
        (a * d - b * c).abs().sqrt()
    }

    /// How far a square one pixel to every side reaches in the texture.
    fn widest(&self) -> f64 {
        let [a, b, c, d, ..] = self.there;
        (a.abs() + c.abs()).max(b.abs() + d.abs())
    }

    pub fn identity(&self) -> Vec<u8> {
        self.there.iter().chain(&[self.size.0, self.size.1]).flat_map(|v| v.to_le_bytes()).collect()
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
                look.camera.iter().flat_map(Camera::slots).for_each(|v| out.extend(v.to_le_bytes()));
                if look.quick {
                    out.extend(b"quick");
                }
                out
            }
        }
    }
}

/// Whether any effect file draws on the clip.
pub fn has_looks(clip: &Clip) -> bool {
    clip.effects.iter().any(|e| !e.bypass && e.effect != EffectKind::Blur)
}

/// A clip's stack `at` seconds into the clip.
///
/// The time a file reads is the source's ([`Clip::source_at`]): cutting,
/// trimming or moving the clip leaves every picture as it was. A clip of a
/// picture has a clock of its own there, which can stand below 0.
pub fn steps(clip: &Clip, at: Time, files: &Files) -> Result<Vec<Step>> {
    let time = clip.source_at(at).map_or_else(|_| clip.source_in.as_f64() + at.as_f64() * clip.speed.map_or(1.0, |s| s.as_f64()), |t| t.as_f64());
    stack(&clip.effects, &clip.keyframes, Some(at), time, files, Some(clip.start.plus(at)?))
}

/// What the effect file of a transition draws at one point of it.
pub fn transition(t: &Transition, progress: f64, files: &Files) -> Result<Step> {
    let file = t.hash.as_ref().and_then(|hash| files.get(hash));
    let file = file.ok_or_else(|| Error::new(Code::NotFound, format!("the effect of transition {:?} was not read", t.id)))?;
    // One of a scene has the clip's name before its own, and looks the same wherever the scene is.
    let own = crate::placed::own_name(&t.id);
    Ok(Step::Look(Look::new(file.clone(), &t.params, progress, own)))
}

/// The camera of one scene, at a time of the film or at rest.
pub type Seen = Arc<dyn Fn(Option<Time>) -> Result<Camera>>;

/// Effect files that have been read, by hash, and the cameras of the scenes that effects follow, by layer.
#[derive(Clone, Default)]
pub struct Files {
    read: HashMap<String, Arc<File>>,
    pub cameras: HashMap<String, Seen>,
    /// For a draft.
    pub quick: bool,
}

impl std::ops::Deref for Files {
    type Target = HashMap<String, Arc<File>>;
    fn deref(&self) -> &Self::Target {
        &self.read
    }
}

impl std::ops::DerefMut for Files {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.read
    }
}

/// What a stack of effects does with its keys as they are at `at`, or with
/// `None` at rest, where keys are not looked at. Neighbouring blurs are one.
/// `time` is what a file that reads the time is given, and `now` the time of the film, for the scenes they follow.
pub fn stack(effects: &[Effect], lanes: &[Keyframes], at: Option<Time>, time: f64, files: &Files, now: Option<Time>) -> Result<Vec<Step>> {
    let mut out: Vec<Step> = Vec::new();
    for e in effects.iter().filter(|e| !e.bypass) {
        let mut params = e.params.clone();
        let mut radius = e.radius.unwrap_or(0.0);
        for (lane, at) in lanes.iter().filter(|l| l.effect.as_ref() == Some(&e.id)).zip(std::iter::repeat(at)) {
            let Some(at) = at else { continue };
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
            .ok_or_else(|| Error::new(Code::NotFound, format!("effect {:?} was not read", e.id)))?;
        let mut look = Look::new(file.clone(), &params, time, &e.id);
        if let Some(scene) = e.follow.as_ref().filter(|_| look.camera.is_some()) {
            let seen = files.cameras.get(scene).ok_or_else(|| Error::new(Code::Corrupt, format!("effect {:?} follows {scene:?}, which is no 3D scene of the film", e.id)))?;
            look.camera = Some(seen(now)?);
        }
        look.quick = files.quick && look.file.manifest.samples > 1;
        out.push(Step::Look(look));
    }
    out.retain(|s| !matches!(s, Step::Blur(sigma) if *sigma <= 0.0));
    Ok(out)
}
