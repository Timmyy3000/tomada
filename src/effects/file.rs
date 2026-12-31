//! The effect file: WGSL whose first comment, `/* tomada effect { … } */`,
//! holds a manifest in JSON. The whole file is its own identity: its SHA-256
//! names one exact version for good.

use serde::{Deserialize, Serialize};

use super::check::{self, Guard};
use super::types::{Name, ParamValue, Rgb};
use super::{apart, MAX_PARAMS, MAX_PASSES, MAX_SOURCE_BYTES};
use crate::contract::{Code, Error, Result};
use crate::state::sha256_hex;

const OPENING: &str = "/* tomada effect";

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// One picture in, one out.
    Filter,
    /// Two pictures and a progress.
    Transition,
    /// No picture in. What it draws is laid over what it is put on.
    Generator,
    /// No picture at all: a sound that is made, and what an effect does to one. See [`crate::sounds`].
    Sound,
    /// An effect on the sound of a clip.
    SoundEffect,
}

/// What the effect reads besides its parameters. Only what is named here is
/// there for the code to use.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    Picture,
    /// Everything drawn below the clip.
    Backdrop,
    Time,
    Seed,
    /// Where the camera of a 3D scene is, which the effect is told to follow.
    Camera,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum PassSize {
    #[default]
    Full,
    Half,
    Quarter,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Pass {
    /// The function that draws it.
    pub function: String,
    #[serde(default)]
    pub size: PassSize,
}

fn passes() -> Vec<Pass> {
    vec![Pass {
        function: "effect".into(),
        size: PassSize::Full,
    }]
}

/// One control of an effect. `label` is what a person reads.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Param {
    Number {
        name: String,
        label: String,
        unit: String,
        min: f64,
        max: f64,
        default: f64,
    },
    #[serde(alias = "colour")]
    Color {
        name: String,
        label: String,
        default: Rgb,
    },
    /// `x` and `y` each from `min` to `max`.
    Point {
        name: String,
        label: String,
        unit: String,
        min: f64,
        max: f64,
        default: PointAt,
    },
    Toggle {
        name: String,
        label: String,
        default: bool,
    },
    Choice {
        name: String,
        label: String,
        choices: Vec<String>,
        default: String,
    },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PointAt {
    pub x: f64,
    pub y: f64,
}

impl Param {
    pub fn name(&self) -> &str {
        match self {
            Param::Number { name, .. } | Param::Color { name, .. } | Param::Point { name, .. } | Param::Toggle { name, .. } | Param::Choice { name, .. } => {
                name
            }
        }
    }

    fn label(&self) -> &str {
        match self {
            Param::Number { label, .. }
            | Param::Color { label, .. }
            | Param::Point { label, .. }
            | Param::Toggle { label, .. }
            | Param::Choice { label, .. } => label,
        }
    }

    pub fn default(&self) -> ParamValue {
        match self {
            Param::Number { default, .. } => ParamValue::Number(*default),
            Param::Color { default, .. } => ParamValue::Color(*default),
            Param::Point { default, .. } => ParamValue::Point { x: default.x, y: default.y },
            Param::Toggle { default, .. } => ParamValue::Toggle(*default),
            Param::Choice { default, .. } => ParamValue::Choice(default.clone()),
        }
    }

    /// Whether keys can set it.
    pub fn keyed(&self) -> bool {
        matches!(self, Param::Number { .. } | Param::Color { .. } | Param::Point { .. })
    }

    /// `value` as it may be stored: of this parameter's type, in its range,
    /// negative zero made zero. The error says what it takes.
    pub fn valid(&self, value: &ParamValue) -> std::result::Result<ParamValue, String> {
        let name = self.name();
        let shown = || serde_json::to_string(value).unwrap_or_default();
        let within = |v: f64, min: f64, max: f64| v.is_finite() && (min..=max).contains(&v);
        match (self, value) {
            (Param::Number { min, max, .. }, ParamValue::Number(v)) if within(*v, *min, *max) => Ok(ParamValue::Number(v + 0.0)),
            (Param::Number { min, max, unit, .. }, _) => Err(format!("{name} is a number from {min} to {max} ({unit}), not {}", shown())),
            (Param::Color { .. }, ParamValue::Color(c)) => Ok(ParamValue::Color(*c)),
            (Param::Color { .. }, _) => Err(format!("{name} is a colour written \"#rrggbb\", not {}", shown())),
            (Param::Point { min, max, .. }, ParamValue::Point { x, y }) if within(*x, *min, *max) && within(*y, *min, *max) => {
                Ok(ParamValue::Point { x: x + 0.0, y: y + 0.0 })
            }
            (Param::Point { min, max, unit, .. }, _) => Err(format!(
                "{name} is a point {{ \"x\", \"y\" }}, each from {min} to {max} ({unit}), not {}",
                shown()
            )),
            (Param::Toggle { .. }, ParamValue::Toggle(on)) => Ok(ParamValue::Toggle(*on)),
            (Param::Toggle { .. }, _) => Err(format!("{name} is true or false, not {}", shown())),
            (Param::Choice { choices, .. }, ParamValue::Choice(v)) if choices.contains(v) => Ok(value.clone()),
            (Param::Choice { choices, .. }, _) => Err(format!("{name} is one of {choices:?}, not {}", shown())),
        }
    }

    /// `value` kept inside what the parameter takes: an easing can run past
    /// its key.
    pub fn held(&self, value: ParamValue) -> ParamValue {
        match (self, value) {
            (Param::Number { min, max, .. }, ParamValue::Number(v)) => ParamValue::Number(v.clamp(*min, *max)),
            (Param::Point { min, max, .. }, ParamValue::Point { x, y }) => ParamValue::Point {
                x: x.clamp(*min, *max),
                y: y.clamp(*min, *max),
            },
            (Param::Color { .. }, ParamValue::Color(Rgb(c))) => ParamValue::Color(Rgb(c.map(|v| v.clamp(0.0, 255.0)))),
            (_, value) => value,
        }
    }

    /// The value as the shader is given it.
    pub fn slot(&self, value: &ParamValue) -> [f32; 4] {
        match (self, value) {
            (Param::Choice { choices, .. }, ParamValue::Choice(v)) => [choices.iter().position(|c| c == v).unwrap_or(0) as f32, 0.0, 0.0, 0.0],
            (_, ParamValue::Number(v)) => [*v as f32, 0.0, 0.0, 0.0],
            (_, ParamValue::Color(Rgb(c))) => [(c[0] / 255.0) as f32, (c[1] / 255.0) as f32, (c[2] / 255.0) as f32, 1.0],
            (_, ParamValue::Point { x, y }) => [*x as f32, *y as f32, 0.0, 0.0],
            (_, ParamValue::Toggle(on)) => [*on as u8 as f32, 0.0, 0.0, 0.0],
            (_, ParamValue::Choice(_)) => [0.0; 4],
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    pub description: String,
    pub use_when: String,
    pub fails_when: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub derived_from: Option<String>,
    pub kind: Kind,
    pub inputs: Vec<Input>,
    #[serde(default)]
    pub params: Vec<Param>,
    #[serde(default = "passes")]
    pub passes: Vec<Pass>,
    /// How far from the ink it draws, and reads what it draws from. Absent:
    /// anywhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach: Option<Reach>,
    /// How far a softened copy of the picture is blurred, a number or the
    /// name of one of the params. The code reads it with `soft(uv)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soft: Option<Reach>,
    /// On a clip: the picture is empty past its edge, and the effect draws
    /// there, as far as its reach.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub past_edge: bool,
    /// Of a generator: at how many places of each pixel it is asked, [`SAMPLES`] or one. A draft asks at one.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub samples: u32,
}

/// Places in a pixel, for a file that asks for smooth edges.
pub const SAMPLES: u32 = 4;

fn one() -> u32 {
    1
}
fn is_one(n: &u32) -> bool {
    *n == 1
}

/// A distance in the picture's own pixels.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Reach {
    Pixels(f64),
    /// As far as this parameter's value, a number or the larger side of a point.
    Param(String),
    /// These added up.
    Sum(Vec<Reach>),
}

impl Reach {
    pub fn pixels(&self, of: impl Fn(&str) -> f64 + Copy) -> f64 {
        match self {
            Reach::Pixels(v) => *v,
            Reach::Param(name) => of(name),
            Reach::Sum(all) => all.iter().map(|r| r.pixels(of)).sum(),
        }
    }

    fn valid(&self, m: &Manifest) -> Result<()> {
        match self {
            Reach::Pixels(v) if (0.0..=1024.0).contains(v) => Ok(()),
            Reach::Pixels(v) => Err(wrong(format!("reach is 0 to 1024 pixels, not {v}"))),
            Reach::Param(name) if matches!(m.param(name), Some(Param::Number { .. } | Param::Point { .. })) => Ok(()),
            Reach::Param(name) => Err(wrong(format!("reach names {name:?}, which is no number or point among the params"))),
            Reach::Sum(all) if !all.is_empty() && all.len() <= 8 && all.iter().all(|r| !matches!(r, Reach::Sum(_))) => all.iter().try_for_each(|r| r.valid(m)),
            Reach::Sum(_) => Err(wrong("a list in reach is 1 to 8 numbers and names of params")),
        }
    }
}

impl Manifest {
    pub fn param(&self, name: &str) -> Option<&Param> {
        self.params.iter().find(|p| p.name() == name)
    }

    pub fn takes(&self, input: Input) -> bool {
        self.inputs.contains(&input)
    }
}

/// An effect file that has passed every check.
#[derive(Debug)]
pub struct File {
    pub hash: String,
    pub source: String,
    pub manifest: Manifest,
    /// The author's code with Tomada's added, checked and ready to compile.
    pub module: wgpu::naga::Module,
    /// The most work one pixel can take. See [`super::MAX_WORK`].
    pub work: u64,
    /// The turns its loops may take together as they run, which the shader is
    /// given with the values.
    pub turns: u32,
    /// How many of its loops count them. Those that plainly end do not.
    pub counted: usize,
}

pub fn wrong(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidEffect, msg)
}

/// `line 3: what (its text)`.
pub fn at_line(source: &str, line: usize, what: &str) -> Error {
    let text: String = source.lines().nth(line.saturating_sub(1)).unwrap_or("").trim().chars().take(160).collect();
    wrong(if text.is_empty() {
        format!("line {line}: {what}")
    } else {
        format!("line {line}: {what}\n  {line} | {text}")
    })
}

/// The largest radius of a softened copy, in the picture's own pixels.
pub const MAX_SOFT: f64 = 192.0;

/// Names of effects the engine has or will have, and of the example.
const RESERVED: &[&str] = &[
    "blur",
    "dissolve",
    "template",
    "glow",
    "soft_shadow",
    "frosted_glass",
    "halftone",
    "block_wipe",
    "film_grain",
    "colour_adjust",
    "color_adjust",
];

fn snake(name: &str, longest: usize) -> bool {
    name.len() <= longest
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// The text as it is stored and hashed: line endings differ between systems
/// and editors, and change nothing.
pub fn normal(source: &str) -> String {
    source.strip_prefix('\u{feff}').unwrap_or(source).replace("\r\n", "\n")
}

impl File {
    /// Read and check an effect file. Whatever is wrong is told with the
    /// line it is on in the file.
    pub fn parse(source: &str) -> Result<File> {
        File::parse_as(normal(source), true, asked_guard(), true)
    }

    /// A file a project holds. It may have a name only Tomada takes: a
    /// built-in one, of this engine or of a later one.
    pub fn parse_stored(source: &str) -> Result<File> {
        File::parse_as(normal(source), false, asked_guard(), true)
    }

    /// Read here and now, without a helper: what the helper does.
    pub(super) fn parse_here(source: &str) -> Result<File> {
        File::parse_as(normal(source), false, asked_guard(), false)
    }

    /// The engine's own example, which keeps a name nobody else may take.
    pub(crate) fn parse_own(source: &str) -> Result<File> {
        File::parse_as(normal(source), false, Guard::Whole, false)
    }

    /// With the budget alone, to see that it is enough.
    #[cfg(test)]
    pub(crate) fn parse_on_a_budget(source: &str, turns: u32) -> Result<File> {
        File::parse_as(normal(source), false, Guard::Budget(turns), false)
    }

    fn parse_as(source: String, reserve: bool, guard: Guard, unseen: bool) -> Result<File> {
        if source.len() > MAX_SOURCE_BYTES {
            return Err(wrong(format!(
                "the file is {} bytes; an effect file is at most {MAX_SOURCE_BYTES}",
                source.len()
            )));
        }
        let manifest = manifest(&source)?;
        valid(&manifest, reserve)?;
        let hash = sha256_hex(source.as_bytes());
        if unseen {
            apart::try_out(&source, &hash)?;
        }
        let checked = check::check(&source, &manifest, guard)?;
        Ok(File {
            hash,
            source,
            manifest,
            module: checked.module,
            work: checked.work,
            turns: checked.turns,
            counted: checked.counted,
        })
    }
}

/// Every guard. Two tests ask for less, of a build that is never shipped: one
/// of what the time limit does when a loop has no end, and one of what is said
/// when a loop runs out of turns.
fn asked_guard() -> Guard {
    if cfg!(debug_assertions) {
        if std::env::var_os("TOMADA_TEST_UNBOUNDED_EFFECTS").is_some() {
            return Guard::None;
        }
        if let Some(turns) = std::env::var("TOMADA_TEST_EFFECT_TURNS").ok().and_then(|v| v.parse().ok()) {
            return Guard::Budget(turns);
        }
    }
    Guard::Whole
}

/// The manifest of a stored file, without looking at its code: enough to
/// check the values an edit gives it. Drawing it checks the rest.
pub fn stored_manifest(source: &str) -> Result<Manifest> {
    let m = manifest(source)?;
    valid(&m, false)?;
    Ok(m)
}

fn manifest(source: &str) -> Result<Manifest> {
    let start = source.len() - source.trim_start().len();
    let Some(rest) = source[start..].strip_prefix(OPENING) else {
        return Err(at_line(source, 1, "an effect file starts with its manifest in a comment: /* tomada effect { \"name\": … } */. effect_read with effect \"template\" returns a whole file to start from"));
    };
    let json = start + OPENING.len();
    let first_line = source[..json].matches('\n').count();
    let mut read = serde_json::Deserializer::from_str(rest).into_iter::<Manifest>();
    let manifest = match read.next() {
        Some(Ok(manifest)) => manifest,
        // serde_json counts lines from the start of what it was given.
        Some(Err(e)) => {
            let what = e.to_string();
            let what = what.rsplit_once(" at line ").map_or(what.as_str(), |(what, _)| what);
            return Err(at_line(source, first_line + e.line().max(1), &format!("the manifest: {what}")));
        }
        None => return Err(at_line(source, first_line + 1, "the manifest is empty")),
    };
    let after = json + read.byte_offset();
    if !source[after..].trim_start().starts_with("*/") {
        return Err(at_line(
            source,
            source[..after].matches('\n').count() + 1,
            "the comment must end, with */, right after the manifest",
        ));
    }
    Ok(manifest)
}

fn valid(m: &Manifest, reserve: bool) -> Result<()> {
    if !snake(&m.name, 48) {
        return Err(wrong(format!(
            "name {:?} must be 1 to 48 characters of a-z, 0-9 and '_', starting with a letter",
            m.name
        )));
    }
    if reserve && RESERVED.contains(&m.name.as_str()) {
        return Err(wrong(format!(
            "the name {:?} is Tomada's own; choose another, and say what this was made from in derived_from. Tomada keeps these names, some for effects it does not have yet: {}",
            m.name,
            RESERVED.join(", ")
        )));
    }
    if m.version.is_empty() || m.version.len() > 32 || !m.version.bytes().all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b)) {
        return Err(wrong(format!(
            "version {:?} must be 1 to 32 characters of a-z, A-Z, 0-9, '.' and '-', such as \"1.0.0\"",
            m.version
        )));
    }
    for (field, text) in [("description", &m.description), ("use_when", &m.use_when), ("fails_when", &m.fails_when)] {
        if text.trim().is_empty() || text.chars().count() > 600 {
            return Err(wrong(format!("{field} must be 1 to 600 characters")));
        }
    }
    if m.derived_from.as_ref().is_some_and(|d| d.trim().is_empty() || d.chars().count() > 200) {
        return Err(wrong("derived_from must be 1 to 200 characters, or left out"));
    }
    let unsupported = |what: &str| Err(Error::new(Code::Unsupported, format!("this engine cannot draw {what} yet")));
    match m.kind {
        Kind::Filter => {}
        Kind::Transition => {
            if m.takes(Input::Time) {
                return Err(wrong("a transition has no time; it reads progress, which runs from 0 to 1"));
            }
            if m.takes(Input::Camera) {
                return Err(wrong("a transition follows no camera"));
            }
            if m.reach.is_some() || m.soft.is_some() || m.past_edge {
                return Err(wrong("reach, soft and past_edge are for filters; a transition reads two whole frames"));
            }
        }
        Kind::Generator => {
            if m.takes(Input::Picture) {
                return Err(wrong("a generator reads no picture: take \"picture\" out of inputs, or make it a filter"));
            }
            if m.reach.is_some() || m.soft.is_some() || m.past_edge {
                return Err(wrong("reach, soft and past_edge are for filters; a generator draws everywhere from nothing"));
            }
        }
        Kind::Sound | Kind::SoundEffect => return Err(wrong("a sound is written as a sound file, which begins with /* tomada sound: see the guide's topic sounds")),
    }
    if m.samples != 1 && m.samples != SAMPLES {
        return Err(wrong(format!("samples is {SAMPLES}, for smooth lines and edges, or 1 when it is left out; not {}", m.samples)));
    }
    if m.samples != 1 && m.kind != Kind::Generator {
        return Err(wrong("samples is for generators: what a filter or a transition reads is smooth already"));
    }
    if m.takes(Input::Backdrop) {
        return unsupported("an effect that reads the backdrop");
    }
    if !m.takes(Input::Picture) && m.kind != Kind::Generator {
        return Err(wrong("an effect reads a picture: put \"picture\" in inputs"));
    }
    if m.inputs.iter().enumerate().any(|(i, input)| m.inputs[..i].contains(input)) {
        return Err(wrong("inputs names one thing twice"));
    }
    if !(1..=MAX_PASSES).contains(&m.passes.len()) {
        return Err(wrong(format!("an effect has 1 to {MAX_PASSES} passes, not {}", m.passes.len())));
    }
    if m.passes.len() > 1 || m.passes[0].size != PassSize::Full {
        return unsupported("an effect of more than one pass, or a pass smaller than full size");
    }
    if m.passes.iter().any(|p| !snake(&p.function, 48)) {
        return Err(wrong("a pass's function is a name of a-z, 0-9 and '_', such as \"effect\""));
    }
    if m.params.len() > MAX_PARAMS {
        return Err(wrong(format!("an effect has at most {MAX_PARAMS} params, not {}", m.params.len())));
    }
    for (i, p) in m.params.iter().enumerate() {
        let name = p.name();
        if !snake(name, 32) || Name::new(name).is_none() {
            return Err(wrong(format!(
                "param {name:?}: a name is 1 to 32 characters of a-z, 0-9 and '_', starting with a letter"
            )));
        }
        if wgpu::naga::keywords::wgsl::RESERVED.contains(&name) {
            return Err(wrong(format!("param {name:?}: WGSL keeps that word for itself; choose another name")));
        }
        if m.params[..i].iter().any(|o| o.name() == name) {
            return Err(wrong(format!("two params are named {name:?}")));
        }
        let short = |text: &str| !text.trim().is_empty() && text.chars().count() <= 60;
        if !short(p.label()) {
            return Err(wrong(format!("param {name:?}: label must be 1 to 60 characters")));
        }
        if let Param::Number { unit, min, max, .. } | Param::Point { unit, min, max, .. } = p {
            if !short(unit) {
                return Err(wrong(format!(
                    "param {name:?}: unit must be 1 to 60 characters, such as \"px\", \"degrees\" or \"fraction\""
                )));
            }
            if !(min.is_finite() && max.is_finite() && min < max && min.abs().max(max.abs()) <= 1e6) {
                return Err(wrong(format!("param {name:?}: min must be below max, both within a million of 0")));
            }
        }
        if let Param::Choice { choices, .. } = p {
            if !(2..=16).contains(&choices.len()) || choices.iter().any(|c| !snake(c, 32)) || choices.iter().enumerate().any(|(i, c)| choices[..i].contains(c))
            {
                return Err(wrong(format!("param {name:?}: choices are 2 to 16 different names of a-z, 0-9 and '_'")));
            }
        }
        p.valid(&p.default()).map_err(|e| wrong(format!("the default of param {name:?}: {e}")))?;
    }
    m.reach.iter().try_for_each(|r| r.valid(m))?;
    match &m.soft {
        None => {}
        Some(Reach::Pixels(v)) if (0.0..=MAX_SOFT).contains(v) => {}
        Some(Reach::Param(name)) if matches!(m.param(name), Some(Param::Number { min, max, .. }) if *min >= 0.0 && *max <= MAX_SOFT) => {}
        Some(_) => {
            return Err(wrong(format!(
                "soft is a number from 0 to {MAX_SOFT}, or the name of a number param that stays within that"
            )))
        }
    }
    if m.past_edge && m.reach.is_none() {
        return Err(wrong("past_edge needs reach, to know how far past the edge there is to draw"));
    }
    Ok(())
}
