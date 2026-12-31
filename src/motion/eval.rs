//! Turns a motion, a resting layout and a time into transforms.

use super::spec::{LineMotion, PathMotion, Selector};
use super::{Align, Line, MotionError, PathAnchor, Rect, Result, Xf};

/// One element of a line at one time.
#[derive(Clone, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct GlyphState {
    pub id: u64,
    /// Position in the line, from zero.
    pub ordinal: usize,
    /// Pen position on the baseline at rest with this time's tracking.
    pub pen_x: f64,
    pub depth: f64,
    pub opacity: f64,
    pub squash: f64,
    /// `focal / (focal + depth)`.
    pub perspective: f64,
    /// Maps the anchor's own space (pixels from its pen position on the
    /// baseline, `y` down) to the frame: squash, depth and camera included.
    pub xf: Xf,
    /// Ink bounds at rest with this time's tracking: no squash, depth or camera.
    pub rest_ink: Option<Rect>,
    /// Ink bounds in the frame.
    pub ink: Option<Rect>,
}

/// A line at one time.
#[derive(Clone, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct LineFrame {
    pub tracking: f64,
    /// Left edge and width of the tracked line at rest.
    pub left: f64,
    pub width: f64,
    pub camera_scale: f64,
    /// The point the camera scales about. `None` without a camera.
    pub camera_centre: Option<(f64, f64)>,
    pub glyphs: Vec<GlyphState>,
}

/// One path at one time.
#[derive(Clone, Copy, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct PathState {
    pub id: u64,
    pub ordinal: usize,
    /// Fraction of the length drawn from the start, in `[0, 1]`.
    pub fraction: f64,
    /// The same in pixels along the path.
    pub drawn_length: f64,
}

struct Fnv(u64);

impl Fnv {
    fn new() -> Fnv {
        Fnv(0xcbf29ce484222325)
    }
    fn u64(&mut self, v: u64) {
        for b in v.to_le_bytes() {
            self.0 = (self.0 ^ b as u64).wrapping_mul(0x100000001b3);
        }
    }
    fn f64(&mut self, v: f64) {
        self.u64(v.to_bits());
    }
    fn rect(&mut self, r: Option<Rect>) {
        match r {
            None => self.u64(0),
            Some(r) => {
                self.u64(1);
                for v in [r.x0, r.y0, r.x1, r.y1] {
                    self.f64(v);
                }
            }
        }
    }
}

impl LineFrame {
    /// A hash of every bit of the frame. Equal frames have equal fingerprints
    /// on every machine; use it to compare seeks or to key cached draws.
    pub fn fingerprint(&self) -> u64 {
        let mut h = Fnv::new();
        for v in [self.tracking, self.left, self.width, self.camera_scale] {
            h.f64(v);
        }
        match self.camera_centre {
            None => h.u64(0),
            Some((x, y)) => {
                h.u64(1);
                h.f64(x);
                h.f64(y);
            }
        }
        h.u64(self.glyphs.len() as u64);
        for g in &self.glyphs {
            h.u64(g.id);
            h.u64(g.ordinal as u64);
            for v in [g.pen_x, g.depth, g.opacity, g.squash, g.perspective, g.xf.sx, g.xf.sy, g.xf.tx, g.xf.ty] {
                h.f64(v);
            }
            h.rect(g.rest_ink);
            h.rect(g.ink);
        }
        h.0
    }
}

fn select(line: &Line, target: &Selector) -> Option<usize> {
    match target {
        Selector::Id(id) => line.anchors.iter().position(|a| a.id == *id),
        Selector::Ordinal(i) => (*i < line.anchors.len()).then_some(*i),
        Selector::Text { text, nth } => line.anchors.iter().enumerate().filter(|(_, a)| a.text == *text).nth(*nth).map(|(i, _)| i),
    }
}

fn finite_rect(r: &Rect) -> bool {
    r.x0.is_finite() && r.y0.is_finite() && r.x1.is_finite() && r.y1.is_finite()
}

/// The state of every element of `line` at time `t`.
///
/// Order of operations, as in the renderer trial: place each anchor on the
/// tracked line, squash about its baseline centre, project toward the
/// vanishing point, then scale the whole line about the camera target's
/// resting ink centre.
pub fn evaluate_line(motion: &LineMotion, line: &Line, t: f64) -> Result<LineFrame> {
    if !t.is_finite() {
        return Err(MotionError::BadTime);
    }
    motion.depth.check("depth")?;
    motion.opacity.check("opacity")?;
    motion.squash.check("squash")?;
    motion.tracking.check("tracking")?;
    let p = motion.projection;
    if !(p.focal.is_finite() && p.focal > 0.0 && p.vanish_x.is_finite() && p.vanish_y.is_finite()) {
        return Err(MotionError::BadProjection);
    }
    if !(line.x.is_finite() && line.baseline.is_finite() && line.rows.iter().all(|r| r.1.is_finite()) && line.anchors.iter().all(|a| a.advance.is_finite() && a.ink.as_ref().is_none_or(finite_rect))) {
        return Err(MotionError::BadLayout);
    }

    let n = line.anchors.len();
    let tracking = motion.tracking.at(t, 0);
    // Each line is spaced and aligned by itself.
    let one = [(0, line.baseline)];
    let rows = if line.rows.is_empty() { &one[..] } else { &line.rows[..] };
    let mut pens = Vec::with_capacity(n);
    let (mut left, mut width) = (f64::INFINITY, 0.0f64);
    for (r, (first, baseline)) in rows.iter().enumerate() {
        let anchors = line.anchors.get(*first..rows.get(r + 1).map_or(n, |next| next.0)).ok_or(MotionError::BadLayout)?;
        let wide = anchors.iter().map(|a| a.advance).sum::<f64>() + tracking * (anchors.len().max(1) - 1) as f64;
        let mut pen = match line.align {
            Align::Left => line.x,
            Align::Center => line.x - wide / 2.0,
            Align::Right => line.x - wide,
        };
        (left, width) = (left.min(pen), if r == 0 { wide } else { width.max(wide) });
        for a in anchors {
            pens.push((pen, *baseline));
            pen += a.advance + tracking;
        }
    }
    if pens.len() != n {
        return Err(MotionError::BadLayout);
    }
    let place = |i: usize| Xf { sx: 1.0, sy: 1.0, tx: pens[i].0, ty: pens[i].1 };

    let (camera_scale, camera_centre) = match &motion.camera {
        None => (1.0, None),
        Some(camera) => {
            camera.scale.check("camera scale")?;
            let scale = camera.scale.at(t, 0);
            if !(scale.is_finite() && scale > 0.0) {
                return Err(MotionError::BadCameraScale);
            }
            let i = select(line, &camera.target).ok_or(MotionError::NoTarget)?;
            let ink = line.anchors[i].ink.ok_or(MotionError::TargetHasNoInk { id: line.anchors[i].id })?;
            (scale, Some(place(i).map_rect(ink).centre()))
        }
    };

    let mut glyphs = Vec::with_capacity(n);
    for (i, a) in line.anchors.iter().enumerate() {
        let depth = motion.depth.at(t, i);
        let opacity = motion.opacity.at(t, i).clamp(0.0, 1.0);
        let squash = motion.squash.at(t, i);
        let distance = p.focal + depth;
        if !(distance > 0.0) {
            return Err(MotionError::BehindViewer { id: a.id });
        }
        let perspective = p.focal / distance;
        let mut xf = place(i).then_scale_about(1.0, squash, pens[i].0 + a.advance / 2.0, pens[i].1).then_scale_about(perspective, perspective, p.vanish_x, p.vanish_y);
        if let Some((cx, cy)) = camera_centre {
            xf = xf.then_scale_about(camera_scale, camera_scale, cx, cy);
        }
        if ![depth, opacity, squash, xf.sx, xf.sy, xf.tx, xf.ty].iter().all(|v| v.is_finite()) {
            return Err(MotionError::Overflow);
        }
        glyphs.push(GlyphState { id: a.id, ordinal: i, pen_x: pens[i].0, depth, opacity, squash, perspective, xf, rest_ink: a.ink.map(|r| place(i).map_rect(r)), ink: a.ink.map(|r| xf.map_rect(r)) });
    }
    Ok(LineFrame { tracking, left, width, camera_scale, camera_centre, glyphs })
}

/// How much of each path is drawn at time `t`. Stagger follows the order of `paths`.
pub fn evaluate_paths(motion: &PathMotion, paths: &[PathAnchor], t: f64) -> Result<Vec<PathState>> {
    if !t.is_finite() {
        return Err(MotionError::BadTime);
    }
    motion.trim.check("trim")?;
    if !paths.iter().all(|p| p.length.is_finite() && p.length >= 0.0) {
        return Err(MotionError::BadLayout);
    }
    Ok(paths
        .iter()
        .enumerate()
        .map(|(ordinal, p)| {
            let fraction = motion.trim.at(t, ordinal).clamp(0.0, 1.0);
            PathState { id: p.id, ordinal, fraction, drawn_length: fraction * p.length }
        })
        .collect())
}
