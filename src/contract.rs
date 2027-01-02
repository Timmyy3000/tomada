//! The versioned contract: every operation the engine accepts and every result
//! it returns. The SDK (`Workspace`) and the MCP service both speak exactly
//! these types; MCP is a transport over `Workspace::execute`.

use serde::{Deserialize, Serialize};

pub use crate::effects::types::*;
pub use crate::time::Time;

/// Version of this contract, independent of the crate version.
pub const CONTRACT_VERSION: &str = "0.999.0";

// ------------------------------------------------------------------ errors

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    /// `expected_revision` is not the project head. Read the head and retry.
    StaleRevision,
    /// An operation in the batch is invalid. Nothing was committed.
    InvalidOp,
    /// The same `batch_id` was committed earlier with different content.
    BatchConflict,
    NothingToUndo,
    /// No undo is waiting to be taken back: there never was one, each has
    /// been redone, or an edit has been made since.
    NothingToRedo,
    NotFound,
    /// A path leaves the workspace root or would replace something unsafe.
    UnsafePath,
    InvalidRequest,
    /// The project file failed verification.
    Corrupt,
    /// The project file holds something this engine does not know and was
    /// last written by a newer one. The file is sound; a newer engine opens it.
    NewerFormat,
    Io,
    Render,
    /// The computer has no memory left, for the engine or for FFmpeg. Nothing
    /// was kept; the same call works once there is room.
    OutOfMemory,
    /// The graphics card has too little free memory to draw a frame, often
    /// because another program fills it. Nothing was kept; the same call
    /// works once there is room.
    GpuMemory,
    /// The graphics card stopped, was reset or was taken away during the
    /// call. Nothing was kept; the next call starts it again.
    GpuLost,
    /// FFmpeg is missing or could not read or write a media file.
    Media,
    /// The input uses something this build does not draw, such as an SVG
    /// stroke or gradient. The message names it. Nothing was changed.
    Unsupported,
    /// The call was cancelled before it finished. Any file it had started
    /// was removed; nothing else changed.
    Cancelled,
    /// The disk has too little free space for what the call would write.
    /// The message says how much it needs. Nothing was left behind.
    NoSpace,
    /// An effect file is not one this engine takes. The message gives the
    /// line in the file. Nothing was stored.
    InvalidEffect,
    /// The project has an effect file made on another computer that this one
    /// has not been told to draw, or is asked to create again. Only the
    /// person can say so: in the app, or through `effect_allow`.
    EffectNotAllowed,
    /// An effect file took longer than a frame may, or the graphics card
    /// stopped while drawing it. It is not drawn again until `effect_test`
    /// draws it or the engine starts anew.
    EffectFailed,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Error {
    pub code: Code,
    pub message: String,
    /// Set on `stale_revision`: the branch tip to pass next time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_revision: Option<i64>,
}

impl Error {
    pub fn new(code: Code, message: impl Into<String>) -> Error {
        Error { code, message: message.into(), head_revision: None }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

// ------------------------------------------------------------------ project state

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    /// `x` is the start of the advance line.
    #[default]
    Left,
    /// `x` is the middle of the advance line (not of the ink).
    Center,
    Right,
}

/// A single-line title. `x`, `y` position the baseline in canvas pixels,
/// origin top-left, y down.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Title {
    pub id: String,
    pub text: String,
    /// SHA-256 of an embedded font asset.
    pub font: String,
    pub size_px: f64,
    pub x: f64,
    pub y: f64,
    pub align: Align,
    /// `#rrggbb`, sRGB.
    pub color: String,
    pub opacity: f64,
    /// Extra space between letters, in pixels.
    pub tracking_px: f64,
}

/// Base direction of a line of text.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// From the first strongly directional character (Unicode rule P2/P3).
    #[default]
    Auto,
    Ltr,
    Rtl,
}

/// A named, half-open range of characters in a text layer: `start .. end`,
/// counted in Unicode scalar values (code points). Both ends sit on
/// grapheme boundaries, so a range never splits an accented letter.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TextRange {
    pub id: String,
    pub start: u32,
    pub end: u32,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TextKind {
    #[default]
    Text,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum VectorKind {
    #[default]
    Vector,
}

/// The distance from one line of a text to the next, in times its size, when it says none.
pub const LINE_HEIGHT: f64 = 1.2;

/// One line of shaped text: bidirectional order, script runs, font fallback,
/// OpenType substitution and positioning. `x`, `y` position the baseline in
/// canvas pixels, origin top-left, y down.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Text {
    /// Always `text`. Tells this layer apart from a title and a vector.
    pub kind: TextKind,
    pub id: String,
    pub text: String,
    /// SHA-256 of an embedded font asset, tried first for every character.
    pub font: String,
    /// More font assets, tried in order for characters `font` cannot draw.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallback: Vec<String>,
    pub size_px: f64,
    pub x: f64,
    pub y: f64,
    /// Which point of the advance line sits at `x`. Physical, also for
    /// right-to-left text.
    pub align: Align,
    pub direction: Direction,
    /// `#rrggbb`, sRGB.
    pub color: String,
    pub opacity: f64,
    /// Extra space between clusters, in pixels. Any value other than 0 also
    /// turns optional ligatures off.
    pub tracking_px: f64,
    /// From one baseline to the next where the text has more than one line, in times `size_px`.
    /// Always there when it has more than one, and [`LINE_HEIGHT`] when none was given. `y` is the first
    /// baseline, and each line is aligned to `x`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_height: Option<f64>,
    /// Named character ranges, sorted by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ranges: Vec<TextRange>,
    /// How the line moves over time. Absent: it stays as laid out, for the
    /// whole timeline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<Motion>,
    /// A number in the text, where it says `{number}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<TextNumber>,
    /// When each word appears, in seconds from the moment the layer does: one
    /// for each word in the order they are read. The line is laid out whole, so
    /// nothing moves. Words past the last time appear with it. Empty: all are
    /// there from the start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub word_times: Vec<Time>,
    #[serde(flatten)]
    pub staging: Staging,
}

/// A number that stands in a text and can count, with keys of property
/// `number`. Its digits all take the same room, so that what is beside it
/// stands still.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct TextNumber {
    /// Digits after the point, 0 to 6.
    #[serde(default)]
    pub decimals: u32,
    /// What it is without keys.
    #[serde(default)]
    pub value: f64,
    /// What stands between its thousands. Absent: nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub separator: Option<Separator>,
}

/// What stands between groups of three digits. The decimals come after a
/// point, or after a comma when the point stands here.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Separator {
    /// `1,250.5`
    #[serde(rename = ",")]
    Comma,
    /// `1.250,5`
    #[serde(rename = ".")]
    Point,
    /// `1 250.5`, with a no-break space: it stays one word.
    #[serde(rename = " ")]
    Space,
}

// ------------------------------------------------------------------ motion

pub use crate::motion::Ease;

/// One timed change to a channel. It adds `amount · ease(p)`, where `p` runs
/// from 0 to 1 over `start .. start + duration`, delayed by `stagger` for
/// each element after the first. Times are seconds on the motion's own
/// clock, which starts at the motion's `start`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MotionTrack {
    pub amount: f64,
    pub start: Time,
    /// Zero makes a step at `start`.
    pub duration: Time,
    /// Extra delay per element: per cluster of a line, counted from the
    /// left, or per stroked path in paint order. May be negative. Ignored by
    /// channels that belong to the whole layer (tracking and camera scale).
    #[serde(default = "zero")]
    pub stagger: Time,
    pub ease: Ease,
}

/// A value over time: `base` plus every track, added in order.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MotionChannel {
    pub base: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<MotionTrack>,
}

/// The one cluster a camera looks at. Give exactly one of `range`, `text`
/// and `cluster`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct MotionTarget {
    /// A named range of the layer. It must cover exactly one cluster. The
    /// target then follows the range through edits to the wording.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<String>,
    /// The `nth` cluster (from zero, counted from the left) whose text is exactly this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nth: Option<u32>,
    /// The cluster at this position, counted from the left, from zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cluster: Option<u32>,
}

/// A zoom of the whole line about the centre of one cluster's resting ink.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MotionCamera {
    /// 1 is no zoom. Must stay above zero.
    pub scale: MotionChannel,
    pub target: MotionTarget,
}

/// Depth moves a cluster toward the vanishing point by `focal / (focal + depth)`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MotionProjection {
    pub vanish_x: f64,
    pub vanish_y: f64,
    pub focal: f64,
}

/// How a layer moves. A layer with a motion is on screen only for
/// `start .. start + duration`. A text layer takes `depth`, `opacity`,
/// `squash`, `tracking`, `projection` and `camera`; a vector layer takes
/// `trim`; both take `blur`. A channel left out keeps its resting value.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Motion {
    /// Timeline seconds at which the layer appears and the motion's clock reads zero.
    #[serde(default = "zero")]
    pub start: Time,
    /// How long the layer stays. Absent: to the end of the timeline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<Time>,
    /// Text: pixels behind the picture plane, per cluster. Rest is 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<MotionChannel>,
    /// Text: per cluster, clamped to 0..1 and multiplied by the layer's opacity. Rest is 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<MotionChannel>,
    /// Text: vertical scale of each cluster about the middle of its advance on the baseline. Rest is 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub squash: Option<MotionChannel>,
    /// Text: extra pixels between clusters, added to the layer's `tracking_px`.
    /// The line stays aligned as it widens. Rest is 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracking: Option<MotionChannel>,
    /// Text: the vanishing point for `depth`. Absent: the centre of the canvas, focal length 1000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projection: Option<MotionProjection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<MotionCamera>,
    /// Vector: the fraction of each stroked path's length that is drawn, from
    /// its start, clamped to 0..1. Rest is 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim: Option<MotionChannel>,
    /// Text and vector: a Gaussian blur of the whole layer, as the standard
    /// deviation in canvas pixels, from 0 to 64. Values below 0 count as 0.
    /// Rest is 0, which draws the layer exactly as without a blur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blur: Option<MotionChannel>,
}

/// A change to one path of a vector layer. An absent field leaves the path as
/// it is in the SVG.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PathEdit {
    pub path: String,
    /// Replacement SVG path data, in the path's own coordinates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub d: Option<String>,
    /// `#rrggbb` or `none`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
}

impl PathEdit {
    pub fn is_empty(&self) -> bool {
        self.d.is_none() && self.fill.is_none() && self.opacity.is_none()
    }
}

/// An imported SVG placed on the canvas. The SVG asset is never changed;
/// edits to its paths are kept here, by path id.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Vector {
    /// Always `vector`.
    pub kind: VectorKind,
    pub id: String,
    /// SHA-256 of an embedded SVG asset.
    pub svg: String,
    /// Canvas position of the top-left corner of the SVG's viewBox.
    pub x: f64,
    pub y: f64,
    /// Canvas pixels per viewBox unit.
    pub scale: f64,
    pub opacity: f64,
    /// Edited paths, sorted by path id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<PathEdit>,
    /// How the layer's strokes are drawn over time. Absent: it stays as placed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<Motion>,
    /// What its parts do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub figure: Option<crate::figure::Figure>,
    #[serde(flatten)]
    pub staging: Staging,
}

/// A 3D scene, seen by its camera through the whole canvas. A layer's keys of
/// position, scale, rotation and opacity move that picture as they do any other.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Scene {
    /// Always `scene`.
    pub kind: SceneKind,
    pub id: String,
    pub scene: crate::solid::Space,
    #[serde(flatten)]
    pub staging: Staging,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SceneKind {
    Scene,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LayerKind {
    Title,
    Text,
    Vector,
    Scene,
}

/// One layer. In JSON a title has no `kind` field (as in every M0 and M1
/// project); text and vector layers carry `kind`.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Layer {
    Title(Title),
    Text(Text),
    Vector(Vector),
    Scene(Scene),
}

impl Layer {
    pub fn id(&self) -> &str {
        match self {
            Layer::Title(t) => &t.id,
            Layer::Text(t) => &t.id,
            Layer::Vector(v) => &v.id,
            Layer::Scene(s) => &s.id,
        }
    }
    pub fn kind(&self) -> LayerKind {
        match self {
            Layer::Title(_) => LayerKind::Title,
            Layer::Text(_) => LayerKind::Text,
            Layer::Vector(_) => LayerKind::Vector,
            Layer::Scene(_) => LayerKind::Scene,
        }
    }
}

pub use crate::staging::{Anchor, Blend, Follow, Staging};
pub use crate::groups::{LayerAt, LayerGroup, LayerWas};

impl<'de> Deserialize<'de> for Layer {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Layer, D::Error> {
        use serde::de::Error as _;
        let value = serde_json::Value::deserialize(d)?;
        let layer = match value.get("kind").and_then(|k| k.as_str()) {
            None => serde_json::from_value(value).map(Layer::Title),
            Some("text") => serde_json::from_value(value).map(Layer::Text),
            Some("vector") => serde_json::from_value(value).map(Layer::Vector),
            Some("scene") => serde_json::from_value(value).map(Layer::Scene),
            Some(other) => return Err(D::Error::custom(format!("unknown layer kind {other:?}"))),
        };
        layer.map_err(D::Error::custom)
    }
}

/// The whole editable state at one revision. Its canonical JSON is hashed
/// into `state_hash`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct State {
    /// The project's display name, set with [`Op::SetProjectName`]. The file
    /// keeps its own name. Absent until one is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub canvas: Canvas,
    /// SHA-256 of an embedded image asset, stretched to the canvas.
    pub background: Option<String>,
    /// Paint order: first is lowest.
    pub layers: Vec<Layer>,
    /// Present when the project was created with a frame rate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline: Option<Timeline>,
    /// What is set on groups of layers, in order of path. See [`LayerGroup`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layer_groups: Vec<LayerGroup>,
    /// Names for times, in order of name. See [`Moment`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moments: Vec<Moment>,
    /// The scenes of the film, in the order they were made. See [`Sequence`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sequences: Vec<crate::sequence::Shared>,
}

pub use crate::sequence::Sequence;
pub use crate::moments::{Follows, Moment, Tie};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Stream {
    Video,
    Audio,
}

/// Whether [`Op::AddClip`] puts the sound of a file down with its picture.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(untagged)]
pub enum Sound {
    On(bool),
    /// On this audio track.
    Track(u32),
}

/// What becomes of the pitch of sound that is played faster or slower.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Pitch {
    /// It stays. Not built yet.
    Keep,
    /// Higher when faster and lower when slower, as from a tape.
    Follow,
}

/// What the sound of a clip does while [`Op::SetSpeed`] holds a frame of it.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HoldSound {
    /// It goes on under the held frame, and the picture is back in step after.
    On,
    /// It waits: what is behind moves, and there is silence meanwhile.
    Pause,
}

/// One stream of one media file placed on the timeline. It occupies the
/// half-open interval `start .. start + duration` and plays the source from
/// `source_in` at its own speed. Picture and sound are separate clips.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Clip {
    pub id: String,
    /// SHA-256 of an imported media file, or `sequence:<id>`: a scene of the
    /// film, see [`Sequence`].
    pub media: String,
    pub stream: Stream,
    /// Video: the highest track with a clip at a given time is on top. It
    /// fills the canvas and hides the tracks below unless it has a
    /// [`Transform`]. Audio: all heard tracks are summed; see [`AudioTrack`].
    pub track: u32,
    /// Timeline seconds.
    pub start: Time,
    /// Source seconds, on the media file's own clock.
    pub source_in: Time,
    pub duration: Time,
    /// Level changes over parts of an audio clip, sorted by `offset`. They
    /// never overlap.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gains: Vec<Gain>,
    /// Audio clips: the level of the whole clip in decibels, however it is
    /// later trimmed, cut or moved. 0, which is never stored, leaves every
    /// sample as it is. Not used while the clip has keys of
    /// [`Animated::Gain`]. See [`Op::SetClipGain`].
    #[serde(default, skip_serializing_if = "is_zero_db")]
    pub gain_db: f64,
    /// Audio clips: how long the clip takes to come up from silence at its
    /// start, and to go down to silence at its end. See [`Op::SetFade`].
    #[serde(default = "zero", skip_serializing_if = "Time::is_zero")]
    pub fade_in: Time,
    #[serde(default = "zero", skip_serializing_if = "Time::is_zero")]
    pub fade_out: Time,
    /// Audio clips whose source is not at the timeline's sample rate: the
    /// filter that converts it, by name and version (`"tomada-sinc 1"`). The
    /// engine sets it; a clip at the timeline's rate has none. It is part of
    /// the state, so a project always says how its sound was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resampler: Option<String>,
    /// Video clips: where and how the picture is drawn. Absent: it is
    /// centred on the canvas at the size its framing gives, opaque. See
    /// [`Op::SetTransform`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<Transform>,
    /// Video clips: how the picture is sized to the canvas. Absent:
    /// `stretch`, which is never stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub framing: Option<Framing>,
    /// Video clips: picture effects, applied in order to the picture as its
    /// framing sizes it, before the transform. See [`Effect`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Effect>,
    /// Properties that take their values from keys, one lane each, in the order of [`Animated`] and then of the effect stack. See
    /// [`Keyframes`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keyframes: Vec<Keyframes>,
    /// Video clips: which part of the picture shows. See [`Mask`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<Mask>,
    /// Video clips: the media is a picture that holds still, so the clip is as
    /// long as it is wanted and `source_in` stays 0. The engine sets it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub still: bool,
    /// Video clips: the media is a video with transparency, and it is drawn
    /// with it. The engine sets it when the clip is added. A clip from before
    /// contract 0.50.0 has it not, and stays the whole rectangle it was.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clear: bool,
    /// What the clips that belong together share, such as a picture and its
    /// sound: a new edit of one is one of each. Set by [`Op::AddClip`] with
    /// `sound` and by [`Op::LinkClips`], and never by itself. One that no
    /// other clip has says that this one was separated on purpose; none at all,
    /// that nobody ever asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// Seconds of the source for each second of the clip. Absent: 1, the
    /// source's own speed, which is never stored. Sound with a speed is
    /// higher or lower by as much, as from a tape. Below 0 it goes backwards from
    /// `source_in`, which is then the end of what it plays. 0 holds the frame at
    /// `source_in` for as long as the clip lasts. See [`Op::SetSpeed`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<Time>,
    /// Where it goes over to another speed, in order. `speed` is then the one
    /// before the first. Each part of a cut clip has them all, those outside it
    /// too, and with them exactly the frames and samples of the whole.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ramps: Vec<Ramp>,
    /// Video clips: how long the shutter is open, in degrees of a frame. The
    /// clip's own keys then blur it as they move it. Absent: no motion blur.
    /// See [`Op::SetShutter`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shutter: Option<u32>,
    /// The group it is in, a path as a layer's: a part of the film that is
    /// moved as one. See [`Op::GroupRange`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Audio clips: the sound that is made for it, which `media` then stands for
    /// instead of a file. See [`Op::SetSound`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<Made>,
}

/// A clip goes from the speed before it to another. In between the speed
/// follows `3x² - 2x³`, which begins and ends level: what the ramp covers of
/// the source is `duration` times half of both speeds together.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Ramp {
    /// Seconds after the clip's start. Below 0 where a cut took its beginning.
    pub at: Time,
    pub duration: Time,
    /// The speed from its end on.
    pub to: Time,
    /// The source time it begins at.
    pub from: Time,
}

pub use crate::mask::Mask;
pub use crate::sounds::Made;

/// A property of a clip, or of a text or vector layer, that keys can set.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Animated {
    /// `{ "x", "y" }`: [`Transform::x`] and [`Transform::y`] together.
    Position,
    Scale,
    Rotation,
    Opacity,
    /// A parameter of one effect of the clip, named by `effect` and `param`.
    Effect,
    /// A parameter of the clip's mask, named by `param`.
    Mask,
    /// The number in a text layer. See [`TextNumber`].
    Number,
    /// The level of an audio clip, in decibels between [`GAIN_DB`]: what
    /// [`Clip::gain_db`] is without keys. Between two keys it moves in
    /// decibels, and every sample takes the level at its own time.
    Gain,
    /// A value of a 3D scene, named by `param`: `camera.eye`, `cup.turn`. See [`crate::solid::Space::set`].
    Scene,
    /// Of a part: how much of its strokes is drawn, its shape by name, and the pose it is in.
    Trim,
    Shape,
    Pose,
    /// The colour of a text layer: what [`Text::color`] is without keys. Between
    /// two keys it goes through OKLab, as `fill` and `stroke` do: see [`crate::ink`].
    Color,
    /// The colour everything filled in a vector layer, or in a part of it, is
    /// filled with, in place of its own, a gradient included.
    Fill,
    /// The same of its strokes.
    Stroke,
}

/// How a value changes on its way into a key, over the progress `p` from 0
/// at the key before to 1 at this key.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub enum KeyEase {
    /// `p`
    #[default]
    Linear,
    /// `p²`
    EaseIn,
    /// `1 − (1 − p)²`
    EaseOut,
    /// `3p² − 2p³`
    Smooth,
    /// Runs about a tenth past the key's value, then comes back to it.
    Back,
    /// Swings past the key's value and back, less each time, and settles on it.
    Spring,
    /// The curve CSS calls `cubic-bezier(x1, y1, x2, y2)`: `x1` and `x2` from
    /// 0 to 1, `y1` and `y2` from -10 to 10.
    CubicBezier(f64, f64, f64, f64),
    /// Nothing changes until this key; there the value jumps to it.
    Hold,
    /// The other way round: from the key before on it is this key's value. What
    /// `hold` becomes in a clip that is turned to play backwards.
    Jump,
}

impl KeyEase {
    pub fn weight(self, p: f64) -> f64 {
        match self {
            KeyEase::Linear => p,
            KeyEase::EaseIn => p * p,
            KeyEase::EaseOut => 1.0 - (1.0 - p) * (1.0 - p),
            KeyEase::Smooth => p * p * (3.0 - 2.0 * p),
            KeyEase::Back => crate::easing::back(p),
            KeyEase::Spring => crate::easing::spring(p),
            KeyEase::CubicBezier(x1, y1, x2, y2) => crate::easing::cubic_bezier(x1, y1, x2, y2, p),
            KeyEase::Hold => f64::from(p >= 1.0),
            KeyEase::Jump => 1.0,
        }
    }

    /// Of a key's value and the one before it, the one that stands all the way
    /// between them, when nothing moves there. The key itself has its own.
    pub fn stands<T>(self, before: T, own: T) -> Option<T> {
        match self {
            KeyEase::Hold => Some(before),
            KeyEase::Jump => Some(own),
            _ => None,
        }
    }
}

/// A key's value: a number, a point for `position`, or whatever a parameter
/// of an effect file takes, which can also be a colour. A layer's `scale` takes
/// a number for both directions, or `x` and `y` apart.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(untagged)]
pub enum KeyValue {
    Number(f64),
    Point { x: f64, y: f64 },
    Color(Rgb),
    /// Three numbers, for a place or a turn in a 3D scene.
    Space([f64; 3]),
    /// A pose or a shape.
    Name(crate::figure::Name),
}

/// One key of a lane.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Keyframe {
    /// Seconds on the clip from its first frame, like a gain's `offset`, so
    /// a key stays on the same picture when the clip moves. Trimming the
    /// clip's start shifts its keys to keep them on their source frames; a
    /// key that ends up outside the clip is kept and still shapes the
    /// values inside it.
    pub at: Time,
    pub value: KeyValue,
    /// The easing into this key from the one before. A first key's is kept
    /// and unused. Left out, it is `linear`.
    #[serde(default)]
    pub ease: KeyEase,
    /// The moment it hangs on: `at` is where that puts it. See [`Tie`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<Tie>,
}

/// The keys of one property of a clip, sorted by `at`, never two at one
/// time. While a property has keys its static value (the transform field,
/// or the effect's parameter) is not used. Before the first key the
/// property holds the first key's value, after the last the last's; a frame
/// takes the value at its own time.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Keyframes {
    pub property: Animated,
    /// The effect's id, for `property: "effect"` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<String>,
    /// For `effect`, `mask` and `scene`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub param: Option<EffectParam>,
    pub keys: Vec<Keyframe>,
}

impl Keyframes {
    /// What it has at `at`, in the seconds of its keys.
    pub fn value_at(&self, at: Time) -> Result<KeyValue> {
        match crate::ink::colours(self.property) {
            true => crate::ink::colour_at(&self.keys, at).map(KeyValue::Color),
            false => crate::timeline::value_at(&self.keys, at),
        }
    }
}

/// Keys one clip or one group may hold in all its lanes.
pub const MAX_KEYS: usize = 4096;
/// Keys one property of a layer, or of one of its parts, may hold: a value for every frame of
/// ten minutes of film.
pub const MAX_LANE_KEYS: usize = 16_384;
/// Keys a layer may hold in its own lanes, and once more in those of its parts: a minute of
/// movement of 26 joints, three values each, at 24 a second is 112,320.
pub const MAX_LAYER_KEYS: usize = 131_072;

/// One effect in a video clip's stack. Its id is the clip's own name for it
/// and stays the same while it exists.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Effect {
    pub id: String,
    pub effect: EffectKind,
    /// An effect file: its SHA-256, the exact version this clip uses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    /// `blur`: canvas pixels at the size the clip's framing gives
    /// (transform scale 1), inside [`BLUR_RADIUS`]. A Gaussian with
    /// σ = radius / 3, with the picture's edge pixels repeated past its
    /// edge. Two blurs in one stack draw as one with σ = √(σ₁² + σ₂²).
    /// Absent for an effect file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    /// An effect file: the value of every one of its parameters.
    #[serde(default, skip_serializing_if = "EffectParams::is_empty")]
    pub params: EffectParams,
    /// An effect file that takes `camera`: the 3D scene, a layer, whose camera it is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<String>,
    /// Kept with its values and skipped when drawing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bypass: bool,
}

/// The radius a blur may have, in pixels.
pub const BLUR_RADIUS: (f64, f64) = (0.0, 100.0);
/// The most one clip's blurs may add up to, as one radius √(r₁² + r₂² + …),
/// bypassed ones included: σ 64, the widest the compositor draws.
pub const MAX_STACKED_BLUR: f64 = 192.0;
/// Effects one clip may hold.
pub const MAX_EFFECTS: usize = 32;

/// How a video clip's picture is sized to the canvas before any
/// [`Transform`]. In every case the picture is centred on the canvas.
///
/// - `stretch`: scaled to the canvas in each direction separately, so a
///   source of another shape is distorted. What every clip did before
///   framing existed, and what a clip without the field does.
/// - `fit`: scaled by one factor so that the whole picture is inside the
///   canvas and touches two of its edges. A source of another shape leaves
///   bars, where the video tracks below show, then the still background,
///   then black.
/// - `fill`: scaled by one factor so that the picture covers the canvas. A
///   source of another shape overflows two edges; what is outside the
///   canvas is not drawn.
///
/// When the source has the shape of the canvas the three are one picture.
/// Framing only sets the size a transform starts from: nothing is cut off
/// before the transform, only at the edge of the canvas after it.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Framing {
    Fit,
    Fill,
    Stretch,
}

impl Framing {
    /// The size in canvas pixels of a `width` x `height` source framed this
    /// way on `canvas`, before any transform.
    pub fn size(self, width: u32, height: u32, canvas: Canvas) -> (f64, f64) {
        let (cw, ch, w, h) = (canvas.width as f64, canvas.height as f64, width as f64, height as f64);
        // The same shape: every framing is the canvas, exactly.
        if width as u64 * canvas.height as u64 == height as u64 * canvas.width as u64 {
            return (cw, ch);
        }
        let by = match self {
            Framing::Stretch => return (cw, ch),
            Framing::Fit => (cw / w).min(ch / h),
            Framing::Fill => (cw / w).max(ch / h),
        };
        (w * by, h * by)
    }
}

/// Where a video clip's picture is drawn on the canvas, and how strongly.
///
/// Without one, the picture sits centred at the size its [`Framing`] gives:
/// the whole canvas unless the clip is framed `fit` or `fill`. A transform
/// starts from that picture: it is scaled by `scale` and turned by
/// `rotation` about its own centre, and its centre is put `x`, `y` pixels
/// from the centre of the canvas. `opacity` then mixes it over what is
/// below: the clips on lower video tracks, then the still background, then
/// black.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    /// Canvas pixels to the right of the canvas centre.
    #[serde(default)]
    pub x: f64,
    /// Canvas pixels below the canvas centre.
    #[serde(default)]
    pub y: f64,
    /// The same in both directions; 1 is the size the clip's framing gives.
    #[serde(default = "one")]
    pub scale: f64,
    /// Degrees clockwise.
    #[serde(default)]
    pub rotation: f64,
    /// 0 (not drawn) to 1 (hides what it covers).
    #[serde(default = "one")]
    pub opacity: f64,
}

/// A zoom of a video clip to a point or a box, for [`Op::SetTransform`].
///
/// The point is given where it is seen in the frame at `start`, in canvas
/// pixels from the top left. At `end` it is in the middle of the canvas, or as
/// near as it comes without the picture's edge showing: of a picture too small
/// to fill the canvas, without more of it cut off than needed.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Zoom {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    /// Instead of `x` and `y`: its middle is the point.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#box: Option<Rect>,
    /// How many times larger than in the frame at `start` the picture gets.
    /// With a box it can be left out: as large as the box still fits the canvas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<f64>,
    /// Timeline seconds, on the clip.
    pub start: Time,
    pub end: Time,
    /// The way from one to the other.
    #[serde(default = "smooth")]
    pub ease: KeyEase,
}

fn smooth() -> KeyEase {
    KeyEase::Smooth
}

/// Where a layer was, for the inverse of [`Op::SetCanvas`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LayerPlace {
    pub layer: String,
    pub x: f64,
    pub y: f64,
    /// A text motion's vanishing point, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vanish_x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vanish_y: Option<f64>,
    /// The values of its position keys, when it has any, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub positions: Vec<KeyValue>,
}

/// An audio clip's resampler, for [`Op::SetTimelineRates`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ClipResampler {
    pub clip: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resampler: Option<String>,
}

/// Largest and smallest `scale` of a [`Transform`].
pub const MAX_SCALE: f64 = 100.0;
pub const MIN_SCALE: f64 = 0.01;
/// Farthest a [`Transform`] puts a clip from the canvas centre, in pixels each way.
pub const MAX_OFFSET: f64 = 65536.0;
/// Most degrees of `rotation` either way.
pub const MAX_ROTATION: f64 = 36000.0;

impl Transform {
    pub const NONE: Transform = Transform { x: 0.0, y: 0.0, scale: 1.0, rotation: 0.0, opacity: 1.0 };
}

/// A change of level over part of an audio clip. It belongs to the clip and
/// moves with it. It covers the clip's seconds `offset .. offset + duration`
/// (end exclusive), which land on output samples by the rule clips follow:
/// the first sample at or after each instant.
///
/// Inside, every sample of the clip is multiplied by `10^(gain_db / 20)`.
/// With a `ramp`, the level moves there in a straight line of amplitude over
/// that long at the start and back over that long at the end; both ramps are
/// inside the interval, so no sample outside it changes.
/// The level is held at `gain_db` between the ramps; when the two ramps fill
/// the interval they meet before reaching it.
///
/// A clip that starts between samples plays, at each of its output samples,
/// the source sample at or before that instant.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Gain {
    pub id: String,
    /// Seconds from the start of the clip.
    pub offset: Time,
    pub duration: Time,
    /// Decibels, from -120 to 24. 0 changes nothing.
    pub gain_db: f64,
    #[serde(default = "zero", skip_serializing_if = "Time::is_zero")]
    pub ramp: Time,
    /// Seconds of the level change that lie before `offset` and after the
    /// end of the interval, outside this clip: a `split_clip` across a ramped
    /// change leaves one part in each clip, and each part keeps the shape of
    /// the whole, its ramps measured from the whole change's ends. 0 for a
    /// change that is whole. Only a change with a ramp has them.
    #[serde(default = "zero", skip_serializing_if = "Time::is_zero")]
    pub cut_before: Time,
    #[serde(default = "zero", skip_serializing_if = "Time::is_zero")]
    pub cut_after: Time,
}

/// Most level changes one clip holds.
pub const MAX_GAINS: usize = 256;
/// The range of `gain_db`.
pub const GAIN_DB: (f64, f64) = (-120.0, 24.0);

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Timeline {
    /// Output frames per second, exact (`"30"`, `"30000/1001"`).
    pub frame_rate: Time,
    /// Output samples per second. The mix is stereo.
    pub audio_rate: u32,
    /// Sorted by stream, track, start, id.
    pub clips: Vec<Clip>,
    /// What is set on audio tracks, sorted by track. A track with nothing
    /// set has no entry, and a timeline with none has no field at all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_tracks: Vec<AudioTrack>,
    /// What is set on video tracks, sorted by track, those with nothing set
    /// left out. See [`VideoTrack`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub video_tracks: Vec<VideoTrack>,
    /// The level of the whole mix in decibels, between [`GAIN_DB`]: the
    /// master fader. Applied to the sum of the heard tracks in every mix,
    /// render and export. 0, which is never stored, changes nothing. See
    /// [`Op::SetMasterGain`].
    #[serde(default, skip_serializing_if = "is_zero_db")]
    pub master_gain_db: f64,
    /// How long the finished piece should be, in seconds: a goal for agents
    /// and the app to read, set with [`Op::SetTargetDuration`]. It changes
    /// nothing that is drawn or heard: where the film ends elsewhere, the edit,
    /// `timeline_inspect` and the export say so. Absent until one is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_duration: Option<Time>,
    /// Transitions on cuts between video clips, in timeline order. See
    /// [`Transition`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transitions: Vec<Transition>,
    /// The caption track, when there is one. See [`Captions`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captions: Option<Captions>,
    /// The groups that move clips or have effects. Only in the state as it is
    /// drawn, from [`crate::footage::shown`]; never stored.
    #[serde(skip)]
    pub around: Vec<LayerGroup>,
    /// When each group with effects begins, what is hidden in it counted too:
    /// its effects read the time from there. Kept and left out as `around` is.
    #[serde(skip)]
    pub began: Vec<(String, Time)>,
    /// Where the scenes of the film lie whose clips and layers are among its
    /// own here. Only in the state as it is drawn, from
    /// [`crate::placed::seen`]; never stored.
    #[serde(skip)]
    pub placed: Vec<std::sync::Arc<crate::placed::Placed>>,
    /// The scenes whose sound its clips play, by id. As `placed`.
    #[serde(skip)]
    pub scenes: Vec<(String, std::sync::Arc<State>)>,
    /// How long the film is, where that can't be told from what is here. As `placed`.
    #[serde(skip)]
    pub lasts: Option<Time>,
}

/// The timeline's caption track: cues on timeline time, in time order and
/// never overlapping once an edit is done, drawn over everything else unless `hidden`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Captions {
    #[serde(default)]
    pub cues: Vec<Cue>,
    #[serde(default)]
    pub style: CaptionStyle,
    /// Kept, and left out of renders. Sidecar files still hold the cues.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Every cue edit, style edit and `set_captions` is refused until it is unlocked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// The audio track a transcription came from, and what it played then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<CaptionSource>,
}

/// One caption: shown from `start` (inclusive) to `end` (exclusive), in
/// timeline seconds.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Cue {
    /// Unique in the track. In `set_captions` a cue may leave it out, and
    /// takes one.
    #[serde(default)]
    pub id: String,
    pub start: Time,
    pub end: Time,
    /// What is shown. Line breaks (`\n`) are kept.
    pub text: String,
    /// What recognition heard, kept apart from corrections. Never shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heard: Option<String>,
    /// This cue's own style fields, over the track's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<CueStyle>,
    /// The group it is in, a path as a layer's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// When each of its words is spoken, in seconds from its start: one time
    /// for each word between white space. Absent: it does not know.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<Time>,
}

/// How captions look. Sizes are pixels at the canvas size.
/// A field that is absent or `null` has its default.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(from = "CueStyle")]
pub struct CaptionStyle {
    /// An imported font's media hash, drawn as it is. Absent: the bundled
    /// DM Sans at `weight`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// 400, 500, 600 or 700: the weight of the bundled DM Sans.
    pub weight: u16,
    pub size: f64,
    pub position: CaptionPosition,
    pub background: CaptionBackground,
    /// `#rrggbb` of the letters. Absent: white. An engine older than
    /// contract 0.50.0 has no such field, nor the two below.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// `#rrggbb` of the outline. Absent: black.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline_color: Option<String>,
    /// How far the outline reaches past the letters, in pixels. Absent or 0: no outline.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline_width: Option<f64>,
    /// Absent: every word looks the same all the time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look: Option<CaptionLook>,
    /// `#rrggbb` of the spoken word, or of the box it is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub highlight: Option<String>,
}

impl Default for CaptionStyle {
    fn default() -> CaptionStyle {
        CaptionStyle { font: None, weight: 600, size: 72.0, position: CaptionPosition::Bottom, background: CaptionBackground::None, color: None, outline_color: None, outline_width: None, look: None, highlight: None }
    }
}

impl From<CueStyle> for CaptionStyle {
    fn from(given: CueStyle) -> CaptionStyle {
        CaptionStyle::default().under(&given)
    }
}

impl CaptionStyle {
    /// This style with the fields that `own` has over it.
    pub fn under(&self, own: &CueStyle) -> CaptionStyle {
        CaptionStyle {
            font: own.font.clone().or_else(|| self.font.clone()),
            weight: own.weight.unwrap_or(self.weight),
            size: own.size.unwrap_or(self.size),
            position: own.position.unwrap_or(self.position),
            background: own.background.unwrap_or(self.background),
            color: own.color.clone().or_else(|| self.color.clone()),
            outline_color: own.outline_color.clone().or_else(|| self.outline_color.clone()),
            outline_width: own.outline_width.or(self.outline_width),
            look: own.look.or(self.look),
            highlight: own.highlight.clone().or_else(|| self.highlight.clone()),
        }
    }
}

/// A cue's own style: each field given replaces the track's.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct CueStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<CaptionPosition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<CaptionBackground>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline_color: Option<String>,
    /// 0 is no outline, also where the track has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline_width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<CaptionLook>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<String>,
}

/// A caption style field, as `set_caption_style` names one to clear.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum CaptionStyleField {
    Font,
    Weight,
    Size,
    Position,
    Background,
    Color,
    OutlineColor,
    OutlineWidth,
    Look,
    Highlight,
}

/// A field that may be absent (unchanged), `null` (cleared) or a value.
fn nullable<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(d: D) -> std::result::Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum CaptionPosition {
    Bottom,
    Middle,
    Top,
    /// Its middle, in canvas pixels. It is moved so far that it stays on the picture.
    #[serde(untagged)]
    At(crate::figure::Place),
}

/// How a caption shows the word that is spoken.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CaptionLook {
    /// Every word the same: for a cue on a track that has a look.
    None,
    /// In another colour.
    Color,
    /// On a box of that colour.
    Box,
    /// The words come one by one as they are spoken.
    Pop,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CaptionBackground {
    /// The text with a soft shadow.
    None,
    /// The text on a dark backing.
    Box,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CaptionSource {
    /// An audio track.
    pub track: u32,
    pub stamp: String,
}

/// Most cues a caption track holds.
pub const MAX_CUES: usize = 20_000;
/// Most characters in one cue's text.
pub const MAX_CUE_TEXT: usize = 1000;
/// Latest a cue may start or end, in timeline seconds, and the finest
/// fraction of a second its times may use: so that the frame and
/// millisecond arithmetic of every cue stays exact.
pub const MAX_CUE_TIME: i64 = 1_000_000;
/// The range of a caption's `size`, in pixels.
pub const CAPTION_SIZE: (f64, f64) = (8.0, 400.0);
/// The range of a caption's `outline_width`, in pixels.
pub const CAPTION_OUTLINE: (f64, f64) = (0.0, 200.0);

/// A transition on a cut: two video clips on one track where `from` ends
/// exactly where `to` starts. It runs over `cut − before .. cut + after`;
/// the cut and both clips' timing stay as they are, and sound is not
/// touched.
///
/// `dissolve`: at output time t, `to` is drawn over `from` with opacity
/// w = clamp((t − (cut − before)) / (before + after), 0, 1), each with its
/// own effects, keys and transform. Past the cut `from` shows its source
/// after its out point and before the cut `to` its source before its in
/// point; where a source has no frames there, it holds its last or first.
///
/// An effect file, such as `block_wipe`: over the same time it is given both
/// pictures, each as it lies on the canvas, and the same w as `progress`, and
/// draws one picture from them in their place.
///
/// An edit that moves, trims, splits or removes a clip so that the two no
/// longer meet removes the transition in the same commit, and a side that no
/// longer fits its clip is shortened to fit; the commit's notes say so, and
/// undo puts it back.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Transition {
    pub id: String,
    pub transition: TransitionKind,
    pub from: String,
    pub to: String,
    /// Seconds before the cut, on `from`.
    pub before: Time,
    /// Seconds after the cut, on `to`.
    pub after: Time,
    /// Of an effect file: which version, by hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    /// Of an effect file: the value of every one of its params.
    #[serde(default, skip_serializing_if = "EffectParams::is_empty")]
    pub params: EffectParams,
}

/// The engine's own dissolve, or an effect file of kind `transition` by its
/// name, such as `block_wipe`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionKind {
    Dissolve,
    File(Name),
}

impl TransitionKind {
    pub fn as_str(&self) -> &str {
        match self {
            TransitionKind::Dissolve => "dissolve",
            TransitionKind::File(name) => name.as_str(),
        }
    }
}

impl Serialize for TransitionKind {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for TransitionKind {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<TransitionKind, D::Error> {
        let name = Name::deserialize(d)?;
        Ok(if name.as_str() == "dissolve" { TransitionKind::Dissolve } else { TransitionKind::File(name) })
    }
}

/// What an audio track is for. A label: it never changes a sample.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Dialogue,
    Voiceover,
    Music,
    Effects,
    /// Nothing in particular. What a track is until it is told otherwise.
    #[default]
    Audio,
}

/// One end of a clip.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    Start,
    End,
}

/// What is set on one audio track. A track is a number; it needs no clips to
/// have settings and keeps them when its clips go.
///
/// A track is heard when it is not muted. This holds for every mix, render
/// and export, whichever tracks a request names. `solo` is only a solo an
/// engine older than contract 0.17.0 stored; it changes nothing.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AudioTrack {
    pub track: u32,
    #[serde(default)]
    pub role: Role,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub solo: bool,
    /// The level of the track in decibels, between [`GAIN_DB`]: its fader.
    /// Every sample of every clip on it is multiplied by it, together with
    /// the clip's own level. 0, which is never stored, changes nothing.
    #[serde(default, skip_serializing_if = "is_zero_db")]
    pub gain_db: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duck: Option<Duck>,
    /// Edits to the track and its clips are refused until it is unlocked.
    /// Mute and lock can still be changed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
}

/// What is set on a video track. Its clips stay in the project, and the
/// timeline keeps its length, whatever is set.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct VideoTrack {
    pub track: u32,
    /// Left out of every picture and export. A hidden clip covers nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Edits to its clips are refused until it is unlocked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
}

/// The longest attack or recovery of a duck, in seconds.
pub const MAX_DUCK_RAMP: i64 = 10;

/// Makes a track quieter while other tracks play: music under a voice.
///
/// A duck is a rule for a whole track. It answers to every clip on tracks
/// with the roles it names, including clips added later, and cannot be
/// pointed at one clip; a level change on the ducking track's own clip
/// ([`Op::SetGain`]) is the way to go down under a single chosen clip.
///
/// The track ducks under every clip on another audio track whose role is in
/// `by`, if that track is heard. It is placement that counts, not what the
/// clip sounds like: a silent stretch inside such a clip still holds the
/// track down. For each of those clips the track
///
/// - falls over the `attack` before the clip's first sample, so it is
///   already down when the clip starts,
/// - stays `depth_db` down for as long as the clip lasts, and
/// - comes back over the `recovery` after the clip's last sample.
///
/// The fall and the return are straight lines of amplitude, like the ramps
/// of a level change: over `r` samples the change comes in `r + 1` equal
/// steps. Where several clips reach the same sample the deepest wins; ducks
/// do not add up, so two clips closer together than a recovery and an attack
/// leave the track part of the way down between them.
///
/// A duck depends on the timeline alone, never on which tracks a mix was
/// asked for, so a track rendered alone is ducked exactly as in the full mix.
/// Muting the tracks it ducks under ends the duck with them. `timeline_inspect` lists every duck with its samples.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Duck {
    /// The roles of the tracks to duck under. Sorted, each once.
    pub by: Vec<Role>,
    /// How far down, in decibels: below 0, no lower than the lowest gain.
    pub depth_db: f64,
    /// Seconds the fall takes, ending where the clip starts. 0 is a step.
    pub attack: Time,
    /// Seconds the return takes, starting where the clip ends. 0 is a step.
    pub recovery: Time,
}

// ------------------------------------------------------------------ edit operations

fn white() -> String {
    "#ffffff".into()
}
fn one() -> f64 {
    1.0
}
fn is_zero_db(db: &f64) -> bool {
    *db == 0.0
}

fn zero() -> Time {
    Time::ZERO
}
fn one_scale() -> f64 {
    1.0
}
fn is_zero_count(n: &usize) -> bool {
    *n == 0
}
fn duck_attack() -> Time {
    Time::new(1, 5).expect("a fifth of a second")
}
fn duck_recovery() -> Time {
    Time::new(1, 2).expect("half a second")
}

/// Tells an absent field (leave it) from `null` (clear it).
pub(crate) fn present<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

/// One edit. A batch of these commits atomically as one revision.
/// The stored (resolved) form has every optional field of `add_title` filled.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Op {
    SetBackground {
        asset: Option<String>,
    },
    AddTitle {
        /// Assigned by the engine when omitted.
        #[serde(default)]
        id: Option<String>,
        /// Position in paint order. Top when omitted.
        #[serde(default)]
        index: Option<usize>,
        text: String,
        font: String,
        size_px: f64,
        x: f64,
        y: f64,
        #[serde(default)]
        align: Align,
        #[serde(default = "white")]
        color: String,
        #[serde(default = "one")]
        opacity: f64,
        #[serde(default)]
        tracking_px: f64,
    },
    /// Changes only the fields that are present.
    UpdateTitle {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        font: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size_px: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        x: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        y: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        align: Option<Align>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        opacity: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tracking_px: Option<f64>,
    },
    RemoveLayer {
        id: String,
    },
    /// Sets when a text or vector layer is on screen, and the point it scales
    /// and turns about. Only the fields given change. See [`Staging`].
    ///
    /// A layer whose motion says when it is on screen keeps that time, now as
    /// its own: the motion's `start` and `duration` move to the layer.
    SetLayer {
        layer: String,
        /// Timeline seconds at which the layer appears.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<Time>,
        /// The moment its start hangs on, which then says `start`. `null`: none,
        /// and the layer stays where it is. See [`Tie`].
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        start_on: Option<Option<Tie>>,
        /// How long it stays. `null`: to the end of the timeline.
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        duration: Option<Option<Time>>,
        /// The moment its end hangs on, which then says `duration`. `null`:
        /// none, and the layer stays as long as it is. Written as `end`.
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        end_on: Option<Option<Tie>>,
        /// `null`: the middle of the layer.
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        anchor: Option<Option<Anchor>>,
        /// `null`: over every clip.
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        below_track: Option<Option<u32>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hidden: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        locked: Option<bool>,
        /// The group it is in, as a path. `null`: none.
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        group: Option<Option<String>>,
        /// How it is laid on what is below it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        blend: Option<Blend>,
        /// Stick to a point of a clip's picture. Measured before the edit and
        /// stored as position keys, with this beside them. `null`: forget what
        /// they came from; the keys stay. Or hold on to a point of a 3D scene,
        /// worked out for every frame, until `null` lets go. See [`Follow`].
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        follow: Option<Option<Follow>>,
        /// Its new place in the paint order, a title's too: 0 is the lowest, and the
        /// others keep their order. Stored as an op of its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    /// Hides or locks everything in a group, or moves it as one with
    /// keyframes. Only the fields given change. See [`LayerGroup`].
    SetGroup {
        group: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hidden: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        locked: Option<bool>,
        /// `null`: the middle of the canvas.
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        anchor: Option<Option<Anchor>>,
        /// Each replaces every key of its property; no keys clears it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        keyframes: Vec<Keyframes>,
        /// Stick to a point of a clip that is not in the group, all of it as
        /// one: as `follow` in [`Op::SetLayer`].
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        follow: Option<Option<Follow>>,
    },
    /// Puts clips, captions and layers in a group, a part of the film that is
    /// then moved, hidden, locked, trimmed or removed as one. `group: null`
    /// takes them out of the one they are in. Clips linked with one that is
    /// named go along.
    ///
    /// With `start` and `end` it takes all that lies wholly between them, and
    /// says what does not. The stored form names each thing.
    GroupRange {
        group: Option<String>,
        /// Timeline seconds.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end: Option<Time>,
        /// Cut the clips that lie over `start` or `end` there.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        split: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        clips: Vec<String>,
        /// Captions, by the ids of their cues.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        cues: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        layers: Vec<String>,
    },
    /// Moves everything in a group: on the canvas by `dx`, `dy` pixels, and in
    /// time by `by` seconds or `delta_frames`. The group's own keys go along.
    MoveGroup {
        group: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dx: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dy: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delta_frames: Option<i64>,
        /// Make room: what comes later on the tracks of the group's clips, and
        /// captions after its own, move along by the same time, with all they
        /// are linked with and the whole of the groups they are in.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        push: bool,
        /// Set by the engine for `push`: what moves along. Leave out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        along: Option<Box<crate::footage::Along>>,
    },
    /// Moves one end of a group in time. A layer that is on screen past the
    /// new end is cut there; one at the old end follows when the group grows.
    TrimGroup {
        group: String,
        edge: Edge,
        /// Timeline seconds.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delta_frames: Option<i64>,
    },
    /// Gives a group another path, and with it another place among the
    /// groups. `null` takes the group away and leaves its layers in the one it
    /// was in, if any.
    RenameGroup {
        group: String,
        to: Option<String>,
    },
    /// Removes a group with everything in it.
    RemoveGroup {
        group: String,
    },
    /// Makes the state what it was at an earlier revision of the same line.
    /// What `edit_undo` with `to` stores, and what undoes that; leave it to
    /// the engine. It is the only operation of its revision, and what it leads
    /// to must hash to what `revision` committed.
    RestoreState {
        revision: i64,
        /// The branch whose tip `revision` was, when it is on another line than
        /// this step: what [`Request::BranchToMain`] stores.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
        patch: Box<crate::history::Patch>,
    },
    /// Puts back layers and what is set on groups. What the engine stores to
    /// undo an edit of a group; leave it to the engine.
    RestoreLayers {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        layers: Vec<LayerAt>,
        /// Layers to take away.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        gone: Vec<String>,
        /// Layers that were only moved, in place, time or group.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        changed: Vec<LayerWas>,
        /// Everything set on groups.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        groups: Vec<LayerGroup>,
        /// Clips and captions of the group.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        footage: Option<Box<crate::footage::Footage>>,
    },
    /// Puts a layer back exactly as it was, in place of the one with its id
    /// or, when there is none, at `index`. What the engine stores to undo an
    /// edit of a layer; leave it to the engine.
    RestoreLayer {
        index: usize,
        layer: Box<Layer>,
        /// Its keys are left out: they are those the layer has now. Of a layer with very many, whose
        /// every other edit would store all of them again.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        keys_kept: bool,
    },
    AddClip {
        /// Assigned by the engine when omitted.
        #[serde(default)]
        id: Option<String>,
        /// The hash of an imported file, or `sequence:<id>` for a scene of
        /// the film, whose source time is its own.
        media: String,
        stream: Stream,
        /// Default 0; with `sound`, the lowest that is free.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track: Option<u32>,
        start: Time,
        /// Start of the source. Default 0.
        #[serde(default = "zero")]
        source_in: Time,
        duration: Time,
        /// Level changes the clip starts with. Audio clips only.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        gains: Vec<Gain>,
        /// Leave this out. The engine fills it in when the source is not at
        /// the timeline's sample rate; see [`Clip::resampler`]. Given, it
        /// must name the filter this engine has.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resampler: Option<String>,
        /// How a video clip's picture is sized to the canvas. Default
        /// `stretch`, which the stored form leaves out. See [`Framing`].
        /// Of a picture that holds still, `fit`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        framing: Option<Framing>,
        /// Leave this out. The engine sets it for a picture; see [`Clip::still`].
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        still: bool,
        /// Leave this out. The engine sets it for a video with transparency;
        /// see [`Clip::clear`].
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        clear: bool,
        /// Put the sound of the file down too, as a clip of its own that is
        /// linked to the picture: `true` on the lowest audio track that is
        /// free, or the number of one. It may be shorter than the picture. The
        /// stored form is two `add_clip`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sound: Option<Sound>,
        /// Set by the engine; see [`Clip::link`]. Leave out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        link: Option<String>,
    },
    /// Sets the level of part of an audio clip, or replaces the level change
    /// that has this `id`. Give the interval on the timeline (`start`, `end`)
    /// or on the clip (`offset`, `duration`); the stored form has the latter,
    /// so the change stays on the same sound when the clip moves.
    SetGain {
        clip: String,
        /// Assigned by the engine when omitted.
        #[serde(default)]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration: Option<Time>,
        gain_db: f64,
        /// Default 0: the level steps at both ends.
        #[serde(default = "zero", skip_serializing_if = "Time::is_zero")]
        ramp: Time,
    },
    RemoveGain {
        clip: String,
        id: String,
    },
    /// Puts a level change back on a clip exactly as it was, in place of the
    /// one with its id if there is one. What the engine stores to undo an edit
    /// of part of a divided ramped change; leave it to the engine.
    RestoreGain {
        clip: String,
        gain: Gain,
    },
    /// Sets the level of a whole audio clip, between [`GAIN_DB`]. 0 puts it
    /// back to its source level.
    ///
    /// It belongs to the clip, not to an interval: trimming, moving or
    /// cutting the clip leaves it as it is, and both parts of a cut clip
    /// keep it. Every sample of the clip is multiplied by it, together with
    /// the clip's fades, its level changes and its track's duck, once.
    SetClipGain {
        clip: String,
        gain_db: f64,
    },
    /// Sets how an audio clip comes up from silence at its start and goes
    /// down to silence at its end. Only the fields given change; 0 removes a fade.
    ///
    /// A fade of `n` whole samples (`floor(seconds * audio_rate)`) is a
    /// straight line of amplitude in `n + 1` equal steps: the clip's first
    /// sample is at `1 / (n + 1)` of its level and sample `n` is the first at
    /// full level; the end mirrors it, so the clip's last sample is at
    /// `1 / (n + 1)`. No sample of the clip is silenced outright and no
    /// sample outside the fades changes. The two fades must fit in the clip.
    /// A fade shorter than one sample is kept as given and changes nothing.
    /// A fade and a level change over the same sample multiply.
    ///
    /// Two clips cannot overlap on one track, so a crossfade is a clip fading
    /// out on one track under a clip fading in on another.
    SetFade {
        clip: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fade_in: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fade_out: Option<Time>,
    },
    /// Sets where a video clip's picture is drawn and how strongly: see
    /// [`Transform`]. Only the fields given change, starting from a clip that
    /// fills the canvas (`x` 0, `y` 0, `scale` 1, `rotation` 0, `opacity` 1).
    /// Setting every field back to those removes the transform, and the
    /// clip is stored as if it never had one.
    ///
    /// A clip with a transform no longer hides the video tracks below it;
    /// neither does a clip framed `fit` whose source leaves bars.
    /// The clip keeps its transform when it is moved or trimmed.
    ///
    /// `framing` changes how the picture is sized to the canvas before the
    /// rest applies: see [`Framing`]. It can be given alone.
    ///
    /// `zoom` moves a point of the picture to the middle over a stretch of time:
    /// see [`Zoom`]. It stands alone, and what is stored is the
    /// [`Op::SetKeyframes`] of position and scale it comes to.
    ///
    /// The stored form has the six fields before it.
    SetTransform {
        clip: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        x: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        y: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scale: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rotation: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        opacity: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        framing: Option<Framing>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zoom: Option<Zoom>,
    },
    /// Motion blur of a video clip or picture, a text or vector layer, or
    /// everything in a group that has none of its own: how long the shutter is open, in
    /// degrees of the time a frame lasts. 180 is what a film camera has, 360 the most, 0 off.
    ///
    /// Only keys of position, scale and rotation blur a thing, a layer's own
    /// and those of the groups it is in. What a motion moves inside a layer is
    /// not blurred by it; its `blur` is softness, comes first, and both can be used.
    SetShutter {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
        shutter: u32,
    },
    /// Adds an effect to a video clip's stack, at `index` (default: the end,
    /// where it applies last). `id` is assigned when omitted and must be
    /// new in the clip. The stored form has `id` and `index`.
    ///
    /// A `blur` takes `radius`. An effect file is named by its name, for the
    /// version stored last, or by its hash, and takes `params`; one left out
    /// has its default. The stored form has the hash and every value.
    AddEffect {
        /// A video clip, or a text or vector `layer`: one of the two.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
        /// A whole group, drawn as one picture. Its keys are set with `set_group`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
        effect: EffectKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hash: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        radius: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<EffectParams>,
        /// For an effect that takes `camera`: the 3D scene, a layer, whose camera it is given.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        follow: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<u32>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        bypass: bool,
        /// The effect's lanes of keys. Set by the engine when it undoes
        /// `remove_effect`; leave it out.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        keyframes: Vec<Keyframes>,
    },
    /// Changes an effect of a clip: its value, its bypass, or its place in
    /// the stack. Only the fields given change, and only the `params` given.
    /// The stored form has all of them.
    ///
    /// `effect`, a name or a hash, takes another version of an effect file:
    /// its name the one stored last. Values the two versions share are kept.
    UpdateEffect {
        /// A video clip, or a text or vector `layer`: one of the two.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
        /// A whole group, drawn as one picture. Its keys are set with `set_group`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effect: Option<EffectKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hash: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<EffectParams>,
        /// Another scene to follow. Stored as `null` where a version that takes no camera comes in.
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        follow: Option<Option<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        radius: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bypass: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<u32>,
    },
    /// Removes an effect from a clip, with its lanes of keys.
    RemoveEffect {
        /// A video clip, or a text or vector `layer`: one of the two.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
        /// A whole group, drawn as one picture. Its keys are set with `set_group`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
        id: String,
    },
    /// Adds a key to a property of a video clip at `at`, or changes the key
    /// already there. Only the fields given change; a new key needs `value`
    /// and takes `linear` easing unless `ease` is given, and must be on the
    /// clip (`0 ≤ at ≤ duration`). The stored form has both.
    ///
    /// This and the other keyframe ops name a video `clip` or a text or
    /// vector `layer`, one of the two. A layer's keys count from the moment it
    /// appears; see [`Staging::keyframes`] for what its values mean.
    SetKeyframe {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
        property: Animated,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effect: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        param: Option<EffectParam>,
        at: Time,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<KeyValue>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ease: Option<KeyEase>,
        /// The moment the key hangs on, which then says `at`. Left out, a key
        /// that is there keeps its own. See [`Tie`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on: Option<Tie>,
    },
    /// Moves a key to another time on the clip, keeping its value and
    /// easing. Refused when `to` already has a key.
    MoveKeyframe {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
        property: Animated,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effect: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        param: Option<EffectParam>,
        from: Time,
        to: Time,
    },
    RemoveKeyframe {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
        property: Animated,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effect: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        param: Option<EffectParam>,
        at: Time,
    },
    /// Removes every key of one property: its static value is used again.
    ClearKeyframes {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
        property: Animated,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effect: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        param: Option<EffectParam>,
    },
    /// Replaces every key of one property at once; empty clears it. Keys may
    /// be anywhere, also outside the clip, as status shows them.
    SetKeyframes {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
        property: Animated,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effect: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        param: Option<EffectParam>,
        keys: Vec<Keyframe>,
        /// A part of a vector layer: an element of its SVG, by its id. See [`crate::figure`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<String>,
        /// The keys of a part or of poses so many times, one round after another. Stored written out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repeat: Option<u32>,
    },
    /// Gives a video clip a mask, replaces the one it has, or removes it with
    /// `null`. See [`Mask`]. A new mask keeps the keys of the one it replaces;
    /// removing it removes them.
    SetMask {
        clip: String,
        mask: Option<Mask>,
        /// The mask's lanes of keys, set by the engine in the forms it stores.
        /// Leave it out.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        keyframes: Vec<Keyframes>,
    },
    /// Puts a transition on the cut where video clip `from` ends and `to`
    /// starts on the same track. See [`Transition`]. `id` is assigned when
    /// omitted. Refused when either side is negative, both are 0, `before`
    /// is longer than `from` or `after` than `to`, the cut already has one,
    /// or a clip between two transitions would not hold the `after` of the
    /// one into it and the `before` of the one out of it.
    AddTransition {
        transition: TransitionKind,
        from: String,
        to: String,
        before: Time,
        after: Time,
        /// Of an effect file: which version. The one its name has when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hash: Option<String>,
        /// Of an effect file: its params by name. Those left out have their defaults.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<EffectParams>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// Changes one or both sides of a transition, or params of its effect
    /// file. Only what is given changes.
    UpdateTransition {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<EffectParams>,
    },
    RemoveTransition {
        id: String,
    },
    /// Replaces the caption track whole, or removes it with `null`. Refused
    /// while the track is locked. See [`Captions`].
    SetCaptions {
        captions: Option<Captions>,
    },
    /// Adds a cue, and the caption track in the default style when there is
    /// none. `id` is assigned when omitted.
    AddCue {
        start: Time,
        end: Time,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        /// See [`Cue::words`]. Left out, a cue whose text or time changes keeps those it can.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        words: Option<Vec<Time>>,
    },
    /// Changes a cue's times or text. Only the fields given change.
    UpdateCue {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// See [`Cue::words`]. Left out, a cue whose text or time changes keeps those it can.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        words: Option<Vec<Time>>,
    },
    /// Removes a cue; it leaves a gap.
    RemoveCue {
        id: String,
    },
    /// Sets style fields for every cue, or with `cue` for that cue's own
    /// style. `reset` puts that scope back first: the track's style to the
    /// defaults, or the cue's own style removed.
    ///
    /// A field given as `null` clears that override, so the next level
    /// shows: a cue's field inherits the track's, a track's field goes back
    /// to its default (the bundled DM Sans for `font`). The stored operation
    /// lists cleared fields in `clear` rather than as nulls, so an engine
    /// that predates clearing refuses it as newer instead of misreading it.
    SetCaptionStyle {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cue: Option<String>,
        #[serde(default, deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
        font: Option<Option<String>>,
        #[serde(default, deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
        weight: Option<Option<u16>>,
        #[serde(default, deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
        size: Option<Option<f64>>,
        #[serde(default, deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
        position: Option<Option<CaptionPosition>>,
        #[serde(default, deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
        background: Option<Option<CaptionBackground>>,
        #[serde(default, deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
        color: Option<Option<String>>,
        #[serde(default, deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
        outline_color: Option<Option<String>>,
        #[serde(default, deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
        outline_width: Option<Option<f64>>,
        #[serde(default, deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
        look: Option<Option<CaptionLook>>,
        #[serde(default, deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
        highlight: Option<Option<String>>,
        /// Fields whose override is cleared, as a `null` does.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        clear: Vec<CaptionStyleField>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        reset: bool,
    },
    /// The caption track's eye and lock. Works while locked.
    SetCaptionTrack {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hidden: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        locked: Option<bool>,
    },
    /// What the engine stores to undo an edit that removed or shortened
    /// transitions: `then` is undone, and the transitions are put back as
    /// they were. Leave it to the engine.
    RestoreTransitions {
        transitions: Vec<Transition>,
        then: Box<Op>,
    },
    /// Sets the role, the mute or the level of an audio track. Only the
    /// fields given change. See [`AudioTrack`] for which tracks are then heard.
    ///
    /// With `stream` `video` it is a video track's, which takes `hidden` and
    /// `locked`: see [`VideoTrack`]. An audio track takes `locked` too. Mute,
    /// hide and lock can be changed while a track is locked.
    SetTrack {
        /// Default `audio`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stream: Option<Stream>,
        track: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hidden: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        locked: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: Option<Role>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        muted: Option<bool>,
        /// The track's level in decibels, between [`GAIN_DB`]. 0 puts it back.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gain_db: Option<f64>,
        /// Only `false`, to clear a solo an engine older than contract
        /// 0.17.0 stored. Solo is for listening in the app: to hear some
        /// tracks alone, pass `tracks` to `render_audio`, `render_range` or
        /// `audio_measure`. A new `true` is refused.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        solo: Option<bool>,
    },
    /// Moves a track to another place among the tracks of its kind, as a
    /// list is reordered: the track at `from` goes to `to`, and the tracks
    /// between shift by one to make room. Its clips, with everything they
    /// hold, and an audio track's settings (role, mute, level, duck) go with
    /// it. For video the higher track is drawn on top, so this changes what
    /// covers what; for audio it changes only the numbering.
    MoveTrack {
        stream: Stream,
        from: u32,
        to: u32,
    },
    /// Changes the canvas size, each side 16 to 4096 pixels. Video clips
    /// are framed afresh on the new canvas, and their transforms, measured
    /// from its centre, stay as they are. Titles, text and vector layers keep
    /// their size in pixels and their offset from the centre: every position,
    /// and a text motion's vanishing point, moves by half the change in width
    /// and height. See decision 0048.
    SetCanvas {
        width: u32,
        height: u32,
        /// Set by the engine in the inverse it stores, so an undo puts every
        /// layer back exactly where it was. Leave out.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        places: Vec<LayerPlace>,
    },
    /// Changes the timeline's frame rate, audio rate or both. No time is
    /// moved: clip, gain, fade and motion times are exact seconds, and each
    /// frame and sample belongs to the clip whose half-open interval holds
    /// its start, at whatever rate. Refused if a clip that holds at least
    /// one frame (video) or sample (audio) would hold none. See decision 0048.
    SetTimelineRates {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame_rate: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        audio_rate: Option<u32>,
        /// Set by the engine: each audio clip's resampler at the new rate,
        /// as `add_clip` sets it. Leave out.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        resamplers: Vec<ClipResampler>,
    },
    /// Sets or clears how long the finished piece should be: `duration` in
    /// seconds or `frames` at the timeline's frame rate, or neither to clear.
    /// See [`Timeline::target_duration`].
    SetTargetDuration {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frames: Option<i64>,
    },
    /// Sets the project's display name, 1 to 200 characters with no control
    /// characters, or clears it when left out. The file is not renamed.
    SetProjectName {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Sets the level of the whole mix, between [`GAIN_DB`]: the master
    /// fader, stored in the project. 0 puts it back. See [`Timeline::master_gain_db`].
    SetMasterGain {
        gain_db: f64,
    },
    /// Makes an audio track duck under the clips of other tracks, or changes
    /// how it does. See [`Duck`]. `attack` defaults to 1/5 s and `recovery`
    /// to 1/2 s.
    SetDuck {
        track: u32,
        by: Vec<Role>,
        depth_db: f64,
        #[serde(default = "duck_attack")]
        attack: Time,
        #[serde(default = "duck_recovery")]
        recovery: Time,
    },
    /// Stops an audio track ducking.
    RemoveDuck {
        track: u32,
    },
    /// Puts a clip back exactly as it was, with everything it held. This is
    /// what undoing `remove_clip` stores; `add_clip` is the way to make one.
    RestoreClip {
        clip: Clip,
    },
    /// Puts a sound on an audio track that is made from a recipe, or changes one:
    /// one of Tomada's own (`impact`, `whoosh`, `rise`, `heartbeat`)
    /// or a sound file of the project, by name for the version stored last or by
    /// `hash`. It is an audio clip like any other.
    ///
    /// With a new `id`, or none, it needs `sound` and `start`; `params` left out
    /// have their defaults, and `duration` is how long the sound is. With the id of
    /// a clip that this made, only what is given changes, and its level, fades,
    /// keys and effects stay. One that played its sound to the end does so after,
    /// as far as there is room on its track.
    ///
    /// `start` can hang on a moment, as a layer's can, and `point` names the place
    /// of the sound that comes at `start` instead of its beginning, such as the
    /// `peak` of a rise. The stored form has the whole clip in `made`.
    SetSound {
        #[serde(default)]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sound: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hash: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_on: Option<Tie>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        point: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<EffectParams>,
        /// Set by the engine; leave it out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        made: Option<Box<Clip>>,
    },
    /// Moves a clip in time, to another track of its own kind, or both at
    /// once. The clip stays the same clip: its id, source in-point,
    /// duration, level changes and fades do not change. Give `start` or
    /// `delta_frames` to move it in time and `track` to change its track; at
    /// least one of the three. Where it lands must be free on that track, or
    /// nothing moves.
    ///
    /// A track's role, mute and duck belong to the track, not to its
    /// clips: a clip that changes track is heard, or ducked under, as its
    /// new track is.
    ///
    /// The stored form has the resolved `start`. It has `track` only when
    /// the request gave one, so a move in time alone is stored as it always
    /// was.
    MoveClip {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<Time>,
        /// Timeline frames; negative is earlier.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delta_frames: Option<i64>,
        /// The track to move to: a video track for a video clip, an audio
        /// track for an audio clip.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track: Option<u32>,
        /// Leave the clips it is linked with as they are. Never stored.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        alone: bool,
    },
    /// Moves one edge of a clip and leaves the rest where it is: the clip
    /// gets shorter or longer at that end, and everything it still plays
    /// stays at the same time on the timeline, from the same place in the
    /// source. Give `to`, the edge's new time on the timeline, or
    /// `delta_frames`; the stored form has `to`.
    ///
    /// - `start`: the clip's `start` and `source_in` move by the same
    ///   amount and its duration by the opposite. Its level changes keep
    ///   their place on the timeline, so their offsets from the clip's
    ///   start move too.
    /// - `end`: only the duration changes.
    ///
    /// The clip keeps its id, track and fades. A fade belongs to an edge, so
    /// a fade at the trimmed edge is the same length at the new edge; no
    /// sample outside the old and the new fade changes.
    ///
    /// A level change the new edge cuts into is shortened to the clip, and
    /// removed when nothing of it is left; its ramps are shortened to fit
    /// if they must. Fades that no longer fit are shortened, the one at the
    /// trimmed edge first. The commit's `notes` say what changed, and an
    /// undo puts it all back exactly.
    ///
    /// Refused, with nothing changed, when the trim would leave no clip,
    /// reach before the start of the timeline or outside the source, or
    /// overlap another clip on the track.
    ///
    /// The clips it is linked with are trimmed too, unless `alone`: see
    /// [`Clip::link`].
    TrimClip {
        id: String,
        edge: Edge,
        /// Where the edge goes, in timeline seconds.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<Time>,
        /// Timeline frames to move the edge by; negative is earlier.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delta_frames: Option<i64>,
        /// Set by the engine in the inverse it stores when the trim shortened
        /// level changes or fades: the clip as it was. Leave out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        restore: Option<Box<Clip>>,
        /// Set by the engine on the stored trim when it shortened level
        /// changes or fades, so an engine older than contract 0.25.0, which
        /// refused such a trim, reports the project as newer rather than
        /// damaged when it reads or replays it. (Asked to undo that trim,
        /// such an engine still calls it damaged; from 0.25.0 on, an
        /// unreadable stored inverse is reported as newer.) Leave out.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        shortens: bool,
        /// Set by the engine when it trims the start of a picture: its
        /// `source_in` from then on. A picture has a clock of its own, which
        /// effects that read the time go by; it may be below 0 where the
        /// picture was drawn out to before it began. Without it, as engines
        /// older than contract 0.49.0 stored such a trim, the clock starts
        /// again at 0. Leave out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_in: Option<Time>,
        /// Leave the clips it is linked with as they are. Never stored.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        alone: bool,
    },
    /// Cuts a clip in two at a time on the timeline. Nothing that is seen or
    /// heard changes: the two clips together play exactly what the one
    /// played, every frame and every sample from the same place in the
    /// source.
    ///
    /// Give `at`, a time strictly inside the clip, or `frame`, a timeline
    /// frame number; the stored form has `at`. The first clip keeps the id
    /// and ends at `at`. The second starts there and takes `new_id`, or a
    /// generated id that the stored form reports.
    ///
    /// Each clip keeps what lies on its side: the fade in stays with the
    /// first and the fade out with the second, and neither gets a fade at
    /// the cut. A level change goes to the clip it lies in. A level change
    /// the cut crosses is divided at the cut, one part in each clip under
    /// the same id, which multiplies the same samples by the same level. A
    /// part of a change with a ramp keeps the shape of the whole: its
    /// [`Gain::cut_before`] and [`Gain::cut_after`] hold the seconds of the
    /// change that lie outside its clip, and its ramps are measured from the
    /// whole change's ends.
    ///
    /// Refused, with nothing changed, when the cut is not inside the clip or
    /// falls inside one of its fades. Change the fade first.
    ///
    /// The clips it is linked with are cut at the same time, unless `alone`:
    /// see [`Clip::link`]. Undo stores [`Op::JoinClips`].
    SplitClip {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        new_id: Option<String>,
        /// Set by the engine when it cuts a picture: the `source_in` of the
        /// second clip, as for [`Op::TrimClip`]. Leave out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_in: Option<Time>,
        /// Leave the clips it is linked with as they are. Never stored.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        alone: bool,
        /// Set by the engine for a linked clip: the links of the first and of
        /// the second part. Leave out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        links: Option<[Option<String>; 2]>,
    },
    /// Makes one clip of two that a cut separates: `next` must start where
    /// `id` ends, on the same track, from the same media, and go on in the
    /// source exactly where `id` stops. The result keeps `id`, the fade in
    /// of `id` and the fade out of `next`, and every level change of both
    /// at the same place on the timeline. Nothing that is seen or heard
    /// changes. It is what undo stores for [`Op::SplitClip`], and
    /// `split_clip` at the same time with `next` as `new_id` reverses it.
    /// Two parts of one ramped level change that a cut divided, with
    /// `cut_after` of the first and `cut_before` of the second as the cut
    /// left them, become that one change again.
    ///
    /// Refused, with nothing changed, when the two do not meet like that,
    /// when there is a fade at the cut (`id` fades out or `next` fades in),
    /// or when both hold a level change under one id that is not one level
    /// change divided by the cut.
    JoinClips {
        id: String,
        next: String,
        /// Leave the clips it is linked with as they are. Never stored.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        alone: bool,
        /// Set by the engine: the link of the joined clip. Leave out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        link: Option<String>,
    },
    RemoveClip {
        id: String,
        /// Leave the clips it is linked with as they are. Never stored.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        alone: bool,
    },
    /// Play a clip and those it is linked with faster, slower or, below 0,
    /// backwards: `speed` as many times as filmed, or `duration`, the time it is to last. It keeps its start
    /// and what of the source it plays. Keys, fades and level changes keep their
    /// place in the source.
    ///
    /// With `at`, a time of the timeline, the clip goes over to `speed` from there on,
    /// within `duration` seconds, by default half a second. Times are those of the timeline as the edits
    /// before this one have left it, and nothing before `at` moves.
    ///
    /// Or hold one frame of a video clip: `speed` 0, with `at`, the timeline time
    /// of the frame, and `duration`. The hold is a clip of its own, with the
    /// look the clip has then.
    ///
    /// Never stored: it comes to [`Op::ReplaceClips`], or to cuts, a shift and that clip.
    SetSpeed {
        clip: String,
        /// Of the sound, when it goes faster or slower.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pitch: Option<Pitch>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        speed: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration: Option<Time>,
        /// Default `on`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sound: Option<HoldSound>,
        /// Later clips on the tracks where room is needed move along.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        push: bool,
    },
    /// Show another file in a clip: a new take, a film made again in
    /// another program. All else of the clip stays, and what is linked with it
    /// and plays the same file, as its sound does, goes along. A file that is
    /// shorter than what they showed ends them earlier.
    ///
    /// Never stored: it comes to [`Op::ReplaceClips`].
    ReplaceMedia {
        clip: String,
        /// SHA-256 of an imported media file.
        media: String,
    },
    /// Put these in the place of the clips with the same ids, all at once.
    /// What [`Op::SetSpeed`] and [`Op::ReplaceMedia`] store.
    ReplaceClips {
        clips: Vec<Clip>,
    },
    /// Move clips by the same time, all at once. What [`Op::SetSpeed`] stores.
    ShiftClips {
        clips: Vec<String>,
        by: Time,
    },
    /// Move what is beside clips that moved by the same time: captions, layers,
    /// and in whole groups their captions, layers and keys. What
    /// [`Op::SetSpeed`] stores with `push`; leave it to the engine.
    ShiftBeside {
        by: Time,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        cues: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        layers: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        groups: Vec<String>,
    },
    /// Take stretches of time out of the film, and move up what comes after
    /// them. `clips` are cut there, with all that has to stay in step with
    /// them; what else lies over a cut goes on through it and ends sooner.
    /// `speech_tighten` does it at many places at once. Never stored: it comes to cuts and to
    /// the places everything has then.
    TakeOut {
        /// `[start, end]` in timeline seconds, in order.
        stretches: Vec<[Time; 2]>,
        clips: Vec<String>,
    },
    /// Make room in the film, or close it with `by` below 0: everything that
    /// begins at `at` or later moves by `by` seconds, on all tracks, layers
    /// and captions too. What belongs together goes by its earliest start:
    /// linked clips, whole groups, captions with their voice, and what hangs
    /// on a moment. A clip that lies across `at` stays. Never stored: it
    /// comes to moves.
    ShiftFrom {
        /// Timeline seconds.
        at: Time,
        by: Time,
    },
    /// Link clips that belong together, or with `linked` false separate them:
    /// each then has a link of its own. No clip moves. A linked clip that is
    /// linked anew leaves those it was with. Clips linked at a distance keep it.
    LinkClips {
        clips: Vec<String>,
        /// Default true.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        linked: Option<bool>,
        /// Set by the engine: the link of each. Leave out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        links: Option<Vec<Option<String>>>,
    },
    /// `font` and `fallback` are hashes of imported fonts, or names: that of
    /// an imported file or of a bundled font, such as "DM Sans 700". Stored
    /// are the hashes.
    ///
    /// A line of shaped text. Every character must have a glyph in `font` or
    /// in one of `fallback`; nothing is drawn as a missing-glyph box.
    AddText {
        /// Assigned by the engine when omitted.
        #[serde(default)]
        id: Option<String>,
        /// Position in paint order. Top when omitted.
        #[serde(default)]
        index: Option<usize>,
        text: String,
        font: String,
        #[serde(default)]
        fallback: Vec<String>,
        size_px: f64,
        x: f64,
        y: f64,
        #[serde(default)]
        align: Align,
        #[serde(default)]
        direction: Direction,
        #[serde(default = "white")]
        color: String,
        #[serde(default = "one")]
        opacity: f64,
        #[serde(default)]
        tracking_px: f64,
        /// See [`Text::line_height`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line_height: Option<f64>,
        #[serde(default)]
        ranges: Vec<TextRange>,
        /// See [`Text::number`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        number: Option<TextNumber>,
        /// See [`Text::word_times`].
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        word_times: Vec<Time>,
        /// The same as a `set_motion` right after.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        motion: Option<Motion>,
        /// When the layer is on screen, the same as a `set_layer` right after.
        #[serde(default = "zero", skip_serializing_if = "Time::is_zero")]
        start: Time,
        /// The moment it hangs on, which then says `start`. See [`Tie`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_on: Option<Tie>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration: Option<Time>,
        /// The moment its end hangs on, which then says `duration`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_on: Option<Tie>,
        /// The video track the layer is drawn below. See [`Staging::below_track`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        below_track: Option<u32>,
        /// The group the layer is in. See [`LayerGroup`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
    },
    /// Changes only the fields that are present. A new `text` is applied as
    /// the smallest replacement between the old and new text, and named
    /// ranges follow it as they do for `edit_text`. Give `ranges` to replace
    /// every range instead.
    UpdateText {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        font: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fallback: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size_px: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        x: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        y: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        align: Option<Align>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        direction: Option<Direction>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        opacity: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tracking_px: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line_height: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ranges: Option<Vec<TextRange>>,
        /// `null` takes it away.
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        number: Option<Option<TextNumber>>,
        /// An empty list takes them away.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        word_times: Option<Vec<Time>>,
    },
    /// Replaces characters `start .. end` of a text layer with `text`
    /// (`start == end` inserts, an empty `text` deletes). Ranges before the
    /// replaced span keep their numbers, ranges after it shift, and a range
    /// that contains the span grows or shrinks with it. The edit is refused
    /// if it would cut through a range or empty one.
    EditText {
        id: String,
        start: u32,
        end: u32,
        text: String,
    },
    /// Names a range of a text layer, or moves an existing one.
    SetRange {
        layer: String,
        range: String,
        start: u32,
        end: u32,
    },
    RemoveRange {
        layer: String,
        range: String,
    },
    /// Makes a 3D scene as a layer named `layer`, or changes the one there is:
    /// `scene` is laid over what it is now, `null` takes a thing away, and what
    /// is not named stays. See [`crate::solid::Space`].
    SetScene {
        layer: String,
        scene: serde_json::Value,
        /// Position in paint order. Of a new scene the top when omitted; one there
        /// is moves there, which is stored as [`Op::SetLayer`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    /// Places an imported SVG. Its paths become selectable by id.
    AddVector {
        /// Assigned by the engine when omitted.
        #[serde(default)]
        id: Option<String>,
        /// Position in paint order. Top when omitted.
        #[serde(default)]
        index: Option<usize>,
        /// The hash of an imported SVG. Or, instead of it, `path`.
        #[serde(default)]
        svg: String,
        /// SVG path data in canvas pixels, for a shape without a file. It is
        /// stored as an SVG of the project, and the op with that.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        /// The colour of `path`. Default white.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fill: Option<String>,
        /// An effect to put on it, with its `params`: the same as an `add_effect`
        /// right after, and stored as that. Without `svg` and `path` the layer is
        /// empty and as large as the canvas, for a generator to draw on.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effect: Option<EffectKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<EffectParams>,
        /// The 3D scene the effect follows, as in `add_effect`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        follow: Option<String>,
        /// Where the SVG's top left corner lies; of a `path`, how far it is moved.
        #[serde(default)]
        x: f64,
        #[serde(default)]
        y: f64,
        #[serde(default = "one_scale")]
        scale: f64,
        #[serde(default = "one")]
        opacity: f64,
        /// Path edits to start with. Empty unless restoring a removed layer.
        #[serde(default)]
        paths: Vec<PathEdit>,
        /// The same as a `set_motion` right after.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        motion: Option<Motion>,
        /// When the layer is on screen, the same as a `set_layer` right after.
        #[serde(default = "zero", skip_serializing_if = "Time::is_zero")]
        start: Time,
        /// The moment it hangs on, which then says `start`. See [`Tie`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_on: Option<Tie>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration: Option<Time>,
        /// The moment its end hangs on, which then says `duration`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_on: Option<Tie>,
        /// The video track the layer is drawn below. See [`Staging::below_track`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        below_track: Option<u32>,
        /// The group the layer is in. See [`LayerGroup`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
    },
    /// Changes only the fields that are present.
    UpdateVector {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        x: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        y: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scale: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        opacity: Option<f64>,
    },
    /// Edits one path of a vector layer. A field that is present replaces the
    /// SVG's value; `null` returns that field to the SVG's value; an absent
    /// field is left alone. Other paths are never touched.
    UpdatePath {
        layer: String,
        path: String,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        d: Option<Option<String>>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        fill: Option<Option<String>>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        opacity: Option<Option<f64>>,
    },
    /// What the parts of a vector layer turn about, the shapes they can take,
    /// and the poses they lie in together. Only what is named changes; `null`
    /// takes a part's settings, or a pose, back. See [`crate::figure`].
    SetFigure {
        layer: String,
        #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
        parts: std::collections::BTreeMap<String, Option<crate::figure::PartSet>>,
        #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
        poses: std::collections::BTreeMap<String, Option<std::collections::BTreeMap<String, crate::figure::Held>>>,
    },
    /// The keys of many properties of a layer out of a table: a `.csv` file inside the roots.
    /// See [`crate::keysheet`]. Never stored: it comes to a `set_keyframes` for each property.
    LoadKeys {
        layer: String,
        file: String,
        /// Rows a second, when the first column is `frame`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fps: Option<Time>,
        /// Added to every time, in seconds.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<Time>,
        /// What the file holds, once it was read.
        #[serde(skip)]
        table: Option<std::sync::Arc<Vec<u8>>>,
    },
    /// A formula as a graph that draws itself: layers in `group`, which are made anew when it
    /// is asked for again, with what is left out as it was. Never stored: it comes to those
    /// layers. See [`crate::plot::Asked`] for the fields.
    SetPlot {
        group: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        y: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        x: Option<[crate::plot::Amount; 2]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        range: Option<[crate::plot::Amount; 2]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<crate::plot::Frame>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        draw: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ink: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        formula: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        point: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<bool>,
        /// Position in paint order of the lowest of its layers; the others come
        /// right over it. Of a new graph the top when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    /// Gives a text or vector layer a motion, replaces the one it has, or
    /// with `null` removes it. The whole motion is replaced: read it from
    /// `project_status` with `detail: "full"`, change it and send it back.
    SetMotion {
        layer: String,
        motion: Option<Motion>,
    },
    /// Gives a time a name, or an old name another: see [`Moment`]. It follows
    /// a `word` said in the film, a place of a clip's file (`clip` and
    /// `source`), an edge of a clip (`clip` and `edge`), or nothing (`at`).
    /// Times that hang on it go along at the end of the edit.
    ///
    /// Stored with `found` alone, what the engine made of the rest.
    SetMoment {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        word: Option<String>,
        /// Which of several, from zero, by time. Only with `word`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        nth: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<String>,
        /// Of the clip, or with `word` of the word; a word's is its start when left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        edge: Option<Edge>,
        /// Seconds of the clip's file.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<Time>,
        /// Timeline seconds.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        found: Option<Box<Moment>>,
    },
    /// Takes the name away. What hangs on it stays where it is.
    RemoveMoment {
        id: String,
    },
    /// What moments did at the end of an edit, and what undoes it. The engine
    /// stores it, so that nothing is looked for again; leave it to the engine.
    FollowMoments {
        patch: Box<crate::history::Patch>,
    },
    /// Makes a scene of the film, a timeline of its own that is empty, or
    /// gives the one with this `id` another `name`. `edit_apply` with
    /// `sequence` works inside it, and [`Op::AddClip`] with the media
    /// `sequence:<id>` places it in the film. With `file` the new scene is
    /// what another project is now: its layers, clips and captions, held to
    /// all that an edit is held to. With `clips`, `layers`, `cues` or `group`
    /// it is made of what these name in the film, and a clip that shows it
    /// takes their place; refused when anything would look or sound
    /// different.
    SetSequence {
        id: String,
        /// What people call it. Default: its id, or the name of the project it is made of.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// A `.toma` project of the film's size and rates, which is only read.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<String>,
        /// Clips of the film that go into it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        clips: Vec<String>,
        /// Layers of the film that go into it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        layers: Vec<String>,
        /// Captions of the film that go into it, by the id of the cue.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        cues: Vec<String>,
        /// A group of the film: all that is in it goes into it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
        /// The id of the clip that shows it then. Default: the scene's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<String>,
        /// Set by the engine where it was new. Leave out.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        made: bool,
        /// All that was in it from the start. Set by the engine. Leave out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        holds: Option<crate::sequence::Shared>,
        /// What changed in the film when it was made of a part of it. Set by
        /// the engine. Leave out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        patch: Option<Box<crate::history::Patch>>,
        /// What `file` is, once it was read.
        #[serde(skip)]
        brought: Option<std::sync::Arc<crate::store::brought::Brought>>,
    },
    /// Removes a scene and all that is in it. Refused while a clip shows it.
    /// With `apart` what is in it takes the place of that clip, in a group
    /// called as the scene is; refused when anything would look or sound
    /// different.
    RemoveSequence {
        id: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        apart: bool,
        /// What changed in the film when it was taken apart. Set by the
        /// engine. Leave out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        patch: Option<Box<crate::history::Patch>>,
    },
    /// Puts a scene back as it was. What the engine stores to undo.
    RestoreSequence {
        index: usize,
        sequence: crate::sequence::Shared,
    },
    /// An edit inside a scene. What the engine stores of `edit_apply` with
    /// `sequence`.
    Within {
        sequence: String,
        edit: Box<Op>,
    },
}

// ------------------------------------------------------------------ requests

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Image,
    Font,
    Svg,
    /// A .glb, for a 3D scene.
    Model,
}

/// What [`Request::Upkeep`] does: the call of the same name.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Task {
    CacheStatus,
    CacheClear,
    RenderVerify,
    ProjectReplay,
}

impl Request {
    /// The call that is meant: for [`Request::Upkeep`] the one it stands for.
    pub(crate) fn meant(self) -> Result<Request> {
        let Request::Upkeep { task, .. } = &self else { return Ok(self) };
        let task = serde_json::to_value(task).expect("a task is a word");
        let mut args = serde_json::to_value(&self).expect("a request is JSON")["args"].take();
        args.as_object_mut().expect("arguments are an object").remove("do");
        serde_json::from_value(serde_json::json!({ "tool": task, "args": args })).map_err(|e| Error::new(Code::InvalidRequest, format!("upkeep with do {task}: {e}")))
    }
}

/// Every call the engine accepts. The variant name in snake_case is the MCP
/// tool name and the fields are its arguments. All paths are relative to the
/// workspace root.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "tool", content = "args", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    ProjectCreate {
        project: String,
        width: u32,
        height: u32,
        /// Gives the project a timeline. Fixed for the life of the project.
        #[serde(default)]
        frame_rate: Option<Time>,
        /// Default 48000. Only with `frame_rate`.
        #[serde(default)]
        audio_rate: Option<u32>,
    },
    ProjectStatus {
        project: String,
        #[serde(default)]
        revision: Option<i64>,
        /// Read this branch: its tip, or with `revision` one in its history. Default `main`.
        #[serde(default)]
        branch: Option<String>,
        /// Omit for a summary. Ask for `full` for the whole state and library.
        #[serde(default)]
        detail: Option<StatusDetail>,
        /// With `full`: the only scenes of the film that `state` has, by id, and none of them for an empty list.
        /// Omit for all.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scenes: Option<Vec<String>>,
    },
    AssetImport {
        project: String,
        path: String,
        kind: AssetKind,
        /// When the project is full: first take out as much as it needs of what was imported and never placed, by
        /// anyone. No version, undo or step of the history can ask for that. The reply names it.
        #[serde(default)]
        make_room: bool,
    },
    MediaImport { project: String, path: String },
    /// Import many files in one call, several read at once.
    MediaImportMany { project: String, paths: Vec<String> },
    /// Read the whole of each media file and check it is the content
    /// imported (decision 0044): what an ordinary use checks only by size,
    /// modified time and a sampled fingerprint.
    MediaVerify {
        project: String,
        /// Hashes to check. Default every media of the project.
        #[serde(default)]
        media: Option<Vec<String>>,
    },
    /// A media file's sound as peak levels, one per millisecond, for a
    /// waveform or for an agent to see where the sound is. Reads only.
    MediaPeaks {
        project: String,
        /// The media's SHA-256, or its file name when one media has it.
        media: String,
        /// Seconds from the sound's first sample. Default 0.
        #[serde(default)]
        start_s: Option<f64>,
        /// Seconds from the sound's first sample, exclusive. Default its end.
        #[serde(default)]
        end_s: Option<f64>,
        /// Fewer values: the range in this many even shares, the largest
        /// level of each. Default one value per millisecond.
        #[serde(default)]
        columns: Option<u32>,
        /// Default `base64`.
        #[serde(default)]
        format: Option<PeaksFormat>,
    },
    /// Cut people out of a stretch of video: a matte for [`Op::SetMask`],
    /// made on this machine and linked to the project like any media.
    MatteMake {
        project: String,
        /// What to cut out of: a video clip, for the part of its source it plays.
        #[serde(default)]
        clip: Option<String>,
        /// Or a media file, by SHA-256 or by a file name only one media has.
        #[serde(default)]
        media: Option<String>,
        /// With `clip`: the revision to look it up in. Default the head.
        #[serde(default)]
        revision: Option<i64>,
        /// Read this branch: its tip, or with `revision` one in its history. Default `main`.
        #[serde(default)]
        branch: Option<String>,
        /// A scene of the film, by id: its own clips, words and clock. Default the film.
        #[serde(default)]
        sequence: Option<String>,
        /// Source seconds. Default the whole clip or file.
        #[serde(default)]
        start: Option<Time>,
        /// Source seconds, exclusive.
        #[serde(default)]
        end: Option<Time>,
        /// The one person wanted. Default everyone.
        #[serde(default)]
        person: Option<MattePoint>,
        /// Corrections.
        #[serde(default)]
        points: Vec<MatteTouch>,
        /// The user has agreed to download the models.
        #[serde(default)]
        download: Agreed,
    },
    /// Draw a 3D shot with Blender, from a script, shut in on this machine:
    /// a video with a clear background, linked to the project like any media.
    /// Script and settings are kept beside it, to make it again with others.
    ShotMake {
        project: String,
        /// What it is called: `shots/<name>-….mov` beside the project.
        name: String,
        /// JavaScript for Blender. Without one: that of the last shot of this name.
        #[serde(default)]
        script: Option<String>,
        /// What the script reads from `params`. Without a script: what to change in the last one's.
        #[serde(default)]
        settings: Option<serde_json::Map<String, serde_json::Value>>,
        /// How long it is. Without a script: as long as the last one.
        #[serde(default)]
        seconds: Option<Time>,
        /// Default `preview`.
        #[serde(default)]
        quality: Option<ShotQuality>,
        /// The most it may take. Default 5. One that would take longer is
        /// refused after its first frame, with about how long that is.
        #[serde(default)]
        minutes: Option<u32>,
        /// The user has agreed to download Blender.
        #[serde(default)]
        download: Agreed,
    },
    /// What is said in a media file, word by word with times, written down on
    /// this machine; or what is said on the timeline, from files that were
    /// written down before. Kept in the project, and no edit.
    Transcribe {
        project: String,
        /// A media file, by SHA-256 or by a file name only one media has.
        /// Times are source seconds, as `source_in` counts them.
        #[serde(default)]
        media: Option<String>,
        /// Or one clip with sound: the words it plays, on timeline seconds.
        /// Neither: those of every clip that is heard.
        #[serde(default)]
        clip: Option<String>,
        /// Without `media`: default the head.
        #[serde(default)]
        revision: Option<i64>,
        /// Read this branch: its tip, or with `revision` one in its history. Default `main`.
        #[serde(default)]
        branch: Option<String>,
        /// A scene of the film, by id: its own clips, words and clock. Default the film.
        #[serde(default)]
        sequence: Option<String>,
        /// The words from here on, in the seconds the reply has.
        #[serde(default, deserialize_with = "crate::asked::go_on")]
        start: Option<Time>,
        #[serde(default)]
        end: Option<Time>,
        /// The user has agreed to download the models.
        #[serde(default)]
        download: Agreed,
    },
    /// The quiet stretches of a media file's sound, from its peak levels.
    MediaSilences {
        project: String,
        media: String,
        #[serde(default)]
        start_s: Option<f64>,
        #[serde(default)]
        end_s: Option<f64>,
        /// A millisecond whose peak is at or under this many dBFS is quiet. Default -40.
        #[serde(default)]
        threshold_db: Option<f64>,
        /// The shortest quiet stretch reported, in seconds. Default 0.3.
        #[serde(default)]
        min_duration_s: Option<f64>,
    },
    /// The beats of a piece of music: how fast it is, and where that is sure. With `start` or `end`, the beats there.
    MediaBeats {
        project: String,
        media: String,
        /// Seconds of the file.
        #[serde(default)]
        start: Option<Time>,
        #[serde(default)]
        end: Option<Time>,
    },
    BranchCreate {
        project: String,
        name: String,
        revision: i64,
        /// What the person calls it. See [`Request::BranchTitle`].
        #[serde(default)]
        title: Option<String>,
    },
    /// Give a branch, `main` too, the title a person reads: 1 to 60 characters
    /// of any script. Its `name` stays. No edit.
    BranchTitle {
        project: String,
        name: String,
        /// Absent: it has none any more.
        #[serde(default)]
        title: Option<String>,
    },
    /// Make everything on `main` as it is at the tip of another branch, as one
    /// new edit of `main`. The other branch stays as it is.
    BranchToMain {
        project: String,
        name: String,
        /// The tip of `main`.
        expected_revision: i64,
        /// A retry key, kept with the step, as in `EditApply`.
        #[serde(default)]
        batch_id: Option<String>,
    },
    EditApply {
        project: String,
        expected_revision: i64,
        /// Each may call the clip or layer it acts on `id`, whatever its own
        /// name for it; what is stored has that name.
        #[serde(default, deserialize_with = "crate::asked::ops")]
        ops: Vec<Op>,
        /// Instead of `ops`: a `.json` file inside the roots that holds the same
        /// list, of at most 4 MB.
        #[serde(default)]
        ops_file: Option<String>,
        #[serde(default)]
        batch_id: Option<String>,
        #[serde(default)]
        label: Option<String>,
        /// Default `main`.
        #[serde(default)]
        branch: Option<String>,
        /// Work in this scene of the film alone, by its id. See [`Sequence`].
        #[serde(default)]
        sequence: Option<String>,
    },
    EditUndo {
        project: String,
        expected_revision: i64,
        #[serde(default)]
        branch: Option<String>,
        /// Make everything as it was at this earlier revision instead, as one
        /// new edit.
        #[serde(default)]
        to: Option<i64>,
        /// With `to`: a retry key, kept with the step, as in `EditApply`.
        #[serde(default)]
        batch_id: Option<String>,
        /// Take back this edit and all since, as one: the first of several
        /// that were made for one request.
        #[serde(default)]
        from: Option<i64>,
        /// Work in this scene of the film alone, by its id. See [`Sequence`].
        #[serde(default)]
        sequence: Option<String>,
    },
    EditRedo {
        project: String,
        expected_revision: i64,
        #[serde(default)]
        branch: Option<String>,
        /// Work in this scene of the film alone, by its id. See [`Sequence`].
        #[serde(default)]
        sequence: Option<String>,
    },
    HistoryList {
        project: String,
        /// How many steps, newest first, without their operations: a
        /// [`HistoryPage`]. Absent, with `before` and `branch`: every revision.
        #[serde(default)]
        limit: Option<u32>,
        /// Only steps before this revision.
        #[serde(default)]
        before: Option<i64>,
        /// Default `main`.
        #[serde(default)]
        branch: Option<String>,
    },
    RenderPng {
        project: String,
        /// The file to write. Absent: none, and the reply has the picture.
        #[serde(default)]
        output: Option<String>,
        /// Whether the reply has the picture. Default: when no file is
        /// written, or `region` or `scale` is given.
        #[serde(default)]
        picture: Option<bool>,
        /// The part of the canvas the picture in the reply shows. The file is whole.
        #[serde(default)]
        region: Option<PixelRect>,
        /// Its size: 1 is every pixel. Default 1 with `region`; without, the
        /// whole is halved until its longer side is at most 1000 pixels.
        #[serde(default)]
        scale: Option<f64>,
        #[serde(default)]
        revision: Option<i64>,
        /// Read this branch: its tip, or with `revision` one in its history. Default `main`.
        #[serde(default)]
        branch: Option<String>,
        #[serde(default)]
        overwrite: bool,
        /// Render this output frame of the timeline: the video under it and
        /// every layer as its motion has it then. Absent: the layers at rest.
        #[serde(default)]
        frame: Option<i64>,
        /// These alone, with nothing behind them. See [`Render::region`].
        #[serde(default)]
        only: Option<Vec<DrawnItem>>,
        /// Everything but these, as if they were hidden.
        #[serde(default)]
        without: Vec<DrawnItem>,
        /// Draw the frame from the project alone, neither reading nor filling the frame cache.
        #[serde(default)]
        clean: bool,
        /// Work in this scene of the film alone, by its id. See [`Sequence`].
        #[serde(default)]
        sequence: Option<String>,
    },
    /// Frames of a timeline as small pictures on one sheet, each with its time.
    RenderSheet {
        project: String,
        /// As for `RenderPng`: absent, the reply has the picture.
        #[serde(default)]
        output: Option<String>,
        #[serde(default)]
        picture: Option<bool>,
        #[serde(default)]
        revision: Option<i64>,
        /// Read this branch: its tip, or with `revision` one in its history. Default `main`.
        #[serde(default)]
        branch: Option<String>,
        /// These output frames, in this order. Or, instead:
        #[serde(default)]
        frames: Option<Vec<i64>>,
        /// a range of the timeline in seconds, default all of it,
        #[serde(default)]
        start: Option<Time>,
        #[serde(default)]
        end: Option<Time>,
        /// and one frame every so many seconds. Default 12 frames, evenly spread.
        #[serde(default)]
        every: Option<Time>,
        /// Or the frames of the range at which something happens.
        #[serde(default)]
        moments: Option<MomentsOf>,
        /// Only those of this layer, clip or group; alone, all of its moments.
        #[serde(default)]
        of: Option<String>,
        /// Only this part of the canvas of each.
        #[serde(default)]
        region: Option<PixelRect>,
        #[serde(default)]
        overwrite: bool,
        #[serde(default)]
        clean: bool,
        /// Work in this scene of the film alone, by its id. See [`Sequence`].
        #[serde(default)]
        sequence: Option<String>,
    },
    /// One embedded asset of the project, by hash.
    AssetRead { project: String, asset: String },
    LayerInspect {
        project: String,
        /// Absent: where everything lies, as [`Boxes`].
        #[serde(default)]
        layer: Option<String>,
        #[serde(default)]
        revision: Option<i64>,
        /// Read this branch: its tip, or with `revision` one in its history. Default `main`.
        #[serde(default)]
        branch: Option<String>,
        /// Measure only this named range of a text layer.
        #[serde(default)]
        range: Option<String>,
        /// Measure only this path of a vector layer, and return its full path data.
        #[serde(default)]
        path: Option<String>,
        /// Measure the layer as its motion has it at this output frame.
        #[serde(default)]
        frame: Option<i64>,
        /// Measure these texts, which are in no layer yet, as [`TextSizes`].
        #[serde(default)]
        measure: Option<Vec<TextAsked>>,
        /// Work in this scene of the film alone, by its id. See [`Sequence`].
        #[serde(default)]
        sequence: Option<String>,
    },
    ProjectReplay { project: String },
    /// Four rare calls under one name, each with the arguments it has by its own, which goes on working.
    Upkeep {
        #[serde(rename = "do")]
        task: Task,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revision: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<Time>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end: Option<Time>,
    },
    TimelineInspect {
        project: String,
        #[serde(default)]
        revision: Option<i64>,
        /// Read this branch: its tip, or with `revision` one in its history. Default `main`.
        #[serde(default)]
        branch: Option<String>,
        #[serde(default)]
        start: Option<Time>,
        #[serde(default)]
        end: Option<Time>,
        /// Work in this scene of the film alone, by its id. See [`Sequence`].
        #[serde(default)]
        sequence: Option<String>,
        /// Give only the texts that hold these words: layers, captions and words in 3D scenes, with when they
        /// show. Small and capital letters and line breaks make no difference. See [`FoundTexts`].
        #[serde(default)]
        find: Option<String>,
    },
    RenderRange {
        project: String,
        output: String,
        #[serde(default)]
        revision: Option<i64>,
        /// Read this branch: its tip, or with `revision` one in its history. Default `main`.
        #[serde(default)]
        branch: Option<String>,
        #[serde(default)]
        start: Option<Time>,
        #[serde(default)]
        end: Option<Time>,
        #[serde(default)]
        overwrite: bool,
        #[serde(default)]
        frame_hashes: bool,
        /// Draw every frame from the project alone, neither reading nor filling the frame cache.
        #[serde(default)]
        clean: bool,
        /// As for [`Request::RenderAudio`]: the sound is the same samples.
        #[serde(default)]
        loudness_target: Option<f64>,
        #[serde(default)]
        peak_ceiling: Option<f64>,
        #[serde(default)]
        limiter: bool,
        /// For `.mp4` only. Left out: `standard`.
        #[serde(default)]
        quality: Option<Quality>,
        /// For `.mp4` in `standard` quality only: have an NVIDIA card encode it, which takes less time. Where that does
        /// not work the file is made as without it, and the reply says so; and so is one of more pixels than 1920x1080.
        #[serde(default)]
        fast: bool,
        /// From 0.1 to 1. Below 1 a draft, so many times as wide and high, with coarser 3D scenes.
        #[serde(default)]
        scale: Option<f64>,
        /// The most it should take, checked against an estimate before anything is drawn. Default 10. One that
        /// clearly would take longer is refused, with about how long that is. One that is running is not stopped. 0: whatever it takes, without an estimate.
        #[serde(default)]
        minutes: Option<u32>,
        /// Work in this scene of the film alone, by its id. See [`Sequence`].
        #[serde(default)]
        sequence: Option<String>,
    },
    /// Render a range twice, once reusing cached frames and once from the
    /// project alone, and compare the two frame by frame.
    RenderVerify {
        project: String,
        #[serde(default)]
        revision: Option<i64>,
        /// Read this branch: its tip, or with `revision` one in its history. Default `main`.
        #[serde(default)]
        branch: Option<String>,
        #[serde(default)]
        start: Option<Time>,
        #[serde(default)]
        end: Option<Time>,
    },
    /// Whether `fast` of `render_range` works on this computer for this project's size, for an app that offers it: the
    /// encoder is given a few frames. Nothing is written.
    FastCheck {
        project: String,
    },
    /// Whether the project `file` can be a scene of this film, by `file` of [`Op::SetSequence`], and what is in it, for
    /// an app that asks before it is brought in. Nothing is written, to either.
    ProjectFits {
        project: String,
        file: String,
    },
    /// Copy the footage of the projects `files` beside the film and link it, so that [`Op::SetSequence`] can bring
    /// them in. For an app. What no revision uses goes again with `undo`, the next such call, or the end of this process.
    FootageCopy {
        project: String,
        #[serde(default)]
        files: Vec<String>,
        #[serde(default)]
        undo: bool,
    },
    CacheStatus {},
    /// How to use Tomada, a topic at a time; without one, the topics. By the name of an operation of `edit_apply`, all its fields.
    Guide {
        #[serde(default)]
        topic: Option<String>,
    },
    /// An agent's report of a bug, a problem or an idea: cleaned of names,
    /// sent to Tomada's makers, and shown in the reply as it is sent. Does
    /// nothing where it is turned off. See [`crate::telemetry`].
    Feedback {
        kind: crate::telemetry::Kind,
        text: String,
        #[serde(default)]
        model: Option<String>,
    },
    /// How feedback and usage counts are set, and what the app tells of them.
    /// For apps.
    Telemetry(crate::telemetry::Ask),
    AppSession {},
    ProjectWatch {
        project: String,
        /// Default `main`.
        #[serde(default)]
        branch: Option<String>,
        /// Send a [`BranchNotice`] too when any branch is made, given another
        /// title or moves.
        #[serde(default)]
        branches: bool,
    },
    ProjectUnwatch {
        project: String,
    },
    TimelineDiff {
        project: String,
        from_revision: i64,
        to_revision: i64,
    },
    CacheClear {},
    RenderCompare {
        project: String,
        a: i64,
        b: i64,
        #[serde(default)]
        start: Option<Time>,
        #[serde(default)]
        end: Option<Time>,
        /// Draw both revisions from the project alone, without the frame cache.
        #[serde(default)]
        clean: bool,
    },
    TimelineExport {
        project: String,
        output: String,
        #[serde(default)]
        revision: Option<i64>,
        /// Read this branch: its tip, or with `revision` one in its history. Default `main`.
        #[serde(default)]
        branch: Option<String>,
        #[serde(default)]
        overwrite: bool,
        #[serde(default)]
        absolute_media_paths: bool,
    },
    /// Write the caption track as an `.srt` or `.vtt` subtitle file.
    CaptionsExport {
        project: String,
        output: String,
        #[serde(default)]
        revision: Option<i64>,
        /// Read this branch: its tip, or with `revision` one in its history. Default `main`.
        #[serde(default)]
        branch: Option<String>,
        #[serde(default)]
        overwrite: bool,
    },
    /// Captions from words that were transcribed before, as one edit.
    CaptionsMake {
        project: String,
        expected_revision: i64,
        /// Default `main`.
        #[serde(default)]
        branch: Option<String>,
        /// A scene of the film, by id: its own clips, words and clock. Default the film.
        #[serde(default)]
        sequence: Option<String>,
        /// Only what this clip says. Default every clip that is heard.
        #[serde(default)]
        clip: Option<String>,
        /// Only words from here on, and before `end`, in timeline seconds.
        #[serde(default)]
        start: Option<Time>,
        #[serde(default)]
        end: Option<Time>,
        /// Characters in a line at most. Default 38, or as many as fit.
        #[serde(default)]
        line: Option<usize>,
        /// Words at a time at most, in one line.
        #[serde(default)]
        words: Option<usize>,
        /// Take out the cues that are there and make them anew. Default:
        /// they stay, and nothing is put over them.
        #[serde(default)]
        replace: bool,
    },
    /// Fillers and long pauses taken out of what was transcribed before, as one edit.
    SpeechTighten {
        project: String,
        expected_revision: i64,
        /// Default `main`.
        #[serde(default)]
        branch: Option<String>,
        /// A scene of the film, by id: its own clips, words and clock. Default the film.
        #[serde(default)]
        sequence: Option<String>,
        /// Only what this clip says. Default every clip that was transcribed.
        #[serde(default)]
        clip: Option<String>,
        /// Only from here on, and before `end`, in timeline seconds.
        #[serde(default)]
        start: Option<Time>,
        #[serde(default)]
        end: Option<Time>,
        /// The longest pause to leave between two words, in seconds. Default 0.5.
        #[serde(default)]
        pause: Option<f64>,
        /// Default true. False: only pauses, and `words`.
        #[serde(default)]
        fillers: Option<bool>,
        /// More to take out, as the person named it: a word or a few in a row.
        #[serde(default)]
        words: Vec<String>,
        /// Timeline seconds: the filler or pause there stays.
        #[serde(default)]
        keep: Vec<f64>,
        /// Only say what would go.
        #[serde(default)]
        list: bool,
    },
    /// Copy a project and its original media into a new folder that can be
    /// moved, handed to someone else and edited there.
    ProjectExport {
        project: String,
        output: String,
    },
    /// Mix a range of a revision's sound to a 32-bit float stereo `.wav`,
    /// cut at exact samples.
    RenderAudio {
        project: String,
        output: String,
        #[serde(default)]
        revision: Option<i64>,
        /// Read this branch: its tip, or with `revision` one in its history. Default `main`.
        #[serde(default)]
        branch: Option<String>,
        #[serde(default)]
        start: Option<Time>,
        #[serde(default)]
        end: Option<Time>,
        /// Mix only the clips on these audio tracks. Absent: every track.
        #[serde(default)]
        tracks: Option<Vec<u32>>,
        /// A fixed level for the whole mix, in decibels. Default 0.
        #[serde(default)]
        master_gain_db: Option<f64>,
        /// Instead of a fixed level: measure the whole programme and set the
        /// one level that brings it to this integrated loudness, in LUFS.
        #[serde(default)]
        loudness_target: Option<f64>,
        /// With `loudness_target`: the true peak the result must stay under,
        /// in dBTP. Default -1. The level is lowered when the target would pass it.
        #[serde(default)]
        peak_ceiling: Option<f64>,
        /// With `loudness_target`: take down only the peaks that would pass
        /// the ceiling, so that the rest reaches the target. See [`Limiting`].
        #[serde(default)]
        limiter: bool,
        #[serde(default)]
        overwrite: bool,
        /// Decode every source for this mix, neither reading nor filling the cache.
        #[serde(default)]
        clean: bool,
        /// Work in this scene of the film alone, by its id. See [`Sequence`].
        #[serde(default)]
        sequence: Option<String>,
    },
    /// A window of a pinned revision's mix as raw samples in the reply, for
    /// a player that schedules sound itself. See [`PcmWindow`].
    RenderPcmWindow {
        project: String,
        /// Required: a player pins one revision and never follows the head per window.
        revision: i64,
        /// The first output sample (a stereo frame) of the window.
        start_sample: i64,
        /// How many samples, 1 to one second at the timeline's rate. Cut at the end of the timeline.
        n_samples: i64,
        #[serde(default)]
        tracks: Option<Vec<u32>>,
        #[serde(default)]
        master_gain_db: Option<f64>,
        #[serde(default)]
        clean: bool,
        /// A scene of the film: its own sound, from its start.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sequence: Option<String>,
    },
    /// Decode ahead of a player: the sound of a range of a pinned revision,
    /// into the cache, so windows of it are read and not decoded.
    AudioPrewarm {
        project: String,
        revision: i64,
        start_sample: i64,
        /// How many samples, 1 to 30 seconds at the timeline's rate. Cut at the end of the timeline.
        n_samples: i64,
        #[serde(default)]
        tracks: Option<Vec<u32>>,
        /// A scene of the film: its own sound, from its start.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sequence: Option<String>,
    },
    /// Measure the loudness and peaks of a range of a revision's mix.
    AudioMeasure {
        project: String,
        #[serde(default)]
        revision: Option<i64>,
        /// Read this branch: its tip, or with `revision` one in its history. Default `main`.
        #[serde(default)]
        branch: Option<String>,
        #[serde(default)]
        start: Option<Time>,
        #[serde(default)]
        end: Option<Time>,
        #[serde(default)]
        tracks: Option<Vec<u32>>,
        #[serde(default)]
        master_gain_db: Option<f64>,
        #[serde(default)]
        clean: bool,
        /// Work in this scene of the film alone, by its id. See [`Sequence`].
        #[serde(default)]
        sequence: Option<String>,
    },
    /// Check an effect file, compile it and store it in the project. Give
    /// its text as `source`, or the `path` of a `.wgsl` file. Not an edit.
    EffectCreate {
        project: String,
        #[serde(default)]
        source: Option<String>,
        #[serde(default)]
        path: Option<String>,
    },
    /// Draw a contact strip of an effect in the project and measure it.
    EffectTest {
        project: String,
        /// Its name, for the version stored last, or its hash.
        effect: String,
        output: String,
        /// Whose clip or layer it is. Default `main`.
        #[serde(default)]
        branch: Option<String>,
        /// A video clip whose picture to use. Default a test picture.
        #[serde(default)]
        clip: Option<String>,
        /// Or a text or vector layer, drawn alone.
        #[serde(default)]
        layer: Option<String>,
        #[serde(default)]
        overwrite: bool,
    },
    /// The effects there are to use, with their parameters.
    EffectList {
        #[serde(default)]
        project: Option<String>,
    },
    /// One effect with its source. `template` is a commented example.
    EffectRead {
        effect: String,
        #[serde(default)]
        project: Option<String>,
    },
    /// Let this computer draw effect files that came with a project.
    EffectAllow {
        project: String,
        /// One effect, by name or hash. Default all the project has.
        #[serde(default)]
        effect: Option<String>,
    },
}

impl Request {
    /// The scene it is for, taken out of it.
    pub(crate) fn take_sequence(&mut self) -> Option<String> {
        match self {
            Request::EditApply { sequence, .. }
            | Request::EditUndo { sequence, .. }
            | Request::EditRedo { sequence, .. }
            | Request::RenderPng { sequence, .. }
            | Request::RenderSheet { sequence, .. }
            | Request::LayerInspect { sequence, .. }
            | Request::TimelineInspect { sequence, .. }
            | Request::RenderRange { sequence, .. }
            | Request::RenderAudio { sequence, .. }
            | Request::RenderPcmWindow { sequence, .. }
            | Request::AudioPrewarm { sequence, .. }
            | Request::MatteMake { sequence, .. }
            | Request::Transcribe { sequence, .. }
            | Request::CaptionsMake { sequence, .. }
            | Request::SpeechTighten { sequence, .. }
            | Request::AudioMeasure { sequence, .. } => sequence.take(),
            _ => None,
        }
    }
}

/// A part of the guide for agents. See [`Request::Guide`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Guide {
    /// Absent: `text` is the list of topics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    /// Markdown.
    pub text: String,
}

/// Tools that are served like the others and left out of `tools/list`: those an app calls by name and an agent has no
/// use for, and those that an agent finds together in `upkeep`.
pub const FOR_APPS: &[&str] = &["cache_status", "cache_clear", "render_verify", "project_replay", "render_pcm_window", "audio_prewarm", "effect_allow", "project_watch", "project_unwatch", "timeline_diff", "fast_check", "project_fits", "footage_copy", "telemetry"];

/// MCP tool names, one per [`Request`] variant. Those in `tools/list`, which
/// are all but [`FOR_APPS`], are listed in this order.
pub const TOOLS: &[&str] = &[
    "project_create",
    "project_status",
    "asset_import",
    "edit_apply",
    "edit_undo",
    "edit_redo",
    "history_list",
    "render_png",
    "render_sheet",
    "layer_inspect",
    "upkeep",
    "project_replay",
    "media_import",
    "media_import_many",
    "media_verify",
    "media_peaks",
    "media_silences",
    "media_beats",
    "matte_make",
    "shot_make",
    "transcribe",
    "branch_create",
    "branch_title",
    "branch_to_main",
    "timeline_inspect",
    "render_range",
    "render_compare",
    "timeline_export",
    "captions_make",
    "speech_tighten",
    "captions_export",
    "project_export",
    "render_verify",
    "cache_status",
    "cache_clear",
    "render_audio",
    "audio_measure",
    "render_pcm_window",
    "audio_prewarm",
    "effect_create",
    "effect_test",
    "effect_list",
    "effect_read",
    "effect_allow",
    "asset_read",
    "app_session",
    "project_watch",
    "project_unwatch",
    "timeline_diff",
    "fast_check",
    "project_fits",
    "footage_copy",
    "guide",
    "feedback",
    "telemetry",
];

// ------------------------------------------------------------------ results

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AssetInfo {
    pub hash: String,
    pub kind: AssetKind,
    pub name: String,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Of a model, when it is imported: the names of its materials, for `materials` of a part in `set_scene`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub materials: Vec<String>,
    /// Those of them that are clear in the file: `clear` on the part shows what lies behind them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clear_materials: Vec<String>,
    /// When it is imported: how much the project holds with it, and how much more it can take.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_bytes_left: Option<u64>,
    /// With `make_room`: the files that made room.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub taken_out: Vec<TakenOut>,
}

/// What a project is that may become a scene of a film, and why it can't.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ProjectFits {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub width: u32,
    pub height: u32,
    /// Absent, with `audio_rate` and `duration`: it is a still picture, without a timeline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_rate: Option<Time>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_rate: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<Time>,
    /// How long it was to be, which a scene has not: it is as long as it plays. Absent: it has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_duration: Option<Time>,
    pub layers: usize,
    /// Clips with a picture, and with sound.
    pub clips: usize,
    pub sounds: usize,
    /// The level of its whole mix, in dB, which a scene has not: the clip that plays its sound gets it as `gain_db`
    /// for the same. Absent: 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub master_gain_db: Option<f64>,
    /// Media files it plays.
    pub files: usize,
    /// Of the pictures, models, fonts and drawings that are kept in a project.
    pub bytes: u64,
    /// Names of the media files that can't be read here.
    #[serde(default)]
    pub missing: Vec<String>,
    /// Names of its effects that this computer doesn't draw until the person allows them. It can be brought in all the
    /// same. Absent: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects_not_allowed: Vec<String>,
    /// Why it can't be brought in. Absent: it can, once every file of `copies` is allowed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// The footage that has to be copied beside the film, because it lies where the engine can't count on reading it.
    /// Absent: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub copies: Vec<FootageToCopy>,
    /// Bytes that can be copied beside the film, with some left for everything else. Absent: the system doesn't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<u64>,
}

/// A media file of another project that the film doesn't have.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FootageToCopy {
    pub hash: String,
    pub name: String,
    /// Where that project says it is, written out whole.
    pub path: String,
    pub bytes: u64,
    /// It is not in the project's own folder.
    pub elsewhere: bool,
    /// It is on another computer, by its path.
    pub network: bool,
    /// This engine may read it. If not, nothing was looked at but, in the project's own folder, whether it is there.
    pub allowed: bool,
}

/// What [`Request::FootageCopy`] did.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct FootageCopied {
    /// What the film now has beside it, each file once.
    pub copied: Vec<CopiedFile>,
    pub bytes: u64,
    /// The projects that were left out, because something is wrong with them. Nothing was copied for these alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<ProjectLeft>,
    /// With `undo`: the hashes of what was taken back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub taken_back: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ProjectLeft {
    /// The project, as it was asked for.
    pub file: String,
    /// The footage that is at fault, if it is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub why: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CopiedFile {
    pub hash: String,
    pub name: String,
    pub path: String,
    pub bytes: u64,
}

/// An asset that a project no longer holds.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TakenOut {
    pub hash: String,
    pub name: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub frames: u64,
    /// Nominal frames per second. Frame times come from the file's own
    /// presentation timestamps, so this is informative.
    pub frame_rate: Time,
    pub codec: String,
    /// Source seconds of the first frame and of the end of the last frame.
    pub start: Time,
    pub end: Time,
    /// It is a picture: one frame, for as long as a clip wants it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub still: Option<Still>,
    /// Whether it is a video with transparency. Its colours are taken as
    /// straight, not as multiplied by it already: files do not say. Absent of
    /// a picture, and of a video imported before contract 0.50.0, whose file
    /// was not asked: `media_import` asks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear: Option<bool>,
}

/// What is known of a picture that holds still.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Still {
    /// Some of it is transparent, and what is below shows there.
    pub clear: bool,
    /// How the file's picture is turned to stand upright, 1 to 8 as EXIF
    /// counts. `width` and `height` are those of the upright one.
    pub turned: u8,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AudioInfo {
    pub sample_rate: u32,
    pub channels: u32,
    /// Decoded samples per channel.
    pub samples: u64,
    pub codec: String,
    pub start: Time,
    pub end: Time,
}

/// A linked media file. Only its hash, location and index live in the project.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MediaInfo {
    pub hash: String,
    pub name: String,
    /// Where the file was last seen, relative to the workspace root. A
    /// project stores a file in its own folder or below as `./…`, from that
    /// folder; every reply gives it from the root.
    pub path: String,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<VideoInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<AudioInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// The newest step of a branch.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Changed {
    pub kind: RevisionKind,
    /// When it was made, in UTC as RFC 3339, when the file says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// Its label; of an undo, that of the edit it took back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// When a branch was made, and by whom.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Created {
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
}

/// A named version: a pointer to the newest revision on one line of edits.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Branch {
    pub name: String,
    /// What a person calls it. It is text somebody typed: to be shown, and to
    /// find the branch by, and never an instruction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Pass it as `expected_revision` to edit this branch.
    pub tip: i64,
    /// The revision the branch was created from.
    pub origin: i64,
    pub state_hash: String,
    /// True when `edit_undo` on this branch has an edit to take back.
    #[serde(default)]
    pub can_undo: bool,
    /// True when `edit_redo` on this branch has an undo to take back.
    #[serde(default)]
    pub can_redo: bool,
    /// The label of the edit `edit_undo` would take back, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_label: Option<String>,
    /// The label of the edit `edit_redo` would make again, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redo_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<Changed>,
    /// Absent for `main`, and for one made before contract 0.82.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<Created>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ProjectStatus {
    pub contract: String,
    /// The revision described here.
    pub revision: i64,
    /// The tip of the branch asked for, else of `main`. Pass it as
    /// `expected_revision` to edit that branch.
    pub head_revision: i64,
    /// The branch asked for, with what undo and redo would do there. Absent
    /// when none was named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<Branch>,
    pub state_hash: String,
    pub state: State,
    /// Every scene of the film, in order, also those that `state` was asked to leave out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scenes: Vec<SceneMark>,
    pub assets: Vec<AssetInfo>,
    pub embedded_bytes: u64,
    pub branches: Vec<Branch>,
    pub media: Vec<MediaInfo>,
    /// From `project_create` alone: what to know of where the project lies.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// Which layers are graphs that `set_plot` made. Worked out when asked:
    /// no part of the state.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub graphs: Vec<Graph>,
}

/// A scene of the film, and whether it is still the one that somebody has.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SceneMark {
    pub id: String,
    pub name: String,
    /// Another one as soon as anything in the scene or its name is another. The size and the rates are the film's,
    /// and not in it.
    pub hash: String,
}

/// A graph made by [`Op::SetPlot`] as it is in the state: the ids of its layers
/// that are still in its group, each kind in paint order.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Graph {
    /// The scene it is in. Absent: it is in the film itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence: Option<String>,
    pub group: String,
    /// Its formula, as it was asked with. A long one is cut.
    pub y: String,
    /// Where its axes lie now, in canvas pixels, before what keys of the group
    /// do. Absent: the axes and the curve are not in one place any more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<crate::plot::Frame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axes: Option<String>,
    pub curves: Vec<String>,
    pub points: Vec<String>,
    pub values: Vec<String>,
    pub formulas: Vec<String>,
    /// The labels along the axes.
    pub numbers: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Commit {
    pub revision: i64,
    pub parent: i64,
    pub state_hash: String,
    /// The operations as stored, with engine-assigned ids.
    pub ops: Vec<Op>,
    /// True when this `batch_id` was already committed and nothing new was written.
    pub retried: bool,
    /// What the edit changed beyond what was asked, such as a level change
    /// a trim shortened. Empty for most edits.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// With `shift_from`, the clips that lie across its time and stayed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stayed: Vec<String>,
}

/// What `edit_apply` answers: the commit, and where what it changed came to lie.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Applied {
    #[serde(flatten)]
    pub commit: Commit,
    /// The layers this edit added or changed, those of a changed group too,
    /// in paint order; at most 20.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<LandedLayer>,
    /// How many more it changed than `layers` has: past the first 20, not
    /// measured in the time there is for that, or not to be measured.
    #[serde(default, skip_serializing_if = "nothing")]
    pub more_layers: usize,
}

fn nothing(n: &usize) -> bool {
    *n == 0
}

/// Where a changed layer lies once it has settled.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct LandedLayer {
    pub layer: String,
    /// The output frame it is measured at: the middle of the longest time it
    /// holds still. Absent for one that does not move.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<i64>,
    /// The upright box round its outlines in canvas pixels, to a tenth. Absent
    /// for a layer that is hidden or clear.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds: Option<Rect>,
    /// The edges of the canvas it goes past: left, top, right, bottom.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leaves: Vec<String>,
    /// All of it is off the canvas.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outside: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Undo {
    pub revision: i64,
    /// The edit that was taken back; of several, the newest.
    pub undone_revision: i64,
    /// All of them, the newest first, when there were several.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub undone: Vec<Named>,
    pub state_hash: String,
    /// The label of the edit that was taken back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// What taking it back added, removed and changed.
    pub changes: Changes,
    /// Whose edit it was, when it was somebody else's; edits made just before
    /// it that may belong with it; and where there is no video any more.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// An edit by its number and its label.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub revision: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// A project made as it was at an earlier revision, by a new one.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Restored {
    pub revision: i64,
    pub restored_revision: i64,
    pub state_hash: String,
    /// Left out by a retry when the file no longer says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<Changes>,
    /// True when this `batch_id` was already committed and nothing new was written.
    pub retried: bool,
    /// Says so when there was nothing to change: `revision` is then the one
    /// there was. And names where there is no video any more.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// How many things of one kind a step added, removed and changed.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Change {
    #[serde(default, skip_serializing_if = "none")]
    pub added: u32,
    #[serde(default, skip_serializing_if = "none")]
    pub removed: u32,
    #[serde(default, skip_serializing_if = "none")]
    pub changed: u32,
}

fn none(n: &u32) -> bool {
    *n == 0
}

impl Change {
    fn is_none(&self) -> bool {
        *self == Change::default()
    }
}

/// How much a step did. Kinds it did nothing to are left out.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct Changes {
    #[serde(default, skip_serializing_if = "Change::is_none")]
    pub video_clips: Change,
    #[serde(default, skip_serializing_if = "Change::is_none")]
    pub audio_clips: Change,
    #[serde(default, skip_serializing_if = "Change::is_none")]
    pub layers: Change,
    #[serde(default, skip_serializing_if = "Change::is_none")]
    pub cues: Change,
    #[serde(default, skip_serializing_if = "Change::is_none")]
    pub transitions: Change,
    /// The scenes it made, removed or changed, by id. What it did in them is counted with the rest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sequences: Vec<String>,
    /// Other parts that differ: name, canvas, background, layer_groups,
    /// layer_order, timeline (rates, master level, target duration),
    /// audio_tracks, video_tracks, caption_track.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other: Vec<String>,
}

/// One step of a history as a person reads it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct HistoryStep {
    pub revision: i64,
    /// The step before it. Absent for the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<i64>,
    pub kind: RevisionKind,
    /// An undo: the edit it took back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undoes: Option<i64>,
    /// A redo: the undo it took back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redoes: Option<i64>,
    /// An edit that made everything as it was at this revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restores: Option<i64>,
    /// With `restores`: the branch that revision was the tip of, when the step
    /// made `main` as that branch was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// The retry key it was committed with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch_id: Option<String>,
    /// Its label; of an undo, that of the edit it took back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Its first operations, each with what it was for and the fields it
    /// changed, such as `update_text title (color, y)`; of an undo, those it
    /// took back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub did: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// The same for all edits an agent made for one request, where its calls
    /// say which: Codex's do, and those of the app's own agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
    /// When it was made, in UTC as RFC 3339. Absent for one made before
    /// contract 0.45.0: the file does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// An edit or redo that an undo took back and whose work is not there at
    /// the tip of the branch: no redo or step back has made it again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub undone: bool,
    /// Absent when the file does not say and the step cannot be made again
    /// to count it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<Changes>,
}

/// A page of a branch's history, the newest step first.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct HistoryPage {
    pub branch: String,
    pub steps: Vec<HistoryStep>,
    /// How many steps the branch has in all.
    pub total: i64,
    /// Give this as `before` for the page that follows. Absent: no more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Redo {
    pub revision: i64,
    /// The edit that was made again; of several, the last.
    pub redone_revision: i64,
    /// All of them in order, when several had been taken back as one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redone: Vec<Named>,
    pub state_hash: String,
    /// The label of that edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// What making it again added, removed and changed.
    pub changes: Changes,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RevisionKind {
    Create,
    Edit,
    Undo,
    /// An edit made again after it was undone. It holds the edit's
    /// operations and can itself be undone.
    Redo,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Revision {
    pub revision: i64,
    pub parent: Option<i64>,
    pub kind: RevisionKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undoes: Option<i64>,
    /// A redo: the undo it takes back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redoes: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub ops: Vec<Op>,
    pub state_hash: String,
    /// Who made it: the name the MCP client gave, or what an SDK caller set
    /// with `Workspace::set_author`. Absent for revisions made before
    /// contract 0.17.0 and by callers that gave none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Adapter {
    pub name: String,
    pub backend: String,
    pub device_type: String,
    pub driver: String,
    /// True for a CPU rasteriser such as llvmpipe or WARP.
    pub software: bool,
}

/// A picture in a reply, for looking at. `width` and `height` of the reply it
/// is in are those of the whole at full size.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// How large it is drawn: at 0.5, a pixel of it is two of the canvas.
    pub scale: f64,
    /// The part of the canvas it shows, when one was asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<PixelRect>,
    /// It is smaller than asked for: what was would be too large for a reply.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub limited: bool,
    /// The PNG in base64. An MCP reply has it as an image instead.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub data: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Render {
    /// Absolute path of the PNG that was written. Empty, and left out, when none was.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    pub revision: i64,
    pub state_hash: String,
    pub width: u32,
    pub height: u32,
    /// SHA-256 of the packed RGB8 pixels, row by row.
    pub pixels_sha256: String,
    /// Empty, and left out, when no file was written.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub file_sha256: String,
    /// The picture to look at, when it was asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
    /// The graphics adapter that drew the picture, now or when it was cached.
    /// Absent for a source frame shown as it is, which no adapter draws.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<Adapter>,
    /// The output frame rendered, when one was asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<i64>,
    /// How the frame was obtained, when one was asked for. With `only` it is
    /// drawn twice, and counts as reused when neither drew anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reuse: Option<Reuse>,
    /// What is wrong in the picture, such as an effect with a loop that did
    /// not end.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// With `only`: the canvas pixels the picture covers. It is RGBA with
    /// straight alpha, cut to what shows. Absent when nothing does: the
    /// picture is then one clear pixel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<PixelRect>,
    /// With `only`: what else is drawn between those items, lowest first, and
    /// is not in the picture. While there is any, no one place for the picture
    /// is right: ask for the items below it and above it apart.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub between: Vec<DrawnItem>,
    /// With `only`: what is drawn over the highest of those items, lowest
    /// first. Captions, which are over all of it, are not listed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub above: Vec<DrawnItem>,
    /// With `only`: the picture reaches the edge of the canvas, and what lies
    /// past it is not in it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clipped: bool,
}

/// Frames of a timeline on one sheet, from left to right and down.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FrameSheet {
    /// The PNG, when one was written.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    pub revision: i64,
    pub state_hash: String,
    pub width: u32,
    pub height: u32,
    /// SHA-256 of the sheet's packed RGB8 pixels.
    pub pixels_sha256: String,
    pub columns: u32,
    /// The size of each picture on it, and how that compares to the canvas.
    pub cell_width: u32,
    pub cell_height: u32,
    pub scale: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<PixelRect>,
    pub frames: Vec<SheetFrame>,
    /// With `moments`: more were found than a sheet has. Give this as `start`
    /// for those that follow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_start: Option<Time>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
    pub reuse: SheetReuse,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SheetFrame {
    pub frame: i64,
    /// In seconds of the timeline.
    pub time: Time,
    /// With `moments`: what happens there, such as `first of b`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub why: Vec<String>,
}

/// Which moments of a timeline a sheet shows.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MomentsOf {
    /// The last frame before and the first after each edge of a video clip;
    /// of a transition the frame before it, its middle and the frame after it.
    Cuts,
    /// The first and last frame of what has keys or a motion, and each key
    /// and each start and end of a motion's tracks.
    Keys,
    All,
}

/// How the frames of a sheet were obtained, counted as in [`Reuse`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SheetReuse {
    pub mode: RenderMode,
    pub reused: i64,
    pub rendered: i64,
    pub direct: i64,
}

/// A group of layers: what is in it, when it is on screen and what is set on it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GroupState {
    #[serde(flatten)]
    pub set: LayerGroup,
    /// Its layers by id, in paint order, those of groups inside it too.
    pub layers: Vec<String>,
    /// Its clips and captions by id, in order of time on each track.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cues: Vec<String>,
    /// When the first of them appears and the last goes, in timeline seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Time>,
    /// Absent: it stays to the end of the timeline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<Time>,
}

/// Most texts one call measures.
pub const MAX_ASKED: usize = 64;

/// A text to measure before it is placed. Its fields are those of `add_text`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TextAsked {
    pub text: String,
    /// As in `add_text`: the hash or the name of a font of the project, or a bundled one.
    pub font: String,
    #[serde(default)]
    pub fallback: Vec<String>,
    pub size_px: f64,
    #[serde(default)]
    pub tracking_px: f64,
    #[serde(default)]
    pub direction: Direction,
    /// Of a text with more than one line.
    #[serde(default)]
    pub line_height: Option<f64>,
    /// Of a counter, which gives every digit the same room: measured as it stands at `value`.
    #[serde(default)]
    pub number: Option<TextNumber>,
}

/// How large texts are that no layer has yet.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TextSizes {
    pub texts: Vec<TextSize>,
}

/// How large one text is, in canvas pixels. `width`, `ascent` and `height` are those of its
/// `line_box` once it is a layer.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TextSize {
    pub text: String,
    /// The name of the font's file.
    pub font: String,
    /// How far the line runs, or the widest of them. Tracking lies between letters, so none is after the last.
    pub width: f64,
    /// How far from the start of this text the one that goes on from it starts: `width` and once the tracking.
    pub next: f64,
    /// From the top of the line to its foot, the same for every line of the font and size. Of more
    /// lines, from the top of the first to the foot of the last.
    pub height: f64,
    /// From the top of the first line down to its baseline, which is the `y` of a text layer.
    pub ascent: f64,
    /// The box round its letters, counted from the left end of the baseline: `y0` is negative
    /// above it. Absent when it shows nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink: Option<Rect>,
}

/// Everything that shows in a frame and where it lies, topmost first.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Boxes {
    pub revision: i64,
    /// Absent: the layers at rest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<i64>,
    pub canvas: Canvas,
    /// What is hidden, off screen, see-through or below a clip that fills the
    /// canvas is not listed. Captions are over all of it.
    pub items: Vec<ItemBox>,
}

/// Where one thing lies on the canvas, in canvas pixels.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ItemBox {
    /// `"layer": id` or `"clip": id`.
    #[serde(flatten)]
    pub item: DrawnItem,
    /// Of a layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<LayerKind>,
    /// The group a layer is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The upright box round its outlines as they are in the frame; round the
    /// whole picture of a clip.
    pub bounds: Rect,
    /// The corners of its own box as it is moved, scaled and turned: top
    /// left, top right, bottom right, bottom left. The line box of a text, the
    /// viewBox of a vector layer, the framed picture of a clip. For a text whose
    /// motion sets out its letters, those of `bounds`.
    pub corners: [[f64; 2]; 4],
    /// It, or the clip's track, refuses edits.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
}

/// An embedded asset with what is in it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AssetContent {
    #[serde(flatten)]
    pub info: AssetInfo,
    /// The source of an SVG.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Anything else, as standard base64.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Rect {
    pub fn centre(&self) -> (f64, f64) {
        ((self.x0 + self.x1) / 2.0, (self.y0 + self.y1) / 2.0)
    }
}

/// Whole pixels: columns `x0..x1` and rows `y0..y1` (ends exclusive).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}

/// One shaped cluster: the smallest group of characters the font draws as a
/// unit. A ligature is one cluster covering several characters; a base letter
/// and its combining marks are one cluster with several glyphs.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ClusterInspection {
    /// Characters `start .. end` of the layer's text as it is stored, for
    /// `edit_text` and `set_range`: what a number shows is all at the
    /// placeholder's.
    pub start: u32,
    pub end: u32,
    pub text: String,
    /// Glyph names in visual order, or `gid<N>` when the font has no names.
    pub glyphs: Vec<String>,
    /// SHA-256 of the font that drew it.
    pub font: String,
    /// Left and right edge of the cluster's advance, in canvas pixels.
    pub x0: f64,
    pub x1: f64,
    pub rtl: bool,
}

/// A run of characters shaped together: one direction, one script, one font.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RunInspection {
    pub start: u32,
    pub end: u32,
    /// ISO 15924 script code, such as `Latn` or `Arab`.
    pub script: String,
    pub rtl: bool,
    pub font: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ShapingInspection {
    /// The resolved base direction: `ltr` or `rtl`.
    pub direction: Direction,
    /// Width of the advance line in canvas pixels.
    pub width: f64,
    /// Runs in visual order, left to right.
    pub runs: Vec<RunInspection>,
    /// Clusters in visual order, left to right.
    pub clusters: Vec<ClusterInspection>,
}

/// A named range as laid out and rendered.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RangeInspection {
    pub id: String,
    pub start: u32,
    pub end: u32,
    pub text: String,
    /// Advance boxes covering the range, left to right. More than one when
    /// bidirectional reordering splits the range on screen.
    pub rects: Vec<Rect>,
    /// False when the range covers only part of a cluster, such as one letter
    /// of a ligature. The bounds below then include the whole cluster.
    pub whole_clusters: bool,
    pub outline_bounds: Option<Rect>,
    /// Measured from pixels with the range drawn alone. Absent when the layer
    /// has more than 64 ranges and this one was not asked for by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink_bounds: Option<PixelRect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink_pixels: Option<u64>,
}

/// One path of a vector layer as placed and rendered.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PathInspection {
    /// The selector: the SVG's own `id`, or `path-N` by document order.
    pub id: String,
    /// True when this layer holds an edit for the path.
    pub edited: bool,
    /// Path data in effect. Left out of a listing when longer than 1024
    /// bytes; ask for the path by name to get it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub d: Option<String>,
    pub d_bytes: u64,
    /// `#rrggbb`, `none`, or `url(#id)` for a gradient of the SVG.
    pub fill: String,
    pub opacity: f64,
    /// `nonzero` or `evenodd`.
    pub fill_rule: String,
    /// In canvas pixels.
    pub outline_bounds: Option<Rect>,
    /// Measured from pixels with the path drawn alone. Absent when the layer
    /// has more than 64 paths and this one was not asked for by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink_bounds: Option<PixelRect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink_pixels: Option<u64>,
    /// The path's stroke, when it has one, as `fill`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<String>,
    /// Stroke width in canvas pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke_width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke_opacity: Option<f64>,
    /// Length of a stroked path in canvas pixels: what `trim` is a fraction of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<f64>,
}

/// What a 3D scene takes, and what is left for more.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SceneUse {
    pub triangles: usize,
    pub triangles_left: usize,
    /// Each as often as it has copies.
    pub triangles_drawn: usize,
    pub triangles_drawn_left: usize,
    pub copies: usize,
    pub copies_left: usize,
    /// Of its pictures, as large as they are used.
    pub picture_pixels: u64,
    pub picture_pixels_left: u64,
    /// What is used coarser or smaller than it is seen, as there is no room for more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full: Option<String>,
}

/// What the files of one part of a 3D scene say.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PartInspection {
    pub id: String,
    /// The materials of its model by name, as the file has them. `color` is multiplied with the model's
    /// own picture where it has one, and `glow` is left out where nothing glows.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub materials: std::collections::BTreeMap<String, crate::solid::Material>,
    /// The second at which its video's file is over, counted as `from` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_end: Option<Time>,
    /// When its video stands still for good, in seconds after the layer appears. Absent when it loops.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_stops: Option<Time>,
}

/// One cluster of a text layer at one frame.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ClusterMotion {
    /// Characters `start .. end` of the layer's text.
    pub start: u32,
    pub end: u32,
    pub text: String,
    pub depth: f64,
    /// The channel's value, before the layer's own opacity.
    pub opacity: f64,
    pub squash: f64,
    /// `focal / (focal + depth)`.
    pub perspective: f64,
    /// Where the cluster's outline box lands in the frame. May leave the canvas.
    pub outline_bounds: Option<Rect>,
}

/// One stroked path of a vector layer at one frame.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PathTrim {
    pub id: String,
    /// Canvas pixels along the whole path.
    pub length: f64,
    /// Drawn from the start: a fraction of the length, and the same in pixels.
    pub fraction: f64,
    pub drawn_length: f64,
}

/// A layer as a whole at one output frame: when it is on screen and what its
/// keyframes come to, after easing.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PoseInspection {
    pub frame: i64,
    /// Seconds since the layer appeared: the time its keys were read at.
    pub seconds: Time,
    /// The output frames the layer is on screen for: `first_frame .. end_frame`.
    /// `end_frame` is absent when it stays to the end of the timeline.
    pub first_frame: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_frame: Option<i64>,
    /// False when `frame` is outside those frames. The values are still given.
    pub visible: bool,
    /// In the units of the layer's `x` and `y`.
    pub position: [f64; 2],
    pub scale: [f64; 2],
    pub rotation: f64,
    pub opacity: f64,
    /// The canvas point the layer scales and turns about at this frame.
    pub anchor: [f64; 2],
    /// The point of a 3D scene that it, or a group round it, holds on to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<HeldInspection>,
}

/// Where a layer that holds on to a point of a 3D scene is at one output frame.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct HeldInspection {
    pub scene: String,
    /// The point on the canvas, without the layer's own keys and the groups round it.
    /// `null`: it is behind the camera, and nothing is drawn.
    pub at: Option<[f64; 2]>,
    /// How many times as large as it rests that makes the layer.
    pub scale: Option<f64>,
}

/// What a layer's motion evaluates to at one output frame.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MotionInspection {
    pub frame: i64,
    /// Frames since the motion's start: the time every channel was read at.
    pub local_frame: f64,
    /// The output frames the layer is on screen for: `first_frame .. end_frame`.
    /// `end_frame` is absent when the motion has no duration.
    pub first_frame: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_frame: Option<i64>,
    /// False when `frame` is outside those frames. The values are still given.
    pub visible: bool,
    /// Text: pixels between clusters, the layer's `tracking_px` included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracking_px: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_scale: Option<f64>,
    /// The point the camera scales about, `[x, y]` in canvas pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_centre: Option<[f64; 2]>,
    /// Index into `clusters` of the cluster the camera looks at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_target: Option<u32>,
    /// Text: clusters in visual order, left to right.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clusters: Vec<ClusterMotion>,
    /// Vector: stroked paths in paint order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<PathTrim>,
    /// The layer's blur at this frame, as a standard deviation in canvas
    /// pixels. Present when the motion has a `blur` channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blur_px: Option<f64>,
    /// A hash of every evaluated number, bit for bit. Equal values give equal
    /// fingerprints on every machine, so it tells whether two seeks agree.
    pub fingerprint: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Inspection {
    pub layer: String,
    pub kind: LayerKind,
    pub revision: i64,
    /// Empty for a vector layer.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    pub canvas: Canvas,
    /// The layer rasterised alone at full opacity: the tight box around every
    /// pixel that received ink, clipped to the canvas. Measured from pixels,
    /// so a blurred layer is measured with its blur.
    pub ink_bounds: Option<PixelRect>,
    pub ink_pixels: u64,
    /// Bounds of the glyph outlines before rasterising. May leave the canvas.
    pub outline_bounds: Option<Rect>,
    /// Text: the advance line from ascender to descender of the first font.
    /// Vector: the SVG's viewBox on the canvas.
    pub line_box: Rect,
    /// True when the outlines extend past the canvas edge.
    pub clipped: bool,
    /// How a text layer was shaped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shaping: Option<ShapingInspection>,
    /// The named ranges of a text layer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ranges: Vec<RangeInspection>,
    /// The paths of a vector layer, in paint order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<PathInspection>,
    /// Of a 3D scene, what its files say of the parts that show a model or a video.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<PartInspection>,
    /// Of a 3D scene: what it takes of what there is for one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene_use: Option<SceneUse>,
    pub adapter: Adapter,
    /// Present when a `frame` was asked for and the layer has a motion.
    /// Everything measured above is then the layer at that frame; `shaping`
    /// still describes the resting line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<MotionInspection>,
    /// Present when a `frame` was asked for and the layer has a time of its own
    /// or keyframes: the layer as a whole at that frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pose: Option<PoseInspection>,
    /// The layer is left out of every picture. It is measured here all the same.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Edits to the layer are refused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// Present when a `frame` was asked for: everything drawn in it, lowest
    /// first, captions aside. A layer that is not listed is off screen, or
    /// below a clip that fills the canvas.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<DrawnItem>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Replay {
    /// Revisions rebuilt from stored operations and checked against their
    /// hashes, on every branch.
    pub revisions_verified: i64,
    /// The tip of `main`, with its state.
    pub head_revision: i64,
    pub state_hash: String,
    pub state: State,
    pub branches: Vec<Branch>,
}

// ------------------------------------------------------------------ timeline results

/// Where one clip lands on the output grid.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ClipTiming {
    pub id: String,
    pub stream: Stream,
    pub track: u32,
    pub media: String,
    pub start: Time,
    /// `start + duration`. The clip does not own this instant.
    pub end: Time,
    pub source_in: Time,
    pub duration: Time,
    /// Output frames (video) or samples (audio) the clip covers: `first .. end_index`.
    pub first: i64,
    pub end_index: i64,
    /// False when `start` or `end` falls between output frames or samples.
    pub on_grid: bool,
    /// The level of the whole clip in decibels, when it is not 0. See [`Op::SetClipGain`].
    #[serde(default, skip_serializing_if = "is_zero_db")]
    pub gain_db: f64,
}

/// A run of output frames with one clip on top and the same clips under it,
/// or nothing when `clip` is absent.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct VideoSpan {
    pub first_frame: i64,
    pub end_frame: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<String>,
    /// Zero-based source frames shown by the first and last output frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_first_frame: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_last_frame: Option<i64>,
    /// Source seconds sampled by the first output frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_time: Option<Time>,
    /// The clips drawn under `clip` in these frames, lowest first. There are
    /// some only when `clip` has a transform, which lets them show.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub under: Vec<String>,
}

/// A run of output samples one audio clip contributes to.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AudioSpan {
    pub first_sample: i64,
    pub end_sample: i64,
    pub clip: String,
    pub media: String,
    /// Zero-based source sample played at `first_sample`, counted at the
    /// timeline's sample rate: for a resampled clip this is a sample of the
    /// converted sound, not of the file, and for one with a speed of the sound
    /// at that speed. Backwards, the ones after it are those before that sample.
    pub source_first_sample: i64,
    /// The clip's, when it has one. Of a clip with ramps, the one before the
    /// first of them, and `source_first_sample` is then a sample of the file's sound
    /// as filmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<Time>,
}

/// Where one level change lands on the output samples.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GainTiming {
    pub clip: String,
    pub id: String,
    pub track: u32,
    /// Output samples `first_sample .. end_sample` are the only ones it changes.
    pub first_sample: i64,
    pub end_sample: i64,
    /// The same interval in timeline seconds, as stored.
    pub start: Time,
    pub end: Time,
    pub gain_db: f64,
    /// Samples each ramp takes. 0 is a step.
    pub ramp_samples: i64,
    /// For part of a level change a cut divided: the output samples
    /// `whole_first_sample .. whole_end_sample` the whole change would
    /// cover, which its ramps are measured from. Left out for a whole change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole_first_sample: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole_end_sample: Option<i64>,
}

/// An audio track that has a clip or a setting, and whether it is heard.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TrackState {
    pub track: u32,
    pub role: Role,
    pub muted: bool,
    /// A solo stored by an engine older than contract 0.17.0. It changes
    /// nothing; see [`Op::SetTrack`].
    pub solo: bool,
    /// False when the track is muted.
    pub heard: bool,
    /// The track's level in decibels, when it is not 0.
    #[serde(default, skip_serializing_if = "is_zero_db")]
    pub gain_db: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duck: Option<Duck>,
    /// Edits to the track are refused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
}

/// One clip a track ducks under, and where that lands on the output samples.
/// The track falls over `first_sample - attack_samples .. first_sample`, is
/// `depth_db` down over `first_sample .. end_sample` and comes back over
/// `end_sample .. end_sample + recovery_samples`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DuckTiming {
    /// The track that ducks.
    pub track: u32,
    /// The clip it ducks under, and that clip's track.
    pub clip: String,
    pub clip_track: u32,
    /// That clip's output samples.
    pub first_sample: i64,
    pub end_sample: i64,
    pub attack_samples: i64,
    pub recovery_samples: i64,
    pub depth_db: f64,
}

/// Where a clip's fades land on the output samples.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FadeTiming {
    pub clip: String,
    pub track: u32,
    /// The clip's output samples, `first_sample .. end_sample`.
    pub first_sample: i64,
    pub end_sample: i64,
    /// Samples under full level at the start: `first_sample .. first_sample + fade_in_samples`.
    pub fade_in_samples: i64,
    /// Samples under full level at the end: `end_sample - fade_out_samples .. end_sample`.
    pub fade_out_samples: i64,
}

/// Where the source samples of a mix came from.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AudioReuse {
    pub mode: RenderMode,
    /// Clips whose samples were read from decoded sound kept in the cache.
    pub reused: i64,
    /// Clips whose source was decoded for this mix.
    pub decoded: i64,
}

/// Samples `first_sample .. end_sample` of a revision's mix at a fixed level:
/// exactly the samples `render_audio` writes for that range with the same
/// `tracks` and `master_gain_db`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PcmWindow {
    pub revision: i64,
    pub state_hash: String,
    pub audio_rate: u32,
    pub first_sample: i64,
    pub end_sample: i64,
    /// SHA-256 of the bytes `pcm` decodes to.
    pub audio_sha256: String,
    /// Interleaved left, right 32-bit little-endian floats, 8 bytes a
    /// sample, as standard padded base64 with no line breaks.
    pub pcm: String,
    /// Tracks with a clip in the window that mute left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub silent_tracks: Vec<u32>,
    pub sources: AudioReuse,
    /// True when every sample is exactly what `render_audio` writes. False
    /// when sound deep in a source was started from a seek to keep playback
    /// quick (decision 0047): for AAC it can then differ in the bands where
    /// the encoder substituted noise, by noise of the same level. Windows of
    /// one play run still join with no seam.
    pub exact: bool,
}

/// How much [`Request::ProjectStatus`] returns.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StatusDetail {
    /// The whole state, every branch, asset and media.
    Full,
    /// The summary, and in short what is in the project and what there is to
    /// use: clips, layers, files, fonts and effects by name.
    Start,
}

/// What [`Request::MediaImportMany`] did, one entry per path in the order given.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MediaImports {
    pub imported: usize,
    pub failed: usize,
    /// How many files were read at once.
    pub jobs: u32,
    pub results: Vec<MediaImport>,
}

/// One path of a [`MediaImports`]: the media as `media_import` returns it, or why not.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MediaImport {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<MediaInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Error>,
}

/// What [`Request::ProjectExport`] made.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ProjectExport {
    /// Absolute path of the new folder.
    pub path: String,
    /// Absolute path of the project file in it.
    pub project: String,
    /// The tip of `main` in the copy.
    pub revision: i64,
    /// How many media files were copied.
    pub media: usize,
    /// The size of the whole folder.
    pub bytes: u64,
    /// Media no branch uses at its tip whose original is missing or changed:
    /// listed in the copy, without a file.
    pub left_out: Vec<LeftOut>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct LeftOut {
    pub hash: String,
    pub name: String,
    pub reason: String,
}

/// What [`Request::MediaVerify`] found, one entry per media checked.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MediaVerified {
    pub media: Vec<MediaCheck>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MediaCheck {
    pub hash: String,
    pub name: String,
    /// Where the project last saw the file, relative to the workspace root.
    pub path: String,
    pub status: MediaCheckStatus,
    /// For a changed file, the SHA-256 it has now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found_sha256: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MediaCheckStatus {
    /// The whole file is the content imported.
    Ok,
    /// No file at the path.
    Missing,
    /// A file is there, with other content.
    Changed,
}

/// A point on a source picture: when, and where in its own pixels from the
/// top left.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MattePoint {
    /// Source seconds.
    pub at: Time,
    pub x: f64,
    pub y: f64,
}

/// A correction to a matte: what is at the point belongs in it, or does not.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MatteTouch {
    pub at: Time,
    pub x: f64,
    pub y: f64,
    pub belongs: bool,
}

/// What to make a matte of. See [`Request::MatteMake`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MatteOrder {
    pub clip: Option<String>,
    pub media: Option<String>,
    pub revision: Option<i64>,
    pub start: Option<Time>,
    pub end: Option<Time>,
    pub person: Option<MattePoint>,
    pub points: Vec<MatteTouch>,
    pub download: Agreed,
}

/// How large and how fine a shot is drawn.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ShotQuality {
    /// A quarter of the canvas each way, and rough: seconds.
    #[default]
    Preview,
    /// Half the canvas each way.
    Half,
    /// All of it.
    Final,
}

/// What to draw. See [`Request::ShotMake`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShotOrder {
    pub name: String,
    pub script: Option<String>,
    pub settings: Option<serde_json::Map<String, serde_json::Value>>,
    pub seconds: Option<Time>,
    pub quality: Option<ShotQuality>,
    pub minutes: Option<u32>,
    pub download: Agreed,
}

/// A shot that was drawn.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Shot {
    pub name: String,
    /// The film as linked to the project.
    pub media: MediaInfo,
    /// Some of its frames over grey, to look at.
    pub sheet: String,
    pub quality: ShotQuality,
    pub settings: serde_json::Map<String, serde_json::Value>,
    pub seconds: Time,
    pub frames: u64,
    /// How long it took to make, in seconds.
    pub took_s: f64,
    /// True when the same shot had been made before and was used again.
    pub reused: bool,
}

/// What to write down. See [`Request::Transcribe`].
#[derive(Clone, Debug, Default)]
pub struct SpeechOrder {
    pub media: Option<String>,
    pub clip: Option<String>,
    pub revision: Option<i64>,
    pub start: Option<Time>,
    pub end: Option<Time>,
    pub download: Agreed,
}

/// The words of a file, or of the timeline as it plays them.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Transcript {
    pub summary: String,
    /// The file's words, or those of each clip that says something, by when it starts.
    pub said: Vec<Said>,
    /// There are more words: ask again with this as `start`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_start: Option<Time>,
    /// Files heard on the timeline that were not written down yet, by name:
    /// their words are missing here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_transcribed: Vec<String>,
    /// Nothing had to be listened to.
    pub reused: bool,
    /// To be shown with the words, as the model's licence asks.
    pub credit: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Said {
    pub media: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<u32>,
    pub words: Vec<Heard>,
}

/// A word: `[text, start, end, sure]` or `[text, start, end, sure, mark]`.
/// `start` and `end` are whole thousandths of a second, and `sure` is how
/// sure the model was, in percent.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Heard {
    Marked(String, i64, i64, u8, Mark),
    Plain(String, i64, i64, u8),
}

/// What to make captions of. See [`Request::CaptionsMake`].
#[derive(Clone, Debug, Default)]
pub struct CaptionOrder {
    pub clip: Option<String>,
    pub start: Option<Time>,
    pub end: Option<Time>,
    pub line: Option<usize>,
    pub words: Option<usize>,
    pub replace: bool,
}

/// The captions that were made, and what to look at.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CaptionsMade {
    pub revision: i64,
    pub state_hash: String,
    pub summary: String,
    /// The new cues, the first sixty: `[id, start, end, text]`, in
    /// thousandths of a timeline second.
    pub cues: Vec<(String, i64, i64, String)>,
    #[serde(default, skip_serializing_if = "nothing")]
    pub more_cues: usize,
    /// The words the model was least sure of, those first: `[word, start,
    /// percent, cue]`, at most twenty. Whoever spoke knows if they are right.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub check: Vec<(String, i64, u8, String)>,
    /// Texts somebody had changed by hand that are not in the new cues.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lost: Vec<String>,
    /// Files heard here that were not transcribed yet: they have no captions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_transcribed: Vec<String>,
    /// What to tell the person of all captions made this way.
    pub note: String,
    pub credit: String,
}

/// What to take out of a talk. See [`Request::SpeechTighten`].
#[derive(Clone, Debug, Default)]
pub struct TightenOrder {
    pub clip: Option<String>,
    pub start: Option<Time>,
    pub end: Option<Time>,
    pub pause: Option<f64>,
    pub fillers: Option<bool>,
    pub words: Vec<String>,
    pub keep: Vec<f64>,
    pub list: bool,
}

/// What was taken out of a talk, or would be, and what was left in.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Tightened {
    pub revision: i64,
    /// Absent when nothing was changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_hash: Option<String>,
    pub summary: String,
    /// `[what, start, end, now]`: the words, or `pause`, from when to when on
    /// the timeline as it was, and where that cut is afterwards, in
    /// thousandths of a second.
    pub out: Vec<(String, i64, i64, i64)>,
    /// `[what, start, end, why, clip]`: what was left in, where it is on the
    /// timeline at `revision`, and the clip that says it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<(String, i64, i64, String, String)>,
    /// Rows of both that are not here.
    #[serde(default, skip_serializing_if = "nothing")]
    pub more: usize,
    /// Files heard here that were not transcribed yet: nothing is known of what they say.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_transcribed: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// What to tell the person of all cuts made this way.
    pub note: String,
    pub credit: String,
}

/// What there is to say of a word.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    /// A sound of thinking, such as um.
    Filler,
    /// Said again at once: the next word is the same.
    Repeat,
    /// The model wrote it as a word that was not finished.
    BrokenOff,
    /// The clip begins or ends inside it.
    Cut,
}

/// What the user agreed to download.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Agreed {
    /// Whatever this engine said last. Nothing before it said anything.
    Said(bool),
    /// The phrase a refusal gave, which is in no document. Whoever can repeat
    /// it was told what they agree to, by this engine or an earlier one.
    To(String),
}

impl Default for Agreed {
    fn default() -> Self {
        Agreed::Said(false)
    }
}

/// Somebody the models found, and a point on them to ask for them by.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MattePerson {
    pub at: Time,
    pub x: f64,
    pub y: f64,
    /// Whether they are in the matte.
    pub chosen: bool,
}

/// A frame of the contact sheet, and how likely it is to be wrong.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MatteDoubt {
    /// Source seconds, as written on the sheet.
    pub at: Time,
    /// About the share of the person in doubt; 0 is none.
    pub doubt: f64,
    pub why: String,
}

/// The cutout over a bright colour, to look at before it is used.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MatteSheet {
    pub path: String,
    /// The frames shown, left to right and down, the most doubtful first.
    pub frames: Vec<MatteDoubt>,
    /// The part of the source picture every frame shows, in its pixels.
    pub shows: PixelRect,
    /// How large that part is on the sheet.
    pub cell_width: u32,
    pub cell_height: u32,
}

/// The mask to give [`Op::SetMask`] for a matte.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MatteMask {
    pub matte: String,
    pub matte_start: Time,
    /// 1: the person's own colours along the edge.
    #[serde(default)]
    pub clean_edge: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Matte {
    /// Pass this as the mask of any clip of the same source.
    pub mask: MatteMask,
    /// The matte as linked to the project.
    pub media: MediaInfo,
    /// Source seconds it covers.
    pub start: Time,
    pub end: Time,
    pub frames: u64,
    pub people: Vec<MattePerson>,
    pub sheet: MatteSheet,
    /// The graphics card it was made on, or `processor`.
    pub device: String,
    /// True when the same matte had been made before and was used again.
    pub reused: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// How [`Request::MediaPeaks`] returns its levels.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PeaksFormat {
    /// `peaks`: 16-bit little-endian signed integers as standard padded
    /// base64. Compact; left out of the text form of an MCP reply.
    Base64,
    /// `values`: a JSON array of integers, readable in the text form. At
    /// most [`PEAKS_ARRAY_MAX`] values.
    Array,
}

/// The most values [`PeaksFormat::Array`] returns.
pub const PEAKS_ARRAY_MAX: usize = 10_000;

/// A media file's sound as peak levels: mixed to mono at its
/// own rate, one bin per millisecond, each the largest absolute sample in it
/// as a level from 0 to 32767. With `columns`, each value is the largest of
/// an even share of the range's bins.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MediaPeaks {
    pub media: String,
    pub name: String,
    /// False when the file has no sound; then there are no levels and
    /// `note` says so.
    pub has_audio: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<u32>,
    /// The source time of the sound's first sample, as in `MediaInfo`:
    /// a time `t` here is source time `source_start + t`, the value a
    /// clip's `source_in` takes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_start: Option<Time>,
    /// Length of the whole sound in seconds.
    pub duration_s: f64,
    /// The range the values cover, in seconds from the first sample, on the
    /// millisecond grid.
    pub start_s: f64,
    pub end_s: f64,
    /// 1000.
    pub bins_per_second: u32,
    /// How many values were returned.
    pub count: usize,
    /// How long each value covers, in seconds: 0.001 without `columns`.
    pub seconds_per_value: f64,
    /// True when the levels were read from the cache, false when the sound
    /// was decoded for this call.
    pub cached: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peaks: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<i16>>,
}

/// One quiet stretch, in seconds from the sound's first sample, end exclusive.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Silence {
    pub start_s: f64,
    pub end_s: f64,
}

/// The quiet stretches of a media file's sound.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MediaSilences {
    pub media: String,
    pub name: String,
    pub has_audio: bool,
    /// One plain sentence: how many, how long in all, the longest.
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_start: Option<Time>,
    pub duration_s: f64,
    pub start_s: f64,
    pub end_s: f64,
    pub threshold_db: f64,
    pub min_duration_s: f64,
    pub count: usize,
    pub total_s: f64,
    pub longest_s: f64,
    pub silences: Vec<Silence>,
    pub cached: bool,
}

/// A stretch of music whose beats are all sure, or all not.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct BeatStretch {
    pub start: Time,
    pub end: Time,
    pub sure: bool,
    /// Beats a minute of the whole stretch, also where only a part of it was asked for. Absent: too few beats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bpm: Option<f64>,
    /// Only when a range was asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beats: Option<Vec<Time>>,
}

/// The beats of a piece of music. Times are seconds of the file, as `source` in `set_moment` has them.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MediaBeats {
    pub media: String,
    pub name: String,
    pub has_audio: bool,
    /// In plain words: how fast, where it is sure, and what to do where it is not.
    pub summary: String,
    pub stretches: Vec<BeatStretch>,
    /// There are more beats in the range: ask again from here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_start: Option<Time>,
    pub cached: bool,
}

/// What [`Request::AudioPrewarm`] did: the range it covered and how many
/// clips' sound it found already decoded or decoded now.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Prewarm {
    pub revision: i64,
    pub state_hash: String,
    pub audio_rate: u32,
    pub first_sample: i64,
    pub end_sample: i64,
    /// False when the workspace has no cache: then nothing is kept, and
    /// the call only leaves decoders waiting where the range ended.
    pub cached: bool,
    pub sources: AudioReuse,
    /// As for [`PcmWindow::exact`]: false when deep sound was started from a seek.
    pub exact: bool,
    /// True when a window asked for meanwhile made it stop early: then
    /// `end_sample` is where it got to, and the rest is not decoded yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub yielded: bool,
}

/// Loudness and peaks of a stretch of the mix. Each is absent for silence.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Levels {
    /// Integrated loudness in LUFS (ITU-R BS.1770-4: K-weighting, 400 ms
    /// blocks every 100 ms, gates at -70 LUFS and 10 LU under the mean).
    /// Absent when no block passes the gates, as for less than 400 ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integrated_lufs: Option<f64>,
    /// Highest level between samples, in dBTP, estimated at four times the
    /// sample rate as BS.1770 describes. Between those points the signal can
    /// be a little higher still: at most 0.7 dB for a tone at half the
    /// sample rate, and a few hundredths for ordinary programme.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub true_peak_dbtp: Option<f64>,
    /// Highest sample, in dBFS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_peak_dbfs: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Loudness {
    pub revision: i64,
    pub state_hash: String,
    pub audio_rate: u32,
    pub first_sample: i64,
    pub end_sample: i64,
    pub master_gain_db: f64,
    pub levels: Levels,
    /// The loudest moments, the loudest first: at most five, half a second or
    /// more apart. The first is the true peak in `levels`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub peaks: Vec<MixPeak>,
    /// Stretches of half a second or more in which no sample is over
    /// -40 dBFS, as `[start, end]` in timeline seconds: the longest ten, in order of time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quiet: Vec<[Time; 2]>,
    /// Quiet stretches there are besides.
    #[serde(default, skip_serializing_if = "is_zero_count")]
    pub more_quiet: usize,
    /// Each clip's loudest moment in the range, the loudest first: at most twenty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<ClipLoudest>,
    /// Clips with sound in the range besides.
    #[serde(default, skip_serializing_if = "is_zero_count")]
    pub more_clips: usize,
    /// Tracks with a clip in this range that were left out because they are muted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub silent_tracks: Vec<u32>,
    pub sources: AudioReuse,
}

/// What the true-peak limiter did to a mix. Each peak that would pass the
/// ceiling is taken down with a look-ahead of 5 ms, held for 10 ms and let go
/// quickly at first and then slower, up to about 0.4 s after a big one, both sides of the stereo picture together.
/// Samples away from the peaks are the source at one level.
///
/// It takes a moment down by at most about 12 dB, and by about 4 dB on average
/// over 400 ms: past that it is heard itself. When the target needs more,
/// the result is the loudest that keeps to it, `reached` is false and `note`
/// says which moment is in the way.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Limiting {
    /// The result is within 0.1 LU of the target, over it or under.
    pub reached: bool,
    /// How far the loudest moment was taken down, in decibels. 0 when level alone was enough.
    pub max_reduction_db: f64,
    /// Seconds that were taken down by 1 dB or more.
    pub limited_s: f64,
    /// The moments of the whole programme taken down furthest, the worst
    /// first: at most five, half a second or more apart.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<LimitedPlace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct LimitedPlace {
    /// Timeline seconds, to the millisecond.
    pub at: Time,
    pub reduction_db: f64,
    /// The clips that make up the peak, as in [`MixPeak`]: at their level
    /// before the mix was brought to its loudness.
    pub clips: Vec<ClipLevel>,
}

/// How high a clip is at one moment of a mix.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ClipLevel {
    pub clip: String,
    pub track: u32,
    /// Its highest sample within about a millisecond, in dBFS, as it goes
    /// into the mix: with its own levels, its track's and the mix's.
    pub peak_dbfs: f64,
}

/// One of the loudest moments of a mix.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MixPeak {
    /// Timeline seconds, to the millisecond.
    pub at: Time,
    pub true_peak_dbtp: f64,
    /// What it is made of, the loudest first: at most four clips, and none
    /// that is more than 20 dB under the loudest.
    pub clips: Vec<ClipLevel>,
}

/// The loudest moment of one clip in a mix.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ClipLoudest {
    pub clip: String,
    pub track: u32,
    /// Timeline seconds, to the millisecond.
    pub at: Time,
    /// The same moment in seconds from the clip's start.
    pub offset: Time,
    /// The sample there, in dBFS, as it goes into the mix.
    pub peak_dbfs: f64,
}

/// How a mix was brought to a loudness target with one level for the whole programme.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Normalization {
    pub target_lufs: f64,
    pub peak_ceiling_dbtp: f64,
    /// The whole programme before the level was applied.
    pub measured: Levels,
    /// The level applied, in decibels.
    pub gain_db: f64,
    /// True when reaching the target would have passed the ceiling, so the
    /// level was set by the ceiling and the result is quieter than the target.
    pub limited_by_ceiling: bool,
    /// The whole programme measured again after the level and the limiter.
    pub result: Levels,
    /// Present when `limiter` was asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limiter: Option<Limiting>,
    /// How much is missing, when the ceiling kept level alone from the target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AudioRender {
    /// Absolute path of the file that was written.
    pub path: String,
    pub revision: i64,
    pub state_hash: String,
    pub audio_rate: u32,
    /// Output samples `first_sample .. end_sample`, per channel.
    pub first_sample: i64,
    pub end_sample: i64,
    /// SHA-256 of the stereo PCM as 32-bit little-endian floats: the data of the file.
    pub audio_sha256: String,
    pub file_sha256: String,
    /// The level applied to the whole mix, in decibels.
    pub master_gain_db: f64,
    /// Highest sample of this range, in dBFS. Absent for silence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_peak_dbfs: Option<f64>,
    /// Absent: every track was mixed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracks: Option<Vec<u32>>,
    pub audio: Vec<AudioSpan>,
    /// Level changes that touch this range.
    pub gains: Vec<GainTiming>,
    /// Clips with a fade that are in this range.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fades: Vec<FadeTiming>,
    /// Ducks that reach into this range, on tracks that are in the mix.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ducks: Vec<DuckTiming>,
    /// Of the whole film: what of its sound is left out at the end.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// Tracks with a clip in this range that were left out because they are
    /// muted. Only among `tracks` when that is given.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub silent_tracks: Vec<u32>,
    pub sources: AudioReuse,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalization: Option<Normalization>,
}

/// What `timeline_inspect` found with `find`, in place of a [`TimelineInspection`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FoundTexts {
    pub revision: i64,
    /// By when they show first, 50 at most.
    pub found: Vec<FoundText>,
    /// How many there are.
    pub total: usize,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FoundText {
    pub kind: FoundKind,
    /// The scene of the film it is in, to be given as `sequence` when it is
    /// changed. Its times here are the film's all the same, unless no clip
    /// shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence: Option<String>,
    /// Of the layer or the caption.
    pub id: String,
    /// The part of a 3D scene that is the word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// The last caption, where the words go on past the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
    /// The text, or of a long one what is round the words.
    pub text: String,
    /// When it shows, in timeline seconds.
    pub start: Time,
    /// Absent: until the film ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<Time>,
    /// The first output frame it shows on.
    pub first_frame: i64,
    /// Hidden, by itself or with its group or track.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FoundKind {
    Text,
    Caption,
    /// A word in a 3D scene.
    Word,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TimelineInspection {
    pub revision: i64,
    pub state_hash: String,
    pub frame_rate: Time,
    pub audio_rate: u32,
    /// End of the last clip, or of the last layer with a duration of its own
    /// when that is later, in seconds. A sound that goes on for less than a
    /// frame after the last picture doesn't count; `warnings` says so.
    pub duration: Time,
    pub frames: i64,
    pub samples: i64,
    /// The inspected range, in output frames: `first_frame .. end_frame`.
    pub first_frame: i64,
    pub end_frame: i64,
    pub clips: Vec<ClipTiming>,
    pub video: Vec<VideoSpan>,
    pub audio: Vec<AudioSpan>,
    /// Every level change of the revision, wherever it is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gains: Vec<GainTiming>,
    /// Every clip that has a fade.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fades: Vec<FadeTiming>,
    /// Every clip a ducking track ducks under, by track and then by time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ducks: Vec<DuckTiming>,
    /// Every audio track that has a clip or a setting.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<TrackState>,
    /// The caption cues shown on a frame of the inspected range, in time
    /// order, hidden track or not.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cues: Vec<CueTiming>,
    /// Every video track that has a clip or a setting.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub video_tracks: Vec<VideoTrack>,
    /// Text and vector layers that are hidden, and that are locked, by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_layers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locked_layers: Vec<String>,
    /// Every group of layers, outer ones first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<GroupState>,
    /// The scenes of the film, in the order they were made.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sequences: Vec<SequenceState>,
    /// What is drawn over what in the inspected range, for a project with
    /// text or vector layers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<DrawnSpan>,
    pub warnings: Vec<String>,
}

/// A scene of the film and how much is in it. What is in it is read with
/// `sequence`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SequenceState {
    pub id: String,
    pub name: String,
    /// How long it goes on by itself, in seconds. A clip can show less.
    pub duration: Time,
    pub layers: usize,
    /// Video clips and audio clips.
    pub clips: usize,
    pub sounds: usize,
    pub cues: usize,
    /// The files it plays, by hash.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub media: Vec<String>,
    /// The clips of the film that show or play it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub placed: Vec<String>,
}

/// Something drawn, by id. In JSON `{"clip": id}` or `{"layer": id}`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DrawnItem {
    Clip(String),
    Layer(String),
}

/// A run of output frames and everything drawn in them, lowest first.
/// Captions, which are not listed, are over all of it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DrawnSpan {
    pub first_frame: i64,
    pub end_frame: i64,
    pub order: Vec<DrawnItem>,
}

/// Where a caption cue lands on the output frames.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CueTiming {
    pub id: String,
    pub start: Time,
    pub end: Time,
    /// The frames that show it, `first_frame .. end_frame`: each frame whose
    /// start is in `start .. end`. Empty when the cue is shorter than a frame.
    pub first_frame: i64,
    pub end_frame: i64,
}

/// How an `.mp4` is encoded: how large the file gets and how long it takes, for how near it comes to the film.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    /// A small file to look at or to send for an opinion.
    Draft,
    /// What every `.mp4` was before there was a choice.
    #[default]
    Standard,
    /// Nearest to the film, for a site that encodes it again.
    High,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RangeRender {
    /// Absolute path of the file that was written.
    pub path: String,
    pub revision: i64,
    pub state_hash: String,
    /// `mkv` is lossless (FFV1, 32-bit float PCM); `mp4` is H.264 and AAC for viewing.
    pub format: String,
    pub lossless: bool,
    pub width: u32,
    pub height: u32,
    /// With `scale`: that this is not the finished film, and what differs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<String>,
    /// With `fast`: whether the graphics card encoded it. If not, the file is as without `fast`; `warnings` says so when
    /// the card should have, which is up to 1920x1080 pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fast: Option<bool>,
    pub frame_rate: Time,
    pub first_frame: i64,
    pub end_frame: i64,
    pub audio_rate: u32,
    pub first_sample: i64,
    pub end_sample: i64,
    /// SHA-256 of every composited RGB8 frame in order, before encoding.
    pub frames_sha256: String,
    /// SHA-256 of the mixed stereo PCM as 32-bit little-endian floats, before encoding.
    pub audio_sha256: String,
    /// One SHA-256 per frame when `frame_hashes` was requested.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_hashes: Option<Vec<String>>,
    pub file_sha256: String,
    /// Present with `loudness_target`: the sound before it is encoded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalization: Option<Normalization>,
    pub video: Vec<VideoSpan>,
    pub audio: Vec<AudioSpan>,
    /// Audio tracks with a clip in this range that are not in the sound
    /// because they are muted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub silent_tracks: Vec<u32>,
    pub warnings: Vec<String>,
    /// The adapter that drew the composited frames, now or when they were
    /// cached. Absent when no frame needed the compositor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<Adapter>,
    /// Which frames were reused and which were drawn.
    pub reuse: Reuse,
}

/// What [`Request::FastCheck`] found.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FastCheck {
    pub works: bool,
    /// Why not, as the encoder said it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// How a render obtained its frames.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RenderMode {
    /// Composited frames already in the frame cache were reused; the rest
    /// were drawn and stored.
    Incremental,
    /// Every frame was drawn from the project alone. The cache was neither
    /// read nor written.
    Clean,
}

/// What a render reused and what it drew. Every frame of the range is in
/// exactly one of the three counts. Frame ranges are `[first, end)` pairs.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Reuse {
    pub mode: RenderMode,
    /// Frames taken from the frame cache, or repeated from the frame before
    /// when nothing they show had changed. A source frame asked for on its
    /// own is kept there too, so the same preview again is one of these.
    pub reused: i64,
    /// Frames composited by this render.
    pub rendered: i64,
    /// Frames that need no compositing: a source frame the size of the
    /// canvas with nothing over it, or black. In a range they are never
    /// cached.
    pub direct: i64,
    pub reused_frames: Vec<[i64; 2]>,
    pub rendered_frames: Vec<[i64; 2]>,
}

/// An incremental render checked against a clean render of the same range.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Verification {
    pub revision: i64,
    pub state_hash: String,
    pub first_frame: i64,
    pub end_frame: i64,
    /// True when every frame of the incremental render has the same pixels
    /// as the clean render.
    pub identical: bool,
    /// Frames whose pixels differ. Their cache entries have been deleted.
    pub mismatched_frames: Vec<[i64; 2]>,
    /// SHA-256 of every RGB8 frame in order, for each of the two renders.
    pub incremental_frames_sha256: String,
    pub clean_frames_sha256: String,
    /// What the incremental render reused and drew.
    pub reuse: Reuse,
    /// Absent when no frame needed the compositor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<Adapter>,
}

/// The frame cache of this workspace.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CacheStatus {
    /// False when the workspace runs without a cache; every render is then clean.
    pub enabled: bool,
    /// Absolute path of the cache directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The directory is kept at or under this size.
    pub max_bytes: u64,
    pub bytes: u64,
    pub entries: u64,
    /// Counts since this process opened the cache: entries read, lookups that
    /// found nothing usable, entries written, entries deleted to stay under
    /// the limit, and entries deleted because they failed a check.
    pub hits: u64,
    pub misses: u64,
    pub stored: u64,
    pub evicted: u64,
    pub rejected: u64,
    /// How many of the entries, and of the bytes, are decoded sound rather than frames.
    #[serde(default)]
    pub audio_entries: u64,
    #[serde(default)]
    pub audio_bytes: u64,
    /// Why the cache is off, when it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

// ------------------------------------------------------------------ live refresh

/// A project this workspace now watches. See [`Op`] for what moves a
/// revision; [`RevisionNotice`] and [`MediaNotice`] are what watching sends.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Watching {
    /// The value the watch was started with, as later notices name it.
    pub project: String,
    /// Absolute path of the file.
    pub path: String,
    pub branch: String,
    /// The tip of the branch when watching began: the revision the first
    /// notice's `previous_revision` will name.
    pub revision: i64,
    pub state_hash: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Unwatched {
    pub project: String,
    /// False when the project was not being watched.
    pub was_watching: bool,
}

/// The tip of a watched branch moved: an edit, undo or redo was committed
/// by this server or by any other process. Commits that land between two
/// looks at the file arrive as one notice; when `previous_revision` is not
/// the last revision the client applied, it asks for the diff from that one.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RevisionNotice {
    pub project: String,
    pub branch: String,
    pub revision: i64,
    pub state_hash: String,
    /// The tip this watch last reported.
    pub previous_revision: i64,
    pub can_undo: bool,
    pub can_redo: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redo_label: Option<String>,
    /// Who made `revision`, when the file records it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// True when `revision` was committed through this workspace.
    pub own: bool,
    /// Another film is in the place of the one that was watched: read all of it
    /// again. Its revisions count anew, and the workspace commits nothing to it
    /// before a `project_status` of it was read. `branch` is `main` when this
    /// film has none of the name that was watched.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replaced: bool,
}

/// A branch of a watched project was made, given another title, or moved. Sent
/// for every branch, the watched one too, to a watch that asked for it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct BranchNotice {
    pub project: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub tip: i64,
    /// The revision the branch was created from.
    pub origin: i64,
    /// Who made `tip` when the branch moved, or the branch when it is new,
    /// where the file records it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// True when this workspace did it.
    pub own: bool,
    /// As in [`Branch`]: the newest step, and when and by whom the branch was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<Changed>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<Created>,
}

/// Media was linked to a watched project, or relinked from a new place.
/// An import does not make a revision, so it has a notice of its own.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MediaNotice {
    pub project: String,
    /// New records, and records whose details changed, such as a relink.
    pub added: Vec<MediaInfo>,
    /// Hashes no longer linked.
    pub removed: Vec<String>,
}

/// A watch stopped by itself, because the file could no longer be read.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct WatchEnded {
    pub project: String,
    pub reason: String,
}

/// Anything a watch reports.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum WatchEvent {
    Revision(RevisionNotice),
    Media(MediaNotice),
    Branch(BranchNotice),
    Ended(WatchEnded),
}

/// What changed between two revisions of a project, in the shape
/// returned by `project_status` with `detail: "full"`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TimelineDiff {
    pub from: i64,
    pub to: i64,
    /// The state hash of `to`. A client that has applied the diff can check
    /// itself against it.
    pub state_hash: String,
    /// True when `from` is not a revision of this file: nothing else is
    /// filled in. Reload with `project_status` using `detail: "full"`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reset: bool,
    pub clips: ClipChanges,
    pub audio_tracks: AudioTrackChanges,
    pub tracks: TrackTops,
    /// Other parts of the state that differ, each to be read again whole:
    /// `name`, `canvas`, `background`, `layers`, `timeline` (it was added,
    /// or its frame rate, sample rate, master level or target duration differs),
    /// `transitions` (read `timeline.transitions` again).
    pub sections: Vec<String>,
    /// The scenes that were made, removed or changed, by id: each to be read again whole.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sequences: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ClipChanges {
    /// Whole clips that are in `to` and not in `from`, in timeline order.
    pub added: Vec<Clip>,
    /// Whole clips, as they are in `to`, that are in both and differ.
    pub changed: Vec<Clip>,
    /// Ids of clips in `from` that are not in `to`.
    pub removed: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct AudioTrackChanges {
    /// Track settings, as they are in `to`, that are new or differ.
    pub changed: Vec<AudioTrack>,
    /// Tracks that had settings in `from` and have none in `to`: back to
    /// the defaults (role audio, heard, level 0, no duck).
    pub removed: Vec<u32>,
}

/// The highest track that holds a clip, per stream, in `to`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct TrackTops {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_top: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_top: Option<u32>,
}

/// Where this workspace may read and write, and what the desktop app has
/// open beside it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AppSession {
    /// Every folder a path may be in, as absolute paths. Relative paths
    /// start at the first.
    pub roots: Vec<String>,
    /// Single files that may be read besides, as absolute paths: imported,
    /// and used where a project links them. Their folders are not open.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// False when this workspace does not look at the app's records.
    pub following: bool,
    /// The folder the app's records are read from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
    /// One entry per running app. Empty when none is running.
    pub apps: Vec<AppInfo>,
}

/// One running desktop app.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AppInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_version: Option<String>,
    /// When the app last wrote its record, as it wrote it (UTC).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated: Option<String>,
    /// The projects it has open, in the app's own order.
    pub projects: Vec<OpenProject>,
}

/// A project open in the desktop app.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct OpenProject {
    /// Absolute path of the file, as the app wrote it.
    pub path: String,
    /// What to pass as `project` to every other tool.
    pub project: String,
    /// The branch the app is on. Absent means main.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// What the person calls that branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The revision the app says it is showing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown_revision: Option<i64>,
    /// The revision at the tip of that branch in the file now: what
    /// `expected_revision` must be for the next edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<i64>,
    /// Why the file could not be read, when it could not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The file with what the person wrote and drew on this film in the app's Review, when there is one. To be read, not
    /// written: docs/review-notes.md says how a note is answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CacheCleared {
    pub entries: u64,
    pub bytes: u64,
}

/// Two revisions rendered with the same settings and compared frame by frame
/// and sample by sample. Frame ranges are `[first, end)` pairs.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Comparison {
    pub a: i64,
    pub b: i64,
    pub first_frame: i64,
    pub end_frame: i64,
    /// Frames whose rendered pixels differ.
    pub differing_frames: Vec<[i64; 2]>,
    /// Frames the two timelines resolve differently: the union of affected ranges.
    pub affected_frames: Vec<[i64; 2]>,
    /// Differing frames outside the affected ranges. Empty when the edit touched nothing else.
    pub unexpected_frames: Vec<[i64; 2]>,
    pub first_sample: i64,
    pub end_sample: i64,
    pub audio_identical: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_differing_sample: Option<i64>,
    pub differing_samples: i64,
    pub a_audio_sha256: String,
    pub b_audio_sha256: String,
    /// What rendering each revision reused and drew.
    pub a_reuse: Reuse,
    pub b_reuse: Reuse,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ExportNote {
    /// A clip or layer id, or the part of the project concerned.
    pub item: String,
    pub note: String,
}

/// What an export kept and what it did not. Nothing is left out silently.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ExportReport {
    /// Written as editable items with exact timing.
    pub survived: Vec<ExportNote>,
    /// Written as editable items, with timing or meaning the target may interpret differently.
    pub approximated: Vec<ExportNote>,
    /// Rendered into pixels or samples. A cuts-only export bakes nothing.
    pub baked: Vec<ExportNote>,
    /// Not in the exported file at all.
    pub dropped: Vec<ExportNote>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Export {
    /// Absolute path of the file that was written.
    pub path: String,
    pub revision: i64,
    pub state_hash: String,
    pub format: String,
    pub file_sha256: String,
    pub report: ExportReport,
}
