//! Where the evaluator meets the engine.
//!
//! A rig is built once per layer and revision. It turns the layer's authored
//! [`Motion`] (exact seconds) into the evaluator's channels (frames), its
//! shaped line or placed paths into anchors, and an evaluated frame back into
//! outlines. Nothing here remembers a frame: every pose starts from the
//! resting layout.

use crate::contract::{Canvas, Code, Error, LayerKind, Motion, MotionChannel, MotionTarget, Rect, Result, Text, Time};
use crate::pose::map_rect;
use crate::shape;
use crate::svg::{self, Affine};
use crate::text::{Shape, Xf as OutlineXf};

use super::{evaluate_line, evaluate_paths, Anchor, Camera, Channel, Ease, Line, LineFrame, LineMotion, MotionError, PathAnchor, PathMotion, PathState, Projection, Selector, Track};

/// Focal length when a motion names no projection.
pub const DEFAULT_FOCAL: f64 = 1000.0;
pub const MAX_TRACKS: usize = 16;
/// Largest blur a layer takes: the standard deviation of the Gaussian, in pixels.
pub const MAX_BLUR: f64 = 64.0;
/// Largest whole power an ease may use.
pub const MAX_EASE_POWER: u32 = 8;
const MAX_SECONDS: i64 = 86_400;
const MAX_VALUE: f64 = 1.0e6;
const MAX_CAMERA_SCALE: f64 = 1.0e5;

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

// ------------------------------------------------------------------ validation

/// The least and greatest value a channel can take at any time and for any element.
fn reach(c: &MotionChannel) -> (f64, f64) {
    let (mut lo, mut hi) = (c.base, c.base);
    for t in &c.tracks {
        match t.ease {
            // A wobble swings both ways, by less than its amount.
            Ease::Wobble { .. } => {
                lo -= t.amount.abs();
                hi += t.amount.abs();
            }
            _ => {
                lo += t.amount.min(0.0);
                hi += t.amount.max(0.0);
            }
        }
    }
    (lo, hi)
}

fn check_channel(name: &str, c: &MotionChannel) -> Result<()> {
    let number = |v: f64| v.is_finite() && v.abs() <= MAX_VALUE;
    if !number(c.base) {
        return Err(invalid(format!("motion.{name}.base must be a finite number within ±1e6")));
    }
    if c.tracks.len() > MAX_TRACKS {
        return Err(invalid(format!("motion.{name} has {} tracks; a channel takes at most {MAX_TRACKS}", c.tracks.len())));
    }
    let limit = Time::int(MAX_SECONDS);
    for (i, t) in c.tracks.iter().enumerate() {
        let at = format!("motion.{name}.tracks[{i}]");
        if !number(t.amount) {
            return Err(invalid(format!("{at}.amount must be a finite number within ±1e6")));
        }
        if t.duration.is_negative() || t.duration > limit {
            return Err(invalid(format!("{at}.duration must be between 0 and {MAX_SECONDS} seconds")));
        }
        for (field, v) in [("start", t.start), ("stagger", t.stagger)] {
            if v > limit || Time::ZERO.minus(v)? > limit {
                return Err(invalid(format!("{at}.{field} must be within ±{MAX_SECONDS} seconds")));
            }
        }
        match t.ease {
            Ease::Linear => {}
            Ease::In(n) | Ease::Out(n) | Ease::InOut(n) => {
                if !(1..=MAX_EASE_POWER).contains(&n) {
                    return Err(invalid(format!("{at}.ease: the power must be a whole number from 1 to {MAX_EASE_POWER}, got {n}")));
                }
            }
            Ease::Wobble { cycles } => {
                if !(cycles.is_finite() && cycles.abs() <= 64.0) {
                    return Err(invalid(format!("{at}.ease: wobble cycles must be a finite number within ±64")));
                }
            }
        }
    }
    Ok(())
}

/// Everything about a motion that can be judged without the layer's layout.
/// Runs when a motion is committed and again when history is replayed.
pub fn validate(m: &Motion, kind: LayerKind) -> Result<()> {
    let limit = Time::int(MAX_SECONDS);
    if m.start.is_negative() || m.start > limit {
        return Err(invalid(format!("motion.start must be between 0 and {MAX_SECONDS} seconds")));
    }
    if let Some(d) = m.duration {
        if !d.is_positive() || d > limit {
            return Err(invalid(format!("motion.duration must be greater than 0 and at most {MAX_SECONDS} seconds; leave it out to keep the layer to the end of the timeline")));
        }
    }
    let text_only = [("depth", m.depth.is_some()), ("opacity", m.opacity.is_some()), ("squash", m.squash.is_some()), ("tracking", m.tracking.is_some()), ("projection", m.projection.is_some()), ("camera", m.camera.is_some())];
    match kind {
        LayerKind::Title => return Err(invalid("a title cannot move: it is drawn without shaping and has no clusters to animate. Add the line with add_text")),
        LayerKind::Scene => return Err(invalid("a 3D scene takes no motion: set keys of property scene, such as param camera.eye")),
        LayerKind::Text => {
            if m.trim.is_some() {
                return Err(invalid("motion.trim draws the strokes of a vector layer; a text layer takes depth, opacity, squash, tracking, blur, projection and camera"));
            }
        }
        LayerKind::Vector => {
            if let Some((name, _)) = text_only.iter().find(|(_, present)| *present) {
                return Err(invalid(format!("motion.{name} moves the clusters of a text layer; a vector layer takes trim and blur")));
            }
        }
    }
    for (name, c) in [("depth", &m.depth), ("opacity", &m.opacity), ("squash", &m.squash), ("tracking", &m.tracking), ("trim", &m.trim), ("blur", &m.blur)] {
        if let Some(c) = c {
            check_channel(name, c)?;
        }
    }
    if let Some(blur) = &m.blur {
        let (_, hi) = reach(blur);
        if hi > MAX_BLUR {
            return Err(invalid(format!("motion.blur can reach {hi}; the limit is {MAX_BLUR} (the standard deviation of the blur, in pixels)")));
        }
    }
    let focal = match &m.projection {
        None => DEFAULT_FOCAL,
        Some(p) => {
            let ok = |v: f64| v.is_finite() && v.abs() <= MAX_VALUE;
            if !(ok(p.vanish_x) && ok(p.vanish_y) && ok(p.focal) && p.focal > 0.0) {
                return Err(invalid("motion.projection needs finite vanish_x and vanish_y within ±1e6 and a focal length above 0"));
            }
            p.focal
        }
    };
    if let Some(depth) = &m.depth {
        let (lo, _) = reach(depth);
        if !(focal + lo > 0.0) {
            return Err(invalid(format!("motion.depth can reach {lo}, which is at or behind the viewer at focal length {focal}; keep depth above {}", -focal)));
        }
    }
    if let Some(camera) = &m.camera {
        check_channel("camera.scale", &camera.scale)?;
        let (lo, hi) = reach(&camera.scale);
        if !(lo > 0.0) {
            return Err(invalid(format!("motion.camera.scale can reach {lo}; it must stay above 0 (1 is no zoom)")));
        }
        if hi > MAX_CAMERA_SCALE {
            return Err(invalid(format!("motion.camera.scale can reach {hi}; the limit is {MAX_CAMERA_SCALE}")));
        }
        let t = &camera.target;
        let given = [t.range.is_some(), t.text.is_some(), t.cluster.is_some()].iter().filter(|g| **g).count();
        if given != 1 {
            return Err(invalid("motion.camera.target needs exactly one of range (a named range over one cluster), text (with optional nth) and cluster (a position from the left)"));
        }
        if t.nth.is_some() && t.text.is_none() {
            return Err(invalid("motion.camera.target.nth counts clusters with the same text; give it with text"));
        }
        if t.text.as_ref().is_some_and(|s| s.is_empty() || s.chars().count() > 64) {
            return Err(invalid("motion.camera.target.text must be 1 to 64 characters"));
        }
    }
    Ok(())
}

/// A camera target named by range must name a range the layer has. Pure, so
/// it also guards `remove_range` during replay.
pub fn check_ranges(t: &Text) -> Result<()> {
    let Some(range) = t.motion.as_ref().and_then(|m| m.camera.as_ref()).and_then(|c| c.target.range.as_ref()) else { return Ok(()) };
    if t.ranges.iter().any(|r| r.id == *range) {
        return Ok(());
    }
    let ids: Vec<&str> = t.ranges.iter().map(|r| r.id.as_str()).collect();
    Err(invalid(format!("the camera of layer {:?} looks at range {range:?}, and the layer has no such range (its ranges are {ids:?}). Name the range with set_range first, or change the camera target with set_motion", t.id)))
}

// ------------------------------------------------------------------ time

/// When a layer with a motion is on screen, on the output frame grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    /// The motion's start in frames, exact. It need not be a whole frame.
    start: Time,
    /// First output frame at or after the start.
    pub first: i64,
    /// One past the last frame. `None` runs to the end of the timeline.
    pub end: Option<i64>,
}

impl Span {
    /// On screen from `start` seconds for `duration`, or to the end.
    pub fn over(start: Time, duration: Option<Time>, rate: Time) -> Result<Span> {
        let end = match duration {
            Some(d) => Some(start.plus(d)?.times(rate)?.ceil()),
            None => None,
        };
        let start = start.times(rate)?;
        Ok(Span { start, first: start.ceil(), end })
    }

    pub fn covers(&self, frame: i64) -> bool {
        frame >= self.first && self.end.is_none_or(|end| frame < end)
    }

    /// Frames from the motion's start to output frame `frame`. The division
    /// that turns the exact fraction into a float happens once, here.
    pub fn local(&self, frame: i64) -> Result<f64> {
        Ok(Time::int(frame).minus(self.start)?.as_f64())
    }
}

fn channel(c: Option<&MotionChannel>, rest: f64, rate: Time) -> Result<Channel> {
    let Some(c) = c else { return Ok(Channel::constant(rest)) };
    let frames = |t: Time| -> Result<f64> { Ok(t.times(rate)?.as_f64()) };
    let mut out = Channel::constant(c.base);
    for t in &c.tracks {
        out.tracks.push(Track { amount: t.amount, start: frames(t.start)?, duration: frames(t.duration)?, stagger: frames(t.stagger)?, ease: t.ease });
    }
    Ok(out)
}

/// A layer's blur at a local time: the channel's value, kept within `0 ..= MAX_BLUR`.
/// It belongs to the whole layer, so stagger does not apply.
fn blur_at(blur: &Option<Channel>, local: f64) -> Option<f64> {
    blur.as_ref().map(|c| c.at(local, 0).clamp(0.0, MAX_BLUR))
}

/// How far a blur spreads ink, in whole pixels: the Gaussian is cut off at
/// three standard deviations. Zero for no blur.
pub fn blur_reach(blur: f64) -> u32 {
    if blur > 0.0 {
        ((3.0 * blur).ceil() as u32).max(1)
    } else {
        0
    }
}

/// `fingerprint` with a blur folded in. Without a blur channel it is unchanged.
pub fn with_blur(fingerprint: u64, blur: Option<f64>) -> u64 {
    let Some(blur) = blur else { return fingerprint };
    blur.to_bits().to_le_bytes().iter().fold(fingerprint, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3))
}

fn fail(layer: &str, frame: i64, e: MotionError) -> Error {
    Error::new(Code::Render, format!("layer {layer:?} cannot be drawn at frame {frame}: {e}"))
}

// ------------------------------------------------------------------ text

/// The cluster a camera target names, as a position in `line.clusters`.
pub fn target(line: &shape::Line, t: &Text, target: &MotionTarget) -> Result<usize> {
    let has_ink = |i: usize| line.glyphs[line.clusters[i].glyphs.clone()].iter().any(|g| !g.shape.is_empty());
    let cluster_text = |i: usize| shape::slice(&t.text, line.clusters[i].start, line.clusters[i].end);
    let listed = || -> Vec<String> { (0..line.clusters.len()).take(32).map(cluster_text).collect() };
    let found = if let Some(id) = &target.range {
        let r = t.ranges.iter().find(|r| r.id == *id).ok_or_else(|| invalid(format!("motion.camera.target: layer {:?} has no range {id:?}", t.id)))?;
        let span = shape::span(line, &t.text, r.start, r.end);
        match span.clusters.as_slice() {
            [one] if span.whole_clusters => *one,
            many => {
                return Err(invalid(format!(
                    "motion.camera.target: range {id:?} ({}..{}, {:?}) covers {} clusters{}; a camera looks at one. Name a range over a single letter",
                    r.start,
                    r.end,
                    shape::slice(&t.text, r.start, r.end),
                    many.len(),
                    if span.whole_clusters { "" } else { ", one of them only in part" }
                )))
            }
        }
    } else if let Some(text) = &target.text {
        let nth = target.nth.unwrap_or(0) as usize;
        (0..line.clusters.len()).filter(|i| cluster_text(*i) == *text).nth(nth).ok_or_else(|| invalid(format!("motion.camera.target: the line has no cluster {text:?} number {nth} (counted from 0, from the left); its clusters are {:?}", listed())))?
    } else if let Some(index) = target.cluster {
        if index as usize >= line.clusters.len() {
            return Err(invalid(format!("motion.camera.target: cluster {index} is past the end of the line, which has {} clusters", line.clusters.len())));
        }
        index as usize
    } else {
        return Err(invalid("motion.camera.target names nothing"));
    };
    if !has_ink(found) {
        return Err(invalid(format!("motion.camera.target: cluster {found} ({:?}) draws nothing, so it has no centre to zoom about", cluster_text(found))));
    }
    Ok(found)
}

/// A text layer ready to be posed at any frame.
pub struct TextRig {
    pub span: Span,
    line: Line,
    motion: LineMotion,
    /// Position in the line of the cluster the camera looks at.
    pub target: Option<usize>,
    canvas: Canvas,
    blur: Option<Channel>,
}

/// A text layer at one frame.
pub struct TextPose {
    pub visible: bool,
    /// Frames since the motion's start.
    pub local: f64,
    pub frame: LineFrame,
    /// Present when the motion has a blur channel.
    pub blur: Option<f64>,
}

impl TextRig {
    pub fn new(line: &shape::Line, t: &Text, m: &Motion, span: Span, canvas: Canvas, rate: Time) -> Result<TextRig> {
        let mut anchors = Vec::with_capacity(line.clusters.len());
        for (i, c) in line.clusters.iter().enumerate() {
            // Ink in the cluster's own space: pixels from its pen position on the baseline, y down.
            let mut ink: Option<Rect> = None;
            for g in &line.glyphs[c.glyphs.clone()] {
                let mut s = Shape::new();
                s.add_outline(&g.outline, OutlineXf { sx: g.scale, sy: -g.scale, tx: g.dx, ty: -g.up });
                if !s.is_empty() {
                    let b = s.bounds;
                    ink = Some(ink.map_or(b, |u| Rect { x0: u.x0.min(b.x0), y0: u.y0.min(b.y0), x1: u.x1.max(b.x1), y1: u.y1.max(b.y1) }));
                }
            }
            anchors.push(Anchor { id: i as u64 + 1, text: shape::slice(&t.text, c.start, c.end), advance: c.advance, ink });
        }
        let found = match &m.camera {
            Some(camera) => Some(target(line, t, &camera.target)?),
            None => None,
        };
        let projection = match m.projection {
            Some(p) => Projection { vanish_x: p.vanish_x, vanish_y: p.vanish_y, focal: p.focal },
            None => Projection { vanish_x: canvas.width as f64 / 2.0, vanish_y: canvas.height as f64 / 2.0, focal: DEFAULT_FOCAL },
        };
        // The layer's own tracking and the animated tracking are one spacing.
        let mut tracking = channel(m.tracking.as_ref(), 0.0, rate)?;
        tracking.base += t.tracking_px;
        let camera = match (&m.camera, found) {
            (Some(camera), Some(i)) => Some(Camera { scale: channel(Some(&camera.scale), 1.0, rate)?, target: Selector::Ordinal(i) }),
            _ => None,
        };
        let motion = LineMotion { depth: channel(m.depth.as_ref(), 0.0, rate)?, opacity: channel(m.opacity.as_ref(), 1.0, rate)?, squash: channel(m.squash.as_ref(), 1.0, rate)?, tracking, projection, camera };
        let blur = m.blur.as_ref().map(|b| channel(Some(b), 0.0, rate)).transpose()?;
        let rows = if line.rows.len() > 1 { line.rows.iter().map(|r| (r.clusters.start, r.baseline)).collect() } else { Vec::new() };
        // The one line of a text can lie lower than its first, which is then empty.
        let baseline = line.rows.first().map_or(t.y, |r| r.baseline);
        Ok(TextRig { span, line: Line { anchors, x: t.x, baseline, align: t.align, rows }, motion, target: found, canvas, blur })
    }

    pub fn pose(&self, layer: &str, frame: i64) -> Result<TextPose> {
        let local = self.span.local(frame)?;
        let evaluated = evaluate_line(&self.motion, &self.line, local).map_err(|e| fail(layer, frame, e))?;
        Ok(TextPose { visible: self.span.covers(frame), local, frame: evaluated, blur: blur_at(&self.blur, local) })
    }

    /// The outlines of a pose in canvas pixels: one group per cluster with
    /// its opacity. Clusters that fall wholly outside the canvas, and too far
    /// for the pose's blur to bring any of their ink into it, are left out,
    /// unless `whole` asks for them too. `shown` says how strongly each cluster
    /// shows besides; one that does not at all is left out.
    /// With `through`, everything is carried through that last.
    pub fn shapes(&self, line: &shape::Line, pose: &TextPose, through: Option<Affine>, whole: bool, shown: Option<&[f64]>) -> Vec<(Vec<Shape>, f64)> {
        let (w, h) = (self.canvas.width as f64, self.canvas.height as f64);
        let reach = blur_reach(pose.blur.unwrap_or(0.0)) as f64;
        let mut out = Vec::new();
        for (i, (g, c)) in pose.frame.glyphs.iter().zip(&line.clusters).enumerate() {
            let shown = shown.and_then(|s| s.get(i)).copied().unwrap_or(1.0);
            if shown <= 0.0 {
                continue;
            }
            let Some(ink) = g.ink.map(|ink| through.map_or(ink, |m| map_rect(m, ink))) else { continue };
            if !whole && (ink.x1 <= -reach || ink.y1 <= -reach || ink.x0 >= w + reach || ink.y0 >= h + reach) {
                continue;
            }
            let mut shapes = Vec::new();
            for glyph in &line.glyphs[c.glyphs.clone()] {
                // Font units to the cluster's space, then the cluster's transform.
                let xf = OutlineXf { sx: g.xf.sx * glyph.scale, sy: -(g.xf.sy * glyph.scale), tx: g.xf.sx * glyph.dx + g.xf.tx, ty: g.xf.sy * -glyph.up + g.xf.ty };
                let s = match through {
                    Some(m) => svg::shape_through(&glyph.outline, svg::compose(m, [xf.sx, 0.0, 0.0, xf.sy, xf.tx, xf.ty]), None),
                    None => {
                        let mut s = Shape::new();
                        s.add_outline(&glyph.outline, xf);
                        s
                    }
                };
                if !s.is_empty() {
                    shapes.push(s);
                }
            }
            if !shapes.is_empty() {
                out.push((shapes, g.opacity * shown));
            }
        }
        out
    }
}

// ------------------------------------------------------------------ paths

/// A vector layer ready to be posed at any frame. Only stroked paths move.
pub struct PathRig {
    pub span: Span,
    motion: PathMotion,
    anchors: Vec<PathAnchor>,
    /// For each anchor, the position of its path in the layer.
    pub paths: Vec<usize>,
    blur: Option<Channel>,
}

pub struct PathPose {
    pub visible: bool,
    pub local: f64,
    /// One per stroked path, in the order of [`PathRig::paths`].
    pub states: Vec<PathState>,
    /// Present when the motion has a blur channel.
    pub blur: Option<f64>,
}

impl PathRig {
    pub fn new(placed: &[svg::Placed], m: &Motion, span: Span, rate: Time) -> Result<PathRig> {
        let paths: Vec<usize> = placed.iter().enumerate().filter(|(_, p)| p.stroke.is_some()).map(|(i, _)| i).collect();
        let anchors = paths.iter().enumerate().map(|(n, i)| PathAnchor { id: n as u64 + 1, length: placed[*i].stroke.as_ref().map_or(0.0, |s| s.length) }).collect();
        let blur = m.blur.as_ref().map(|b| channel(Some(b), 0.0, rate)).transpose()?;
        Ok(PathRig { span, motion: PathMotion { trim: channel(m.trim.as_ref(), 1.0, rate)? }, anchors, paths, blur })
    }

    pub fn pose(&self, layer: &str, frame: i64) -> Result<PathPose> {
        let local = self.span.local(frame)?;
        let states = evaluate_paths(&self.motion, &self.anchors, local).map_err(|e| fail(layer, frame, e))?;
        Ok(PathPose { visible: self.span.covers(frame), local, states, blur: blur_at(&self.blur, local) })
    }
}

/// A hash of every bit of a set of path states, as [`LineFrame::fingerprint`] is for a line.
pub fn path_fingerprint(states: &[PathState]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mut put = |v: u64| {
        for b in v.to_le_bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
    };
    put(states.len() as u64);
    for s in states {
        put(s.id);
        put(s.ordinal as u64);
        put(s.fraction.to_bits());
        put(s.drawn_length.to_bits());
    }
    h
}
