//! A text or vector layer as a whole at one frame: its keyframes read at the
//! frame's exact time, and the map that carries its resting outlines there.
//!
//! The order is fixed. The layer's own motion comes first, at the place and
//! size the layer rests at: per-letter channels, tracking and camera, or
//! `trim`. Then the whole is scaled about its anchor, turned about it, and
//! moved. The motion's blur is last, in canvas pixels.
//!
//! Like the motion evaluator, this uses `+ - * /` and its own sine alone.

use crate::hold::{self, Hold, Leads};
use crate::contract::{Animated, Code, Error, KeyValue, Keyframe, Keyframes, Layer, PoseInspection, Rect, Result, State, Time, MAX_SCALE};
use crate::motion::rig::Span;
use crate::motion::sin_turns;
use crate::sheet::{self, Sheet, M3};
use crate::shutter;
use crate::staging::Anchor;
use crate::svg::{self, Affine, IDENTITY};
use crate::timeline::value_at;

/// What decides how a layer lies as a whole at any frame.
#[derive(Clone)]
pub struct Poser {
    lanes: Vec<Keyframes>,
    /// Timeline seconds at which the layer appears.
    start: Time,
    rate: Time,
    rest: Pose,
    /// The groups it is in that move, turn or fade it, the outermost first.
    groups: Vec<Around>,
    /// The point of a 3D scene it holds on to itself.
    hold: Option<Hold>,
    /// The layer's box at rest, and how long the shutter is open.
    bounds: Rect,
    shutter: Option<u32>,
}

#[derive(Clone)]
struct Around {
    path: String,
    lanes: Vec<Keyframes>,
    /// The canvas point it turns about.
    pivot: (f64, f64),
    /// The point of a 3D scene it holds on to.
    hold: Option<Hold>,
}

impl Around {
    /// The groups at `path` and round it that move, turn or fade what is in them, the outermost first.
    fn all(state: &State, path: Option<&str>) -> Vec<Around> {
        let middle = (state.canvas.width as f64 / 2.0, state.canvas.height as f64 / 2.0);
        // The keys of a group's effects are no matter of its layers.
        let lanes = |g: &crate::groups::LayerGroup| g.keyframes.iter().filter(|l| l.property != Animated::Effect).cloned().collect::<Vec<_>>();
        let keyed = crate::groups::around(state, path).filter(|g| crate::hold::poses(g));
        keyed.map(|g| Around { path: g.group.clone(), lanes: lanes(g), pivot: g.anchor.map_or(middle, |a| (middle.0 + a.x, middle.1 + a.y)), hold: None }).collect()
    }

    /// How its keys have it.
    fn at(&self, t: Time, own: Time, frame: Time) -> Result<Pose> {
        let mut g = Pose::moved((0.0, 0.0), self.pivot, (0.0, 0.0), (1.0, 1.0), 0.0);
        between(&self.lanes, t, own, frame, &mut g)?;
        g.by = (g.x, g.y);
        Ok(g)
    }

    fn lies(&self) -> bool {
        self.hold.as_ref().is_some_and(Hold::lies)
    }

    fn moves(&self) -> bool {
        self.hold.is_some() || moving(&self.lanes)
    }
}

fn moving(lanes: &[Keyframes]) -> bool {
    lanes.iter().any(|l| shutter::moves(l.property))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub x: f64,
    pub y: f64,
    pub scale: (f64, f64),
    /// Degrees clockwise.
    pub rotation: f64,
    pub opacity: f64,
    /// From where the layer rests.
    by: (f64, f64),
    pivot: (f64, f64),
    /// What the groups it is in do to it after that, and how much larger that makes it.
    outer: Affine,
    outer_size: f64,
}

/// An easing that runs past its key stays inside what the property can be.
fn scales(v: f64) -> f64 {
    v.clamp(0.0, MAX_SCALE)
}

/// When `layer` is on screen, on the frame grid. `None`: every frame.
pub fn span(layer: &Layer, rate: Time) -> Result<Option<Span>> {
    layer.time().map(|(start, duration)| Span::over(start, duration, rate)).transpose()
}

impl Poser {
    /// `line_box` is the layer's box at rest.
    pub fn new(layer: &Layer, line_box: Rect, rate: Time) -> Poser {
        let (staging, x, y, opacity) = match layer {
            Layer::Title(t) => (None, t.x, t.y, t.opacity),
            Layer::Text(t) => (Some(&t.staging), t.x, t.y, t.opacity),
            Layer::Vector(v) => (Some(&v.staging), v.x, v.y, v.opacity),
            Layer::Scene(s) => (Some(&s.staging), 0.0, 0.0, 1.0),
        };
        let a = staging.and_then(|s| s.anchor).unwrap_or(Anchor::MIDDLE);
        let pivot = (line_box.x0 + (line_box.x1 - line_box.x0) * a.x, line_box.y0 + (line_box.y1 - line_box.y0) * a.y);
        Poser {
            // Those of its effects are not about how it lies.
            lanes: staging
                .map(|s| s.keyframes.iter().filter(|l| !matches!(l.property, Animated::Effect | Animated::Number | Animated::Scene) && !crate::ink::colours(l.property)).cloned().collect())
                .unwrap_or_default(),
            start: layer.time().map_or(Time::ZERO, |(start, _)| start),
            rate,
            rest: Pose {
                x,
                y,
                scale: (1.0, 1.0),
                rotation: 0.0,
                opacity,
                by: (0.0, 0.0),
                pivot,
                outer: IDENTITY,
                outer_size: 1.0,
            },
            groups: Vec::new(),
            hold: None,
            bounds: line_box,
            shutter: staging.and_then(|s| s.shutter),
        }
    }

    /// The same layer moved by the keys of the groups it is in as well.
    pub fn grouped(mut self, state: &State, layer: &Layer) -> Poser {
        self.shutter = crate::groups::shutter(state, layer);
        self.groups = Around::all(state, crate::groups::of(layer));
        self
    }

    /// What decides how a group lies that lies in a 3D scene as one flat picture. See [`Poser::sheet`].
    pub fn group(state: &State, path: &str, rate: Time, leads: &Leads) -> Result<Poser> {
        let nowhere = Rect { x0: 0.0, y0: 0.0, x1: 0.0, y1: 0.0 };
        let mut out = Poser { lanes: Vec::new(), start: Time::ZERO, rate, rest: Pose::moved((0.0, 0.0), (0.0, 0.0), (0.0, 0.0), (1.0, 1.0), 0.0), groups: Around::all(state, Some(path)), hold: None, bounds: nowhere, shutter: None };
        out.hold_groups(state, leads)?;
        Ok(out)
    }

    fn hold_groups(&mut self, state: &State, leads: &Leads) -> Result<()> {
        for a in &mut self.groups {
            let of = state.layer_groups.iter().find(|g| g.group == a.path).and_then(hold::of_group);
            let Some(point) = of else { continue };
            a.hold = Some(Hold::new(point, crate::groups::around(state, Some(&a.path)).filter(|g| g.group != a.path), state.canvas, leads)?);
        }
        Ok(())
    }

    /// The same layer, and the groups round it, held where the cameras of `leads` see their points.
    pub fn held(mut self, state: &State, layer: &Layer, leads: &Leads) -> Result<Poser> {
        if let Some(point) = hold::of_layer(layer) {
            self.hold = Some(Hold::new(point, crate::groups::around(state, crate::groups::of(layer)), state.canvas, leads)?);
        }
        self.hold_groups(state, leads)?;
        Ok(self)
    }

    /// Whether it, or a group round it, holds on to a point of a 3D scene.
    pub fn holds(&self) -> bool {
        self.hold.is_some() || self.groups.iter().any(|a| a.hold.is_some())
    }

    /// Whether a scene it holds on to is not as `leads` have it: then it is of no more use, and keeps the scene as it was.
    pub fn outdated(&self, leads: &Leads) -> bool {
        self.hold.iter().chain(self.groups.iter().filter_map(|a| a.hold.as_ref())).any(|h| h.outdated(leads))
    }

    /// Where that point is in output frame `frame`.
    pub fn held_at(&self, frame: i64) -> Result<Option<crate::contract::HeldInspection>> {
        let hold = self.hold.as_ref().or_else(|| self.groups.iter().find_map(|a| a.hold.as_ref()));
        hold.map(|h| h.inspect(Time::int(frame).over(self.rate)?)).transpose()
    }

    /// What the keys of the layer and of its groups, but for those in `without`, do to it at `t` for the frame at
    /// `own`, in seconds of the film: the map, and how much larger that makes it.
    pub fn carries(&self, t: Time, own: Time, without: &[String]) -> Result<(Affine, f64)> {
        if !self.keyed() {
            return Ok((IDENTITY, 1.0));
        }
        let p = self.posed(t, own, &[], &[], without)?;
        Ok((p.map(), p.size()))
    }

    /// Whether the layer, or a group it is in, has keys that move, turn or fade it. Without any it lies as it rests at every frame.
    pub fn keyed(&self) -> bool {
        !self.lanes.is_empty() || self.hold.is_some() || self.in_moving_group()
    }

    pub fn in_moving_group(&self) -> bool {
        !self.groups.is_empty()
    }

    /// Seconds from the moment the layer appears to output frame `frame`.
    pub fn seconds(&self, frame: i64) -> Result<Time> {
        Time::int(frame).over(self.rate)?.minus(self.start)
    }

    /// Seconds of the film at output frame `frame`.
    pub fn now(&self, frame: i64) -> Result<Time> {
        Time::int(frame).over(self.rate)
    }

    pub fn at(&self, frame: i64) -> Result<Pose> {
        self.at_but(frame, &[])
    }

    /// [`Poser::at`] without the opacity of the groups in `lifted`, which are
    /// drawn as one picture and faded as that.
    pub fn at_but(&self, frame: i64, lifted: &[String]) -> Result<Pose> {
        let own = Time::int(frame).over(self.rate)?;
        self.when(own, own, lifted, &[])
    }

    /// Where the layer is drawn in output frame `frame` when its keys move it
    /// while the shutter is open: for each of the moments, the map from the
    /// canvas back to where the layer lies at the frame's own time. Empty: only there.
    /// Without the keys of the groups in `carried`, whose whole picture is blurred.
    pub fn smear(&self, frame: i64, carried: &[String]) -> Result<Vec<Affine>> {
        // Of one that lies in a scene [`Poser::sheet`] has it.
        if self.lies() {
            return Ok(Vec::new());
        }
        let goes = moving(&self.lanes) || self.hold.is_some() || self.groups.iter().any(|a| !carried.contains(&a.path) && a.moves());
        let Some(shutter) = self.shutter.filter(|_| goes) else { return Ok(Vec::new()) };
        let own = self.at(frame)?;
        if own.flat() {
            return Ok(Vec::new());
        }
        let time = Time::int(frame).over(self.rate)?;
        let at = |t: &Time| self.when(*t, time, &[], carried).unwrap_or(own).map();
        let b = self.bounds;
        shutter::maps(frame, self.rate, shutter, [(b.x0, b.y0), (b.x1, b.y0), (b.x1, b.y1), (b.x0, b.y1)], own.map(), at)
    }

    /// Whether a group with keys that move it has the layer blurred with them.
    pub fn swept(&self) -> bool {
        self.shutter.is_some() && (self.hold.is_some() || self.groups.iter().any(Around::moves))
    }

    /// How long the shutter is open for it, in seconds.
    pub fn open(&self) -> Option<Time> {
        Time::new(self.shutter? as i64, 360)?.over(self.rate).ok()
    }

    /// How long the shutter is open for it, and whether keys of its own move it.
    pub fn shutter(&self) -> (Option<u32>, bool) {
        (self.shutter, self.hold.is_some() || moving(&self.lanes))
    }

    /// How the layer lies `t` seconds into the timeline, for the frame at `own`:
    /// of a jump between the two it stays on the frame's side. The groups in `still` lie as at `own`.
    fn when(&self, t: Time, own: Time, lifted: &[String], still: &[String]) -> Result<Pose> {
        self.posed(t, own, lifted, still, &[])
    }

    /// Whether it lies in a 3D scene itself, and not a group round it.
    pub fn lies(&self) -> bool {
        self.hold.as_ref().is_some_and(Hold::lies)
    }

    /// Whether it is drawn on a flat picture that lies in a 3D scene: its own, or that of a group round it.
    pub fn on_sheet(&self) -> bool {
        self.lies() || self.groups.iter().any(Around::lies)
    }

    /// How the flat picture of what lies in a 3D scene is laid into output frame `frame`: that of the layer
    /// itself, or of the group at `path`. While the shutter is open so long, the groups in `still` lie as at the
    /// frame's own time. `None`: it does not lie in one, or nothing of it is seen.
    pub fn sheet(&self, path: Option<&str>, frame: i64, shutter: Option<u32>, still: &[String]) -> Result<Option<Sheet>> {
        let which = match path {
            None if self.lies() => None,
            Some(path) if self.groups.iter().any(|a| a.path == path && a.lies()) => self.groups.iter().position(|a| a.path == path),
            _ => return Ok(None),
        };
        let own = Time::int(frame).over(self.rate)?;
        let Some(flat) = self.flat(which, own)? else { return Ok(None) };
        // From where it rests, its own keys and all.
        let keys = |t: Time| if which.is_some() { Ok(IDENTITY) } else { self.alone(t, own).map(|p| p.map()) };
        let all = |t: Time| -> Result<Option<M3>> { let keys = keys(t)?; Ok(self.forth(which, t, own, still)?.map(|m| sheet::mul(&m, &sheet::of(keys)))) };
        let Some(there) = all(own)? else { return Ok(None) };
        let on = svg::compose(flat, keys(own)?);
        let times = match (shutter, self.frame_of(which)) {
            (Some(shutter), Some(canvas)) => {
                let rest = if which.is_some() { canvas } else { self.bounds };
                shutter::moments(frame, self.rate, shutter, |looks| Ok(sheet::way(&looks.iter().map(|t| all(*t)).collect::<Result<Vec<_>>>()?, &there, rest, canvas)))?
            }
            _ => Vec::new(),
        };
        // At a moment when it is nowhere, every pixel is behind the camera.
        let back = |m: Option<M3>| m.and_then(|m| sheet::inverse(&m)).map_or([[0.0; 3]; 3], |back| sheet::mul(&sheet::of(on), &back));
        let back = if times.is_empty() { vec![back(Some(there))] } else { times.iter().map(|t| Ok(back(all(*t)?))).collect::<Result<Vec<_>>>()? };
        let rest = map_rect(on, if which.is_some() { self.frame_of(which).unwrap_or(self.bounds) } else { self.bounds });
        Ok(Some(Sheet { back, rest }))
    }

    /// How its own flat picture is laid into output frame `frame`: [`Poser::sheet`] with its own shutter.
    pub fn own_sheet(&self, frame: i64, carried: &[String]) -> Result<Option<Sheet>> {
        self.sheet(None, frame, self.shutter, carried)
    }

    /// How many pixels of the flat picture it is on are one of the canvas it was made for. 1: it is on none.
    pub fn grown(&self, frame: i64) -> Result<f64> {
        let which = if self.lies() { None } else { self.groups.iter().rposition(Around::lies) };
        if !self.on_sheet() {
            return Ok(1.0);
        }
        Ok(self.flat(which, self.now(frame)?)?.map_or(1.0, |m| m[0]))
    }

    /// Where the flat picture of the group at `path` has what is in it, in output frame `frame`. See [`Poser::sheet`].
    pub fn flat_at(&self, path: &str, frame: i64) -> Result<Option<Affine>> {
        self.flat(self.groups.iter().position(|a| a.path == path && a.lies()), Time::int(frame).over(self.rate)?)
    }

    /// From where the layer is drawn in output frame `frame` to the canvas, when that is on a flat picture
    /// that lies in a 3D scene.
    pub fn through(&self, frame: i64) -> Result<Option<M3>> {
        Ok(self.any_sheet(frame)?.and_then(|s| sheet::inverse(&s.back[0])))
    }

    /// The flat picture it is on, its own or that of a group round it, at the frame's own time.
    pub fn any_sheet(&self, frame: i64) -> Result<Option<Sheet>> {
        let round = self.groups.iter().rev().find(|a| a.lies()).map(|a| a.path.as_str());
        if self.on_sheet() { self.sheet(if self.lies() { None } else { round }, frame, None, &[]) } else { Ok(None) }
    }

    fn frame_of(&self, which: Option<usize>) -> Option<Rect> {
        which.map_or(self.hold.as_ref(), |i| self.groups[i].hold.as_ref()).map(Hold::frame)
    }

    /// From the resting layer, or the group in that place, to the canvas, where it lies in a 3D scene. The keys of
    /// the group are in it, and those of the layer are not. `None`: it is nowhere.
    fn forth(&self, which: Option<usize>, t: Time, own: Time, still: &[String]) -> Result<Option<M3>> {
        let mut round = self.rest;
        self.carried(which.unwrap_or(self.groups.len()), t, own, &[], still, &[], &mut round)?;
        let (hold, pivot, t) = match which {
            None => (&self.hold, self.rest.pivot, t),
            Some(i) => (&self.groups[i].hold, self.groups[i].pivot, if still.contains(&self.groups[i].path) { own } else { t }),
        };
        let Some(m) = hold.as_ref().map(|h| h.laid(t, own, pivot)).transpose()?.flatten() else { return Ok(None) };
        let m = sheet::mul(&sheet::of(round.outer), &m);
        Ok(Some(match which {
            None => m,
            Some(i) => sheet::mul(&m, &sheet::of(self.groups[i].at(t, own, Time::int(1).over(self.rate)?)?.map())),
        }))
    }

    /// Where its flat picture has it: the same at every moment of a frame. `None`: nothing of it is seen.
    fn flat(&self, which: Option<usize>, own: Time) -> Result<Option<Affine>> {
        let (Some(m), Some(canvas)) = (self.forth(which, own, own, &[])?, self.frame_of(which)) else { return Ok(None) };
        let there = if which.is_some() { canvas } else { map_rect(self.alone(own, own)?.map(), self.bounds) };
        Ok(sheet::inverse(&m).and_then(|_| sheet::drawn(&m, there, canvas)))
    }

    /// How its own keys alone have it.
    fn alone(&self, t: Time, own: Time) -> Result<Pose> {
        let mut p = self.rest;
        between(&self.lanes, t.minus(self.start)?, own.minus(self.start)?, Time::int(1).over(self.rate)?, &mut p)?;
        p.by = (p.x - self.rest.x, p.y - self.rest.y);
        Ok(p)
    }

    /// The same without what the groups in `without` do.
    fn posed(&self, t: Time, own: Time, lifted: &[String], still: &[String], without: &[String]) -> Result<Pose> {
        let mut p = self.alone(t, own)?;
        self.carried(self.groups.len(), t, own, lifted, still, without, &mut p)?;
        match self.lies() {
            true => p.on(self.flat(None, own)?),
            false => p.held(&self.hold, t, own, self.rest.pivot)?,
        }
        Ok(p)
    }

    /// What the first `count` of its groups do to it.
    #[allow(clippy::too_many_arguments)]
    fn carried(&self, count: usize, t: Time, own: Time, lifted: &[String], still: &[String], without: &[String], p: &mut Pose) -> Result<()> {
        let frame = Time::int(1).over(self.rate)?;
        for (i, a) in self.groups[..count].iter().enumerate().filter(|(_, a)| !without.contains(&a.path)) {
            let t = if still.contains(&a.path) { own } else { t };
            let mut g = a.at(t, own, frame)?;
            if !lifted.contains(&a.path) {
                p.opacity *= g.opacity;
            }
            if a.lies() {
                // Its keys and all round it move the flat picture, and not what is on that.
                p.on(self.flat(Some(i), own)?);
                continue;
            }
            p.held(&a.hold, t, own, a.pivot)?;
            // However the groups are nested, and whatever a file asks for, no more than one layer may.
            let most = MAX_SCALE / (p.outer_size * p.scale.0.max(p.scale.1).max(1.0));
            g.scale = (g.scale.0.min(most), g.scale.1.min(most));
            p.outer = svg::compose(p.outer, g.map());
            p.outer_size *= g.size();
        }
        Ok(())
    }
}

/// What `lanes` have at `at` for the frame at `own`, on that frame's side of a jump.
fn between(lanes: &[Keyframes], at: Time, own: Time, frame: Time, p: &mut Pose) -> Result<()> {
    match at == own {
        true => read(lanes, |_| at, p),
        false => read(lanes, |keys| shutter::this_side(keys, own, at, frame), p),
    }
}

/// Set what `lanes` have, each at the time `at` says for its keys, in their own seconds.
fn read(lanes: &[Keyframes], at: impl Fn(&[Keyframe]) -> Time, p: &mut Pose) -> Result<()> {
    for lane in lanes {
        match (lane.property, value_at(&lane.keys, at(&lane.keys))?) {
            (Animated::Position, KeyValue::Point { x, y }) => (p.x, p.y) = (x, y),
            (Animated::Scale, KeyValue::Number(v)) => p.scale = (scales(v), scales(v)),
            (Animated::Scale, KeyValue::Point { x, y }) => p.scale = (scales(x), scales(y)),
            (Animated::Rotation, KeyValue::Number(v)) => p.rotation = v,
            (Animated::Opacity, KeyValue::Number(v)) => p.opacity = v.clamp(0.0, 1.0),
            _ => return Err(Error::new(Code::Corrupt, format!("a layer has a {:?} key of the wrong form", lane.property))),
        }
    }
    Ok(())
}

impl Pose {
    /// Something resting at `rest` with its middle at `pivot`, moved to `to`.
    pub fn moved(rest: (f64, f64), pivot: (f64, f64), to: (f64, f64), scale: (f64, f64), rotation: f64) -> Pose {
        Pose {
            x: to.0,
            y: to.1,
            scale,
            rotation,
            opacity: 1.0,
            by: (to.0 - rest.0, to.1 - rest.1),
            pivot,
            outer: IDENTITY,
            outer_size: 1.0,
        }
    }

    /// Held where the camera sees a point, as a sign.
    fn held(&mut self, hold: &Option<Hold>, t: Time, own: Time, pivot: (f64, f64)) -> Result<()> {
        let Some(hold) = hold else { return Ok(()) };
        // A point behind the camera is nowhere, and what holds on to it is not drawn.
        let (map, size) = hold.map(t, own, pivot)?.unwrap_or(([0.0; 6], 1.0));
        // However near it is, no more than a layer may be scaled.
        let most = (MAX_SCALE / (self.outer_size * size * self.scale.0.max(self.scale.1).max(1.0))).min(1.0);
        let about = svg::point(map, pivot.0, pivot.1);
        let [a, b, c, d, ..] = map.map(|v| v * most);
        self.outer = svg::compose(self.outer, [a, b, c, d, about.0 - a * pivot.0 - c * pivot.1, about.1 - b * pivot.0 - d * pivot.1]);
        self.outer_size *= size * most;
        Ok(())
    }

    /// On a flat picture of its own. `None`: nothing of that is seen.
    fn on(&mut self, flat: Option<Affine>) {
        self.outer = flat.unwrap_or([0.0; 6]);
        self.outer_size = flat.map_or(1.0, |m| m[0]);
    }

    /// Where a point of the resting layer goes.
    pub fn map(&self) -> Affine {
        self.through(self.map_scaled(self.scale))
    }

    /// `own` and then what the groups do, which may be nothing, to the bit.
    fn through(&self, own: Affine) -> Affine {
        if self.outer == IDENTITY {
            own
        } else {
            svg::compose(self.outer, own)
        }
    }

    /// The same map for outlines already drawn [`Pose::size`] times larger
    /// about the canvas corner: what is left to do is never an enlargement.
    pub fn map_sized(&self) -> Affine {
        let s = self.scale.0.max(self.scale.1);
        let [a, b, c, d, ..] = self.through(self.map_scaled((self.scale.0 / s, self.scale.1 / s)));
        let [a, b, c, d] = [a, b, c, d].map(|v| v / self.outer_size);
        let [.., e, f] = self.map();
        [a, b, c, d, e, f]
    }

    /// The larger of the two scales.
    pub fn size(&self) -> f64 {
        self.scale.0.max(self.scale.1) * self.outer_size
    }

    fn map_scaled(&self, (sx, sy): (f64, f64)) -> Affine {
        let turns = self.rotation / 360.0;
        let (sin, cos) = (sin_turns(turns), sin_turns(turns + 0.25));
        if (sx, sy, sin, cos) == (1.0, 1.0, 0.0, 1.0) {
            // A layer that is only moved is moved exactly.
            return [1.0, 0.0, 0.0, 1.0, self.by.0, self.by.1];
        }
        let (a, b, c, d) = (cos * sx, sin * sx, -sin * sy, cos * sy);
        let (px, py) = self.pivot;
        [a, b, c, d, px + self.by.0 - (a * px + c * py), py + self.by.1 - (b * px + d * py)]
    }

    pub fn at_rest(&self) -> bool {
        self.map() == IDENTITY
    }

    /// Scaled to nothing in some direction.
    pub fn flat(&self) -> bool {
        let [a, b, c, d, ..] = self.outer;
        self.scale.0 <= 0.0 || self.scale.1 <= 0.0 || a * d == b * c
    }

    /// Every number that decides how the layer lies, for a cache key.
    pub fn bits(&self) -> Vec<u8> {
        [self.x, self.y, self.scale.0, self.scale.1, self.rotation, self.opacity]
            .map(f64::to_le_bytes)
            .into_iter()
            .chain(
                self.outer
                    .iter()
                    .chain([&self.outer_size])
                    .filter(|_| self.outer != IDENTITY || self.outer_size != 1.0)
                    .map(|v| v.to_le_bytes()),
            )
            .flatten()
            .collect()
    }

    /// Where the point it scales and turns about is, groups and all.
    fn anchor(&self) -> [f64; 2] {
        let (x, y) = svg::point(self.outer, self.pivot.0 + self.by.0, self.pivot.1 + self.by.1);
        [x, y]
    }

    pub fn inspect(&self, frame: i64, seconds: Time, span: Option<Span>) -> PoseInspection {
        PoseInspection {
            frame,
            seconds,
            first_frame: span.map_or(0, |s| s.first),
            end_frame: span.and_then(|s| s.end),
            visible: span.is_none_or(|s| s.covers(frame)),
            position: [self.x, self.y],
            scale: [self.scale.0, self.scale.1],
            rotation: self.rotation,
            opacity: self.opacity,
            anchor: self.anchor(),
            held: None,
        }
    }
}

/// The box round a box carried through `m`.
pub fn map_rect(m: Affine, r: Rect) -> Rect {
    let corners = [(r.x0, r.y0), (r.x1, r.y0), (r.x1, r.y1), (r.x0, r.y1)].map(|(x, y)| svg::point(m, x, y));
    let mut out = Rect {
        x0: f64::INFINITY,
        y0: f64::INFINITY,
        x1: f64::NEG_INFINITY,
        y1: f64::NEG_INFINITY,
    };
    for (x, y) in corners {
        out = Rect {
            x0: out.x0.min(x),
            y0: out.y0.min(y),
            x1: out.x1.max(x),
            y1: out.y1.max(y),
        };
    }
    out
}
