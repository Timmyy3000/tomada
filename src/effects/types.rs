//! What the contract says about effects: how a clip names one, the values it
//! gives it, and what the effect tools answer.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::file::{Input, Kind, Param};

/// A short name of `a-z A-Z 0-9 - _`, 1 to 64 long, held in place so that
/// what carries one can be copied.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Name {
    len: u8,
    bytes: [u8; 64],
}

impl Name {
    /// `None` when `text` is not such a name.
    pub const fn new(text: &str) -> Option<Name> {
        Name::read(text, false)
    }

    /// `dot`: it may be in parts, as `cup.turn` is.
    const fn read(text: &str, dot: bool) -> Option<Name> {
        let from = text.as_bytes();
        if from.is_empty() || from.len() > 64 {
            return None;
        }
        let mut bytes = [0; 64];
        let mut i = 0;
        while i < from.len() {
            let b = from[i];
            if !(b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || (dot && b == b'.')) {
                return None;
            }
            bytes[i] = b;
            i += 1;
        }
        Some(Name { len: from.len() as u8, bytes })
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len as usize]).expect("a name is ASCII")
    }
}

impl std::fmt::Debug for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.as_str())
    }
}

impl Serialize for Name {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Name {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Name, D::Error> {
        let text = String::deserialize(d)?;
        Name::new(&text).ok_or_else(|| serde::de::Error::custom(format!("{text:?} is not a name: 1 to 64 characters of a-z, A-Z, 0-9, '-' or '_'")))
    }
}

/// Which effect: the engine's own `blur`, or one made from an effect file,
/// by the file's name. A request may give the file's hash as the name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectKind {
    Blur,
    File(Name),
}

impl EffectKind {
    pub fn as_str(&self) -> &str {
        match self {
            EffectKind::Blur => "blur",
            EffectKind::File(name) => name.as_str(),
        }
    }
}

impl Serialize for EffectKind {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for EffectKind {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<EffectKind, D::Error> {
        let name = Name::deserialize(d)?;
        Ok(if name.as_str() == "blur" { EffectKind::Blur } else { EffectKind::File(name) })
    }
}

/// A parameter of an effect that keys can set: `radius` of a blur, or a
/// number, colour or point of an effect file, by its name. Or a value of a 3D
/// scene, such as `cup.turn`.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(transparent)]
pub struct EffectParam(pub Name);

impl<'de> Deserialize<'de> for EffectParam {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<EffectParam, D::Error> {
        let text = String::deserialize(d)?;
        Name::read(&text, true).map(EffectParam).ok_or_else(|| serde::de::Error::custom(format!("{text:?} is not the name of a param: 1 to 64 characters of a-z, A-Z, 0-9, '-', '_' or, in a 3D scene, '.'")))
    }
}

impl EffectParam {
    /// `None` when `text` can't be the name of one.
    pub fn new(text: &str) -> Option<EffectParam> {
        Name::read(text, true).map(EffectParam)
    }

    #[allow(non_upper_case_globals)]
    pub const Radius: EffectParam = match Name::new("radius") {
        Some(name) => EffectParam(name),
        None => panic!("radius is a name"),
    };

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

/// An sRGB colour, each channel from 0 to 255. Written `#rrggbb`; between
/// two keys the channels take the fractions in between.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb(pub [f64; 3]);

impl Rgb {
    pub fn parse(text: &str) -> Option<Rgb> {
        crate::state::parse_color(text).map(|rgb| Rgb(rgb.map(f64::from)))
    }
}

impl std::fmt::Display for Rgb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [r, g, b] = self.0.map(|v| v.round().clamp(0.0, 255.0) as u8);
        write!(f, "#{r:02x}{g:02x}{b:02x}")
    }
}

impl Serialize for Rgb {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Rgb, D::Error> {
        let text = String::deserialize(d)?;
        Rgb::parse(&text).ok_or_else(|| serde::de::Error::custom(format!("{text:?} is not a colour written #rrggbb")))
    }
}

/// The value of one parameter of an effect file.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum ParamValue {
    Toggle(bool),
    Number(f64),
    Color(Rgb),
    Choice(String),
    Point { x: f64, y: f64 },
}

/// Values of an effect file's parameters, by name. A stored effect has every
/// one of them.
pub type EffectParams = BTreeMap<String, ParamValue>;

// ------------------------------------------------------------------ results

/// Where an effect comes from.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// Part of the engine.
    BuiltIn,
    /// A file in the `effects` folder of the workspace, not in the project
    /// until `effect_create` is given its path.
    Library,
    /// Stored in the project.
    Project,
}

/// What `effect_create` stored.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct EffectCreated {
    pub name: String,
    pub version: String,
    /// SHA-256 of the file as stored: this exact version.
    pub hash: String,
    /// True when the project already held these bytes.
    pub already: bool,
    /// The most work one pixel can take, in shader operations. See
    /// [`crate::effects::MAX_WORK`].
    pub work: u64,
    pub params: Vec<Param>,
    /// Clips and layers that still use another version of this name, which they keep
    /// until `update_effect` gives them this one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub older_in_use: Vec<EffectUse>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// One effect of one clip or layer, at the tip of `main`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct EffectUse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    /// A group, whose finished picture it is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The transition, which `id` names too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition: Option<String>,
    /// The scene of the film that it is in. Absent: the film itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence: Option<String>,
    pub id: String,
    pub hash: String,
}

/// One effect as `effect_list` shows it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct EffectInfo {
    pub name: String,
    pub origin: Origin,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_when: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fails_when: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub derived_from: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<Input>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<Param>,
    /// Library effects: the path to give `effect_create`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Project effects: whether this computer draws it. See `effect_allow`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed: Option<bool>,
    /// Clips and layers of the project that use this version, at the tip of `main`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub used_by: Vec<EffectUse>,
    /// Why the file cannot be used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct EffectList {
    pub effects: Vec<EffectInfo>,
}

/// An effect file as `effect_read` returns it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct EffectSource {
    #[serde(flatten)]
    pub info: EffectInfo,
    /// The whole file. Absent for `blur`, which the engine draws itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// What `effect_allow` let this computer draw.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct EffectsAllowed {
    /// Names and hashes newly allowed.
    pub allowed: Vec<AllowedEffect>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AllowedEffect {
    pub name: String,
    pub hash: String,
}

/// One picture of a contact strip and what is wrong with it, if anything.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct EffectCell {
    /// The row of the strip: `defaults`, `time` or a parameter's name.
    pub row: String,
    /// What the picture was drawn with, as its label says.
    pub label: String,
    /// The mean change from the picture before, in levels of 255.
    pub mean_change: f64,
    /// Every pixel is the same, or see-through.
    pub blank: bool,
    /// Pixels with a value that is not a number or is infinite. Drawn as 0.
    pub invalid_pixels: u64,
    /// Pixels whose loops did not end by themselves and were stopped. Drawn
    /// magenta.
    #[serde(default, skip_serializing_if = "no_pixels")]
    pub endless_pixels: u64,
    /// Pixels with a value outside 0 to 1, which drawing cuts off.
    pub clipped_pixels: u64,
    /// Pixels it drew farther from the ink than the file's `reach`, which a
    /// frame leaves out.
    #[serde(default, skip_serializing_if = "no_pixels")]
    pub cut_pixels: u64,
    /// Pixels that change when the picture is missing farther away than the
    /// file's `reach`, as it can be in a frame.
    #[serde(default, skip_serializing_if = "no_pixels")]
    pub misread_pixels: u64,
}

fn no_pixels(n: &u64) -> bool {
    *n == 0
}

/// What `effect_test` drew and measured.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct EffectTest {
    pub path: String,
    pub name: String,
    pub hash: String,
    /// Size of the pictures the effect drew, before they were made small.
    pub width: u32,
    pub height: u32,
    pub cells: Vec<EffectCell>,
    /// Milliseconds to draw the effect once at 1920 x 1080 with its
    /// defaults, on `adapter`: the best of a few tries, without upload and
    /// readback.
    pub ms_per_1080p_frame: f64,
    pub adapter: crate::contract::Adapter,
    /// Pictures drawn again in the opposite order were the same, bit for bit.
    pub order_independent: bool,
    /// What to look at first. Empty when nothing stood out.
    pub warnings: Vec<String>,
}
