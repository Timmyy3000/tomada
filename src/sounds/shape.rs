//! What an effect does to the sound of a clip.
//!
//! An effect remembers: a filter rings, a room goes on. So that playback may
//! start anywhere and hear what the export holds, the sound is worked out in
//! blocks counted from the clip's first sample, each from silence with a
//! run-up long enough for what came before to have died away (by 90 dB). Every
//! sample hangs on the clip and its own place alone, whoever asks for it.

use std::sync::OnceLock;

use super::synth::sine;
use crate::audio::Envelope;
use crate::contract::{Animated, Clip, Code, Effect, Error, Result};
use crate::effects::file::{Kind, Manifest, Param};
use crate::effects::{EffectKind, Name, ParamValue};
use crate::limiter::amplitude;
use crate::state::sha256_hex;

/// Seconds in a block.
pub const BLOCK: i64 = 4;
/// Effects one clip's sound can have.
pub const MOST: usize = 4;
/// The param every one has, and the only one keys can set.
pub const AMOUNT: &str = "amount";

/// One effect on sound: part of the engine, under a hash as effect files are, so
/// that a film keeps the version it was made with.
pub struct Shaper {
    pub hash: String,
    pub manifest: Manifest,
}

pub fn all() -> &'static [Shaper] {
    static ALL: OnceLock<Vec<Shaper>> = OnceLock::new();
    ALL.get_or_init(|| {
        let number = |name: &str, label: &str, unit: &str, min: f64, max: f64, default: f64| Param::Number { name: name.into(), label: label.into(), unit: unit.into(), min, max, default };
        let one = |name: &str, description: &str, use_when: &str, fails_when: &str, params: Vec<Param>| Shaper {
            hash: sha256_hex(format!("tomada sound effect {name} 1").as_bytes()),
            manifest: Manifest {
                name: name.into(),
                version: "1.0.0".into(),
                description: description.into(),
                use_when: use_when.into(),
                fails_when: fails_when.into(),
                derived_from: None,
                kind: Kind::SoundEffect,
                inputs: Vec::new(),
                params,
                passes: Vec::new(),
                reach: None,
                soft: None,
                past_edge: false,
                samples: 1,
            },
        };
        let amount = |default| number(AMOUNT, "Amount", "fraction", 0.0, 1.0, default);
        vec![
            one("phone", "A voice on the telephone: narrow, even in level and a little rough.", "Someone is heard through a phone, a radio or an intercom.", "On music, which is left thin. To change in the middle of a line, split the clip there or give amount keys.", vec![amount(1.0)]),
            one(
                "filter",
                "Takes away what is below low_cut and above high_cut, in Hz.",
                "Rumble under a voice (low_cut 80), or a sound from behind a wall (high_cut 500).",
                "Cutting what the sound is made of.",
                vec![number("low_cut", "Low cut", "Hz", 10.0, 10_000.0, 10.0), number("high_cut", "High cut", "Hz", 50.0, 20_000.0, 20_000.0), amount(1.0)],
            ),
            one("room", "The clip heard in a room: it answers, and rings on after the clip has ended.", "Dry sound that has to sit in a place, or a hit that should feel large.", "On a voice above about 0.4 the words blur.", vec![number("size", "From a bathroom to a hall", "fraction", 0.0, 1.0, 0.5), amount(0.25)]),
        ]
    })
}

pub fn find(asked: &str) -> Option<&'static Shaper> {
    all().iter().find(|s| s.manifest.name == asked || s.hash == asked)
}

/// A filter of two poles, in f64.
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    /// Butterworth's, taking away what is below or above `hz`.
    fn new(hz: f64, rate: f64, high_pass: bool, q: f64) -> Biquad {
        let turns = (hz / rate).min(0.49);
        let (s, c) = (sine(turns), sine(turns + 0.25));
        let alpha = s / (2.0 * q);
        let a0 = 1.0 + alpha;
        let (edge, mid) = if high_pass { ((1.0 + c) / 2.0, -(1.0 + c)) } else { ((1.0 - c) / 2.0, 1.0 - c) };
        Biquad { b: [edge / a0, mid / a0, edge / a0], a: [-2.0 * c / a0, (1.0 - alpha) / a0], z: [0.0; 2] }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z = [quiet(self.b[1] * x - self.a[0] * y + self.z[1]), quiet(self.b[2] * x - self.a[1] * y)];
        y
    }
}

/// Nothing below what anyone hears, so that a silence does not slow the processor down.
fn quiet(v: f64) -> f64 {
    if v.abs() < 1e-18 { 0.0 } else { v }
}

/// Four poles as Butterworth's: the two halves of it.
const FOUR: [f64; 2] = [0.541_196_100_146_197, 1.306_562_964_876_376_4];

enum Does {
    Phone,
    Filter { low: Option<f64>, high: Option<f64> },
    Room { size: f64 },
}

struct Stage {
    does: Does,
    amount: f64,
    keys: Option<Envelope>,
}

/// What is done to a clip's sound, in order.
pub struct Chain {
    stages: Vec<Stage>,
    rate: f64,
    /// The clip's first sample on the timeline, from which the blocks count, and the first after it.
    first: i64,
    end: i64,
}

fn seconds_of(room: f64) -> f64 {
    0.35 + room * room * 2.15
}

impl Chain {
    /// Of a clip that covers samples `first .. end`. `None`: nothing is done to it.
    pub fn new(clip: &Clip, rate: u32, first: i64, end: i64) -> Result<Option<Chain>> {
        let stage = |e: &Effect| -> Result<Stage> {
            let known = e.hash.as_deref().and_then(find).filter(|s| s.manifest.name == e.effect.as_str());
            known.ok_or_else(|| Error::new(Code::Unsupported, format!("clip {:?} has the effect {:?} in a version this engine does not know", clip.id, e.effect.as_str())))?;
            let value = |name: &str| if let Some(ParamValue::Number(v)) = e.params.get(name) { *v } else { 0.0 };
            let does = match e.effect.as_str() {
                "phone" => Does::Phone,
                "filter" => Does::Filter { low: Some(value("low_cut")).filter(|v| *v > 10.0), high: Some(value("high_cut")).filter(|v| *v < 20_000.0) },
                _ => Does::Room { size: value("size") },
            };
            let lane = clip.keyframes.iter().find(|l| l.property == Animated::Effect && l.effect.as_ref() == Some(&e.id));
            Ok(Stage { does, amount: value(AMOUNT), keys: lane.map(|l| Envelope::new(&l.keys, clip.start, rate)).transpose()?.flatten() })
        };
        let stages = clip.effects.iter().filter(|e| !e.bypass).map(stage).collect::<Result<Vec<_>>>()?;
        Ok((!stages.is_empty()).then_some(Chain { stages, rate: rate as f64, first, end }))
    }

    fn samples(&self, seconds: f64) -> i64 {
        (seconds * self.rate).ceil() as i64
    }

    /// How long a block runs before it counts.
    fn run_up(&self) -> i64 {
        self.stages.iter().map(|s| self.samples(match s.does { Does::Phone => 1.5, Does::Filter { .. } => 0.75, Does::Room { size } => seconds_of(size) * 1.5 })).sum()
    }

    /// The samples it can be heard in: the clip's, and those it rings on for.
    pub fn heard(&self) -> (i64, i64) {
        let tail = self.stages.iter().map(|s| if let Does::Room { size } = s.does { self.samples(seconds_of(size) * 1.5) } else { 0 }).sum::<i64>();
        (self.first, self.end + tail)
    }

    /// The blocks that hold samples `a .. b`, each with its first sample.
    pub fn blocks(&self, a: i64, b: i64) -> impl Iterator<Item = i64> + '_ {
        let long = BLOCK * self.rate as i64;
        let (from, to) = ((a.max(self.first) - self.first) / long, (b.min(self.heard().1) - self.first + long - 1).max(0) / long);
        (from..to).map(move |n| self.first + n * long)
    }

    /// What a block is worked out from: samples `.0 .. .1` of the clip as it is.
    pub fn needs(&self, block: i64) -> (i64, i64) {
        ((block - self.run_up()).max(self.first), (block + BLOCK * self.rate as i64).min(self.heard().1))
    }

    /// The block at `block`, from the clip's own sound over [`Chain::needs`].
    pub fn run(&self, block: i64, pcm: &[f32]) -> Vec<f32> {
        let from = self.needs(block).0;
        let mut sound: Vec<[f64; 2]> = pcm.chunks_exact(2).map(|f| [f[0] as f64, f[1] as f64]).collect();
        for s in &self.stages {
            let dry = sound.clone();
            match s.does {
                Does::Phone => phone(&mut sound, self.rate),
                Does::Filter { low, high } => cut(&mut sound, self.rate, low, high),
                Does::Room { size } => room(&mut sound, self.rate, size),
            }
            // How much of the clip as it was, and of what became of it. A room is another sound beside the clip's, and the
            // two are as loud as one all the way; what a filter leaves is the clip's own.
            let mix = |amount: f64| if let Does::Room { .. } = s.does { (sine(0.25 + amount / 4.0), sine(amount / 4.0)) } else { (1.0 - amount, amount) };
            let mut last = (f64::NAN, (1.0, 0.0));
            for (i, (wet, dry)) in sound.iter_mut().zip(&dry).enumerate() {
                let amount = match &s.keys {
                    Some(keys) => keys.db(from + i as i64).clamp(0.0, 1.0),
                    None => s.amount,
                };
                if amount != last.0 {
                    last = (amount, mix(amount));
                }
                for side in 0..2 {
                    wet[side] = match amount {
                        0.0 => dry[side],
                        _ => dry[side] * last.1 .0 + wet[side] * last.1 .1,
                    };
                }
            }
        }
        sound[(block - from) as usize..].iter().flat_map(|f| [f[0] as f32, f[1] as f32]).collect()
    }
}

fn cut(sound: &mut [[f64; 2]], rate: f64, low: Option<f64>, high: Option<f64>) {
    for side in 0..2 {
        let mut all: Vec<Biquad> = low.iter().map(|hz| (*hz, true)).chain(high.iter().map(|hz| (*hz, false))).flat_map(|(hz, pass)| FOUR.map(|q| Biquad::new(hz, rate, pass, q))).collect();
        for f in sound.iter_mut() {
            f[side] = all.iter_mut().fold(f[side], |x, filter| filter.run(x));
        }
    }
}

/// One small loudspeaker: both sides as one, 400 to 3,200 Hz, brought to one level and driven.
fn phone(sound: &mut [[f64; 2]], rate: f64) {
    for f in sound.iter_mut() {
        *f = [(f[0] + f[1]) / 2.0; 2];
    }
    cut(sound, rate, Some(400.0), Some(3200.0));
    // How loud it is now: up within some milliseconds, down within a fifth of a second.
    let (up, down) = (1.0 / (0.004 * rate), 1.0 / (0.12 * rate));
    let mut level = 0.0f64;
    for f in sound.iter_mut() {
        let now = f[0].abs();
        level = quiet(level + (now - level) * if now > level { up } else { down });
        // Above -30 dB a quarter of every decibel is left, and all of it comes up by 14.
        const OVER: f64 = 0.031_622_776_601_683_79;
        let by = if level > OVER {
            let root = (OVER / level).sqrt();
            root * root.sqrt()
        } else {
            1.0
        };
        let x = f[0] * by * 5.0;
        // What goes past the little loudspeaker's reach bends.
        *f = [x * 1.4 / (1.0 + 0.9 * x.abs()); 2];
    }
    cut(sound, rate, None, Some(3600.0));
}

/// How loud a room answers, so that speech is about as loud with `amount` 1 as with 0.
const ROOM: f64 = 0.22;

/// Schroeder's room with the lengths of Freeverb: eight combs that lose their
/// treble, and four all-passes, each side with other lengths.
fn room(sound: &mut [[f64; 2]], rate: f64, size: f64) {
    const COMBS: [f64; 8] = [1116.0, 1188.0, 1277.0, 1356.0, 1422.0, 1491.0, 1557.0, 1617.0];
    const PASSES: [f64; 4] = [556.0, 441.0, 341.0, 225.0];
    let fade = seconds_of(size);
    // A small room answers sooner, and loses less of its treble on the way.
    let near = 0.45 + 0.55 * size;
    let damp = 0.25 + 0.2 * size;
    // Bass is what makes a room boom: little of it goes in.
    cut(sound, rate, Some(110.0), None);
    struct Line(Vec<f64>, usize);
    impl Line {
        fn new(samples: f64) -> Line {
            Line(vec![0.0; (samples as usize).max(1)], 0)
        }
        fn turn(&mut self, put: f64) {
            self.0[self.1] = put;
            self.1 = (self.1 + 1) % self.0.len();
        }
    }
    for side in 0..2 {
        let long = |samples: f64| ((samples * near + side as f64 * 23.0) * rate / 44_100.0).floor();
        let mut combs: Vec<(Line, f64, f64)> = COMBS.iter().map(|l| (Line::new(long(*l)), amplitude(-60.0 * long(*l) / rate / fade), 0.0)).collect();
        let mut passes: Vec<Line> = PASSES.iter().map(|l| Line::new(long(*l))).collect();
        // What goes round for longer adds up to more: whatever its size, a room is as loud as what is heard in it.
        let into = ROOM / combs.iter().map(|(_, back, _)| 1.0 / (1.0 - back * back)).sum::<f64>().sqrt();
        for f in sound.iter_mut() {
            let x = f[side] * into;
            let mut sum = 0.0;
            for (line, back, dull) in &mut combs {
                let out = line.0[line.1];
                *dull = quiet(out * (1.0 - damp) + *dull * damp);
                line.turn(quiet(x + *dull * *back));
                sum += out;
            }
            for line in &mut passes {
                let held = line.0[line.1];
                line.turn(quiet(sum + held * 0.5));
                sum = held - sum;
            }
            f[side] = sum;
        }
    }
}

/// What the sound of a clip may have on it.
pub fn valid(clip: &Clip) -> Result<()> {
    let invalid = |words: String| Err(Error::new(Code::InvalidOp, words));
    if clip.effects.len() > MOST {
        return invalid(format!("the sound of clip {:?} can have at most {MOST} effects", clip.id));
    }
    if let Some(e) = clip.effects.iter().find(|e| e.effect == EffectKind::Blur || Name::new(e.effect.as_str()).is_none()) {
        return invalid(format!("clip {:?} is an audio clip, which {:?} does nothing to; its effects are {}", clip.id, e.effect.as_str(), names()));
    }
    if let Some(l) = clip.keyframes.iter().find(|l| l.property == Animated::Effect && l.param.is_none_or(|p| p.as_str() != AMOUNT)) {
        return invalid(format!("on sound, keys can set only the param {AMOUNT} of an effect, not {:?}", l.param.map_or(String::new(), |p| p.as_str().to_string())));
    }
    Ok(())
}

pub fn names() -> String {
    all().iter().map(|s| s.manifest.name.as_str()).collect::<Vec<_>>().join(", ")
}
