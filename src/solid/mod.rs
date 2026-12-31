//! Scenes in 3D: a layer with a camera, light, a ground and things that stand on it.
//!
//! A scene is a description, stored in the project like any layer. `set_scene` lays a
//! change over it: what the change does not name stays as it is. Models, fonts and
//! pictures are files of the project, named by their hashes.
//!
//! A frame is worked out from the description, the layer's keys and the time alone.
//! See [`draw`] for how it is drawn.

pub mod copies;
pub mod draw;
pub mod glb;
pub mod math;
pub mod mesh;
mod path;
pub mod prints;
pub mod seen;
pub mod shelf;

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::contract::{Animated, Canvas, Code, Error, KeyValue, Keyframe, Keyframes, Rect, Result, Time};
use crate::effects::types::Rgb;
use crate::svg::Affine;
use crate::timeline::value_at;
use copies::{Copies, Crowd, Sheet, MAX_COPIES, MAX_DRAWN};
use math::{add, dot, point, sub, times, unit, M4, V3};
use mesh::Mesh;
use seen::{Fine, Seen};
use prints::Print;
use shelf::{Files, Kind, Leaf};

/// Most things in a scene.
pub const MAX_PARTS: usize = 64;
/// Most triangles in a scene, all its things together.
pub const MAX_TRIANGLES: usize = 1_000_000;
/// What a scene had room for before 0.94.0: see [`Space::large`].
const OLD_TRIANGLES: usize = 1_000_000;
const OLD_VIDEOS: usize = 4;
/// Triangles of all parts at their finest, before any is made coarser.
const MOST_MADE: usize = 16_000_000;
/// What it takes to fill all outlines once, from when on they aren't made at many levels to see what fits.
const MUCH_WORK: usize = 60_000_000;
/// Farthest anything is from the middle of the world.
pub(crate) const FAR: f64 = 1_000.0;

/// Triangles of a box without a round edge before 0.94.0: nothing was made of fewer.
const SHARP: usize = 2_796;

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

/// Lengths are in units of the scene's own, with y up. A model or shape stands on the ground at y = 0.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Space {
    pub camera: Camera,
    pub light: Light,
    pub ground: Ground,
    pub parts: BTreeMap<String, Part>,
    /// More than an engine before 0.94.0 has room for. It is said by the engine and for the older ones, which
    /// know no such field: they refuse the project at once, and don't fail when they draw it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub large: bool,
    /// The same for its pictures: more than an engine before 0.96.0 has room for, which used them larger than they
    /// are seen.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub more_pictures: bool,
}

/// What is said of a scene for engines that have no room for it: see [`Space::large`] and [`Space::more_pictures`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Past {
    pub large: bool,
    pub more_pictures: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Camera {
    /// Where it stands. Left out, it stands where everything is seen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eye: Option<V3>,
    /// What it looks at, which is also what is sharp. Left out, the middle of everything.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<V3>,
    /// Degrees from the top of the picture to the bottom.
    pub fov: f64,
    /// How wide the lens is open: what is nearer or farther than `at` blurs with it. 0 keeps all sharp.
    pub blur: f64,
    /// Degrees the picture is turned to the right, as a layer's rotation is.
    #[serde(skip_serializing_if = "is_zero")]
    pub roll: f64,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

impl Default for Camera {
    fn default() -> Camera {
        Camera { eye: None, at: None, fov: 30.0, blur: 0.0, roll: 0.0 }
    }
}

/// A photo studio: a large soft light up on the left, which casts the shadows, and others round the scene.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Light {
    pub strength: f64,
    pub color: Rgb,
    /// Degrees the whole studio is turned round the scene.
    pub turn: f64,
}

impl Default for Light {
    fn default() -> Light {
        Light { strength: 1.0, color: Rgb([255.0; 3]), turn: 0.0 }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum GroundKind {
    /// Nothing: the things alone.
    #[default]
    None,
    /// Their shadow alone, on what lies below the layer.
    Shadow,
    /// A round slab of glass with light in it, which mirrors them a little.
    Table,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Ground {
    pub kind: GroundKind,
    pub color: Rgb,
    /// From the middle of the table to its edge.
    pub size: f64,
}

impl Default for Ground {
    fn default() -> Ground {
        Ground { kind: GroundKind::None, color: Rgb([255.0; 3]), size: 1.3 }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Solid {
    Box,
    Ball,
    Cylinder,
}

/// A side of a box, as it stands before it is turned: `front` is to the viewer, `left` and `right` are the viewer's.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Front,
    Back,
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    /// The axis it lies across, and which end of it.
    fn axis(self) -> (usize, f64) {
        match self {
            Side::Right => (0, 1.0),
            Side::Left => (0, -1.0),
            Side::Top => (1, 1.0),
            Side::Bottom => (1, -1.0),
            Side::Front => (2, 1.0),
            Side::Back => (2, -1.0),
        }
    }
    /// The axes a picture on it goes along, to the right and down, and which way: as it is seen when that side is
    /// turned to the viewer the short way, so that on top its lower edge is the near one.
    fn along(self) -> [(usize, f64); 2] {
        match self {
            Side::Front => [(0, 1.0), (1, -1.0)],
            Side::Back => [(0, -1.0), (1, -1.0)],
            Side::Right => [(2, -1.0), (1, -1.0)],
            Side::Left => [(2, 1.0), (1, -1.0)],
            Side::Top => [(0, 1.0), (2, 1.0)],
            Side::Bottom => [(0, 1.0), (2, -1.0)],
        }
    }
}

/// What a scene says of one material of a model, in place of what the file does.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Material {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Rgb>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metal: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rough: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glow: Option<f64>,
}

/// The names of the materials that parts of the model in `file` have, each once.
pub fn materials(parts: &[glb::Part]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for p in parts {
        if !names.contains(&p.material) {
            names.push(p.material.clone());
        }
    }
    names
}

/// Those of them that aren't solid all over in the file, whose pictures are `pics`.
pub fn clear_materials(parts: &[glb::Part], pics: &[Option<Arc<glb::Pic>>]) -> Vec<String> {
    let seen = |i: &usize| pics.get(*i).and_then(Option::as_ref).is_some_and(|pic| pic.data.chunks_exact(4).any(|c| c[3] < 255));
    let clear = |p: &glb::Part| p.clear.is_some() && (p.base[3] < 1.0 || p.clear > Some(1.0) || p.pics[0].as_ref().is_some_and(seen));
    materials(parts).into_iter().filter(|name| parts.iter().any(|p| p.material == *name && clear(p))).collect()
}

/// What a video does when its file is over.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum End {
    #[default]
    Hold,
    Loop,
}

/// A video on a part: a file of the project, linked as a clip's is.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Video {
    pub media: String,
    /// Where in the file it begins, in seconds of that.
    #[serde(default = "zero")]
    pub from: Time,
    /// When it begins, in seconds after the layer appears. Before that its first frame stands still.
    #[serde(default = "zero")]
    pub start: Time,
    /// How many times as fast as it was filmed.
    #[serde(default = "one")]
    pub speed: Time,
    #[serde(default)]
    pub end: End,
}

fn zero() -> Time {
    Time::ZERO
}

fn one() -> Time {
    Time::int(1)
}

/// Most videos in one scene.
pub const MAX_VIDEOS: usize = 16;
/// Up to so many may be of any size. More of them are read by smaller decoders, and may have so many pixels
/// in their files together: as many as four in 4K, or 16 in 1080p.
pub const FEW_VIDEOS: usize = 4;
const FILM_PIXELS: u64 = 4 * 3840 * 2160;
/// What they are laid on the scene with together at most, then: twice as much as four large ones, so that a fifth
/// doesn't make the others smaller.
pub const SHOWN_PIXELS: u64 = 8 * 2048 * 1152;

/// Whether so many videos, with so many pixels a frame together, can be read at once.
pub fn videos_fit(count: usize, pixels: u64) -> Result<()> {
    if count > FEW_VIDEOS && pixels > FILM_PIXELS {
        return Err(invalid(format!("the {count} videos of the scene have {:.1} million pixels a frame together, and more than {FEW_VIDEOS} of them may have {:.1} million: as many as 4 in 4K or 16 in 1080p. Import smaller copies of them", pixels as f64 / 1e6, FILM_PIXELS as f64 / 1e6)));
    }
    Ok(())
}

impl Video {
    fn valid(&self) -> Result<()> {
        let within = |name: &str, t: Time, most: i64| {
            if t.is_negative() || t > Time::int(most) || t.den() > 1_000_000 {
                return Err(invalid(format!("video.{name} must be from 0 to {most}, as a fraction whose denominator is at most 1000000, not {t}")));
            }
            Ok(())
        };
        within("from", self.from, 86_400)?;
        within("start", self.start, 86_400)?;
        within("speed", self.speed, 100)?;
        if self.speed < Time::new(1, 100).expect("a time") {
            return Err(invalid(format!("video.speed must be from 1/100 to 100, not {}: it cannot stand still or go backwards", self.speed)));
        }
        Ok(())
    }

    /// The second of the file that shows `t` seconds after the layer appeared, for a file that is over at `end`.
    pub fn at(&self, t: Time, end: Time) -> Result<Time> {
        // Fractions of many digits have no exact sum: then to the nearest millionth, as everywhere the same.
        self.exactly(t, end).or_else(|_| self.nearly(t, end))
    }

    /// The frame of the file that shows then.
    pub fn frame(&self, index: &crate::media::Index, t: Time, end: Time) -> Result<i64> {
        // A time that is exact may still have too many digits to be counted in the file's own ticks.
        self.exactly(t, end).and_then(|s| index.frame_at(s)).or_else(|_| index.frame_at(self.nearly(t, end)?))
    }

    fn nearly(&self, t: Time, end: Time) -> Result<Time> {
        let [t, end, from, start, speed] = [t, end, self.from, self.start, self.speed].map(Time::as_f64);
        let (into, long) = ((t - start).max(0.0) * speed, end - from);
        let into = if self.end == End::Loop && long > 0.0 { into - (into / long).floor() * long } else { into };
        Time::new(((from + into) * 1e6).round() as i64, 1_000_000).ok_or_else(|| Error::new(Code::Corrupt, "the time of a video on a surface is out of range"))
    }

    fn exactly(&self, t: Time, end: Time) -> Result<Time> {
        let into = t.minus(self.start)?.max(Time::ZERO).times(self.speed)?;
        let long = end.minus(self.from)?;
        if self.end == End::Loop && long.is_positive() {
            let rounds = into.over(long)?.floor();
            return self.from.plus(into.minus(long.times(Time::int(rounds))?)?);
        }
        self.from.plus(into)
    }
}

/// The frame of its video that a part shows: which one, and its picture.
#[derive(Clone)]
pub struct Shown {
    pub media: String,
    pub frame: i64,
    pub picture: Arc<glb::Pic>,
}

/// One thing: exactly one of `model`, `word`, `outline`, `profile` and `shape`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Part {
    /// The hash of an imported .glb. Its longest side is made 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Letters 1 high, given depth.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub word: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// SVG path data, given depth. Its longest side is made 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline: Option<String>,
    /// Points `[radius, height]` from the bottom up, turned round the upright axis, as a cup or a vase is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<Vec<[f64; 2]>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shape: Option<Solid>,
    /// Width, height and depth of a `shape`.
    pub size: V3,
    /// How deep a word or outline is.
    pub depth: f64,
    /// The radius of the edges and, for a box, `corner` of its upright ones.
    pub round: f64,
    pub corner: f64,
    pub at: V3,
    /// Degrees round the axes to the right, up and to the viewer: tipped about the first, turned about the second.
    pub turn: V3,
    pub scale: f64,
    /// Left out, a model's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Rgb>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metal: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rough: Option<f64>,
    /// A layer of clear varnish.
    pub coat: f64,
    /// Light of its own: its colour or, with a `picture`, that as a screen shows it.
    pub glow: f64,
    /// The hash of an imported PNG, over the front and the back, or the front of what is round. Where it
    /// is clear the part's colour shows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// The picture goes all the way round a profile, ball or cylinder.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub wrap: bool,
    /// How much of it there is, all over: under 1 what lies behind shows through it. It multiplies what is clear.
    #[serde(skip_serializing_if = "solid")]
    pub opacity: f64,
    /// The one side of a box the picture or video is on. Left out, it is on the front and the back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<Side>,
    /// What lies behind it shows where its picture or video is clear, or as its model says of each material. Left out, a
    /// picture shows the part's colour there, and a model is solid.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub clear: bool,
    /// A video there instead. It keeps its shape and fills the front: what is over at its sides is cut off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video: Option<Video>,
    /// Single materials of a model, by their names in it. They go before the part's own `color` and the like.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub materials: BTreeMap<String, Material>,
    /// It is drawn at each of these places instead of once.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copies: Option<Copies>,
    /// Its picture or video is many small ones, of which it shows one, and each copy its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sheet: Option<Sheet>,
}

fn solid(opacity: &f64) -> bool {
    *opacity == 1.0
}

impl Default for Part {
    fn default() -> Part {
        Part {
            model: None,
            word: None,
            font: None,
            outline: None,
            profile: None,
            shape: None,
            size: [1.0; 3],
            depth: 0.2,
            round: 0.015,
            corner: 0.0,
            at: [0.0; 3],
            turn: [0.0; 3],
            scale: 1.0,
            color: None,
            metal: None,
            rough: None,
            coat: 0.0,
            glow: 0.0,
            picture: None,
            wrap: false,
            side: None,
            clear: false,
            opacity: 1.0,
            video: None,
            materials: BTreeMap::new(),
            copies: None,
            sheet: None,
        }
    }
}

/// `change` laid over `old`: objects field by field, `null` takes away, anything else takes the place of
/// what was there (RFC 7386).
pub fn patched(old: &Space, change: &Value) -> Result<Space> {
    fn lay(old: &mut Value, change: &Value) {
        let Value::Object(change) = change else {
            *old = change.clone();
            return;
        };
        if !old.is_object() {
            *old = Value::Object(Default::default());
        }
        let old = old.as_object_mut().expect("made one");
        for (name, value) in change {
            if value.is_null() {
                old.remove(name);
            } else {
                lay(old.entry(name.clone()).or_insert(Value::Null), value);
            }
        }
    }
    if !change.is_object() {
        return Err(invalid("a scene is an object with camera, light, ground and parts"));
    }
    let mut all = serde_json::to_value(old).expect("a scene serialises");
    lay(&mut all, change);
    // Said with the part it is about, which the reader of the whole does not know.
    if let Some(parts) = all.get("parts").and_then(Value::as_object) {
        for (name, part) in parts {
            serde_json::from_value::<Part>(part.clone()).map_err(|e| invalid(format!("part {name:?}: {e}")))?;
        }
    }
    serde_json::from_value(all).map_err(|e| invalid(format!("scene: {e}")))
}

fn within(what: &str, v: f64, lo: f64, hi: f64) -> Result<()> {
    if v.is_finite() && (lo..=hi).contains(&v) {
        Ok(())
    } else {
        Err(invalid(format!("{what} must be from {lo} to {hi}, not {v}")))
    }
}

impl Space {
    /// Everything that can be said of it without its files.
    pub fn valid(&self) -> Result<()> {
        let place = |what: &str, p: V3| p.iter().try_for_each(|v| within(what, *v, -FAR, FAR));
        let camera = &self.camera;
        place("camera.eye", camera.eye.unwrap_or_default())?;
        place("camera.at", camera.at.unwrap_or_default())?;
        if camera.eye.zip(camera.at).is_some_and(|(e, a)| dot(sub(e, a), sub(e, a)) < 1e-6) {
            return Err(invalid("camera.eye and camera.at are the same place"));
        }
        within("camera.fov", camera.fov, 1.0, 120.0)?;
        within("camera.blur", camera.blur, 0.0, 10.0)?;
        within("camera.roll", camera.roll, -36_000.0, 36_000.0)?;
        within("light.strength", self.light.strength, 0.0, 10.0)?;
        within("light.turn", self.light.turn, -36_000.0, 36_000.0)?;
        within("ground.size", self.ground.size, 0.01, FAR)?;
        if self.parts.len() > MAX_PARTS {
            return Err(invalid(format!("a scene holds at most {MAX_PARTS} parts")));
        }
        for (name, p) in &self.parts {
            if name.len() > 40 || crate::effects::types::Name::new(name).is_none() || ["camera", "light", "ground"].contains(&name.as_str()) {
                return Err(invalid(format!("{name:?} cannot name a part: 1 to 40 characters of a-z, A-Z, 0-9, '-' or '_', and not camera, light or ground")));
            }
            let said = |e: Error| invalid(format!("part {name:?}: {}", e.message));
            p.valid().map_err(said)?;
        }
        let copies: usize = self.parts.values().filter_map(|p| p.copies.as_ref()).map(Copies::count).sum();
        if copies > MAX_COPIES {
            return Err(invalid(format!("the scene has {copies} copies of its parts, and holds at most {MAX_COPIES}")));
        }
        if self.videos().count() > MAX_VIDEOS {
            return Err(invalid(format!("a scene shows at most {MAX_VIDEOS} videos, as each is read by itself. For more screens lay them beside each other in one file and give that as the video of one part, with sheet and copies: it counts as one")));
        }
        Ok(())
    }

    /// [`Space::valid`], also with each of the keys.
    pub fn valid_with(&self, lanes: &[Keyframes]) -> Result<()> {
        self.valid()?;
        let count: usize = lanes.iter().map(|l| l.keys.len().max(1)).sum();
        if count > crate::contract::MAX_LAYER_KEYS {
            return Err(invalid(format!("a layer holds at most {} keys", crate::contract::MAX_LAYER_KEYS)));
        }
        let small = self.light();
        for lane in lanes.iter().filter(|l| l.property == Animated::Scene) {
            let param = lane.param.as_ref().ok_or_else(|| invalid("keys of a scene need param"))?;
            small.takes(param.as_str(), &lane.keys).map_err(|(i, e)| invalid(format!("the key of {:?} at {} s: {}", param.as_str(), lane.keys[i].at, e.message)))?;
        }
        Ok(())
    }

    /// Whether each of the keys of `param` leaves a scene that can be: else the first that doesn't, and why.
    pub(crate) fn takes(&self, param: &str, keys: &[Keyframe]) -> std::result::Result<(), (usize, Error)> {
        // All that a key changes is one value of one thing, so that is what is looked at anew:
        // there can be a key for each frame of every joint.
        let mut then = self.clone();
        for (i, k) in keys.iter().enumerate() {
            then.set(param, k.value).map_err(|e| (i, e))?;
            if i == 0 {
                then.parts.retain(|name, _| param.split_once('.').is_some_and(|(thing, _)| thing == name));
            }
            then.valid().map_err(|e| (i, e))?;
        }
        Ok(())
    }

    /// Its parts with a video, by name.
    pub fn videos(&self) -> impl Iterator<Item = (&String, &Video)> {
        self.parts.iter().filter_map(|(name, p)| Some((name, p.video.as_ref()?)))
    }

    /// The same but for what its shapes are made from, which can be long and which no key changes.
    pub(crate) fn light(&self) -> Space {
        let mut small = self.clone();
        for p in small.parts.values_mut() {
            p.outline = p.outline.as_ref().map(|_| String::new());
            p.profile = p.profile.as_ref().map(|_| vec![[0.0; 2]; 2]);
            p.copies = p.copies.as_ref().map(Copies::light);
        }
        small
    }

    /// Put a key's value in, by the name a key has for it.
    pub fn set(&mut self, param: &str, value: KeyValue) -> Result<()> {
        let (thing, what) = param.split_once('.').unwrap_or((param, ""));
        let number = || if let KeyValue::Number(v) = value { Ok(v) } else { Err(invalid(format!("a {param} key is a number"))) };
        let three = || if let KeyValue::Space(v) = value { Ok(v) } else { Err(invalid(format!("a {param} key is three numbers, [x, y, z]"))) };
        let color = || if let KeyValue::Color(v) = value { Ok(v) } else { Err(invalid(format!("a {param} key is a colour, #rrggbb"))) };
        match (thing, what) {
            ("camera", "eye") => self.camera.eye = Some(three()?),
            ("camera", "at") => self.camera.at = Some(three()?),
            ("camera", "fov") => self.camera.fov = number()?,
            ("camera", "blur") => self.camera.blur = number()?,
            ("camera", "roll") => self.camera.roll = number()?,
            ("light", "strength") => self.light.strength = number()?,
            ("light", "turn") => self.light.turn = number()?,
            ("light", "color") => self.light.color = color()?,
            ("ground", "color") => self.ground.color = color()?,
            ("camera" | "light" | "ground", _) => return Err(invalid(format!("{param:?} takes no keys; these do: camera.eye, at, fov, blur and roll, light.strength, turn and color, ground.color"))),
            _ => {
                let names: Vec<String> = self.parts.keys().cloned().collect();
                let Some(p) = self.parts.get_mut(thing) else {
                    return Err(invalid(format!("the scene has no part {thing:?} for the keys of {param:?}; its parts are {names:?}. param is such as camera.eye or <part>.turn")));
                };
                match what {
                    "at" => p.at = three()?,
                    "turn" => p.turn = three()?,
                    "scale" => p.scale = number()?,
                    "color" => p.color = Some(color()?),
                    "metal" => p.metal = Some(number()?),
                    "rough" => p.rough = Some(number()?),
                    "coat" => p.coat = number()?,
                    "glow" => p.glow = number()?,
                    "cell" => match &mut p.sheet {
                        Some(sheet) => sheet.cell = number()?,
                        None => return Err(invalid(format!("part {thing:?} has no sheet for the keys of {param:?}: they go through the cells of one"))),
                    },
                    "opacity" => return Err(invalid(format!("{param:?} takes no keys: a part has one opacity all the time. Keys of the layer's own opacity fade the whole scene; of a part at, turn, scale, color, metal, rough, coat, glow and cell take keys"))),
                    _ => return Err(invalid(format!("{param:?} takes no keys; of a part these do: at, turn, scale, color, metal, rough, coat, glow, cell"))),
                }
            }
        }
        Ok(())
    }

    /// An easing that runs past its key stays inside what a value can be.
    fn held(mut self) -> Space {
        let share = |v: f64| v.clamp(0.0, 1.0);
        self.camera.fov = self.camera.fov.clamp(1.0, 120.0);
        self.camera.blur = self.camera.blur.clamp(0.0, 10.0);
        self.light.strength = self.light.strength.clamp(0.0, 10.0);
        for p in self.parts.values_mut() {
            p.scale = p.scale.clamp(0.0, FAR);
            (p.metal, p.rough) = (p.metal.map(share), p.rough.map(share));
            (p.coat, p.glow) = (share(p.coat), p.glow.clamp(0.0, 10.0));
        }
        self
    }

    /// What it is `t` seconds after the layer appears.
    fn at(&self, lanes: &[Keyframes], t: Time) -> Result<Space> {
        let mut now = self.clone();
        for lane in lanes {
            let param = lane.param.as_ref().ok_or_else(|| Error::new(Code::Corrupt, "keys of a scene without a param"))?;
            now.set(param.as_str(), value_at(&lane.keys, t)?)?;
        }
        Ok(now.held())
    }
}

impl Part {
    fn valid(&self) -> Result<()> {
        let kinds = [self.model.is_some(), self.word.is_some(), self.outline.is_some(), self.profile.is_some(), self.shape.is_some()];
        if kinds.iter().filter(|k| **k).count() != 1 {
            return Err(invalid("needs exactly one of model, word, outline, profile and shape"));
        }
        if self.word.is_some() != self.font.is_some() {
            return Err(invalid("a word needs a font, and nothing else takes one"));
        }
        if self.word.as_ref().is_some_and(|w| w.trim().is_empty() || w.chars().count() > 64) {
            return Err(invalid("a word is 1 to 64 characters"));
        }
        if self.outline.as_ref().is_some_and(|d| d.len() > 65_536) {
            return Err(invalid("an outline is at most 65536 bytes of path data"));
        }
        if let Some(line) = &self.profile {
            if !(2..=256).contains(&line.len()) || line.iter().any(|p| !(0.0..=FAR).contains(&p[0]) || !(-FAR..=FAR).contains(&p[1])) {
                return Err(invalid(format!("a profile is 2 to 256 points [radius, height], the radius from 0 to {FAR}")));
            }
        }
        if self.model.is_some() && (self.picture.is_some() || self.video.is_some()) {
            return Err(invalid("a picture or video goes on a word, outline, profile or shape; a model has its own. For a screen of a model lay a thin box on it"));
        }
        if self.picture.is_some() && self.video.is_some() {
            return Err(invalid("takes picture or video, not both; null takes one away"));
        }
        if let Some(video) = &self.video {
            video.valid()?;
        }
        if self.model.is_none() && !self.materials.is_empty() {
            return Err(invalid("materials are those of a model; what is made here has color, metal, rough and glow"));
        }
        if self.materials.len() > MAX_PARTS || self.materials.keys().any(|n| n.is_empty() || n.chars().count() > glb::MAX_NAME) {
            return Err(invalid(format!("materials are at most {MAX_PARTS}, by names of 1 to {} characters", glb::MAX_NAME)));
        }
        for (name, m) in &self.materials {
            within(&format!("metal of material {name:?}"), m.metal.unwrap_or(0.0), 0.0, 1.0)?;
            within(&format!("rough of material {name:?}"), m.rough.unwrap_or(0.0), 0.0, 1.0)?;
            within(&format!("glow of material {name:?}"), m.glow.unwrap_or(0.0), 0.0, 10.0)?;
        }
        if self.wrap && self.profile.is_none() && !matches!(self.shape, Some(Solid::Ball | Solid::Cylinder)) {
            return Err(invalid("wrap takes a picture round a profile, ball or cylinder, and nothing else"));
        }
        if self.side.is_some() {
            if self.shape != Some(Solid::Box) {
                return Err(invalid("side names one of a box, and nothing else has them; null takes it away"));
            }
            if self.picture.is_none() && self.video.is_none() {
                return Err(invalid("side says where a picture or video is, and there is none; null takes the side away"));
            }
        }
        if self.clear && self.model.is_none() && self.picture.is_none() && self.video.is_none() {
            return Err(invalid("clear lets show what lies behind where a picture, a video or the materials of a model are clear, and it has none of these. To see through all of a part give it an \"opacity\" under 1 instead, such as 0.3; null takes clear away"));
        }
        if !(self.opacity > 0.0 && self.opacity <= 1.0) {
            return Err(invalid(format!("opacity must be above 0 and at most 1, not {}; a part that isn't to be seen has scale 0", self.opacity)));
        }
        if let Some(copies) = &self.copies {
            copies.valid()?;
        }
        if let Some(sheet) = &self.sheet {
            if self.picture.is_none() && self.video.is_none() {
                return Err(invalid("a sheet says how a picture or video is divided, and there is none; null takes the sheet away"));
            }
            sheet.valid()?;
        }
        self.size.iter().try_for_each(|v| within("size", *v, 0.001, FAR))?;
        within("depth", self.depth, 0.001, FAR)?;
        within("round", self.round, 0.0, FAR)?;
        within("corner", self.corner, 0.0, FAR)?;
        self.at.iter().try_for_each(|v| within("at", *v, -FAR, FAR))?;
        self.turn.iter().try_for_each(|v| within("turn", *v, -36_000.0, 36_000.0))?;
        within("scale", self.scale, 0.0, FAR)?;
        within("metal", self.metal.unwrap_or(0.0), 0.0, 1.0)?;
        within("rough", self.rough.unwrap_or(0.0), 0.0, 1.0)?;
        within("coat", self.coat, 0.0, 1.0)?;
        within("glow", self.glow, 0.0, 10.0)
    }

    /// The files it names, with what each has to be.
    pub fn files(&self) -> impl Iterator<Item = (&String, crate::contract::AssetKind)> {
        use crate::contract::AssetKind::{Font, Image, Model};
        [(&self.model, Model), (&self.font, Font), (&self.picture, Image)].into_iter().filter_map(|(hash, kind)| Some((hash.as_ref()?, kind)))
    }

    fn place(&self) -> M4 {
        copies::placed(self.at, self.turn, self.scale)
    }
}

/// Triangles with their pictures: colour, roughness and metal, bumps, glow.
pub struct Shape {
    /// What it was made from: two of the same are one on the card.
    pub key: String,
    pub mesh: Arc<Mesh>,
    pub pics: [Option<Arc<Leaf>>; 4],
    /// It shows one frame of a video, and the next frame of the film another.
    pub passing: bool,
    /// How the cells lie in it, if it is a sheet.
    pub cells: glb::Cells,
    /// Whether its picture begins again past its ends, across and down. Else its edge goes on.
    pub repeats: [bool; 2],
}

/// A model of the project as scenes show it: one, however many of them do.
struct Model {
    /// Their pictures are counted from the first of its own.
    pieces: Vec<Piece>,
    prints: Vec<Print>,
    /// What it takes of a scene's room.
    takes: glb::Room,
}

/// Of a picture that is no sheet.
const WHOLE: glb::Cells = [1.0, 1.0, 0.0];

/// The picture of the film as large as `layer` is seen on it: times the most that keys enlarge it.
pub fn canvas(state: &crate::contract::State, layer: &crate::contract::Scene) -> seen::Canvas {
    let high = state.canvas.height as f64 * crate::staging::largest_scale(&layer.staging) * crate::groups::largest(state, layer.staging.group.as_deref());
    seen::Canvas { high, wide: state.canvas.width as f64 / state.canvas.height as f64 }
}

impl Used {
    fn full(&self) -> Option<String> {
        let pictures = format!("its pictures fill the {} million pixels there are for them, so the largest are used smaller than they are seen and may look soft. Keep the camera farther from them, show fewer, or make two scenes that aren't seen at the same time", prints::ROOM / 1_000_000);
        let shapes = "its triangles fill what there is for them, so round things are coarser than they are seen. Take the largest away, or show many alike as copies of one".to_string();
        match (self.smaller, self.coarser) {
            (false, false) => None,
            (true, false) => Some(pictures),
            (false, true) => Some(shapes),
            (true, true) => Some(format!("{pictures}. And {shapes}")),
        }
    }

    pub fn told(&self) -> crate::contract::SceneUse {
        crate::contract::SceneUse {
            triangles: self.triangles,
            triangles_left: MAX_TRIANGLES.saturating_sub(self.triangles),
            triangles_drawn: self.drawn,
            triangles_drawn_left: MAX_DRAWN.saturating_sub(self.drawn),
            copies: self.copies,
            copies_left: MAX_COPIES.saturating_sub(self.copies),
            picture_pixels: self.pixels,
            picture_pixels_left: prints::ROOM.saturating_sub(self.pixels),
            full: self.full(),
        }
    }

    /// Said with an edit as soon as half of anything is used.
    pub fn note(&self, id: &str) -> Option<String> {
        if let Some(full) = self.full() {
            return Some(format!("3D scene {id:?}: {full}"));
        }
        let pixels = prints::ROOM;
        let much = 2 * self.triangles > MAX_TRIANGLES || 2 * self.drawn > MAX_DRAWN || 2 * self.copies > MAX_COPIES || 2 * self.pixels > pixels;
        much.then(|| {
            let copies = if self.copies > 0 { format!(", {} of {MAX_COPIES} copies with {} of {MAX_DRAWN} triangles drawn", self.copies, self.drawn) } else { String::new() };
            format!("3D scene {id:?} uses {:.0} of {} million pixels of pictures and {} of {MAX_TRIANGLES} triangles{copies}", self.pixels as f64 / 1e6, pixels / 1_000_000, self.triangles)
        })
    }
}

/// One shape of a part, and what its file says of its surface.
#[derive(Clone)]
struct Piece {
    material: String,
    shape: Arc<Shape>,
    /// Triangles of what is made here, as fine as it can be.
    full: usize,
    /// What it took to fill its outline.
    work: usize,
    /// Its pictures, by their place among the scene's, and how long one pixel of each is on it at most.
    prints: [Option<usize>; 4],
    spans: [f64; 4],
    /// How deep its sides are that have the picture's edge drawn out along them.
    deep: f64,
    /// Within the part.
    place: M4,
    base: [f64; 4],
    /// What its model says of it: see [`draw::Clear`].
    clear: Option<f64>,
    metal: f64,
    rough: f64,
    glow: V3,
    low: V3,
    high: V3,
}

impl Piece {
    /// How it is clear in this part, if it is: see [`draw::Clear`].
    fn clear(&self, part: &Part) -> Option<f64> {
        self.clear.filter(|_| part.clear).or((part.opacity < 1.0).then_some(draw::Clear::ALL_OVER))
    }
}

/// A scene with its files read and its shapes made.
pub struct Laid {
    /// Without what its shapes were made from, and the hash of it with that.
    scene: Space,
    made: String,
    lanes: Vec<Keyframes>,
    path: path::Path,
    pieces: BTreeMap<String, Vec<Piece>>,
    /// Of the parts that have copies.
    crowds: BTreeMap<String, Arc<Crowd>>,
    slab: Option<Arc<Shape>>,
    /// Round everything, wherever keys take it: the light and its shadows are laid out for this.
    middle: V3,
    radius: f64,
    /// Those it shows are known for as long as it is there.
    _models: Vec<Arc<Model>>,
    pub used: Used,
    pub past: Past,
}

/// What a scene takes of what there is for one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Used {
    pub triangles: usize,
    /// Each as often as it has copies.
    pub drawn: usize,
    pub copies: usize,
    /// Of its pictures, as large as they are used.
    pub pixels: u64,
    /// Shapes are coarser than they are seen: there was no room for more.
    pub coarser: bool,
    /// Pictures are smaller than they are seen, for the same reason.
    pub smaller: bool,
}

/// From when on, in seconds of its layer, the camera of a scene shows it upside down, as it went over the top and
/// no roll sets that right. `lasts`: how long the layer is there, if not to the end. `read` as for [`Laid::new`].
pub fn upside_down(scene: &Space, keyframes: &[Keyframes], lasts: Option<Time>, read: impl FnMut(&str) -> Result<Arc<Vec<u8>>>) -> Option<Time> {
    let lane = |name: &str| keyframes.iter().find(|l| l.property == Animated::Scene && l.param.as_ref().is_some_and(|p| p.as_str() == name) && !l.keys.is_empty());
    let (eye, at, roll) = (lane("camera.eye"), lane("camera.at"), lane("camera.roll"));
    if eye.is_none() && at.is_none() {
        return None;
    }
    // Only a camera that nobody pointed looks at the middle of what is there.
    let middle = if scene.camera.at.is_some() || at.is_some() { [0.0; 3] } else { Laid::with(scene, keyframes, seen::Canvas::LARGE, read, Some(&Files::nowhere())).ok()?.middle };
    let last = [eye, at, roll].into_iter().flatten().flat_map(|l| &l.keys).map(|k| k.at).max()?;
    let turned = |t: Time| match roll.map(|l| crate::timeline::value_at(&l.keys, t)) {
        Some(Ok(KeyValue::Number(v))) => v,
        _ => scene.camera.roll,
    };
    path::Path::new(scene, keyframes, middle).upside_down(turned, lasts.unwrap_or(last.plus(Time::int(1)).ok()?))
}

/// A shape so large that its longest side is 1, or as it is, standing on the ground in the middle.
fn stood(mesh: &Mesh, longest: bool) -> (M4, V3, V3) {
    let (lo, hi) = mesh.bounds();
    let side = (0..3).map(|i| hi[i] - lo[i]).fold(0.0, f64::max);
    let s = if longest && side > 1e-9 { 1.0 / side } else { 1.0 };
    let place = math::mul(math::scaled(s, s, s), math::moved(-(lo[0] + hi[0]) / 2.0, -lo[1], -(lo[2] + hi[2]) / 2.0));
    (place, lo, hi)
}

impl Laid {
    /// For a picture of 2160 lines, with its pictures unpacked for good. `read` gives the bytes of a file of the project.
    pub fn new(scene: &Space, keyframes: &[Keyframes], read: impl FnMut(&str) -> Result<Arc<Vec<u8>>>) -> Result<Laid> {
        Laid::with(scene, keyframes, seen::Canvas::LARGE, read, None)
    }

    /// To know what it takes, without unpacking a picture.
    pub fn measured(scene: &Space, keyframes: &[Keyframes], canvas: seen::Canvas, read: impl FnMut(&str) -> Result<Arc<Vec<u8>>>) -> Result<Laid> {
        Laid::with(scene, keyframes, canvas, read, Some(&Files::nowhere()))
    }

    /// Said with an edit that brought a clear part or changed it: when a model is drawn otherwise than its file says, and
    /// when some of a part isn't drawn, as there is no picture on it. `before`: the scene as it was.
    pub fn clear_note(&self, id: &str, before: Option<&Space>) -> Option<String> {
        let new = |name: &String, p: &Part| before.and_then(|b| b.parts.get(name)).is_none_or(|b| (&b.model, b.clear, b.side, b.wrap, &b.shape) != (&p.model, p.clear, p.side, p.wrap, &p.shape));
        let (mut solid, mut nothing, mut bare) = (Vec::new(), Vec::new(), Vec::new());
        for (name, p) in self.scene.parts.iter().filter(|(name, p)| new(name, p)) {
            if p.model.is_none() {
                let without = |q: &Piece| q.shape.mesh.verts.iter().any(|v| v[6] < -5.0);
                if p.clear && self.pieces.get(name).is_some_and(|made| made.iter().any(without)) {
                    bare.push(name.as_str());
                }
                continue;
            }
            let clear = self.pieces.get(name).is_some_and(|made| made.iter().any(|q| q.clear.is_some()));
            match (clear, p.clear) {
                (true, false) => solid.push(name.as_str()),
                (false, true) => nothing.push(name.as_str()),
                _ => {}
            }
        }
        let named = |names: &[&str]| names.iter().take(8).map(|n| format!("{n:?}")).collect::<Vec<_>>().join(", ") + if names.len() > 8 { " and more" } else { "" };
        let solid = (!solid.is_empty()).then(|| format!("a model has materials that its file calls clear, and they are as solid as the rest of it: {}. With \"clear\": true on the part what lies behind them shows", named(&solid)));
        let nothing = (!nothing.is_empty()).then(|| format!("clear changes nothing here, as every material of the model is solid in its file: {}", named(&nothing)));
        let bare = (!bare.is_empty()).then(|| format!("a clear part is drawn only where its picture or video lies, and its other sides aren't: {}. For glass with a label take two parts: the glass as a box with a color and \"opacity\": 0.3, without a picture, and the label as a flat clear box just in front of it", named(&bare)));
        let said: Vec<String> = [solid, nothing, bare].into_iter().flatten().collect();
        (!said.is_empty()).then(|| format!("3D scene {id:?}: {}", said.join(". And ")))
    }

    /// [`Laid::new`], as fine as it is seen on `canvas`, and with pictures that are unpacked when they are drawn, and
    /// read from `files` again for that.
    pub fn with(scene: &Space, keyframes: &[Keyframes], canvas: seen::Canvas, mut read: impl FnMut(&str) -> Result<Arc<Vec<u8>>>, files: Option<&Arc<Files>>) -> Result<Laid> {
        // Also what a stored project says of itself: an edit has checked it, a stranger's file has not.
        scene.valid_with(keyframes)?;
        let mut pieces: BTreeMap<String, Vec<Piece>> = BTreeMap::new();
        let mut room = glb::Room::default();
        let (mut prints, mut models): (Vec<Print>, Vec<Arc<Model>>) = Default::default();
        // Triangles as they were counted when all was as fine as can be.
        let mut once = 0;
        let mut work = 0;
        for (name, p) in &scene.parts {
            // A model that several parts show is read once, and is there once.
            let same = scene.parts.iter().take_while(|(n, _)| *n != name).find(|(_, o)| p.model.is_some() && (&o.model, o.clear) == (&p.model, p.clear));
            let made = match same.and_then(|(n, _)| pieces.get(n)) {
                Some(there) => {
                    let count: usize = there.iter().map(|p| p.shape.mesh.index.len() / 3).sum();
                    let left = room.triangles.checked_sub(count).zip(room.pieces.checked_sub(there.len()));
                    (room.triangles, room.pieces) = left.ok_or_else(|| invalid(format!("the scene has more than {MAX_TRIANGLES} triangles or 1000 pieces with part {name:?}")))?;
                    there.clone()
                }
                None => p.pieces(&mut read, &mut room, &mut prints, files, &mut models).map_err(|e| Error::new(e.code, format!("part {name:?}: {}", e.message)))?,
            };
            if let Some(unknown) = p.materials.keys().find(|n| !made.iter().any(|q| q.material == **n)) {
                let mut names: Vec<&str> = made.iter().map(|q| q.material.as_str()).collect();
                names.sort_unstable();
                names.dedup();
                let more = if names.len() > 24 { " and more" } else { "" };
                names.truncate(24);
                return Err(invalid(format!("part {name:?}: the model has no material {unknown:?}; it has {names:?}{more}")));
            }
            let had = once;
            work += made.iter().map(|q| q.work).sum::<usize>();
            once += if p.model.is_some() { made.iter().map(|q| q.shape.mesh.index.len() / 3).sum() } else { made[0].full };
            // Each is made as fine as can be first, to know how large it is: that takes its time.
            if once > MOST_MADE && once > had {
                return Err(invalid(format!("the outlines and words of the scene are too detailed together, with part {name:?}: use simpler ones, or fewer")));
            }
            pieces.insert(name.clone(), made);
        }
        let lanes: Vec<Keyframes> = keyframes.iter().filter(|l| l.property == Animated::Scene).cloned().collect();
        let slab = (scene.ground.kind == GroundKind::Table).then(|| Arc::new(Shape { key: "table".into(), mesh: mesh::extrude(&[mesh::circle(1.0)], 0.07, 0.016, Fine::FULL).unwrap_or_default().into(), pics: Default::default(), passing: false, cells: WHOLE, repeats: [true; 2] }));
        let crowds: BTreeMap<String, Arc<Crowd>> = scene.parts.iter().filter_map(|(name, p)| {
            let (copies, made) = (p.copies.as_ref()?, pieces.get(name)?);
            // Those of a model lie in it alike.
            Some((name.clone(), Arc::new(copies.laid(p.sheet.as_ref(), made.first()?.place, boxed(made).1[1], made.iter().filter(|q| q.clear(p).is_some()).count()))))
        }).collect();
        let (middle, radius) = ball_round(scene, &lanes, &pieces, &crowds);
        let seen = Seen::new(scene, &lanes, canvas, middle, radius);
        // Pixels that a length of 1 of each part has where it is seen largest.
        let pixels: BTreeMap<String, f64> = pieces.iter().map(|(name, made)| {
            let one = reach(made);
            let (reach, larger) = crowds.get(name).map_or((one, 1.0), |c| (c.reach(one), c.largest()));
            (name.clone(), seen.most(scene, name, reach, larger))
        }).collect();
        let wanted: Vec<(&String, Fine)> = scene.parts.iter().filter(|(_, p)| p.model.is_none()).map(|(name, p)| {
            // However near the camera comes, no more pieces are made than ever.
            (name, Fine(seen::fine(pixels[name]).0.max(p.finest())))
        }).collect();
        let past = Past { large: once > OLD_TRIANGLES || scene.videos().count() > OLD_VIDEOS, more_pictures: prints.iter().map(Print::before).sum::<u64>() > prints::ROOM };
        let fine = fitted(scene, &mut pieces, &crowds, &wanted, room.triangles, work > MUCH_WORK, &mut read)?;
        let kept = prints::laid(&mut pieces, &mut prints, &pixels, files)?;
        let count = |made: &Vec<Piece>| made.iter().map(|q| q.shape.mesh.index.len() / 3).sum::<usize>();
        let used = Used {
            // A model in several parts counts each time, as it always did.
            triangles: pieces.values().map(count).sum(),
            drawn: pieces.iter().map(|(name, made)| crowds.get(name).map_or(1, |c| c.rows.len()) * count(made)).sum(),
            copies: crowds.values().map(|c| c.rows.len()).sum(),
            pixels: kept.pixels,
            smaller: kept.smaller,
            coarser: wanted.iter().zip(&fine).any(|((_, asked), is)| is.0 > asked.0),
        };
        // How fine its shapes are comes from all keys and the size of the picture.
        let made = crate::state::sha256_hex(&[serde_json::to_vec(scene).expect("a scene serialises"), fine.iter().flat_map(|f| f.0.to_le_bytes()).chain(prints.iter().map(|p| p.halved as u8)).collect()].concat());
        let path = path::Path::new(scene, &lanes, middle);
        Ok(Laid { scene: scene.light(), made, lanes, path, pieces, crowds, slab, middle, radius, used, past, _models: models })
    }

    /// Its pictures, each once.
    pub fn leaves(&self) -> Vec<Arc<Leaf>> {
        let mut seen = std::collections::HashSet::new();
        self.pieces.values().flatten().flat_map(|p| p.shape.pics.iter().flatten()).filter(|s| seen.insert(Arc::as_ptr(s))).cloned().collect()
    }

    /// All that a picture of it can show, but for the frames of its videos.
    pub fn drawn(&self) -> Vec<Arc<Shape>> {
        self.pieces.values().flatten().map(|p| &p.shape).chain(&self.slab).cloned().collect()
    }

    /// Bytes of its triangles, but for those `seen` before, as another scene has them too.
    pub fn shapes(&self, seen: &mut std::collections::HashSet<*const Mesh>) -> usize {
        self.pieces.values().flatten().filter(|p| seen.insert(Arc::as_ptr(&p.shape.mesh))).map(|p| p.shape.mesh.bytes()).sum()
    }

    /// The same for the same shapes: also how fine they are, which keys of the layer's groups can change.
    pub fn made(&self) -> &str {
        &self.made
    }

    /// Whether anything in it changes with time.
    pub fn moves(&self) -> bool {
        !self.lanes.is_empty() || self.scene.videos().next().is_some()
    }

    pub fn videos(&self) -> impl Iterator<Item = (&String, &Video)> {
        self.scene.videos()
    }

    /// Whether the picture or video of a part is many small ones.
    pub fn is_sheet(&self, part: &str) -> bool {
        self.scene.parts.get(part).is_some_and(|p| p.sheet.is_some())
    }

    /// What the files of its parts say. `end`: the second at which a video's file is over.
    pub fn parts(&self, end: impl Fn(&str) -> Option<Time>) -> Vec<crate::contract::PartInspection> {
        let of = |(id, pieces): (&String, &Vec<Piece>)| {
            let p = self.scene.parts.get(id)?;
            let mut materials = BTreeMap::new();
            for q in pieces.iter().filter(|q| !q.material.is_empty()) {
                let glow = q.glow.into_iter().fold(0.0, f64::max);
                let told = Material { color: Some(written([q.base[0], q.base[1], q.base[2]])), metal: Some(q.metal), rough: Some(q.rough), glow: (glow > 0.0).then_some(glow) };
                materials.entry(q.material.clone()).or_insert(told);
            }
            let video_end = p.video.as_ref().and_then(|v| end(&v.media));
            let video_stops = p.video.as_ref().filter(|v| v.end == End::Hold).zip(video_end).and_then(|(v, end)| end.minus(v.from).and_then(|long| long.over(v.speed)).and_then(|long| v.start.plus(long)).ok());
            (!materials.is_empty() || video_end.is_some()).then(|| crate::contract::PartInspection { id: id.clone(), materials, video_end, video_stops })
        };
        self.pieces.iter().filter_map(of).collect()
    }

    /// All that is drawn of it: at `t` or, with a shutter that is open for some
    /// time, at one moment of that for each look. `lay` is how the layer lies on the canvas.
    /// `shown`: the frames of its videos, by part. One that is not there is a dark surface.
    pub fn frame(&self, t: Time, open: Option<Time>, lay: Affine, shown: &BTreeMap<String, Shown>) -> Result<draw::Frame> {
        let moments: Vec<Time> = match open.filter(|_| !self.lanes.is_empty()) {
            None => vec![t],
            Some(open) => {
                let n = draw::LOOKS as i64;
                (0..n).map(|i| Time::new(2 * i + 1 - n, 2 * n).map_or(t, |part| open.times(part).and_then(|by| t.plus(by)).unwrap_or(t))).collect()
            }
        };
        let scenes = moments.iter().map(|t| self.scene.at(&self.lanes, *t)).collect::<Result<Vec<_>>>()?;
        let mut key = serde_json::to_vec(&(&self.made, &scenes)).expect("a scene serialises");
        // Between keys a colour is finer than its text.
        scenes.iter().flat_map(Space::colors).for_each(|c| c.0.iter().for_each(|v| key.extend(v.to_le_bytes())));
        // What decides the light, the shadows and a camera nobody placed comes from all keys, not only from this moment.
        lay.iter().chain(&self.middle).chain([&self.radius]).for_each(|v| key.extend(v.to_le_bytes()));
        for (part, s) in shown {
            key.extend(format!("{part} {} {}", s.media, s.frame).into_bytes());
        }
        // The camera's way decides how it holds its picture: only near upright is that not in what it is now.
        let ups: Vec<V3> = moments.iter().zip(&scenes).map(|(t, s)| self.up(s, *t)).collect();
        ups.iter().filter(|up| **up != [0.0, 1.0, 0.0]).for_each(|up| up.iter().for_each(|v| key.extend(v.to_le_bytes())));
        // The surface of a part with this frame on it, made once for all moments.
        let screens: BTreeMap<&String, Arc<Shape>> = shown.iter().filter_map(|(part, s)| Some((part, Arc::new(on_front(&self.pieces.get(part)?.first()?.shape, s, self.scene.parts.get(part)?))))).collect();
        Ok(draw::Frame { moments: scenes.iter().zip(ups).map(|(s, up)| self.moment(s, up, &screens)).collect(), middle: self.middle, size: self.radius / 0.9, lay, key, coarse: None })
    }

    /// Where the camera is, and what it looks at.
    fn camera(&self, camera: &Camera) -> (V3, V3) {
        let at = camera.at.unwrap_or(self.middle);
        (camera.eye.unwrap_or_else(|| stands(at, self.radius, camera.fov)), at)
    }

    /// The direction that is up in the camera's picture at `t`.
    fn up(&self, scene: &Space, t: Time) -> V3 {
        let (eye, at) = self.camera(&scene.camera);
        let back = unit(sub(eye, at));
        let up = self.path.up(t, back);
        if scene.camera.roll == 0.0 {
            return up;
        }
        let (u, v) = math::beside(back, up);
        sub(times(v, math::cosine(scene.camera.roll)), times(u, math::sine(scene.camera.roll)))
    }

    fn moment(&self, scene: &Space, up: V3, screens: &BTreeMap<&String, Arc<Shape>>) -> draw::Moment {
        let mut things = Vec::new();
        // Of those that are clear, also of one too small to be seen at this moment.
        let mut nth = 0;
        for (name, pieces) in &self.pieces {
            let p = &scene.parts[name];
            let mut next = nth;
            nth += pieces.iter().filter(|q| q.clear(p).is_some()).count();
            if p.scale <= 0.0 {
                continue;
            }
            let place = p.place();
            let color = p.color.map(light);
            for piece in pieces {
                let film = screens.get(name);
                let shown = p.picture.is_some() || film.is_some();
                let own = p.materials.get(&piece.material);
                let mut base = own.and_then(|m| m.color).map(light).or(color).map_or(piece.base, |c| [c[0], c[1], c[2], piece.base[3]]);
                let glows = own.and_then(|m| m.glow).unwrap_or(p.glow);
                let screen = shown && glows > 0.0;
                let glow = match (glows > 0.0, screen) {
                    // Put out, where that is said of a material that glows in the file.
                    (false, _) if own.is_some_and(|m| m.glow.is_some()) => [0.0; 3],
                    (false, _) => piece.glow,
                    (true, true) => [glows; 3],
                    (true, false) if p.video.is_some() => [0.0; 3],
                    (true, false) => times([base[0], base[1], base[2]], glows),
                };
                if p.video.is_some() && film.is_none() {
                    base = [0.0, 0.0, 0.0, 1.0];
                }
                things.push(draw::Thing {
                    shape: film.unwrap_or(&piece.shape).clone(),
                    place: math::mul(place, piece.place),
                    base,
                    metal: own.and_then(|m| m.metal).or(p.metal).unwrap_or(piece.metal),
                    rough: own.and_then(|m| m.rough).or(p.rough).unwrap_or(piece.rough),
                    coat: if screen { p.coat.max(0.6) } else { p.coat },
                    glow,
                    screen,
                    print: shown,
                    pics: [!shown, true, true, !shown],
                    tints: if glows > 0.0 && !screen { glows } else { 0.0 },
                    sheet: p.sheet.as_ref().filter(|_| shown).map(Sheet::numbers),
                    clear: piece.clear(p).map(|least| {
                        next += 1;
                        draw::Clear { least, opacity: p.opacity, nth: next - 1 }
                    }),
                    copies: self.crowds.get(name).cloned(),
                });
            }
        }
        let ground = light(scene.ground.color);
        if let Some(slab) = &self.slab {
            let s = scene.ground.size;
            things.push(draw::Thing {
                shape: slab.clone(),
                // Just under the table's own light, which is drawn at y = 0.
                place: math::mul(math::moved(0.0, -0.043 * s, 0.0), math::mul(math::scaled(s * 1.012, s, s * 1.012), math::turned(0, 90.0))),
                base: [ground[0] * 0.8, ground[1] * 0.8, ground[2] * 0.8, 1.0],
                metal: 0.0,
                rough: 0.3,
                coat: 0.6,
                glow: times(ground, 0.4),
                screen: false,
                print: false,
                pics: [false; 4],
                tints: 0.0,
                sheet: None,
                clear: None,
                copies: None,
            });
        }
        let camera = &scene.camera;
        let (eye, at) = self.camera(camera);
        draw::Moment {
            eye,
            at,
            up,
            fov: camera.fov,
            blur: camera.blur,
            tint: times(light(scene.light.color), scene.light.strength),
            turn: scene.light.turn,
            ground: scene.ground.kind,
            ground_color: ground,
            ground_size: scene.ground.size,
            things,
        }
    }

    /// Its camera `t` seconds after the layer appears, for an effect that follows it.
    pub fn seen(&self, t: Time) -> Result<crate::effects::look::Camera> {
        let scene = self.scene.at(&self.lanes, t)?;
        let (eye, at) = self.camera(&scene.camera);
        let back = unit(sub(eye, at));
        let (right, up) = math::beside(back, self.up(&scene, t));
        Ok(crate::effects::look::Camera { eye, at, right, up, forward: times(back, -1.0), fov: scene.camera.fov })
    }

    /// The box on the canvas round its things at `t`, without ground and shadow.
    pub fn bounds(&self, t: Time, lay: Affine, canvas: Canvas) -> Result<Option<Rect>> {
        let frame = self.frame(t, None, lay, &BTreeMap::new())?;
        let moment = &frame.moments[0];
        let view = frame.view(moment, (canvas.width, canvas.height));
        let mut found: Option<Rect> = None;
        for thing in moment.things.iter().filter(|t| t.shape.key != "table") {
            let (low, high) = thing.shape.mesh.bounds();
            let whole = math::mul(view, thing.place);
            let copies = thing.copies.iter().flat_map(|c| &c.rows).map(copies::moved_by);
            let each = copies.chain(thing.copies.is_none().then_some(math::ONE)).map(|m| math::mul(whole, m));
            for (to, k) in each.flat_map(|to| (0..8).map(move |k| (to, k))) {
                let p: V3 = std::array::from_fn(|i| if k >> i & 1 == 0 { low[i] } else { high[i] });
                let w = to[0][3] * p[0] + to[1][3] * p[1] + to[2][3] * p[2] + to[3][3];
                if w <= 1e-6 {
                    continue;
                }
                let at = point(to, p);
                let (x, y) = ((at[0] / w + 1.0) / 2.0 * canvas.width as f64, (1.0 - at[1] / w) / 2.0 * canvas.height as f64);
                found = Some(found.map_or(Rect { x0: x, y0: y, x1: x, y1: y }, |r| Rect { x0: r.x0.min(x), y0: r.y0.min(y), x1: r.x1.max(x), y1: r.y1.max(y) }));
            }
        }
        Ok(found)
    }
}

impl Space {
    fn colors(&self) -> impl Iterator<Item = Rgb> + '_ {
        [self.light.color, self.ground.color].into_iter().chain(self.parts.values().filter_map(|p| p.color))
    }
}

/// `shape` with a frame of a video on it, as large as covers its front or, with `wrap`, all the way round.
fn on_front(shape: &Shape, shown: &Shown, part: &Part) -> Shape {
    let (lo, hi) = shape.mesh.bounds();
    let [wide, high] = part.face(lo, hi);
    let surface = if part.wrap { std::f64::consts::PI } else { 1.0 } * wide.max(1e-9) / high.max(1e-9);
    let (columns, rows) = part.sheet.as_ref().map_or((1.0, 1.0), |s| (s.columns as f64, s.rows as f64));
    let video = shown.picture.width as f64 / columns / (shown.picture.height as f64 / rows);
    // How much of the video's width and height there is room for.
    let share = [(surface / video).min(1.0), (video / surface).min(1.0)];
    let mut mesh = (*shape.mesh).clone();
    for v in mesh.verts.iter_mut().filter(|v| v[6] > -5.0) {
        for i in 0..2 {
            v[6 + i] = (0.5 + (v[6 + i] as f64 - 0.5) * share[i]) as f32;
        }
    }
    let (picture, cells) = match &part.sheet {
        None => (shown.picture.clone(), WHOLE),
        Some(s) => {
            let (picture, cells) = glb::tiled(glb::Pic { data: shown.picture.data.clone(), ..*shown.picture }, s.columns, s.rows);
            (Arc::new(picture), cells)
        }
    };
    let picture = Some(Leaf::there(picture));
    Shape { key: format!("{} video {} {} {columns} {rows} {}", shape.key, shown.media, shown.frame, part.wrap), mesh: mesh.into(), pics: [picture, None, None, None], passing: true, cells, repeats: shape.repeats }
}

/// Light as people write its colour.
fn written(c: V3) -> Rgb {
    Rgb(c.map(|v| v.clamp(0.0, 1.0)).map(|v| if v < 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }).map(|v| v * 255.0))
}

/// sRGB as people write it, as light.
fn light(c: Rgb) -> V3 {
    c.0.map(|v| (v / 255.0).clamp(0.0, 1.0)).map(|v| if v < 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) })
}

/// Where a camera stands that nobody placed: everything within `radius` is in view.
fn stands(at: V3, radius: f64, fov: f64) -> V3 {
    add(at, times(unit([0.25, 0.3, 1.0]), radius * 1.15 / math::sine(fov / 2.0).max(0.01)))
}

/// Makes the shapes of the parts in `wanted` that fine or, where all of them together would be more than the
/// card is given, as fine as there is room for: how fine each is now.
fn fitted(scene: &Space, pieces: &mut BTreeMap<String, Vec<Piece>>, crowds: &BTreeMap<String, Arc<Crowd>>, wanted: &[(&String, Fine)], room: usize, slow: bool, read: &mut impl FnMut(&str) -> Result<Arc<Vec<u8>>>) -> Result<Vec<Fine>> {
    let many = |name: &String| crowds.get(name).map_or(1, |c| c.rows.len());
    let count = |made: &[Piece]| made.iter().map(|q| q.shape.mesh.index.len() / 3).sum::<usize>();
    // Of models, whose shapes are there already.
    let given: usize = pieces.iter().map(|(name, made)| many(name) * count(made)).sum();
    let mut files: BTreeMap<String, Arc<Vec<u8>>> = BTreeMap::new();
    let mut read = |hash: &str| -> Result<Arc<Vec<u8>>> {
        if let Some(there) = files.get(hash) { return Ok(there.clone()); }
        let bytes = read(hash)?;
        files.insert(hash.to_string(), bytes.clone());
        Ok(bytes)
    };
    let coarser = (0..if slow { 1 } else { 6 }).map(|k| (1u32 << (2 * k)) as f64).chain([f64::INFINITY]);
    for by in coarser {
        let last = by.is_infinite();
        let mut made: BTreeMap<(String, u64), Arc<Mesh>> = BTreeMap::new();
        let mut found = Vec::new();
        let (mut once, mut drawn) = (0, given);
        for (name, fine) in wanted {
            let (fine, p) = (fine.coarser(by), &scene.parts[*name]);
            let key = (pieces[*name][0].shape.key.clone(), fine.0.to_bits());
            let mesh = match made.get(&key) {
                Some(there) => there.clone(),
                None => {
                    let mesh = Arc::new(p.fitting(&mut read, fine).map_err(|e| Error::new(e.code, format!("part {name:?}: {}", e.message)))?);
                    made.insert(key, mesh.clone());
                    mesh
                }
            };
            once += mesh.index.len() / 3;
            drawn += many(name) * (mesh.index.len() / 3);
            found.push((*name, fine, mesh));
            if !last && (once > room || drawn > MAX_DRAWN) {
                break;
            }
        }
        let too_many = |all: usize, most: usize, of: &str| {
            let mut largest: Vec<(usize, &String)> = scene.parts.keys().map(|n| (found.iter().find(|f| f.0 == n).map_or_else(|| count(&pieces[n]), |f| f.2.index.len() / 3), n)).collect();
            largest.sort_by(|a, b| b.cmp(a));
            let named: Vec<String> = largest.iter().take(3).map(|(k, n)| format!("{n:?} has {k}{}", if many(n) > 1 { format!(" and {} copies", many(n)) } else { String::new() })).collect();
            invalid(format!("the scene {of} {all} triangles, and at most {most} are possible, though everything made here is already as coarse as it can be: {}. Use fewer or simpler parts there, or a model with fewer triangles", named.join(", ")))
        };
        let fits = once <= room && drawn <= MAX_DRAWN;
        if last && once > room {
            return Err(too_many(MAX_TRIANGLES - room + once, MAX_TRIANGLES, "has"));
        }
        if last && !fits {
            return Err(too_many(drawn, MAX_DRAWN, "draws, with every copy,"));
        }
        if fits {
            for (name, fine, mesh) in &found {
                let piece = &mut pieces.get_mut(*name).expect("made for each part")[0];
                piece.shape = Arc::new(Shape { key: format!("{} {:x}", piece.shape.key, fine.0.to_bits()), mesh: mesh.clone(), pics: piece.shape.pics.clone(), passing: false, cells: piece.shape.cells, repeats: piece.shape.repeats });
            }
            return Ok(found.iter().map(|f| f.1).collect());
        }
    }
    unreachable!("the last either fits or is refused")
}

/// Farthest any corner of a part is from where it turns.
fn reach(pieces: &[Piece]) -> f64 {
    pieces.iter().flat_map(|q| (0..8).map(|k| point(q.place, std::array::from_fn(|i| if k >> i & 1 == 0 { q.low[i] } else { q.high[i] })))).map(|c| dot(c, c).sqrt()).fold(0.0, f64::max)
}

/// The box round a part's pieces, before it is moved.
fn boxed(pieces: &[Piece]) -> (V3, V3) {
    let corners = || pieces.iter().flat_map(|q| [point(q.place, q.low), point(q.place, q.high)]);
    (corners().fold([f64::MAX; 3], |m, c| std::array::from_fn(|i| m[i].min(c[i]))), corners().fold([f64::MIN; 3], |m, c| std::array::from_fn(|i| m[i].max(c[i]))))
}

/// A ball round all parts at rest and at each of their keys.
fn ball_round(scene: &Space, lanes: &[Keyframes], pieces: &BTreeMap<String, Vec<Piece>>, crowds: &BTreeMap<String, Arc<Crowd>>) -> (V3, f64) {
    let mut balls: Vec<(V3, f64)> = Vec::new();
    for (name, pieces) in pieces {
        let p = &scene.parts[name];
        let keys = |what: &str| lanes.iter().filter(|l| l.param.as_ref().is_some_and(|q| q.as_str().split_once('.') == Some((name, what)))).flat_map(|l| &l.keys).map(|k| k.value).collect::<Vec<_>>();
        let sizes = keys("scale").into_iter().filter_map(|v| if let KeyValue::Number(v) = v { Some(v) } else { None }).fold(p.scale, f64::max);
        let reach = reach(pieces);
        let places = keys("at").into_iter().filter_map(|v| if let KeyValue::Space(v) = v { Some(v) } else { None });
        // A thing that stands still is round its own middle, and one that turns too round where it stands.
        let turns = p.turn != [0.0; 3] || !keys("turn").is_empty();
        let (off, wide) = match (crowds.get(name), turns) {
            (None, true) => ([0.0; 3], reach),
            (None, false) => ([0.0, reach / 2.0, 0.0], reach * 0.6),
            (Some(crowd), true) => ([0.0; 3], crowd.reach(reach)),
            (Some(crowd), false) => {
                let (low, high) = boxed(pieces);
                let (low, high) = crowd.bounds(low, high);
                let across = sub(high, low);
                (times(add(low, high), 0.5), dot(across, across).sqrt() / 2.0)
            }
        };
        // Copies may all lie on one side of where their part grows from: then a small one is elsewhere.
        let least = keys("scale").into_iter().filter_map(|v| if let KeyValue::Number(v) = v { Some(v) } else { None }).fold(p.scale, f64::min).max(0.0);
        let sizes = [Some(sizes), crowds.get(name).map(|_| least)];
        balls.extend(places.chain([p.at]).flat_map(|at| sizes.into_iter().flatten().map(move |s| (add(at, times(off, s)), wide * s))));
    }
    if balls.is_empty() {
        return ([0.0, 0.5, 0.0], 0.9);
    }
    let end = |pick: fn(f64, f64) -> f64, from: f64, sign: f64| -> V3 { std::array::from_fn(|i| balls.iter().fold(from, |m, (c, r)| pick(m, c[i] + sign * r))) };
    let (lo, hi) = (end(f64::min, f64::MAX, -1.0), end(f64::max, f64::MIN, 1.0));
    let middle = times(add(lo, hi), 0.5);
    let radius = balls.iter().map(|(c, r)| dot(sub(*c, middle), sub(*c, middle)).sqrt() + r).fold(0.0, f64::max);
    (middle, radius.clamp(1e-3, 4.0 * FAR))
}

type Models = std::collections::HashMap<(String, String, bool), std::sync::Weak<Model>>;
static MODELS: std::sync::Mutex<Option<Models>> = std::sync::Mutex::new(None);

impl Model {
    /// The model of that hash, if a scene has it.
    fn known(files: &Files, hash: &str, clear: bool) -> Option<Arc<Model>> {
        let models = MODELS.lock().unwrap_or_else(|e| e.into_inner());
        models.as_ref()?.get(&(files.whose.clone(), hash.to_string(), clear))?.upgrade()
    }

    /// It is known from now on, for as long as a scene has it.
    fn keep(files: &Files, hash: &str, clear: bool, pieces: &[Piece], prints: &[Print], takes: glb::Room) -> Arc<Model> {
        let model = Arc::new(Model { pieces: pieces.to_vec(), prints: prints.to_vec(), takes });
        let mut models = MODELS.lock().unwrap_or_else(|e| e.into_inner());
        let models = models.get_or_insert_default();
        models.retain(|_, m| m.strong_count() > 0);
        models.insert((files.whose.clone(), hash.to_string(), clear), Arc::downgrade(&model));
        model
    }
}

impl Part {
    /// [`Part::mesh`], finer where so coarse there would be nothing left of it.
    fn fitting(&self, read: &mut impl FnMut(&str) -> Result<Arc<Vec<u8>>>, mut fine: Fine) -> Result<Mesh> {
        for _ in 0..12 {
            match self.mesh(read, fine) {
                Ok(mesh) if !mesh.index.is_empty() => return Ok(mesh),
                _ => fine = Fine((fine.0 / 8.0).min(0.1)),
            }
        }
        self.mesh(read, Fine::FULL)
    }

    /// How wide and how high what a picture lies on is, of a part between these corners.
    fn face(&self, low: V3, high: V3) -> [f64; 2] {
        self.side.unwrap_or(Side::Front).along().map(|(axis, _)| high[axis] - low[axis])
    }

    /// The coarsest at which each of its bends has as many pieces as it ever gets: see [`Part::mesh`].
    fn finest(&self) -> f64 {
        let (w, h, d) = (self.size[0], self.size[1], self.size[2]);
        let edge = |least: f64| Fine::whole(self.round.min(least * 0.45), 90.0, 6);
        let all = match (&self.profile, self.shape) {
            (Some(line), _) => vec![Fine::whole(line.iter().map(|p| p[0]).fold(0.0, f64::max), 360.0, 160)],
            (_, Some(Solid::Box)) => {
                let least = w.min(h).min(d);
                let corner = self.corner.clamp(self.round.min(least * 0.45), w.min(h) / 2.0);
                vec![edge(least), Fine::whole(corner, 90.0, 24)]
            }
            (_, Some(Solid::Ball)) => vec![w.max(h).max(d) * Fine::whole(0.5, 360.0, 160)],
            (_, Some(Solid::Cylinder)) => vec![w.max(d) * Fine::whole(0.5, 360.0, 160)],
            // Of letters and outlines, which are 1 high or long, the smallest curves too.
            _ => vec![edge(self.depth.min(0.1)), 1e-5],
        };
        all.into_iter().filter(|v| *v > 0.0).fold(f64::MAX, f64::min).min(1.0)
    }

    /// The triangles of a part that is made here.
    fn mesh(&self, read: &mut impl FnMut(&str) -> Result<Arc<Vec<u8>>>, fine: Fine) -> Result<Mesh> {
        let (w, h, d) = (self.size[0], self.size[1], self.size[2]);
        // An edge is never rounder than the shape is thick.
        let round = |least: f64| self.round.min(least * 0.45);
        let detailed = || invalid(format!("its outline is too detailed: at most {} points, where a curve counts as {}, and fewer where many lie beside each other", mesh::MAX_POINTS, mesh::OUTLINE_STEPS));
        let fits = |lines: Vec<Vec<[f64; 2]>>| {
            if lines.iter().flatten().flatten().any(|v| !v.is_finite()) {
                return Err(invalid("its outline has a point that is no place: a number in it is too large or too small"));
            }
            if lines.iter().map(Vec::len).sum::<usize>() > mesh::MAX_POINTS { Err(detailed()) } else { Ok(lines) }
        };
        Ok(match (&self.word, &self.outline, &self.profile, self.shape) {
            (Some(word), ..) => {
                let font = self.font.as_ref().ok_or_else(|| invalid("a word needs a font"))?;
                let lines = fits(mesh::word(&read(font)?, word, fine)?)?;
                mesh::extrude(&lines, self.depth, round(self.depth.min(0.1)), fine).ok_or_else(detailed)?
            }
            (_, Some(d), ..) => {
                let cmds = crate::svg::parse_path(d)?;
                // As large as it is with all of its bends, however few pieces they are made of then.
                let whole = fits(mesh::outline(&cmds, Fine::FULL))?;
                let points = || whole.iter().flatten();
                let side = |i: usize| points().map(|p| p[i]).fold(f64::MIN, f64::max) - points().map(|p| p[i]).fold(f64::MAX, f64::min);
                let side = side(0).max(side(1));
                if !(side.is_finite() && side > 1e-9) {
                    return Err(invalid("the outline encloses nothing"));
                }
                let lines = mesh::outline(&cmds, Fine(fine.0 * side));
                let lines: Vec<Vec<[f64; 2]>> = lines.iter().map(|c| c.iter().map(|p| [p[0] / side, -p[1] / side]).collect()).collect();
                mesh::extrude(&lines, self.depth, round(self.depth.min(0.1)), fine).ok_or_else(detailed)?
            }
            (_, _, Some(line), _) => mesh::lathe(line, self.wrap, fine),
            (_, _, _, Some(Solid::Box)) => {
                let least = w.min(h).min(d);
                let corner = self.corner.clamp(round(least), w.min(h) / 2.0);
                // Where there are thousands of them. One alone keeps the corners it always had, too small to be seen.
                let edge = match (corner == 0.0, self.copies.is_some()) {
                    (true, false) => mesh::rounded(w / 2.0, h / 2.0, 1e-5, Fine::FULL),
                    _ => mesh::rounded(w / 2.0, h / 2.0, corner, fine),
                };
                let made = mesh::extrude(&[edge], d, round(least), fine).ok_or_else(detailed)?;
                if let Some(side) = self.side { mesh::on_side(made, side.axis(), side.along()) } else { made }
            }
            (_, _, _, Some(Solid::Ball)) => {
                let fine = fine.within(w.max(h).max(d));
                let steps = fine.bend(0.5, 180.0, 6, 64).next_multiple_of(2);
                let line: Vec<[f64; 2]> = (0..=steps).map(|k| k as f64 / steps as f64 * 180.0 - 90.0).map(|a| [(math::cosine(a) * 0.5).max(0.0), math::sine(a) * 0.5]).collect();
                mesh::stretched(mesh::lathe(&line, self.wrap, fine), [w, h, d])
            }
            (_, _, _, Some(Solid::Cylinder)) => {
                let r = round(1.0f64.min(h / w.max(d))).max(1e-4);
                let fine = fine.within(w.max(d));
                // The bend at its edge decides how its side and its lid are shaded: always as it was.
                let bend = |cy: f64, from: f64| (0..=6).map(move |k| from + k as f64 * 15.0).map(move |a| [0.5 - r + r * math::cosine(a), cy + r * math::sine(a)]);
                let tall = h / w.max(d);
                let line: Vec<[f64; 2]> = [[0.0, 0.0]].into_iter().chain(bend(r, -90.0)).chain(bend(tall - r, 0.0)).chain([[0.0, tall]]).collect();
                mesh::stretched(mesh::lathe(&line, self.wrap, fine), [w, h / tall, d])
            }
            _ => return Err(invalid("needs exactly one of model, word, outline, profile and shape")),
        })
    }

    fn pieces(&self, read: &mut impl FnMut(&str) -> Result<Arc<Vec<u8>>>, room: &mut glb::Room, prints: &mut Vec<Print>, files: Option<&Arc<Files>>, models: &mut Vec<Arc<Model>>) -> Result<Vec<Piece>> {
        if let Some(hash) = &self.model {
            // Its own pictures are counted from the first of the scene's that are free.
            let first = prints.len();
            let put = |pieces: &[Piece]| pieces.iter().cloned().map(|q| Piece { prints: q.prints.map(|k| k.map(|k| first + k)), ..q }).collect::<Vec<_>>();
            let known = files.and_then(|f| Model::known(f, hash, self.clear));
            if let Some(model) = known.filter(|m| room.takes(&m.takes)) {
                models.push(model.clone());
                prints.extend(model.prints.iter().cloned());
                return Ok(put(&model.pieces));
            }
            let before = room.clone();
            let bytes = read(hash)?;
            let (parts, images) = glb::open(&bytes, room).map_err(|e| invalid(format!("the model cannot be used: {e}")))?;
            let (mut own, mut at): (Vec<Print>, Vec<Option<usize>>) = Default::default();
            // The colours of what is clear are other ones where they are not to be seen.
            let holed = |p: &glb::Part, slot: usize| self.clear && slot == 0 && p.clear.is_some();
            let mut faded = Vec::new();
            for (k, image) in images.into_iter().enumerate() {
                let used = |clear: bool| parts.iter().any(|p| (0..4).any(|slot| p.pics[slot] == Some(k) && holed(p, slot) == clear));
                let mut put = |kind: Kind, wanted: bool| {
                    let i = image.as_ref().filter(|_| wanted)?;
                    own.push(Print::new(hash, &bytes, i.at.clone(), kind, i.whole, files));
                    Some(own.len() - 1)
                };
                at.push(put(Kind::Model, used(false)));
                faded.push(put(Kind::Clear, used(true)));
            }
            let mut whole = Mesh::default();
            // The box of all of it, as eight corners.
            for (lo, hi) in parts.iter().map(|p| p.mesh.bounds()) {
                [lo, hi].iter().for_each(|c| whole.verts.push([c[0] as f32, c[1] as f32, c[2] as f32, 0.0, 0.0, 0.0, 0.0, 0.0]));
            }
            let (place, ..) = stood(&whole, true);
            let pieces: Vec<Piece> = parts
                .into_iter()
                .enumerate()
                .map(|(i, p)| {
                    let (low, high) = p.mesh.bounds();
                    let prints: [Option<usize>; 4] = std::array::from_fn(|slot| *if holed(&p, slot) { &faded } else { &at }.get(p.pics[slot]?)?);
                    let spans = prints.map(|k| k.map_or(0.0, |k| prints::stretched(&p.mesh, (own[k].whole.0 as f64, own[k].whole.1 as f64), false)));
                    Piece { material: p.material, shape: Arc::new(Shape { key: format!("model {hash} {i}{}", if self.clear { " clear" } else { "" }), pics: Default::default(), mesh: p.mesh.into(), passing: false, cells: WHOLE, repeats: [true; 2] }), full: 0, work: 0, prints, spans, deep: 0.0, place, base: p.base, clear: p.clear, metal: p.metal, rough: p.rough, glow: p.glow, low, high }
                })
                .collect();
            if let Some(files) = files {
                models.push(Model::keep(files, hash, self.clear, &pieces, &own, before.less(room)));
            }
            let pieces = put(&pieces);
            prints.extend(own);
            return Ok(pieces);
        }
        let mesh = self.mesh(read, Fine::FULL)?;
        if mesh.index.is_empty() {
            return Err(invalid("nothing of it can be drawn: its outline encloses no area"));
        }
        let sheet = self.sheet.as_ref().map(|s| (s.columns, s.rows));
        // A sheet is many pictures, each of them small.
        let kind = sheet.map_or(Kind::Alone, |(columns, rows)| Kind::Cells(columns, rows));
        let print = match &self.picture {
            None => None,
            Some(hash) => Some(match prints.iter().position(|p| (&p.file, p.kind) == (hash, kind)) {
                Some(there) => there,
                None => {
                    let bytes = read(hash)?;
                    let whole = glb::measured(&bytes).ok_or_else(|| invalid("its picture is not a usable PNG image of at most 8192 pixels a side"))?;
                    prints.push(Print::new(hash, &bytes, 0..bytes.len(), kind, whole, files));
                    prints.len() - 1
                }
            }),
        };
        let whole = print.map_or((1, 1), |k| prints[k].whole);
        let cells = if let (Some(_), Some((columns, rows))) = (print, sheet) { glb::cells(whole, columns, rows).1 } else { WHOLE };
        room.pieces = room.pieces.checked_sub(1).ok_or_else(|| invalid("the scene has more than 1000 pieces with it"))?;
        let (place, low, high) = stood(&mesh, self.outline.is_some());
        // One pixel of the picture, or of the cell that lies there.
        let (across, down) = sheet.map_or((whole.0 as f64, whole.1 as f64), |(columns, rows)| (whole.0 as f64 / columns as f64, whole.1 as f64 / rows as f64));
        let round = self.profile.is_some() || matches!(self.shape, Some(Solid::Ball | Solid::Cylinder));
        let span = match (self.wrap, round) {
            (true, _) => prints::stretched(&mesh, (across, down), true),
            // It lies as it is seen from the front, and is drawn out where the surface turns away: seen from the side
            // it is up to so many times as long.
            (_, true) => 4.0 * ((high[0] - low[0]) / across).max((high[1] - low[1]) / down),
            _ => {
                let [wide, tall] = self.face(low, high);
                (wide / across).max(tall / down)
            }
        };
        let made = (&self.word, &self.font, &self.outline, &self.profile, &self.shape, self.size, self.depth, self.round, self.corner, &self.picture, self.wrap, &sheet, self.copies.is_some(), self.side, self.clear);
        // Its triangles follow once it is known how large it is seen: see [`fitted`].
        let shape = Shape { key: serde_json::to_string(&made).expect("it serialises"), mesh: Default::default(), pics: Default::default(), passing: false, cells, repeats: if self.clear { [self.wrap, false] } else { [true; 2] } };
        Ok(vec![Piece { material: String::new(), shape: Arc::new(shape), full: (mesh.index.len() / 3).max(mesh.before).max(SHARP), work: mesh.work, prints: [print, None, None, None], spans: [span, 0.0, 0.0, 0.0], deep: if round || self.side.is_some() { 0.0 } else { high[2] - low[2] }, place, base: [0.7, 0.7, 0.7, 1.0], clear: Some(draw::Clear::EVEN), metal: 0.0, rough: 0.4, glow: [0.0; 3], low, high }])
    }
}

#[cfg(test)]
mod tests;
