//! When a text or vector layer is on screen and how it moves as a whole: its
//! own time, the point it scales and turns about, and its keyframes. The data,
//! its rules and the operations on it. [`crate::pose`] works out a frame.

use serde::{Deserialize, Serialize};

use crate::contract::{
    Animated, Code, Effect, EffectParam, Error, KeyValue, Keyframe, Keyframes, Layer, Op, Result, State, Time, MAX_LANE_KEYS, MAX_LAYER_KEYS, MAX_ROTATION, MAX_SCALE,
};
use crate::easing::valid_ease;
use crate::effects::stored;
use crate::state::{valid_key_time, valid_key_value, AssetCheck};

/// What a text or vector layer has besides its look and its motion. Every
/// field is left out of the stored layer while it has its default.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Staging {
    /// Timeline seconds at which the layer appears.
    #[serde(default = "zero", skip_serializing_if = "Time::is_zero")]
    pub start: Time,
    /// The moment its start hangs on: `start` is where that puts it. See
    /// [`crate::contract::Tie`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_on: Option<crate::contract::Tie>,
    /// How long it stays. Absent: to the end of the timeline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<Time>,
    /// The moment its end hangs on: `duration` is how long it stays until then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_on: Option<crate::contract::Tie>,
    /// The point the layer scales and turns about. Absent: its middle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
    /// The video track the layer is drawn below: over every clip on a lower
    /// track, and hidden like them by a clip that fills the canvas. Follows the
    /// track when `move_track` renumbers it. Absent: over every clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub below_track: Option<u32>,
    /// Left out of every picture. Kept in the project, and the timeline keeps
    /// its length.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Edits to the layer are refused until it is unlocked. Hide and lock can
    /// still be changed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// The group it is in, as a path. See [`crate::groups`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// How it is laid on what is below it, once it is drawn whole.
    #[serde(default, skip_serializing_if = "Blend::is_normal")]
    pub blend: Blend,
    /// What its position keys were measured from, to do it again, or the point of a 3D scene it holds on to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<Follow>,
    /// How long the shutter is open, in degrees of a frame: the keys that move
    /// the layer blur it. Absent: what the innermost group round it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shutter: Option<u32>,
    /// What is done to the layer's picture once it is drawn, in order: as on a
    /// clip, with the layer's box as the picture.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Effect>,
    /// Properties that take their values from keys, one lane each, in the
    /// order of [`Animated`]. A key's `at` counts seconds from the moment the
    /// layer appears.
    ///
    /// - `position` is in the units of the layer's `x` and `y`, and stands for
    ///   them: the layer goes where it would be with those.
    /// - `scale` 1 is the size the layer is placed at; a number, or `x` and `y`.
    /// - `rotation` is degrees clockwise.
    /// - `opacity` stands for the layer's `opacity`.
    /// - `color` stands for a text's `color`; `fill` and `stroke` for those of a drawing.
    /// - `effect` is a parameter of one of the layer's effects.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keyframes: Vec<Keyframes>,
    /// Whether it and its parts have more keys than an engine before contract 0.93.0 takes. The engine
    /// sets it. Such an engine would take a stored state with them for its own, and refuse only the
    /// edits of this layer: a field it doesn't know keeps it from that, and it answers `newer_format`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub many_keys: bool,
}

fn zero() -> Time {
    Time::ZERO
}

impl Default for Staging {
    fn default() -> Staging {
        Staging {
            start: Time::ZERO,
            start_on: None,
            duration: None,
            end_on: None,
            anchor: None,
            below_track: None,
            hidden: false,
            locked: false,
            group: None,
            blend: Blend::Normal,
            follow: None,
            shutter: None,
            effects: Vec::new(),
            keyframes: Vec::new(),
            many_keys: false,
        }
    }
}

/// A point of a clip's picture, as it is seen in one frame: `x` and `y` in
/// canvas pixels from the top left, `at` in timeline seconds. The layer keeps
/// the distance to it that it has then.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ClipPoint {
    pub clip: String,
    pub x: f64,
    pub y: f64,
    pub at: Time,
}

/// A point of a 3D scene, which the scene's camera takes along whatever holds on to it: see [`crate::hold`].
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ScenePoint {
    /// A layer made with `set_scene`.
    pub scene: String,
    pub at: [f64; 3],
    /// How many canvas pixels of what holds on are 1 in the scene. Left out in an edit, it is the one
    /// that leaves it the size it has when it first shows, and is stored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<f64>,
    /// It lies in the scene, turned so: degrees round x, y and z, as a part's. Without, it is a sign that always faces the viewer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn: Option<[f64; 3]>,
}

/// What a layer or a group goes along with, in one of two forms.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged, try_from = "FollowFields")]
pub enum Follow {
    /// Measured once, before the edit, and stored as position keys.
    Clip(ClipPoint),
    /// Worked out for every frame.
    Scene(ScenePoint),
}

/// The fields of both forms. One that is in neither is refused, also within a stored project:
/// what a later version adds must not get lost here.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FollowFields {
    clip: Option<String>,
    x: Option<f64>,
    y: Option<f64>,
    at: Option<serde_json::Value>,
    scene: Option<String>,
    unit: Option<f64>,
    turn: Option<[f64; 3]>,
}

impl TryFrom<FollowFields> for Follow {
    type Error = String;

    fn try_from(f: FollowFields) -> std::result::Result<Follow, String> {
        const FORMS: &str = "follow is either a point of a clip: clip, x, y and at, a time. Or a point of a 3D scene: scene, at, a point [x, y, z], and as needed unit, and turn, [x, y, z] in degrees, for one that lies there";
        let (of_clip, of_scene) = (f.clip.is_some() || f.x.is_some() || f.y.is_some(), f.scene.is_some() || f.unit.is_some() || f.turn.is_some());
        let wrong = |why: String| format!("{why}. {FORMS}");
        match (f, of_clip, of_scene) {
            (_, true, true) => Err(wrong("these fields don't belong together".into())),
            (FollowFields { clip: Some(clip), x: Some(x), y: Some(y), at: Some(at), .. }, ..) => {
                let at = serde_json::from_value(at).map_err(|e| wrong(format!("at: {e}")))?;
                Ok(Follow::Clip(ClipPoint { clip, x, y, at }))
            }
            (FollowFields { scene: Some(scene), at: Some(at), unit, turn, .. }, ..) => {
                let at = serde_json::from_value(at).map_err(|e| wrong(format!("at: {e}")))?;
                Ok(Follow::Scene(ScenePoint { scene, at, unit, turn }))
            }
            _ => Err(wrong("something is missing".into())),
        }
    }
}

/// How a layer's picture and what is below it come together, on the values as
/// they are stored, as other editors do.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[serde(rename_all = "snake_case")]
pub enum Blend {
    /// It covers what is below by its alpha.
    #[default]
    Normal,
    /// Its light is added: fire, sparks, glow. Black is nothing.
    Add,
    /// Added without ever passing white.
    Screen,
    /// It darkens what is below, as ink does. White is nothing.
    Multiply,
}

impl Blend {
    pub fn is_normal(&self) -> bool {
        *self == Blend::Normal
    }
}

/// A point of a layer as fractions of its box: (0, 0) is the top left corner,
/// (1, 1) the bottom right. The box is the line box of a text layer and the
/// viewBox of a vector layer, as `layer_inspect` gives it in `line_box`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Anchor {
    pub x: f64,
    pub y: f64,
}

impl Anchor {
    pub const MIDDLE: Anchor = Anchor { x: 0.5, y: 0.5 };
}

/// Latest start and longest duration, as for a motion.
const MAX_SECONDS: i64 = 86_400;
/// Farthest a layer or its position keys lie from the canvas corner.
pub(crate) const MAX_COORDINATE: f64 = 1.0e6;
/// Farthest an anchor lies outside its layer, in sizes of the layer.
const MAX_ANCHOR: f64 = 100.0;

impl Staging {
    /// Whether the layer has a time of its own.
    pub fn timed(&self) -> bool {
        !self.start.is_zero() || self.duration.is_some() || self.start_on.is_some() || self.end_on.is_some()
    }
}

impl Layer {
    /// `None` for a title, which stays as it is for the whole timeline.
    pub fn staging(&self) -> Option<&Staging> {
        match self {
            Layer::Title(_) => None,
            Layer::Text(t) => Some(&t.staging),
            Layer::Vector(v) => Some(&v.staging),
            Layer::Scene(s) => Some(&s.staging),
        }
    }

    pub fn staging_mut(&mut self) -> Option<&mut Staging> {
        match self {
            Layer::Title(_) => None,
            Layer::Text(t) => Some(&mut t.staging),
            Layer::Vector(v) => Some(&mut v.staging),
            Layer::Scene(s) => Some(&mut s.staging),
        }
    }

    fn motion_mut(&mut self) -> Option<&mut crate::contract::Motion> {
        match self {
            Layer::Title(_) | Layer::Scene(_) => None,
            Layer::Text(t) => t.motion.as_mut(),
            Layer::Vector(v) => v.motion.as_mut(),
        }
    }

    pub fn motion(&self) -> Option<&crate::contract::Motion> {
        match self {
            Layer::Title(_) | Layer::Scene(_) => None,
            Layer::Text(t) => t.motion.as_ref(),
            Layer::Vector(v) => v.motion.as_ref(),
        }
    }

    /// When the layer is on screen, in timeline seconds: its own time, or the
    /// one its motion gives. `None`: the whole timeline.
    pub fn time(&self) -> Option<(Time, Option<Time>)> {
        match (self.staging(), self.motion()) {
            (Some(s), _) if s.timed() => Some((s.start, s.duration)),
            (_, Some(m)) => Some((m.start, m.duration)),
            _ => None,
        }
    }
}

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

/// A key's value as a layer may hold it, negative zero made zero.
pub(crate) fn valid_value(property: Animated, value: KeyValue) -> Result<KeyValue> {
    let within = |name: &str, v: f64, lo: f64, hi: f64| {
        if v.is_finite() && (lo..=hi).contains(&v) {
            Ok(v + 0.0)
        } else {
            Err(invalid(format!("a layer's {name} key must be from {lo} to {hi}, not {v}")))
        }
    };
    let scale = |v: f64| within("scale", v, 0.0, MAX_SCALE);
    let place = |v: f64| within("position", v, -MAX_COORDINATE, MAX_COORDINATE);
    Ok(match (property, value) {
        (Animated::Position, KeyValue::Point { x, y }) => KeyValue::Point { x: place(x)?, y: place(y)? },
        (Animated::Position, _) => {
            return Err(invalid(
                "a position key is a point: { \"x\": .., \"y\": .. }, in the units of the layer's x and y",
            ))
        }
        (Animated::Scale, KeyValue::Number(v)) => KeyValue::Number(scale(v)?),
        (Animated::Scale, KeyValue::Point { x, y }) => KeyValue::Point { x: scale(x)?, y: scale(y)? },
        (Animated::Rotation, KeyValue::Number(v)) => KeyValue::Number(within("rotation", v, -MAX_ROTATION, MAX_ROTATION)?),
        (Animated::Opacity, KeyValue::Number(v)) => KeyValue::Number(within("opacity", v, 0.0, 1.0)?),
        (Animated::Mask, _) => return Err(no_mask()),
        (Animated::Number, KeyValue::Number(v)) => KeyValue::Number(within("number", v, -crate::telling::MAX_NUMBER, crate::telling::MAX_NUMBER)?),
        (Animated::Gain, _) => return Err(invalid("a layer makes no sound: keys of property gain are for an audio clip")),
        // What each of its values can be is the scene's to say: see `check`.
        (Animated::Scene, KeyValue::Number(v)) if v.is_finite() => KeyValue::Number(v + 0.0),
        (Animated::Scene, KeyValue::Space(v)) if v.iter().all(|v| v.is_finite()) => KeyValue::Space(v.map(|v| v + 0.0)),
        (Animated::Scene, KeyValue::Color(c)) => KeyValue::Color(c),
        (Animated::Scene, _) => return Err(invalid("a scene key is a number, three of them as [x, y, z], or a colour")),
        // Its range is the effect's to say: see `stored::valid` and `stored::checked`.
        (Animated::Effect, _) => valid_key_value(property, None, value)?,
        (Animated::Color | Animated::Fill | Animated::Stroke, KeyValue::Color(c)) => KeyValue::Color(c),
        (Animated::Color | Animated::Fill | Animated::Stroke, _) => return Err(invalid(format!("a {} key is a colour, #rrggbb", format!("{property:?}").to_lowercase()))),
        (Animated::Trim | Animated::Shape | Animated::Pose, _) => return Err(invalid("trim, shape and pose are of the parts of a vector layer: set them with set_keyframes, which takes part")),
        (_, KeyValue::Point { .. } | KeyValue::Color(_) | KeyValue::Space(_) | KeyValue::Name(_)) => return Err(invalid(format!("a {} key is a number", format!("{property:?}").to_lowercase()))),
    })
}

fn no_mask() -> Error {
    invalid("a layer has no mask to keyframe: its keys set position, scale, rotation, opacity and its effects")
}

/// A motion given with a time of its own to a layer that has one: the same
/// motion on the clock of that layer, and what was done, in words. Its `start`
/// is a delay after the layer appears, or, when it is the layer's own, nothing
/// new. `None`: there is nothing to do.
pub(crate) fn motion_within(state: &State, op: &Op) -> Result<Option<(Op, String)>> {
    let (id, own, motion) = match op {
        Op::SetMotion { layer, motion: Some(m) } => {
            let Some(s) = state.layers.iter().find(|l| l.id() == layer).and_then(Layer::staging).filter(|s| s.timed()) else { return Ok(None) };
            (layer.as_str(), (s.start, s.duration), m)
        }
        Op::AddText { id, start, duration, motion: Some(m), .. } | Op::AddVector { id, start, duration, motion: Some(m), .. } if !start.is_zero() || duration.is_some() => (id.as_deref().unwrap_or("new"), (*start, *duration), m),
        _ => return Ok(None),
    };
    // What cannot be meant is refused as it is.
    if (motion.start.is_zero() && motion.duration.is_none()) || motion.start.is_negative() {
        return Ok(None);
    }
    let mut out = motion.clone();
    let delay = if motion.start == own.0 { Time::ZERO } else { motion.start };
    (out.start, out.duration) = (Time::ZERO, None);
    let camera = out.camera.as_mut().map(|c| &mut c.scale);
    let channels = [&mut out.depth, &mut out.opacity, &mut out.squash, &mut out.tracking, &mut out.trim, &mut out.blur].into_iter().flatten().chain(camera);
    for track in channels.flat_map(|c| &mut c.tracks) {
        track.start = track.start.plus(delay)?;
    }
    let mut said = Vec::new();
    if !delay.is_zero() {
        said.push(format!("its start, {delay} s, was taken as a delay after the layer appears and added to the start of each track"));
    } else if !motion.start.is_zero() {
        said.push("its start is the layer's own, so it changes nothing".to_string());
    }
    if let Some(d) = motion.duration.filter(|d| own.1 != Some(*d)) {
        let stays = own.1.map_or("to the end of the timeline".to_string(), |own| format!("its own {own} s"));
        said.push(format!("its duration, {d} s, was left out: the layer stays {stays}, which set_layer changes"));
    }
    let mut made = op.clone();
    if let Op::SetMotion { motion, .. } | Op::AddText { motion, .. } | Op::AddVector { motion, .. } = &mut made {
        *motion = Some(out);
    }
    let note = if said.is_empty() { String::new() } else { format!("the motion of layer {id:?}: {}", said.join("; ")) };
    Ok(Some((made, note)))
}

/// Every lane of keys of a layer, and the part of a drawing it is of.
fn keys_of(layer: &Layer) -> Vec<(Option<&String>, &Keyframes)> {
    let own = layer.staging().into_iter().flat_map(|s| s.keyframes.iter().map(|l| (None, l)));
    let figure = if let Layer::Vector(v) = layer { v.figure.as_ref() } else { None };
    // What the whole of a figure goes through is told from the layer's own by its property.
    own.chain(figure.into_iter().flat_map(|f| f.lanes())).collect()
}

/// Take all keys off a layer.
pub(crate) fn take_keys(layer: &mut Layer) {
    if let Some(s) = layer.staging_mut() {
        s.keyframes.clear();
    }
    if let Layer::Vector(crate::contract::Vector { figure: Some(f), .. }) = layer {
        f.keyframes.clear();
        f.parts.values_mut().for_each(|p| p.keyframes.clear());
    }
}

/// Put the keys of `from` on a layer whose own were taken off.
fn put_keys(layer: &mut Layer, from: &Layer) {
    if let (Some(s), Some(from)) = (layer.staging_mut(), from.staging()) {
        s.keyframes.clone_from(&from.keyframes);
    }
    if let (Layer::Vector(crate::contract::Vector { figure: Some(f), .. }), Layer::Vector(crate::contract::Vector { figure: Some(from), .. })) = (layer, from) {
        f.keyframes.clone_from(&from.keyframes);
        for (name, part) in from.parts.iter().filter(|(_, p)| !p.keyframes.is_empty()) {
            f.parts.entry(name.clone()).or_default().keyframes.clone_from(&part.keyframes);
        }
    }
}

/// Whether an engine from before there could be so many refuses it. That one let a layer have
/// [`crate::contract::MAX_KEYS`] of its own and its parts as many again: a project with those has
/// to come to the state it was stored with.
fn many(layer: &Layer) -> bool {
    let own: usize = layer.staging().map_or(0, |s| s.keyframes.iter().map(|l| l.keys.len()).sum());
    let all: usize = keys_of(layer).iter().map(|(_, l)| l.keys.len()).sum();
    own.max(all - own) > crate::contract::MAX_KEYS
}

/// Say of each layer whether it has [`Staging::many_keys`], once an edit is made.
pub(crate) fn count_keys(state: &mut State) {
    for layer in &mut state.layers {
        let many = many(layer);
        if let Some(s) = layer.staging_mut() {
            s.many_keys = many;
        }
    }
}

/// The undo of an edit that `state` has behind it, without the keys of its layer where there are more
/// than a layer once held and the edit left them alone. All of them in the undo of each edit would
/// make the project grow by megabytes whenever something is hidden or moved.
pub(crate) fn lighter(state: &State, undo: Op) -> Op {
    let alone = |was: &Layer| many(was) && state.layers.iter().find(|l| l.id() == was.id()).is_some_and(|now| keys_of(now) == keys_of(was));
    match undo {
        Op::RestoreLayer { index, mut layer, keys_kept: false } if alone(&layer) => {
            take_keys(&mut layer);
            Op::RestoreLayer { index, layer, keys_kept: true }
        }
        undo => undo,
    }
}

/// The rules of a layer's staging, whatever made it. Pure: replay runs it too.
pub(crate) fn check(layer: &Layer) -> Result<()> {
    let (id, Some(s)) = (layer.id(), layer.staging()) else { return Ok(()) };
    crate::shutter::valid(s.shutter)?;
    if let Layer::Vector(crate::contract::Vector { figure: Some(f), .. }) = layer {
        crate::figure::sound(id, f)?;
    }
    let limit = Time::int(MAX_SECONDS);
    let fine = |t: Time| t.den() <= 1_000_000;
    if s.start.is_negative() || s.start > limit || !fine(s.start) {
        return Err(invalid(format!(
            "a layer's start must be between 0 and {MAX_SECONDS} seconds, as a fraction whose denominator is at most 1000000"
        )));
    }
    if s.duration.is_some_and(|d| !d.is_positive() || d > limit || !fine(d)) {
        return Err(invalid(format!("a layer's duration must be greater than 0 and at most {MAX_SECONDS} seconds, as a fraction whose denominator is at most 1000000; leave it out to keep the layer to the end of the timeline")));
    }
    if s.timed() && layer.motion().is_some_and(|m| !m.start.is_zero() || m.duration.is_some()) {
        return Err(invalid(format!("layer {id:?} has its own time on screen ({}), so its motion takes no start or duration: the motion's clock starts when the layer appears. Leave them out of the motion, and change the time with set_layer", span_text(s))));
    }
    if s.anchor.is_some_and(|a| ![a.x, a.y].iter().all(|v| v.is_finite() && v.abs() <= MAX_ANCHOR)) {
        return Err(invalid(format!(
            "an anchor is x and y as fractions of the layer's box, within ±{MAX_ANCHOR}: 0.5, 0.5 is its middle and 0, 0 its top left corner"
        )));
    }
    let counts = matches!(layer, Layer::Text(t) if t.number.is_some());
    if !counts && s.keyframes.iter().any(|l| l.property == Animated::Number) {
        return Err(invalid(format!("layer {id:?} has no number for keys of property number to count: give a text layer number and {} in its text. To take the number away, clear those keys first", crate::telling::NUMBER)));
    }
    if let Layer::Scene(l) = layer {
        if s.keyframes.iter().map(|k| k.keys.len()).sum::<usize>() <= MAX_LAYER_KEYS {
            l.scene.valid_with(&s.keyframes)?;
        }
    } else if s.keyframes.iter().any(|l| l.property == Animated::Scene) {
        return Err(invalid(format!("layer {id:?} is no 3D scene, and keys of property scene are for one")));
    }
    if s.keyframes.iter().any(|l| crate::ink::colours(l.property) && !matches!((layer, l.property), (Layer::Text(_), Animated::Color) | (Layer::Vector(_), Animated::Fill | Animated::Stroke))) {
        let what = match layer {
            Layer::Text(_) => "is text: its colour is property color",
            Layer::Scene(_) => "is a 3D scene: its colours are property scene, with param such as cup.color",
            _ => "is a drawing: its colours are property fill and property stroke, with part for one part of it",
        };
        return Err(invalid(format!("layer {id:?} {what}")));
    }
    if s.below_track.is_some_and(|t| t > crate::state::MAX_TRACK) {
        return Err(invalid(format!("below_track is a video track, 0 to {}", crate::state::MAX_TRACK)));
    }
    crate::groups::check_path(s.group.as_deref())?;
    stored::valid(&format!("layer {id:?}"), &s.effects, &s.keyframes)?;
    let mut sorted = s.keyframes.clone();
    stored::sort_lanes(&s.effects, &mut sorted);
    let mut total = 0;
    for (i, lane) in s.keyframes.iter().enumerate() {
        let of = Lane::of(id, s, lane.property, &lane.effect, &lane.param)?;
        if lane.keys.is_empty() || sorted[i] != *lane || s.keyframes[..i].iter().any(|o| of.is(o)) {
            return Err(invalid(format!(
                "the lanes of layer {id:?} must each have keys and be in order, one per property"
            )));
        }
        for (j, k) in lane.keys.iter().enumerate() {
            if valid_value(lane.property, k.value)? != k.value {
                return Err(invalid("a key's value has a negative zero; write it as zero"));
            }
            valid_ease(k.ease)?;
            if j > 0 && lane.keys[j - 1].at >= k.at {
                return Err(invalid(format!(
                    "the keys of a lane of layer {id:?} must be in order of time, never two at one time"
                )));
            }
        }
        if lane.keys.len() > MAX_LANE_KEYS {
            return Err(invalid(format!("one property of a layer holds at most {MAX_LANE_KEYS} keys, and this has {}", lane.keys.len())));
        }
        total += lane.keys.len();
    }
    if total > MAX_LAYER_KEYS {
        return Err(invalid(format!("a layer holds at most {MAX_LAYER_KEYS} keys")));
    }
    Ok(())
}

fn span_text(s: &Staging) -> String {
    match s.duration {
        Some(d) => format!("start {}, duration {d}", s.start),
        None => format!("start {}", s.start),
    }
}

/// What a keyframe op sets, without the layer it is on.
struct Lane {
    property: Animated,
    effect: Option<String>,
    param: Option<EffectParam>,
}

impl Lane {
    fn of(id: &str, s: &Staging, property: Animated, effect: &Option<String>, param: &Option<EffectParam>) -> Result<Lane> {
        match (property, effect, param) {
            (Animated::Effect, Some(e), Some(_)) if s.effects.iter().any(|o| &o.id == e) => {}
            (Animated::Effect, Some(e), Some(_)) => return Err(invalid(format!("layer {id:?} has no effect {e:?}"))),
            (Animated::Effect, ..) => return Err(invalid("an effect lane needs effect (the effect's id) and param")),
            (Animated::Mask, ..) => return Err(no_mask()),
            (Animated::Gain, ..) => return Err(invalid("a layer makes no sound: keys of property gain are for an audio clip")),
            (Animated::Scene, None, Some(_)) => {}
            (Animated::Scene, ..) => return Err(invalid("a scene lane needs param, such as camera.eye or cup.turn, and no effect")),
            (_, None, None) => {}
            _ => {
                return Err(invalid(
                    format!("effect and param name an effect's lane; leave them out for {property:?}").to_lowercase(),
                ))
            }
        }
        Ok(Lane {
            property,
            effect: effect.clone(),
            param: *param,
        })
    }

    fn is(&self, l: &Keyframes) -> bool {
        (l.property, &l.effect, l.param) == (self.property, &self.effect, self.param)
    }

    fn keys<'a>(&self, s: &'a mut Staging, id: &str) -> Result<&'a mut Vec<Keyframe>> {
        s.keyframes
            .iter_mut()
            .find(|l| self.is(l))
            .map(|l| &mut l.keys)
            .ok_or_else(|| invalid(format!("{:?} of layer {id:?} has no keys", self.property).to_lowercase()))
    }

    /// Store `keys` as the whole lane, or no lane when there are none.
    fn put(&self, s: &mut Staging, keys: Vec<Keyframe>) {
        s.keyframes.retain(|l| !self.is(l));
        if !keys.is_empty() {
            s.keyframes.push(Keyframes {
                property: self.property,
                effect: self.effect.clone(),
                param: self.param,
                keys,
            });
            stored::sort_lanes(&s.effects, &mut s.keyframes);
        }
    }

    fn set_op(&self, id: &str, k: Keyframe) -> Op {
        Op::SetKeyframe {
            clip: None,
            layer: Some(id.into()),
            property: self.property,
            effect: self.effect.clone(),
            param: self.param,
            at: k.at,
            value: Some(k.value),
            ease: Some(k.ease),
            on: k.on,
        }
    }

    fn set_all_op(&self, id: &str, keys: Vec<Keyframe>) -> Op {
        Op::SetKeyframes {
            clip: None,
            layer: Some(id.into()),
            property: self.property,
            effect: self.effect.clone(),
            param: self.param,
            keys,
            part: None,
            repeat: None,
        }
    }
}

/// When a layer and its motion begin and how long they stay, as stored.
pub(crate) type Times = ((Time, Option<Time>), Option<(Time, Option<Time>)>);

pub(crate) fn times(layer: &Layer) -> Option<Times> {
    let s = layer.staging()?;
    Some(((s.start, s.duration), layer.motion().map(|m| (m.start, m.duration))))
}

/// Put back what [`times`] gave.
pub(crate) fn put_times(layer: &mut Layer, (own, motion): Times) {
    if let (Some(m), Some(was)) = (layer.motion_mut(), motion) {
        (m.start, m.duration) = was;
    }
    if let Some(s) = layer.staging_mut() {
        (s.start, s.duration) = own;
    }
}

/// Give a layer a time of its own, in place of one its motion has.
pub(crate) fn retime(layer: &mut Layer, start: Time, duration: Option<Time>) {
    if let Some(m) = layer.motion_mut() {
        (m.start, m.duration) = (Time::ZERO, None);
    }
    let s = layer.staging_mut().expect("not a title");
    (s.start, s.duration) = (start, duration);
}

fn on_timeline(state: &State, what: &str) -> Result<()> {
    match &state.timeline {
        Some(_) => Ok(()),
        None => Err(invalid(format!("a layer's {what} a timeline, and this project has none. Create the project with frame_rate"))),
    }
}

/// The layer an op changes, changed on a copy and put back once it holds.
fn edit<T>(state: &mut State, id: &str, check: Option<&dyn AssetCheck>, change: impl FnOnce(&mut Layer) -> Result<T>) -> Result<(Layer, T)> {
    let i = crate::state::find(state, id)?;
    if state.layers[i].staging().is_none() {
        return Err(invalid(format!(
            "layer {id:?} is a title, which stays as it is for the whole timeline. Add the line with add_text to give it a time, keyframes or effects"
        )));
    }
    let mut layer = state.layers[i].clone();
    let made = change(&mut layer)?;
    self::check(&layer)?;
    if let (Some(check), Layer::Vector(v)) = (check, &layer) {
        check.place_vector(v, 1.0).map_err(|e| invalid(e.message))?;
    }
    if let (Some(check), Some(s)) = (check, layer.staging()) {
        stored::checked(&s.effects, &s.keyframes, check)?;
    }
    Ok((std::mem::replace(&mut state.layers[i], layer), made))
}

/// The lane an op names, on the layer as it is.
fn lane(state: &State, id: &str, property: Animated, effect: &Option<String>, param: &Option<EffectParam>) -> Result<Lane> {
    let none = Staging::default();
    let i = crate::state::find(state, id)?;
    // A title has none; `edit` says so.
    Lane::of(id, state.layers[i].staging().unwrap_or(&none), property, effect, param)
}

/// Where a new or moved key may be: from the moment the layer appears for as
/// long as it stays.
pub(crate) fn on_layer(layer: &Layer, at: Time) -> Result<()> {
    let stays = layer.time().and_then(|(_, duration)| duration);
    if at.is_negative() || stays.is_some_and(|d| at > d) {
        let until = stays.map_or("on".to_string(), |d| format!("to {d} s"));
        return Err(invalid(format!(
            "a key's time counts from the moment the layer appears, from 0 {until}; {at} s is not on layer {:?}",
            layer.id()
        )));
    }
    valid_key_time(at)
}

/// The same of a layer in the middle of an edit. Where one ends that hangs on a moment is not known
/// here: `moments::timed` has judged that.
fn on_layer_now(layer: &Layer, at: Time) -> Result<()> {
    if layer.staging().is_some_and(|s| s.end_on.is_some()) && !at.is_negative() {
        return valid_key_time(at);
    }
    on_layer(layer, at)
}

/// Apply `op` when it is one of a layer's: its stored form and its inverse.
/// `None`: it is some other op.
pub(crate) fn apply(state: &mut State, op: &Op, rev: i64, index_in_batch: usize, check: Option<&dyn AssetCheck>) -> Result<Option<(Op, Op)>> {
    let live = check.is_some();
    if let Op::SetKeyframe { layer: Some(id), .. } | Op::MoveKeyframe { layer: Some(id), .. } | Op::RemoveKeyframe { layer: Some(id), .. } | Op::ClearKeyframes { layer: Some(id), .. } | Op::SetKeyframes { layer: Some(id), .. } = op {
        // A title or a layer that is not there is told so first.
        if crate::state::find(state, id).is_ok_and(|i| state.layers[i].staging().is_some()) {
            on_timeline(state, "keyframes need")?;
        }
    }
    Ok(Some(match op {
        Op::SetLayer {
            layer: id,
            start,
            start_on,
            duration,
            end_on,
            anchor,
            below_track,
            hidden,
            locked,
            group,
            blend,
            follow,
            index,
        } => {
            if let Some(to) = index {
                let alone = Op::SetLayer { layer: id.clone(), start: None, start_on: None, duration: None, end_on: None, anchor: None, below_track: None, hidden: None, locked: None, group: None, blend: None, follow: None, index: Some(*to) };
                if *op != alone {
                    return Err(invalid("the place in the order is stored as an op of its own"));
                }
                let from = crate::state::find(state, id)?;
                if live && crate::groups::locked(state, &state.layers[from]) {
                    // Locked with a group, it is the group that has to be unlocked.
                    let own = state.layers[from].staging().is_some_and(|s| s.locked);
                    return Err(invalid(match crate::groups::of(&state.layers[from]) {
                        Some(group) if !own => format!("layer {id:?} is locked with its group {group:?}; unlock that first with set_group, or the group around it that is locked"),
                        _ => format!("layer {id:?} is locked; unlock it first with set_layer, locked false"),
                    }));
                }
                if *to >= state.layers.len() {
                    return Err(invalid(format!("index {to} is past the top of {} layers; the top is {}", state.layers.len(), state.layers.len() - 1)));
                }
                if from == *to {
                    return Err(invalid("set_layer changes nothing"));
                }
                let layer = state.layers.remove(from);
                state.layers.insert(*to, layer);
                let mut back = alone;
                if let Op::SetLayer { index, .. } = &mut back {
                    *index = Some(from);
                }
                return Ok(Some((op.clone(), back)));
            }
            if start.is_none() && start_on.is_none() && duration.is_none() && end_on.is_none() && anchor.is_none() && below_track.is_none() && hidden.is_none() && locked.is_none() && group.is_none() && blend.is_none() && follow.is_none() {
                return Err(invalid("set_layer needs start, duration, anchor, below_track, group, hidden, locked, index, blend or follow"));
            }
            let i = crate::state::find(state, id)?;
            if start.is_some() || start_on.is_some() || duration.is_some() || end_on.is_some() || below_track.is_some() {
                on_timeline(state, "start, duration and below_track need")?;
            }
            let (old, _) = edit(state, id, check, |layer| {
                if start.is_some() || duration.is_some() || matches!(end_on, Some(Some(_))) {
                    let (from, stays) = layer.time().unwrap_or((Time::ZERO, None));
                    let now = (start.unwrap_or(from), duration.unwrap_or(stays));
                    retime(layer, now.0, now.1);
                }
                if let Some(on) = start_on {
                    layer.staging_mut().expect("not a title").start_on = on.clone();
                }
                if let Some(on) = end_on {
                    layer.staging_mut().expect("not a title").end_on = on.clone();
                }
                if let Some(anchor) = anchor {
                    layer.staging_mut().expect("not a title").anchor = anchor.map(|a| Anchor { x: a.x + 0.0, y: a.y + 0.0 }).filter(|a| *a != Anchor::MIDDLE);
                }
                if let Some(track) = below_track {
                    layer.staging_mut().expect("not a title").below_track = *track;
                }
                let s = layer.staging_mut().expect("not a title");
                (s.hidden, s.locked) = (hidden.unwrap_or(s.hidden), locked.unwrap_or(s.locked));
                if let Some(group) = group {
                    s.group = group.clone();
                }
                s.blend = blend.unwrap_or(s.blend);
                if let Some(follow) = follow {
                    s.follow = follow.clone();
                }
                Ok(())
            })?;
            if live && follow.is_some() {
                let (was, now) = (old.staging().expect("not a title"), state.layers[i].staging().expect("not a title"));
                crate::hold::unmeasured(&format!("layer {id:?}"), &was.follow, &now.follow, &now.keyframes)?;
            }
            let mut op = op.clone();
            if let (Some(check), Some(point), Op::SetLayer { follow, .. }) = (check, crate::hold::of_layer(&state.layers[i]).filter(|_| follow.is_some()), &mut op) {
                let first = state.layers[i].time().map_or(Time::ZERO, |(start, _)| start);
                let whole = crate::hold::with_unit(state, point, &format!("layer {id:?}"), crate::groups::of(&state.layers[i]), first, |s, t| check.camera(s, t))?;
                let whole = Some(Follow::Scene(whole));
                *follow = Some(whole.clone());
                state.layers[i].staging_mut().expect("not a title").follow = whole;
            }
            if old == state.layers[i] {
                return Err(invalid("set_layer changes nothing"));
            }
            (
                op,
                Op::RestoreLayer {
                    index: i,
                    layer: Box::new(old),
                    keys_kept: false,
                },
            )
        }
        Op::RestoreLayer { index, layer, keys_kept } => {
            if live {
                return Err(invalid(
                    "restore_layer is what the engine stores to undo an edit; use set_layer, set_keyframes, or add_text and add_vector",
                ));
            }
            let held = state.layers.iter().position(|l| l.id() == layer.id());
            let mut layer = (**layer).clone();
            if *keys_kept {
                put_keys(&mut layer, held.map(|i| &state.layers[i]).ok_or_else(|| invalid("a layer that is gone has no keys to keep"))?);
            }
            self::check(&layer)?;
            let undo = match held {
                Some(i) => Op::RestoreLayer {
                    index: i,
                    layer: Box::new(std::mem::replace(&mut state.layers[i], layer)),
                    keys_kept: false,
                },
                None if *index <= state.layers.len() => {
                    state.layers.insert(*index, layer.clone());
                    Op::RemoveLayer { id: layer.id().to_string() }
                }
                None => return Err(invalid(format!("index {index} is past the top of {} layers", state.layers.len()))),
            };
            (op.clone(), undo)
        }
        Op::SetKeyframe {
            layer: Some(id),
            clip: None,
            property,
            effect,
            param,
            at,
            value,
            ease,
            on,
        } => {
            let lane = lane(state, id, *property, effect, param)?;
            let value = value.map(|v| valid_value(*property, v)).transpose()?;
            let (_, (new, was, all)) = edit(state, id, check, |layer| {
                let mut keys = lane.keys(layer.staging_mut().expect("not a title"), id).map(|k| k.clone()).unwrap_or_default();
                let all = keys.clone();
                let was = keys.iter().find(|k| k.at == *at).cloned();
                let new = match &was {
                    Some(_) if value.is_none() && ease.is_none() && on.is_none() => return Err(invalid("set_keyframe on a key that exists needs value or ease")),
                    Some(k) => Keyframe {
                        at: *at,
                        value: value.unwrap_or(k.value),
                        ease: ease.unwrap_or(k.ease),
                        on: on.clone().or_else(|| k.on.clone()),
                    },
                    None => {
                        let value = value.ok_or_else(|| invalid(format!("there is no key at {at} s; a new key needs a value")))?;
                        if live {
                            on_layer_now(layer, *at)?;
                        }
                        Keyframe {
                            at: *at,
                            value,
                            ease: ease.unwrap_or_default(),
                            on: on.clone(),
                        }
                    }
                };
                if was.as_ref() == Some(&new) {
                    return Err(invalid("set_keyframe changes nothing"));
                }
                keys.retain(|k| k.at != *at);
                keys.push(new.clone());
                keys.sort_by(|a, b| a.at.cmp(&b.at));
                lane.put(layer.staging_mut().expect("not a title"), keys);
                Ok((new, was, all))
            })?;
            let inverse = match was {
                // set_keyframe without a moment leaves a key on the one it has.
                Some(k) if k.on.is_none() && new.on.is_some() => lane.set_all_op(id, all),
                Some(k) => lane.set_op(id, k),
                None => Op::RemoveKeyframe {
                    clip: None,
                    layer: Some(id.clone()),
                    property: *property,
                    effect: effect.clone(),
                    param: *param,
                    at: *at,
                },
            };
            (lane.set_op(id, new), inverse)
        }
        Op::MoveKeyframe {
            layer: Some(id),
            clip: None,
            property,
            effect,
            param,
            from,
            to,
        } => {
            let lane = lane(state, id, *property, effect, param)?;
            if from == to {
                return Err(invalid("move_keyframe changes nothing"));
            }
            edit(state, id, check, |layer| {
                if live {
                    on_layer_now(layer, *to)?;
                }
                let keys = lane.keys(layer.staging_mut().expect("not a title"), id)?;
                if keys.iter().any(|k| k.at == *to) {
                    return Err(invalid(format!("there is a key at {to} s already; remove it first")));
                }
                keys.iter_mut()
                    .find(|k| k.at == *from)
                    .ok_or_else(|| invalid(format!("there is no key at {from} s")))?
                    .at = *to;
                keys.sort_by(|a, b| a.at.cmp(&b.at));
                Ok(())
            })?;
            let back = Op::MoveKeyframe {
                clip: None,
                layer: Some(id.clone()),
                property: *property,
                effect: effect.clone(),
                param: *param,
                from: *to,
                to: *from,
            };
            (op.clone(), back)
        }
        Op::RemoveKeyframe {
            layer: Some(id),
            clip: None,
            property,
            effect,
            param,
            at,
        } => {
            let lane = lane(state, id, *property, effect, param)?;
            let (_, gone) = edit(state, id, check, |layer| {
                let s = layer.staging_mut().expect("not a title");
                let mut keys = lane.keys(s, id)?.clone();
                let i = keys
                    .iter()
                    .position(|k| k.at == *at)
                    .ok_or_else(|| invalid(format!("there is no key at {at} s")))?;
                let gone = keys.remove(i);
                lane.put(s, keys);
                Ok(gone)
            })?;
            (op.clone(), lane.set_op(id, gone))
        }
        Op::ClearKeyframes {
            layer: Some(id),
            clip: None,
            property,
            effect,
            param,
        } => {
            let lane = lane(state, id, *property, effect, param)?;
            let (_, gone) = edit(state, id, check, |layer| {
                let s = layer.staging_mut().expect("not a title");
                let gone = std::mem::take(lane.keys(s, id)?);
                lane.put(s, Vec::new());
                Ok(gone)
            })?;
            (op.clone(), lane.set_all_op(id, gone))
        }
        Op::SetKeyframes {
            layer: Some(id),
            clip: None,
            property,
            effect,
            param,
            keys,
            part: _,
            repeat,
        } => {
            if repeat.is_some() {
                return Err(invalid("repeat is for the keys of a part or a pose"));
            }
            let lane = lane(state, id, *property, effect, param)?;
            if live {
                keys.iter().try_for_each(|k| valid_key_time(k.at))?;
            }
            let mut new = keys
                .iter()
                .map(|k| {
                    Ok(Keyframe {
                        value: valid_value(*property, k.value)?,
                        ..k.clone()
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            new.sort_by(|a, b| a.at.cmp(&b.at));
            apart(*property, &new)?;
            let (_, was) = edit(state, id, check, |layer| {
                let s = layer.staging_mut().expect("not a title");
                let was = lane.keys(s, id).map(std::mem::take).unwrap_or_default();
                if was == new {
                    return Err(invalid("set_keyframes changes nothing"));
                }
                lane.put(s, new.clone());
                Ok(was)
            })?;
            (lane.set_all_op(id, new), lane.set_all_op(id, was))
        }
        // A group's: see `groups::apply`.
        Op::AddEffect { group: Some(_), .. } | Op::UpdateEffect { group: Some(_), .. } | Op::RemoveEffect { group: Some(_), .. } => return Ok(None),
        Op::AddEffect {
            layer: Some(id), clip: None, ..
        }
        | Op::UpdateEffect {
            layer: Some(id), clip: None, ..
        }
        | Op::RemoveEffect {
            layer: Some(id), clip: None, ..
        } => {
            let i = crate::state::find(state, id)?;
            if state.layers[i].staging().is_some() {
                on_timeline(state, "effects need")?;
            }
            let (old, done) = edit(state, id, check, |layer| {
                let s = layer.staging_mut().expect("not a title");
                stored::apply(
                    &format!("layer {id:?}"),
                    &mut s.effects,
                    &mut s.keyframes,
                    op,
                    format!("fx-{rev}-{index_in_batch}"),
                    check,
                )
            })?;
            let inverse = Op::RestoreLayer {
                index: i,
                layer: Box::new(old),
                keys_kept: false,
            };
            (done, inverse)
        }
        Op::AddEffect { clip, layer, .. } | Op::UpdateEffect { clip, layer, .. } | Op::RemoveEffect { clip, layer, .. } => {
            return match (clip, layer) {
                (Some(_), None) => Ok(None),
                (Some(_), Some(_)) => Err(invalid("an effect op is for a clip or a layer, not both")),
                _ => Err(invalid("an effect op needs clip (a video clip), layer (a text or vector layer) or group (all of it as one picture)")),
            }
        }
        Op::SetKeyframe { clip, layer, .. }
        | Op::MoveKeyframe { clip, layer, .. }
        | Op::RemoveKeyframe { clip, layer, .. }
        | Op::ClearKeyframes { clip, layer, .. }
        | Op::SetKeyframes { clip, layer, .. } => {
            return match (clip, layer) {
                (Some(_), None) => Ok(None),
                (Some(_), Some(_)) => Err(invalid("a keyframe op is for a clip or a layer, not both")),
                _ => Err(invalid("a keyframe op needs clip (a video clip) or layer (a text or vector layer)")),
            }
        }
        _ => return Ok(None),
    }))
}

/// Refuses keys in order of time of which two are at one.
pub(crate) fn apart(property: Animated, keys: &[Keyframe]) -> Result<()> {
    match keys.windows(2).find(|w| w[0].at == w[1].at) {
        Some(two) => Err(invalid(format!("two {} keys at one time, {} s", format!("{property:?}").to_lowercase(), two[0].at))),
        None => Ok(()),
    }
}

/// The values of a layer's position keys, in order.
pub(crate) fn positions(layer: &Layer) -> Vec<KeyValue> {
    lane_of_positions(layer).map(|l| l.keys.iter().map(|k| k.value).collect()).unwrap_or_default()
}

fn lane_of_positions(layer: &Layer) -> Option<&Keyframes> {
    layer.staging()?.keyframes.iter().find(|l| l.property == Animated::Position)
}

/// Move every position key with the layer, for a canvas that grows round it.
pub(crate) fn shift_positions(layer: &mut Layer, dx: f64, dy: f64) {
    for k in position_keys(layer) {
        if let KeyValue::Point { x, y } = &mut k.value {
            (*x, *y) = (*x + dx, *y + dy);
        }
    }
}

/// Put back what [`positions`] gave.
pub(crate) fn put_positions(layer: &mut Layer, values: &[KeyValue]) {
    for (k, value) in position_keys(layer).zip(values) {
        k.value = *value;
    }
}

fn position_keys(layer: &mut Layer) -> impl Iterator<Item = &mut Keyframe> {
    layer
        .staging_mut()
        .into_iter()
        .flat_map(|s| &mut s.keyframes)
        .filter(|l| l.property == Animated::Position)
        .flat_map(|l| &mut l.keys)
}

/// The largest scale a layer's keys ask for, to judge its outlines by.
pub(crate) fn largest_scale(s: &Staging) -> f64 {
    largest_of(&s.keyframes)
}

/// The same of one stack of lanes, on the way from key to key too: an easing
/// may run past its key.
pub(crate) fn largest_of(lanes: &[Keyframes]) -> f64 {
    let both = |v: KeyValue| match v {
        KeyValue::Number(v) => (v, v),
        KeyValue::Point { x, y } => (x, y),
        KeyValue::Color(_) | KeyValue::Space(_) | KeyValue::Name(_) => (1.0, 1.0),
    };
    let mut most = 1.0f64;
    for lane in lanes.iter().filter(|l| l.property == Animated::Scale) {
        lane.keys.iter().for_each(|k| most = most.max(both(k.value).0).max(both(k.value).1));
        for pair in lane.keys.windows(2) {
            let (low, high) = crate::easing::reach(pair[1].ease);
            let (from, to) = (both(pair[0].value), both(pair[1].value));
            for (from, to) in [(from.0, to.0), (from.1, to.1)] {
                most = most.max(from + (to - from) * low).max(from + (to - from) * high);
            }
        }
    }
    // More is never drawn: see [`crate::pose`].
    most.min(MAX_SCALE)
}
