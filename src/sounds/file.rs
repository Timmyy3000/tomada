//! A sound file: `/* tomada sound { … } */`, JSON and no code. The whole file
//! is its own identity, as an effect file is.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};

use super::synth::Plan;
use crate::contract::{AudioInfo, Code, Error, MediaInfo, Result, Time};
use crate::effects::file::{normal, Kind, Param};
use crate::effects::{EffectParams, Name, ParamValue, MAX_PARAMS, MAX_SOURCE_BYTES};
use crate::moments::Tie;
use crate::state::sha256_hex;

pub const OPENING: &str = "/* tomada sound";
/// The codec such a sound has among the media.
pub const CODEC: &str = "tomada-sound";

/// The sound an audio clip plays, when it is made and not from a file.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Made {
    pub name: String,
    /// The exact version of the sound file.
    pub hash: String,
    /// A value for every param.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: EffectParams,
    /// The point of it that was put at a time, such as the `peak` of a rise. It
    /// stays there when the sound gets longer or shorter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point: Option<String>,
    /// The moment the clip's start hangs on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_on: Option<Tie>,
}

impl Made {
    /// The clip's start went by so many seconds, and not because its moment did.
    pub fn moved(&mut self, by: Time) -> Result<()> {
        if let Some(tie) = &mut self.start_on {
            tie.offset = tie.offset.plus(by)?;
        }
        Ok(())
    }
}

/// A sound as an edit places it.
pub struct Ready {
    pub made: Made,
    pub media: MediaInfo,
    /// How long it is when nothing else is said.
    pub length: Time,
    points: Vec<(String, f64)>,
}

impl Ready {
    pub fn has(&self, point: &str) -> bool {
        self.points.iter().any(|(n, _)| n == point)
    }

    /// How far into the sound the point is that it is placed by.
    pub fn point(&self) -> Result<Time> {
        let Some(name) = &self.made.point else { return Ok(Time::ZERO) };
        let at = self.points.iter().find(|(n, _)| n == name).ok_or_else(|| {
            let names: Vec<&str> = self.points.iter().map(|(n, _)| n.as_str()).collect();
            Error::new(Code::InvalidOp, format!("the sound {:?} has no point {name:?}; it has {names:?}", self.made.name))
        })?;
        Time::int((at.1 * 1000.0 + 0.5).floor() as i64).over(Time::int(1000))
    }
}

/// A number, or one that a param moves from `low` to `high`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Value {
    Fixed(f64),
    By(By),
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct By {
    pub param: String,
    /// At the param's least and at its most.
    pub low: f64,
    pub high: f64,
}

/// A value that stays or goes from one to another over some seconds.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Move {
    Goes(Goes),
    Stays(Value),
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Goes {
    pub from: Value,
    pub to: Value,
    pub over: Value,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Sine,
    Triangle,
    Saw,
    Noise,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Pass {
    Low,
    High,
    Band,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Filter {
    #[serde(rename = "type")]
    pub pass: Pass,
    /// In Hz.
    pub at: Move,
    /// How narrow: 0.5 to 20.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q: Option<Value>,
}

/// Up over `attack` seconds, there for `hold`, and down by 60 dB over `decay`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Level {
    pub attack: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<Value>,
    pub decay: Value,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub source: Source,
    /// In Hz. Every source but noise needs one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch: Option<Move>,
    pub level: Level,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gain_db: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<Filter>,
    /// 0 to 1: how hard it is driven into distortion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drive: Option<Value>,
    /// -1 left to 1 right.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pan: Option<Move>,
    /// Seconds into the sound at which it begins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Value>,
    /// It begins again every so many seconds, for as long as the clip lasts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every: Option<Value>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Control {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub min: f64,
    pub max: f64,
    pub default: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub name: String,
    pub version: String,
    pub description: String,
    /// In seconds. One with a layer that repeats goes on for as long as its
    /// clip, which is this long when nothing else is said.
    pub length: Value,
    /// Moments in it that have a name, in seconds from its start.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub points: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<Control>,
    pub layers: Vec<Layer>,
}

/// A sound file that has passed every check.
#[derive(Debug)]
pub struct Sound {
    pub hash: String,
    pub source: String,
    pub recipe: Recipe,
}

pub fn wrong(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidEffect, msg)
}

/// Whether a text is meant as a sound file.
pub fn is_sound(source: &str) -> bool {
    source.trim_start_matches('\u{feff}').starts_with(OPENING)
}

const SOURCES: &[&str] = &[
    include_str!("builtin/impact.txt"),
    include_str!("builtin/whoosh.txt"),
    include_str!("builtin/rise.txt"),
    include_str!("builtin/heartbeat.txt"),
];

/// Tomada's own. The first use of one copies it into the project, so that a
/// later engine's better one never changes a film that is done.
pub fn builtin() -> &'static [Arc<Sound>] {
    static ALL: OnceLock<Vec<Arc<Sound>>> = OnceLock::new();
    ALL.get_or_init(|| SOURCES.iter().map(|s| Arc::new(Sound::parse(s).expect("a built-in sound passes its own checks"))).collect())
}

/// One of Tomada's own, by name or by hash.
pub fn own(asked: &str) -> Option<Arc<Sound>> {
    builtin().iter().find(|s| s.recipe.name == asked || s.hash == asked).cloned()
}

impl Sound {
    pub fn parse(source: &str) -> Result<Sound> {
        let source = normal(source);
        if source.len() > MAX_SOURCE_BYTES {
            return Err(wrong(format!("a sound file is at most {} KB", MAX_SOURCE_BYTES / 1024)));
        }
        let inside = source.trim().strip_prefix(OPENING).and_then(|s| s.strip_suffix("*/"));
        let inside = inside.ok_or_else(|| wrong(format!("a sound file is {OPENING} {{ … }} */ and nothing else")))?;
        let recipe: Recipe = serde_json::from_str(inside).map_err(|e| wrong(format!("line {} of the sound file: {}", e.line(), e.to_string().split(" at line ").next().unwrap_or_default())))?;
        let sound = Sound { hash: sha256_hex(source.as_bytes()), recipe, source };
        sound.check()?;
        Ok(sound)
    }

    fn check(&self) -> Result<()> {
        let r = &self.recipe;
        let snake = |n: &str| n.len() <= 48 && n.starts_with(|c: char| c.is_ascii_lowercase()) && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        if !snake(&r.name) || Name::new(&r.name).is_none() {
            return Err(wrong(format!("name is 1 to 48 of a-z 0-9 _, starting with a letter, not {:?}", r.name)));
        }
        if r.version.is_empty() || r.version.len() > 32 || r.description.is_empty() || r.description.len() > 600 {
            return Err(wrong("version is 1 to 32 characters and description 1 to 600"));
        }
        if r.params.len() > MAX_PARAMS || r.points.len() > MAX_PARAMS {
            return Err(wrong(format!("a sound has at most {MAX_PARAMS} params and {MAX_PARAMS} points")));
        }
        for (i, p) in r.params.iter().enumerate() {
            if !snake(&p.name) || r.params[..i].iter().any(|o| o.name == p.name) {
                return Err(wrong(format!("param {:?}: names are 1 to 48 of a-z 0-9 _ and differ", p.name)));
            }
            if ![p.min, p.max, p.default].iter().all(|v| v.is_finite()) || p.min >= p.max || !(p.min..=p.max).contains(&p.default) {
                return Err(wrong(format!("param {:?}: min is below max, and default between them", p.name)));
            }
        }
        if let Some(name) = r.points.keys().find(|n| !snake(n)) {
            return Err(wrong(format!("point {name:?}: names are 1 to 48 of a-z 0-9 _")));
        }
        // Every value hangs on one param at most, so the ends of each show the ends of all.
        let defaults = self.filled(&EffectParams::new(), &EffectParams::new())?;
        Plan::new(r, &defaults)?;
        for p in &r.params {
            for end in [p.min, p.max] {
                let mut at = defaults.clone();
                at.insert(p.name.clone(), ParamValue::Number(end));
                Plan::new(r, &at).map_err(|e| wrong(format!("with {} at {end}: {}", p.name, e.message)))?;
            }
        }
        Ok(())
    }

    /// Every param's value: those given, over `held`, over the defaults.
    pub fn filled(&self, held: &EffectParams, given: &EffectParams) -> Result<EffectParams> {
        let r = &self.recipe;
        if let Some(unknown) = given.keys().find(|n| !r.params.iter().any(|p| &p.name == *n)) {
            let names: Vec<&str> = r.params.iter().map(|p| p.name.as_str()).collect();
            return Err(Error::new(Code::InvalidOp, format!("the sound {:?} has no param {unknown:?}; it has {names:?}", r.name)));
        }
        let value = |p: &Control| {
            if let Some(v) = given.get(&p.name) {
                return match v {
                    ParamValue::Number(v) if (p.min..=p.max).contains(v) => Ok(v + 0.0),
                    _ => Err(Error::new(Code::InvalidOp, format!("{} is a number from {} to {}, not {}", p.name, p.min, p.max, serde_json::to_string(v).unwrap_or_default()))),
                };
            }
            // A value of an earlier version that this one does not take.
            Ok(match held.get(&p.name) {
                Some(ParamValue::Number(v)) => v.clamp(p.min, p.max),
                _ => p.default,
            })
        };
        r.params.iter().map(|p| Ok((p.name.clone(), ParamValue::Number(value(p)?)))).collect()
    }

    /// Its params as an effect's are told.
    pub fn told(&self) -> Vec<Param> {
        let one = |p: &Control| Param::Number { name: p.name.clone(), label: p.description.clone().unwrap_or_else(|| p.name.clone()), unit: String::new(), min: p.min, max: p.max, default: p.default };
        self.recipe.params.iter().map(one).collect()
    }

    pub fn kind(&self) -> Kind {
        Kind::Sound
    }

    /// The hash that stands for this version with these values among the media.
    pub fn media(&self, params: &EffectParams) -> String {
        sha256_hex(format!("tomada sound 1\n{}\n{}", self.hash, serde_json::to_string(params).expect("numbers serialise")).as_bytes())
    }

    /// It with these values, as an edit places it.
    pub fn ready(&self, params: EffectParams) -> Result<Ready> {
        let plan = Plan::new(&self.recipe, &params)?;
        Ok(Ready { length: Time::int(plan.length()).over(Time::int(super::RATE as i64))?, points: plan.points, media: self.info(&params)?, made: Made { name: self.recipe.name.clone(), hash: self.hash.clone(), params, point: None, start_on: None } })
    }

    /// What the timeline knows of it, as of a file.
    pub fn info(&self, params: &EffectParams) -> Result<MediaInfo> {
        let plan = Plan::new(&self.recipe, params)?;
        let samples = plan.samples();
        let end = Time::int(samples).over(Time::int(super::RATE as i64))?;
        let audio = AudioInfo { sample_rate: super::RATE, channels: 2, samples: samples as u64, codec: CODEC.into(), start: Time::ZERO, end };
        Ok(MediaInfo { hash: self.media(params), name: self.recipe.name.clone(), path: String::new(), bytes: 0, video: None, audio: Some(audio), warnings: Vec::new() })
    }
}

/// Whether this is a sound that is made, and no file.
pub fn made(info: &MediaInfo) -> bool {
    info.path.is_empty() && info.audio.as_ref().is_some_and(|a| a.codec == CODEC)
}

/// Those that this process has met, by their hash among the media: which one it is, its
/// place in a timeline's library, and how to make it. The hash says all of it.
type Known = std::collections::HashMap<String, (Arc<crate::timeline::Media>, Arc<Plan>)>;
static KNOWN: std::sync::Mutex<Option<Known>> = std::sync::Mutex::new(None);

pub fn known(media: &str) -> Option<(Arc<crate::timeline::Media>, Arc<Plan>)> {
    KNOWN.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(media).cloned()
}

pub fn learn(sound: &Sound, params: &EffectParams) -> Result<Arc<crate::timeline::Media>> {
    let info = sound.info(params)?;
    let plan = Arc::new(Plan::new(&sound.recipe, params)?);
    let media = Arc::new(crate::timeline::Media { index: Default::default(), info: info.clone() });
    KNOWN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(info.hash, (media.clone(), plan));
    Ok(media)
}
