//! Masks on video clips: which part of a clip's picture shows. The data, its
//! rules, and what a mask is at one moment, as pixels of the framed picture.
//! [`crate::mask_pass`] grows, softens and applies it on the graphics card.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::contract::{
    Animated, AssetKind, Canvas, Clip, Code, EffectParam, Error, KeyValue, Keyframes, Op, Rect, Result, State, Stream, Time, Vector, VectorKind, MAX_OFFSET,
    MAX_ROTATION, MAX_SCALE,
};
use crate::pose::Pose;
use crate::state::AssetCheck;
use crate::svg::{self, Doc, SvgPath};
use crate::text::Shape;
use crate::timeline::{value_at, Library};

/// Which part of a clip's picture shows. It applies to the picture as its
/// framing sizes it and after its effects, before the transform, so it scales,
/// turns and moves with the clip. Give exactly one of `svg`, `path` and `matte`.
///
/// A shape is in canvas pixels as the clip lies without a transform: what is
/// drawn over a frame of the untransformed clip fits it. What the shape paints
/// is kept, by how opaque it is; its colours do not matter.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Mask {
    /// An imported SVG asset, by hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub svg: Option<String>,
    /// SVG path data, filled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// An imported video whose brightness is the opacity: white shows, black
    /// does not. It covers the clip's source picture edge to edge and is
    /// locked to the clip's source time, whatever is trimmed, cut or moved. On
    /// a picture that is the picture's own clock, 0 where it began.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matte: Option<String>,
    /// The time in the clip's source at which the matte's own time is 0, for a
    /// matte made from part of the source.
    #[serde(default = "zero", skip_serializing_if = "Time::is_zero")]
    pub matte_start: Time,
    /// Set by the engine for a matte on a picture, which plays by the
    /// picture's own clock. An engine older than contract 0.49.0 would hold
    /// its first frame; this makes it report the project as newer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub on_picture: bool,
    /// Where the corner of the SVG's viewBox, or the path's (0, 0), goes.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub x: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub y: f64,
    /// Canvas pixels per unit of the shape.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub scale: f64,
    /// Show what the mask would hide, and hide what it would show.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub invert: bool,
    /// How far the edge is softened, in canvas pixels: a Gaussian with
    /// σ = feather / 3.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub feather: f64,
    /// Canvas pixels the edge moves outward, or inward when negative, before
    /// it is softened.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub grow: f64,
    /// How far the edge is cleaned, 0 to 1. Where the picture is part
    /// see-through it still holds the old background: there it takes on the
    /// colour of what shows next to it. How see-through it is, is read from the
    /// picture where the two sides differ in colour.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub clean_edge: f64,
    /// What the mask hides shows after all, blurred by this radius in canvas
    /// pixels at the framed size (σ = radius / 3). What the mask shows takes
    /// no part in the blur: the gap it leaves is filled from around it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_blur: Option<f64>,
    /// Only that background shows, with the gap filled: to go under other
    /// things that go under what the mask shows.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub background_only: bool,
}

fn zero() -> Time {
    Time::ZERO
}
fn one() -> f64 {
    1.0
}
fn is_zero(v: &f64) -> bool {
    *v == 0.0
}
fn is_one(v: &f64) -> bool {
    *v == 1.0
}

/// Most pixels an edge is softened or moved by.
pub const MAX_EDGE: f64 = 100.0;
/// Largest side of the picture a mask is worked out in.
const MAX_SIDE: f64 = 8192.0;

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

/// The parameters of a mask that keys can set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Param {
    Position,
    Scale,
    Rotation,
    Feather,
    Grow,
    CleanEdge,
    BackgroundBlur,
}

fn param_of(p: EffectParam) -> Option<Param> {
    Some(match p.as_str() {
        "position" => Param::Position,
        "scale" => Param::Scale,
        "rotation" => Param::Rotation,
        "feather" => Param::Feather,
        "grow" => Param::Grow,
        "clean_edge" => Param::CleanEdge,
        "background_blur" => Param::BackgroundBlur,
        _ => return None,
    })
}

/// A lane of a clip's mask, as a request names it.
pub fn check_lane(c: &Clip, effect: &Option<String>, param: Option<EffectParam>) -> Result<EffectParam> {
    let Some(param) = param.filter(|p| param_of(*p).is_some() && effect.is_none()) else {
        return Err(invalid("a mask lane needs param: position, scale, rotation, feather, grow, clean_edge or background_blur, and no effect"));
    };
    let Some(mask) = &c.mask else {
        return Err(invalid(format!("clip {:?} has no mask to keyframe; give it one with set_mask", c.id)));
    };
    if mask.matte.is_some() && matches!(param_of(param), Some(Param::Position | Param::Scale | Param::Rotation)) {
        return Err(invalid(format!(
            "the matte of clip {:?} is locked to its picture; its keys set feather, grow, clean_edge and background_blur, not {}",
            c.id,
            param.as_str()
        )));
    }
    if mask.matte.is_none() && param_of(param) == Some(Param::CleanEdge) {
        return Err(invalid(format!("the mask of clip {:?} is a drawn shape; clean_edge is for a matte", c.id)));
    }
    if mask.background_blur.is_none() && param_of(param) == Some(Param::BackgroundBlur) {
        return Err(invalid(format!(
            "the mask of clip {:?} hides its background; give it a background_blur with set_mask before keys",
            c.id
        )));
    }
    Ok(param)
}

/// What a key of a mask's `param` can be, from and to.
pub(crate) fn range(param: EffectParam) -> Result<(f64, f64)> {
    Ok(match param_of(param).ok_or_else(|| invalid(format!("a mask has no {}", param.as_str())))? {
        Param::Position => (-MAX_OFFSET, MAX_OFFSET),
        Param::Scale => (0.0, MAX_SCALE),
        Param::Rotation => (-MAX_ROTATION, MAX_ROTATION),
        Param::Grow => (-MAX_EDGE, MAX_EDGE),
        Param::Feather | Param::BackgroundBlur => (0.0, MAX_EDGE),
        Param::CleanEdge => (0.0, 1.0),
    })
}

/// A mask key's value as it may be stored, negative zero made zero.
pub fn valid_value(param: EffectParam, value: KeyValue) -> Result<KeyValue> {
    let kind = param_of(param).ok_or_else(|| invalid(format!("a mask has no {}", param.as_str())))?;
    let within = |v: f64, lo: f64, hi: f64| {
        if v.is_finite() && (lo..=hi).contains(&v) {
            Ok(v + 0.0)
        } else {
            Err(invalid(format!("a mask {} key must be from {lo} to {hi}, not {v}", param.as_str())))
        }
    };
    let (lo, hi) = range(param)?;
    match (kind, value) {
        (Param::Position, KeyValue::Number(_) | KeyValue::Color(_) | KeyValue::Space(_) | KeyValue::Name(_)) => Err(invalid(
            "a mask position key is a point: { \"x\": .., \"y\": .. }, in the units of the mask's x and y",
        )),
        (Param::Position | Param::Scale, KeyValue::Point { x, y }) => Ok(KeyValue::Point {
            x: within(x, lo, hi)?,
            y: within(y, lo, hi)?,
        }),
        (_, KeyValue::Point { .. } | KeyValue::Color(_) | KeyValue::Space(_) | KeyValue::Name(_)) => Err(invalid(format!("a mask {} key is a number", param.as_str()))),
        (_, KeyValue::Number(v)) => Ok(KeyValue::Number(within(v, lo, hi)?)),
    }
}

/// The rules of a clip's mask that need no assets. Replay runs it too.
fn check(c: &Clip) -> Result<()> {
    let Some(m) = &c.mask else { return Ok(()) };
    if c.stream != Stream::Video {
        return Err(invalid(format!("clip {:?} is an audio clip; a mask needs a video clip", c.id)));
    }
    if [m.svg.is_some(), m.path.is_some(), m.matte.is_some()].iter().filter(|g| **g).count() != 1 {
        return Err(invalid(
            "a mask needs exactly one of svg (the hash of an imported SVG), path (SVG path data in canvas pixels) and matte (the hash of an imported video)",
        ));
    }
    if m.matte.is_some() && (m.x, m.y, m.scale) != (0.0, 0.0, 1.0) {
        return Err(invalid("a matte covers the clip's picture edge to edge; x, y and scale are for svg and path"));
    }
    if m.matte.is_none() && !m.matte_start.is_zero() {
        return Err(invalid("matte_start goes with matte"));
    }
    let near = |v: f64| v.is_finite() && v.abs() <= MAX_OFFSET;
    let sized = m.scale.is_finite() && m.scale > 0.0 && m.scale <= 1.0e4;
    if !(near(m.x) && near(m.y) && sized) {
        return Err(invalid(format!(
            "a mask's x and y must be within ±{MAX_OFFSET} and its scale above 0 and at most 10000"
        )));
    }
    if !(0.0..=MAX_EDGE).contains(&m.feather) || !(-MAX_EDGE..=MAX_EDGE).contains(&m.grow) {
        return Err(invalid(format!(
            "feather must be from 0 to {MAX_EDGE} pixels and grow from -{MAX_EDGE} to {MAX_EDGE}"
        )));
    }
    if !(0.0..=1.0).contains(&m.clean_edge) {
        return Err(invalid("clean_edge must be from 0 to 1"));
    }
    if m.clean_edge > 0.0 && m.matte.is_none() {
        return Err(invalid("clean_edge is for a matte: it takes the old background out of an edge that was filmed, and a drawn shape has none. Leave it out"));
    }
    if m.background_blur.is_some_and(|b| !(0.0..=MAX_EDGE).contains(&b)) {
        return Err(invalid(format!("background_blur must be from 0 to {MAX_EDGE} pixels")));
    }
    if m.background_only && m.background_blur.is_none() {
        return Err(invalid("background_only goes with background_blur, which may be 0"));
    }
    if let Some(d) = &m.path {
        if d.len() > svg::MAX_PATH_DATA {
            return Err(invalid(format!(
                "path data is {} bytes; the limit is {}. Import a larger shape as an SVG",
                d.len(),
                svg::MAX_PATH_DATA
            )));
        }
        svg::parse_path(d).map_err(|e| invalid(e.message))?;
    }
    Ok(())
}

/// What a mask needs of the project's assets and media.
fn check_assets(c: &Clip, check: &dyn AssetCheck) -> Result<()> {
    let Some(m) = &c.mask else { return Ok(()) };
    // Farther than any source reaches, or finer than its clock, no frame could be found by it.
    crate::state::valid_key_time(m.matte_start).map_err(|_| {
        invalid(format!(
            "matte_start must be within 1000000 s either way, as a fraction whose denominator is at most 1000000; {} s is not",
            m.matte_start
        ))
    })?;
    if let Some(hash) = &m.svg {
        if check.kind(hash)? != Some(AssetKind::Svg) {
            return Err(invalid(format!(
                "svg {hash:?} is not an imported SVG asset; call asset_import with kind svg first"
            )));
        }
        check.place_vector(&vector(m, hash), 1.0).map_err(|e| invalid(e.message))?;
    }
    if let Some(d) = &m.path {
        svg::place(&path_doc(d), &vector(m, "")).map_err(|e| invalid(e.message))?;
    }
    if let Some(hash) = &m.matte {
        match check.media(hash)? {
            None => return Err(invalid(format!("matte {hash:?} is not imported; call media_import first"))),
            Some(info) if info.video.is_none() => return Err(invalid(format!("{:?} has no picture to be a matte", info.name))),
            Some(info) if info.video.as_ref().is_some_and(|v| v.still.is_some()) => return Err(invalid(format!("{:?} is a picture, and a matte is a video: use svg or path for a shape that holds still. A picture's own transparency needs no mask", info.name))),
            Some(_) => {}
        }
    }
    Ok(())
}

/// Apply `op` when it is `set_mask`.
pub(crate) fn apply(state: &mut State, op: &Op, assets: Option<&dyn AssetCheck>) -> Result<Option<(Op, Op)>> {
    let Op::SetMask { clip, mask, keyframes } = op else { return Ok(None) };
    if assets.is_some() && !keyframes.is_empty() {
        return Err(invalid(
            "keyframes is set by the engine; add keys to a mask with set_keyframes and property mask",
        ));
    }
    let tl = state
        .timeline
        .as_mut()
        .ok_or_else(|| invalid("this project has no timeline; create a project with frame_rate to place clips"))?;
    let i = tl
        .clips
        .iter()
        .position(|c| c.id == *clip)
        .ok_or_else(|| invalid(format!("no clip with id {clip:?}")))?;
    let mut c = tl.clips[i].clone();
    let is_lane = |l: &Keyframes| l.property == Animated::Mask;
    let was: Vec<Keyframes> = c.keyframes.iter().filter(|l| is_lane(l)).cloned().collect();
    let before = std::mem::replace(
        &mut c.mask,
        mask.clone().map(|m| Mask {
            x: m.x + 0.0,
            y: m.y + 0.0,
            grow: m.grow + 0.0,
            feather: m.feather + 0.0,
            clean_edge: m.clean_edge + 0.0,
            background_blur: m.background_blur.map(|b| b + 0.0),
            ..m
        }),
    );
    if assets.is_some() {
        settle(&mut c);
    }
    // A new mask takes the keys of the one it replaces; without a mask they go.
    let lanes = match (assets, mask) {
        (None, _) => keyframes.clone(),
        (Some(_), Some(_)) => was.clone(),
        (Some(_), None) => Vec::new(),
    };
    if before == c.mask && lanes == was {
        return Err(invalid("set_mask changes nothing"));
    }
    c.keyframes.retain(|l| !is_lane(l));
    c.keyframes.extend(lanes.iter().cloned());
    self::check(&c)?;
    if let Some(assets) = assets {
        check_assets(&c, assets)?;
    }
    for l in &lanes {
        check_lane(&c, &l.effect, l.param)
            .map_err(|e| invalid(format!("{}. Clear the keys the new mask cannot have first, with clear_keyframes", e.message)))?;
    }
    crate::state::settle_lanes(&mut c)?;
    let stored = Op::SetMask {
        clip: clip.clone(),
        mask: c.mask.clone(),
        keyframes: lanes,
    };
    tl.clips[i] = c;
    Ok(Some((
        stored,
        Op::SetMask {
            clip: clip.clone(),
            mask: before,
            keyframes: was,
        },
    )))
}

/// Say of a matte whether it is on a picture.
pub(crate) fn settle(c: &mut Clip) {
    if let Some(m) = &mut c.mask {
        m.on_picture = c.still && m.matte.is_some();
    }
}

/// The check a clip that is put back whole goes through.
pub(crate) fn check_clip(c: &Clip, assets: Option<&dyn AssetCheck>) -> Result<()> {
    check(c)?;
    assets.map_or(Ok(()), |a| check_assets(c, a))
}

// ------------------------------------------------------------------ at a moment

/// What a mask's keys and values come to at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Values {
    pub x: f64,
    pub y: f64,
    pub scale: (f64, f64),
    pub rotation: f64,
    pub feather: f64,
    pub grow: f64,
    pub clean_edge: f64,
    pub background_blur: Option<f64>,
}

impl Values {
    pub fn bits(&self) -> Vec<u8> {
        let mut all = vec![self.x, self.y, self.scale.0, self.scale.1, self.rotation, self.feather, self.grow];
        // Without these a mask has the key it always had.
        if self.clean_edge != 0.0 || self.background_blur.is_some() {
            all.extend([self.clean_edge, self.background_blur.unwrap_or(-1.0)]);
        }
        all.into_iter().flat_map(f64::to_le_bytes).collect()
    }
}

/// `at` is seconds into the clip.
pub fn values(c: &Clip, at: Time) -> Result<Option<Values>> {
    let Some(m) = &c.mask else { return Ok(None) };
    let mut v = Values {
        x: m.x,
        y: m.y,
        scale: (1.0, 1.0),
        rotation: 0.0,
        feather: m.feather,
        grow: m.grow,
        clean_edge: m.clean_edge,
        background_blur: m.background_blur,
    };
    for lane in c.keyframes.iter().filter(|l| l.property == Animated::Mask) {
        let size = |s: f64| s.clamp(0.0, MAX_SCALE);
        match (lane.param.and_then(param_of), value_at(&lane.keys, at)?) {
            (Some(Param::Position), KeyValue::Point { x, y }) => (v.x, v.y) = (x, y),
            (Some(Param::Scale), KeyValue::Number(s)) => v.scale = (size(s), size(s)),
            (Some(Param::Scale), KeyValue::Point { x, y }) => v.scale = (size(x), size(y)),
            (Some(Param::Rotation), KeyValue::Number(d)) => v.rotation = d,
            (Some(Param::Feather), KeyValue::Number(f)) => v.feather = f.clamp(0.0, MAX_EDGE),
            (Some(Param::Grow), KeyValue::Number(g)) => v.grow = g.clamp(-MAX_EDGE, MAX_EDGE),
            (Some(Param::CleanEdge), KeyValue::Number(c)) => v.clean_edge = c.clamp(0.0, 1.0),
            (Some(Param::BackgroundBlur), KeyValue::Number(b)) => v.background_blur = Some(b.clamp(0.0, MAX_EDGE)),
            _ => return Err(Error::new(Code::Corrupt, format!("the mask of clip {:?} has a key of the wrong form", c.id))),
        }
    }
    Ok(Some(v))
}

/// The box round what a shape mask shows of a clip `at` seconds into it, in
/// canvas pixels as the clip lies without a transform. `None`: it has none, or
/// one that does not crop the picture, such as a matte or a hole in it.
pub(crate) fn outline(c: &Clip, at: Time, asset: impl Fn(&str) -> Result<Vec<u8>>) -> Result<Option<Rect>> {
    let (Some(m), Some(v)) = (&c.mask, values(c, at)?) else { return Ok(None) };
    if m.invert || m.background_only || v.background_blur.is_some() {
        return Ok(None);
    }
    let Some(laid) = Laid::new(m, asset)? else { return Ok(None) };
    let map = Pose::moved(laid.rest, laid.pivot, (v.x, v.y), v.scale, v.rotation).map();
    // What paints nothing shows nothing.
    let painted = laid.paths.iter().filter(|p| p.folds.iter().all(|f| f.1 > 0.0)).flat_map(|p| {
        let fill = p.fill.as_ref().filter(|_| p.opacity > 0.0).map(|_| &p.shape);
        fill.into_iter().chain(p.stroke.as_ref().filter(|s| s.ink.is_some() && s.opacity > 0.0).map(|s| &s.shape))
    });
    let shapes = painted.filter(|s| !s.is_empty()).map(|s| crate::pose::map_rect(map, s.bounds));
    let round = shapes.reduce(|a, b| Rect { x0: a.x0.min(b.x0), y0: a.y0.min(b.y0), x1: a.x1.max(b.x1), y1: a.y1.max(b.y1) });
    // A soft edge is see-through as far as it reaches inwards.
    let by = v.grow - v.feather;
    Ok(round.map(|r| Rect { x0: r.x0 - by, y0: r.y0 - by, x1: r.x1 + by, y1: r.y1 + by }))
}

/// The matte's frame for source frame `frame` of the clip: the one nearest in
/// time, so a matte whose file rounds its times differently stays in step.
/// A picture has one frame, and its matte plays by the picture's own clock as
/// it stands at timeline frame `k`.
pub fn matte_frame(tl: &crate::contract::Timeline, clip: usize, library: &Library, frame: i64, k: i64) -> Result<Option<(String, i64)>> {
    let c = &tl.clips[clip];
    let Some((hash, start)) = c.mask.as_ref().and_then(|m| Some((m.matte.as_ref()?, m.matte_start))) else {
        return Ok(None);
    };
    let missing = |hash: &str| {
        Error::new(
            Code::NotFound,
            format!("clip {:?} uses media {hash} which is not imported in this project", c.id),
        )
    };
    let source = &library.get(&c.media).ok_or_else(|| missing(&c.media))?.index;
    let matte = &library.get(hash).ok_or_else(|| missing(hash))?.index;
    let time = match c.still {
        true => c.source_in.plus(Time::int(k).over(tl.frame_rate)?.minus(c.start)?)?,
        false => source.time_of(frame)?,
    }
    .minus(start)?;
    Ok(Some((hash.clone(), matte.frame_near(time)?)))
}

/// A mask as the graphics card takes it: opacity, one byte a pixel.
#[derive(Clone)]
pub struct Image {
    pub alpha: Arc<Vec<u8>>,
    pub width: u32,
    pub height: u32,
    pub fit: Fit,
    pub invert: bool,
    pub edge: Edge,
}

/// What is done along a mask's edge and with what it hides, at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edge {
    pub clean: f64,
    /// Standard deviation of the background's blur in canvas pixels, when it shows.
    pub background: Option<f64>,
    pub background_only: bool,
}

impl Edge {
    /// Nothing is hidden, and nothing is blurred: the picture is as it is.
    pub fn shows_all(&self) -> bool {
        self.background == Some(0.0) && !self.background_only
    }

    pub fn new(m: &Mask, v: &Values) -> Edge {
        Edge {
            clean: v.clean_edge,
            // Too little to see is none.
            background: v.background_blur.map(|b| if b < 1.0e-6 { 0.0 } else { b / 3.0 }),
            background_only: m.background_only,
        }
    }
}

/// The grid a mask is worked out on: the framed picture in whole pixels, with
/// a margin round it so what lies just outside still reaches in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub width: u32,
    pub height: u32,
    pub margin: u32,
    /// Pixels of the grid.
    pub sigma: f64,
    pub grow: f64,
}

impl Fit {
    pub fn new(width: f64, height: f64, v: &Values, shape: bool) -> Fit {
        // A matte ends at the picture's edge, so there is nothing outside to keep.
        let reach = if shape && (v.feather > 0.0 || v.grow != 0.0) {
            v.feather.ceil() + v.grow.abs().ceil() + 2.0
        } else {
            0.0
        };
        let r = ((MAX_SIDE - 2.0 * reach) / width.max(height)).min(1.0);
        let side = |s: f64| (s * r).round().max(1.0) as u32;
        Fit {
            width: side(width),
            height: side(height),
            margin: reach as u32,
            sigma: v.feather / 3.0 * r,
            grow: v.grow * r,
        }
    }
}

/// A shape mask laid out once.
pub struct Laid {
    paths: Vec<svg::Placed>,
    rest: (f64, f64),
    pivot: (f64, f64),
}

fn vector(m: &Mask, svg: &str) -> Vector {
    Vector {
        kind: VectorKind::Vector,
        id: String::new(),
        svg: svg.into(),
        x: m.x,
        y: m.y,
        scale: m.scale,
        opacity: 1.0,
        paths: Vec::new(),
        motion: None,
        figure: None,
        staging: Default::default(),
    }
}

fn path_doc(d: &str) -> Doc {
    Doc {
        view: [0.0, 0.0, 1.0, 1.0],
        paths: vec![SvgPath {
            id: "path".into(),
            d: d.into(),
            transform: svg::IDENTITY,
            fill: Some(svg::Ink::Color([255; 3])),
            opacity: 1.0,
            even_odd: false,
            stroke: None,
            clips: Default::default(),
            folds: Vec::new(),
            part: None,
        }],
        parts: Vec::new(),
    }
}

impl Laid {
    /// `asset` reads an SVG by hash. `None` for a matte.
    pub fn new(m: &Mask, asset: impl Fn(&str) -> Result<Vec<u8>>) -> Result<Option<Laid>> {
        let (doc, hash) = match (&m.svg, &m.path) {
            (Some(hash), _) => (svg::parse(&asset(hash)?)?, hash.as_str()),
            (_, Some(d)) => (path_doc(d), ""),
            _ => return Ok(None),
        };
        let paths = svg::place(&doc, &vector(m, hash))?;
        let around = if m.svg.is_some() {
            svg::view_rect(&doc, m.x, m.y, m.scale)
        } else {
            paths[0].shape.bounds
        };
        let pivot = if around.x1 >= around.x0 { around.centre() } else { (m.x, m.y) };
        Ok(Some(Laid {
            paths,
            rest: (m.x, m.y),
            pivot,
        }))
    }

    /// The shape at a moment, `fit` pixels of a picture framed `width` x `height` on `canvas`.
    pub fn image(&self, v: &Values, fit: Fit, width: f64, height: f64, canvas: Canvas, invert: bool) -> Result<Image> {
        let (w, h) = (fit.width + 2 * fit.margin, fit.height + 2 * fit.margin);
        // From the canvas to the grid: the picture is centred on both.
        let (sx, sy) = (fit.width as f64 / width, fit.height as f64 / height);
        let (left, top) = ((canvas.width as f64 - width) / 2.0, (canvas.height as f64 - height) / 2.0);
        let to = |x: f64, y: f64| ((x - left) * sx + fit.margin as f64, (y - top) * sy + fit.margin as f64);
        let mut out = vec![0f32; w as usize * h as usize];
        if v.scale.0 > 0.0 && v.scale.1 > 0.0 {
            let pose = Pose::moved(self.rest, self.pivot, (v.x, v.y), v.scale, v.rotation);
            let mut making = svg::Making::frame();
            // Groups faded as one picture, each on a grid of its own over the one before.
            let mut open: Vec<((u32, f32), Vec<f32>)> = Vec::new();
            let close = |open: &mut Vec<((u32, f32), Vec<f32>)>, to: usize, out: &mut Vec<f32>| {
                while open.len() > to {
                    let ((_, fade), grid) = open.pop().expect("there is one");
                    let under = open.last_mut().map_or(&mut *out, |o| &mut o.1);
                    under.iter_mut().zip(grid).for_each(|(o, a)| *o += a * fade * (1.0 - *o));
                }
            };
            for p in &self.paths {
                let same = open.iter().zip(&p.folds).take_while(|(o, f)| o.0 == **f).count();
                close(&mut open, same, &mut out);
                for fold in &p.folds[same..] {
                    making.work.take(out.len() as u64 / PIXELS)?;
                    open.push((*fold, vec![0f32; out.len()]));
                }
                let fill = match &p.fill {
                    Some(ink) => Some((p.fill_at(&pose, None, &mut making)?, ink, p.even_odd, p.opacity)),
                    None => None,
                };
                let stroke = match p.stroke.as_ref().and_then(|s| Some((s, s.ink.as_ref()?))) {
                    Some((s, ink)) => p.stroke_at(&pose, 1.0, None, &mut making)?.map(|shape| (shape, ink, false, s.opacity)),
                    None => None,
                };
                let out = open.last_mut().map_or(&mut out, |o| &mut o.1);
                for (shape, ink, even_odd, opacity) in fill.into_iter().chain(stroke) {
                    match ink {
                        svg::Painted::Color(_) => lay(out, w, h, &shape, even_odd, |_, _| opacity, to, &making.work)?,
                        // A gradient hides as much as it is see-through there.
                        svg::Painted::Gradient(brush) => {
                            let there = shape.pixels(u32::MAX, u32::MAX).1 as f64 * sx * sy;
                            making.work.take((there as u64).min(out.len() as u64) / SHADED)?;
                            let brush = brush.moved(pose.map());
                            let across = |v: usize, per: f64, from: f64| (v as f64 + 0.5 - fit.margin as f64) / per + from;
                            lay(out, w, h, &shape, even_odd, |x, y| opacity * brush.opacity(across(x, sx, left), across(y, sy, top)), to, &making.work)?;
                        }
                    }
                }
            }
            close(&mut open, 0, &mut out);
        }
        Ok(Image {
            alpha: Arc::new(out.iter().map(|a| (a * 255.0).round() as u8).collect()),
            width: w,
            height: h,
            fit,
            invert,
            edge: Edge::default(),
        })
    }
}

/// All that decides what the shape of a mask comes to.
#[derive(Clone, PartialEq)]
struct Of {
    mask: Mask,
    values: Values,
    fit: Fit,
    size: (f64, f64),
    canvas: Canvas,
}

/// Shapes a live preview painted, the one used last at the end: it asks for one
/// frame at a time, and most masks hold still from one to the next.
#[derive(Default)]
pub struct Painted {
    kept: Vec<(Of, Arc<Vec<u8>>)>,
    most: usize,
}

impl Painted {
    /// The most bytes they take together. None is kept until this is said.
    pub fn limit(&mut self, most: usize) {
        self.most = most;
        self.room_for(0);
    }

    pub fn clear(&mut self) {
        self.kept.clear();
    }

    pub fn bytes(&self) -> usize {
        self.kept.iter().map(|(_, alpha)| alpha.len()).sum()
    }

    fn room_for(&mut self, bytes: usize) {
        while !self.kept.is_empty() && self.bytes() + bytes > self.most {
            self.kept.remove(0);
        }
    }

    /// [`Laid::image`] of `m`, which `laid` was made from.
    pub fn image(&mut self, laid: &Laid, m: &Mask, values: &Values, fit: Fit, (width, height): (f64, f64), canvas: Canvas) -> Result<Image> {
        let of = Of { mask: m.clone(), values: *values, fit, size: (width, height), canvas };
        if let Some(i) = self.kept.iter().position(|(o, _)| *o == of) {
            let one = self.kept.remove(i);
            let alpha = one.1.clone();
            self.kept.push(one);
            return Ok(Image { alpha, width: fit.width + 2 * fit.margin, height: fit.height + 2 * fit.margin, fit, invert: m.invert, edge: Edge::default() });
        }
        let image = laid.image(values, fit, width, height, canvas, m.invert)?;
        if image.alpha.len() <= self.most {
            self.room_for(image.alpha.len());
            self.kept.push((of, image.alpha.clone()));
        }
        Ok(image)
    }
}

/// The brightness of a picture of `channels` bytes a pixel, red, green and
/// blue first, as a matte reads it: Rec. 709 weights on the encoded values.
pub fn brightness(picture: &[u8], channels: usize) -> Vec<u8> {
    picture
        .chunks_exact(channels)
        .map(|p| ((p[0] as u32 * 2126 + p[1] as u32 * 7152 + p[2] as u32 * 722 + 5000) / 10000) as u8)
        .collect()
}

/// How many pixels of a mask are as much work as one unit of a drawing's, and with a gradient.
const PIXELS: u64 = 16;
const SHADED: u64 = 2;

/// Mix the exact area coverage of `shape` into `out`, a `w` x `h` picture.
///
/// Each outline segment adds, in every row it crosses, its signed height to
/// the pixels right of it and a share to the pixels it passes through; summed
/// along the row that is the winding-weighted area each pixel holds. Only the
/// box round the shape is looked at: left and right of it nothing winds.
#[allow(clippy::too_many_arguments)]
fn lay(out: &mut [f32], w: u32, h: u32, shape: &Shape, even_odd: bool, opacity: impl Fn(usize, usize) -> f64, to: impl Fn(f64, f64) -> (f64, f64), work: &svg::work::Work) -> Result<()> {
    if shape.is_empty() {
        return Ok(());
    }
    let Rect { x0, y0, x1, y1 } = shape.bounds;
    let row0 = to(0.0, y0).1.floor().clamp(0.0, h as f64) as usize;
    let row1 = to(0.0, y1).1.ceil().clamp(0.0, h as f64) as usize;
    let (cols, wide) = (w as usize, w as f64);
    let first_col = (to(x0, y0).0.floor().clamp(0.0, wide) as usize).min(cols);
    let last_col = (to(x1, y0).0.ceil().clamp(0.0, wide) as usize).max(first_col);
    let row_long = last_col - first_col + 2;
    let rows = row1.saturating_sub(row0);
    work.take((row_long * rows) as u64 / PIXELS)?;
    let mut sums = vec![0f64; row_long * rows];
    for s in &shape.segs {
        let (a, b) = (to(s[0], s[1]), to(s[2], s[3]));
        let (dir, (xa, ya), (xb, yb)) = if a.1 < b.1 { (1.0, a, b) } else { (-1.0, b, a) };
        let slope = (xb - xa) / (yb - ya);
        // Every pixel it goes through.
        work.take(2 + ((yb.min(row1 as f64) - ya.max(row0 as f64)).max(0.0) + (xb - xa).abs().min(wide)) as u64 / 4)?;
        let (from, until) = (ya.max(row0 as f64), yb.min(row1 as f64));
        let mut row = from.floor() as usize;
        while (row as f64) < until {
            let (top, bottom) = (from.max(row as f64), until.min(row as f64 + 1.0));
            let line = &mut sums[(row - row0) * row_long..][..row_long];
            row += 1;
            let height = (bottom - top) * dir;
            let at = |y: f64| (xa + (y - ya) * slope).clamp(first_col as f64, last_col as f64);
            let (p, q) = (at(top), at(bottom));
            let (x0, x1) = (p.min(q), p.max(q));
            let first = x0.floor();
            if x1 <= first + 1.0 {
                // Within one column: what lies right of the middle of the piece.
                let share = 0.5 * (x0 + x1) - first;
                line[first as usize - first_col] += height * (1.0 - share);
                line[first as usize + 1 - first_col] += height * share;
                continue;
            }
            // Across several: the running sum of the area right of the piece, column by column.
            let per = height / (x1 - x0);
            let mut held = 0.0;
            let mut col = first;
            while col < x1 {
                let (l, r) = (x0.max(col), x1.min(col + 1.0));
                // The part crossed in this column, and what earlier columns crossed.
                let crossed = (r - l) * per;
                let earlier = (l - x0) * per;
                let area = earlier + crossed * (col + 1.0 - 0.5 * (l + r));
                line[col as usize - first_col] += area - held;
                held = area;
                col += 1.0;
            }
            line[col as usize - first_col] += height - held;
        }
    }
    for (row, line) in sums.chunks_exact(row_long).enumerate() {
        let mut winding = 0.0;
        let row = row0 + row;
        for (col, (o, add)) in out[row * cols..][..cols][first_col..].iter_mut().zip(line).enumerate() {
            winding += add;
            let n = winding.abs();
            let cover = if even_odd {
                1.0 - (1.0 - (n - 2.0 * (n * 0.5).floor())).abs()
            } else {
                n.min(1.0)
            };
            if cover <= 0.0 {
                continue;
            }
            let a = (cover * opacity(first_col + col, row)) as f32;
            *o += a * (1.0 - *o);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn covered(d: &str, w: u32, h: u32, even_odd: bool) -> Vec<f32> {
        let shape = svg::shape(&svg::parse_path(d).unwrap(), svg::IDENTITY).unwrap();
        let mut out = vec![0.0; (w * h) as usize];
        lay(&mut out, w, h, &shape, even_odd, |_, _| 1.0, |x, y| (x, y), &svg::work::Work::placing(1)).unwrap();
        out
    }

    #[test]
    fn coverage_is_the_exact_area() {
        // A box off the grid: every edge covers its share.
        let c = covered("M1.25 1.5H3.5V3H1.25Z", 5, 4, false);
        let row = |y: usize| c[y * 5..][..5].to_vec();
        assert_eq!(
            (row(0), row(1), row(2), row(3)),
            (vec![0.0; 5], vec![0.0, 0.375, 0.5, 0.25, 0.0], vec![0.0, 0.75, 1.0, 0.5, 0.0], vec![0.0; 5])
        );
        // A shallow triangle: the sum is its area and each column its own.
        let c = covered("M0 0L8 2H0Z", 8, 2, false);
        assert!((c.iter().sum::<f32>() - 8.0).abs() < 1.0e-5);
        for x in 0..8 {
            assert!((c[x] + c[8 + x] - (2.0 - (x as f32 + 0.5) / 4.0)).abs() < 1.0e-5, "column {x}");
        }
        // Parts outside the picture add nothing inside it but what they enclose.
        assert_eq!(covered("M-9 -9H99V99H-9Z", 3, 3, false), vec![1.0; 9]);
        assert_eq!(covered("M5 0H9V3H5Z", 3, 3, false), vec![0.0; 9]);
        // Rings: a hole by parity, none by winding.
        let ring = "M0 0H4V4H0ZM1 1H3V3H1Z";
        assert_eq!((covered(ring, 4, 4, true)[5], covered(ring, 4, 4, false)[5]), (0.0, 1.0));
    }

    #[test]
    fn a_shape_that_holds_still_is_painted_once() {
        let canvas = Canvas { width: 40, height: 20 };
        let mask = |d: &str| serde_json::from_value::<Mask>(serde_json::json!({ "path": d })).unwrap();
        let (one, two) = (mask("M4 4H30V15H4Z"), mask("M0 0H9L20 20H0Z"));
        let still = Values { x: 0.0, y: 0.0, scale: (1.0, 1.0), rotation: 0.0, feather: 0.0, grow: 0.0, clean_edge: 0.0, background_blur: None };
        let turned = Values { rotation: 20.0, ..still };
        let mut kept = Painted::default();
        let paint = |kept: &mut Painted, m: &Mask, v: &Values, size: (f64, f64)| {
            let (laid, fit) = (Laid::new(m, |_| unreachable!()).unwrap().unwrap(), Fit::new(size.0, size.1, v, true));
            let made = kept.image(&laid, m, v, fit, size, canvas).unwrap();
            let right = laid.image(v, fit, size.0, size.1, canvas, false).unwrap();
            assert!((made.width, made.height, &made.alpha) == (right.width, right.height, &right.alpha));
            made.alpha
        };
        let full = (40.0, 20.0);
        // Nothing is kept without room for it.
        paint(&mut kept, &one, &still, full);
        assert_eq!(kept.bytes(), 0);
        kept.limit(2 * 800);
        let first = paint(&mut kept, &one, &still, full);
        for (m, v, size) in [(&two, &still, full), (&one, &turned, full), (&one, &still, (30.0, 20.0))] {
            paint(&mut kept, m, v, size);
            assert!(Arc::ptr_eq(&first, &paint(&mut kept, &one, &still, full)), "it is used all the time, so it stays");
            assert!(kept.bytes() <= 1600);
        }
        kept.limit(0);
        assert_eq!(kept.bytes(), 0);
    }
}
