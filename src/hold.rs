//! `follow` with `scene`: a layer, or all of a group, holds on to a point of a 3D scene.
//!
//! It lies on a sheet that stands at that point, with the point it scales and turns about on it. The
//! sheet always faces the viewer, as a sign does, or lies as `turn` has it, as a part of the scene
//! would: then it is drawn flat first and laid into the frame in perspective, see [`crate::sheet`].
//! So many canvas pixels of the sheet are 1 in the scene. Where the
//! scene's camera sees the point is worked out for every frame and nothing of it is stored: a new
//! camera move takes the layer along. Its own keys move it on the sheet, and the groups round it
//! move what comes of that, as ever.
//!
//! The layer is drawn in its place among the layers. A part of the scene that is nearer to the
//! camera does not hide it.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::contract::{Animated, Canvas, Code, Error, HeldInspection, KeyValue, Keyframes, Layer, Rect, Result, State, Time, MAX_SCALE};
use crate::effects::look::Camera;
use crate::groups::{self, LayerGroup};
use crate::pose::Poser;
use crate::sheet::{self, M3};
use crate::solid::math::{cosine, dot, sine, sub, times};
use crate::staging::{Follow, ScenePoint};
use crate::svg::{self, Affine};
use crate::{footage, timeline};

/// A point nearer to the camera than this, as a part of the way to what it looks at, counts as behind it.
const NEAR: f64 = 0.01;
/// Degrees it may be turned by, as a part of a scene.
const TURNS: f64 = 36_000.0;
/// Canvas pixels that may be 1 in the scene.
const UNITS: (f64, f64) = (1.0e-3, 1.0e6);

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

fn point_of(follow: &Option<Follow>) -> Option<&ScenePoint> {
    match follow {
        Some(Follow::Scene(p)) => Some(p),
        _ => None,
    }
}

/// The point of a scene a layer holds on to itself.
pub fn of_layer(layer: &Layer) -> Option<&ScenePoint> {
    point_of(&layer.staging()?.follow)
}

pub fn of_group(g: &LayerGroup) -> Option<&ScenePoint> {
    point_of(&g.follow)
}

/// The scenes that something holds on to.
pub fn leaders(state: &State) -> impl Iterator<Item = &String> {
    state.layers.iter().filter_map(of_layer).chain(state.layer_groups.iter().filter_map(of_group)).map(|p| &p.scene)
}

/// A scene that is held on to: where its camera is at a time of the film, and how its layer lies.
#[derive(Clone)]
pub struct Lead {
    /// The same for two that lie and look the same at all times.
    pub name: Arc<str>,
    pub seen: Arc<dyn Fn(Time) -> Result<Camera>>,
    pub lies: Arc<Poser>,
    /// The group its layer is in. Asked here and not of a state, which may be without its hidden layers.
    pub path: Option<Arc<str>>,
}

impl Lead {
    /// Whether the scene is in the group at `path`, or in one in it.
    fn within(&self, path: &str) -> bool {
        self.path.as_ref().is_some_and(|own| groups::within(own, path))
    }
}

/// The scenes held on to in a state, by layer.
pub type Leads = std::collections::HashMap<String, Lead>;

/// Where on the canvas something that holds on is.
#[derive(Clone)]
pub struct Hold {
    point: ScenePoint,
    lead: Lead,
    canvas: Canvas,
    /// The groups round the scene that move what holds on as well.
    shared: Vec<String>,
}

/// Where the camera sees a point: its place on the canvas, and how many pixels there are 1 in the scene.
fn project(camera: &Camera, at: [f64; 3], canvas: Canvas) -> Option<((f64, f64), f64)> {
    let (way, focus) = (sub(at, camera.eye), sub(camera.at, camera.eye));
    let deep = dot(way, camera.forward);
    if deep.is_nan() || deep <= NEAR * dot(focus, focus).sqrt() {
        return None;
    }
    let (w, h) = (canvas.width as f64, canvas.height as f64);
    let one = h / 2.0 * cosine(camera.fov / 2.0) / sine(camera.fov / 2.0) / deep;
    Some(((w / 2.0 + one * dot(way, camera.right), h / 2.0 - one * dot(way, camera.up)), one))
}

impl Hold {
    /// `around`: the groups round what holds on, without itself.
    pub fn new<'a>(point: &ScenePoint, around: impl Iterator<Item = &'a LayerGroup>, canvas: Canvas, leads: &Leads) -> Result<Hold> {
        let lead = leads.get(&point.scene).ok_or_else(|| Error::new(Code::Corrupt, format!("something holds on to {:?}, which is no 3D scene of the film, or holds on itself", point.scene)))?;
        // A project that somebody changed by hand has been through no edit.
        valid(point).map_err(|e| Error::new(Code::Corrupt, format!("what holds on to {:?} is not as an edit makes it: {}", point.scene, e.message)))?;
        let shared = around.filter(|g| lead.within(&g.group)).map(|g| g.group.clone()).collect();
        Ok(Hold { point: point.clone(), lead: lead.clone(), canvas, shared })
    }

    pub fn outdated(&self, leads: &Leads) -> bool {
        leads.get(&self.point.scene).is_none_or(|now| now.name != self.lead.name)
    }

    /// What it does at `t`, for the frame at `own`, both in seconds of the film, to something that rests with
    /// its middle at `pivot`: the map, and how much larger it makes it. `None`: the point is behind the camera.
    pub fn map(&self, t: Time, own: Time, pivot: (f64, f64)) -> Result<Option<(Affine, f64)>> {
        let Some(((x, y), one)) = project(&(self.lead.seen)(t)?, self.point.at, self.canvas) else { return Ok(None) };
        // The engine puts a unit into every one that is stored.
        let s = (one / self.point.unit.unwrap_or(one)).min(MAX_SCALE);
        let (lies, size) = self.lead.lies.carries(t, own, &self.shared)?;
        Ok(Some((svg::compose(lies, [s, 0.0, 0.0, s, x - s * pivot.0, y - s * pivot.1]), s * size)))
    }

    /// Whether it lies in the scene, and does not face the viewer as a sign does.
    pub fn lies(&self) -> bool {
        self.point.turn.is_some()
    }

    pub fn frame(&self) -> Rect {
        Rect { x0: 0.0, y0: 0.0, x1: self.canvas.width as f64, y1: self.canvas.height as f64 }
    }

    /// Where the points of what rests with its middle at `pivot` are on the canvas when it lies in the scene, at the
    /// times [`Hold::map`] has. The third value is how far away they are, and 1 at the nearest that is drawn.
    pub fn laid(&self, t: Time, own: Time, pivot: (f64, f64)) -> Result<Option<M3>> {
        let camera = (self.lead.seen)(t)?;
        let one = match self.point.unit {
            Some(unit) => unit,
            None => match project(&camera, self.point.at, self.canvas) {
                Some((_, one)) => one,
                None => return Ok(None),
            },
        };
        let there = crate::solid::copies::placed([0.0; 3], self.point.turn.unwrap_or_default(), 1.0);
        let axis = |i: usize, by: f64| times([there[i][0], there[i][1], there[i][2]], by / one);
        // To the right and down on the sheet, as y goes on a canvas.
        let (across, down, from) = (axis(0, 1.0), axis(1, -1.0), sub(self.point.at, camera.eye));
        let along = |way: [f64; 3]| [dot(across, way), dot(down, way), dot(from, way) - pivot.0 * dot(across, way) - pivot.1 * dot(down, way)];
        let (right, up, deep) = (along(camera.right), along(camera.up), along(camera.forward));
        let focus = sub(camera.at, camera.eye);
        let near = (NEAR * dot(focus, focus).sqrt()).max(1.0e-9);
        let (w, h) = (self.canvas.width as f64 / 2.0, self.canvas.height as f64 / 2.0);
        let wide = h * cosine(camera.fov / 2.0) / sine(camera.fov / 2.0);
        let seen: M3 = [std::array::from_fn(|i| (w * deep[i] + wide * right[i]) / near), std::array::from_fn(|i| (h * deep[i] - wide * up[i]) / near), deep.map(|v| v / near)];
        let (lies, _) = self.lead.lies.carries(t, own, &self.shared)?;
        Ok(Some(sheet::mul(&sheet::of(lies), &seen)))
    }

    pub fn inspect(&self, t: Time) -> Result<HeldInspection> {
        let there = self.map(t, t, (0.0, 0.0))?;
        Ok(HeldInspection { scene: self.point.scene.clone(), at: there.map(|(m, _)| [m[4], m[5]]), scale: there.map(|(_, size)| size) })
    }
}

/// `leads` as far as a layer needs them, by itself or with a group round it: what decides
/// where it lies beside the layer and the keys of its groups.
pub fn name(state: &State, layer: &Layer, leads: &Leads) -> Option<Vec<u8>> {
    let groups = groups::around(state, groups::of(layer)).filter_map(|g| Some((Some(&g.group), g.anchor, of_group(g)?)));
    let mut held = of_layer(layer).map(|p| (None, None, p)).into_iter().chain(groups).peekable();
    held.peek()?;
    let all: Vec<_> = held.map(|(path, anchor, p)| (path, anchor, p, leads.get(&p.scene).map(|l| (l.path.as_deref(), &*l.name)))).collect();
    Some(serde_json::to_vec(&(groups::of(layer), all)).expect("a hold serialises"))
}

/// What an edit gives, as far as one look at it tells.
pub(crate) fn valid(point: &ScenePoint) -> Result<()> {
    let far = crate::solid::FAR;
    if point.at.iter().any(|v| !v.is_finite() || v.abs() > far) {
        return Err(invalid(format!("follow: at is a point [x, y, z] of the scene, each from -{far} to {far}")));
    }
    if point.unit.is_some_and(|u| !(UNITS.0..=UNITS.1).contains(&u)) {
        return Err(invalid(format!("follow: unit is how many canvas pixels of the layer are 1 in the scene, from {} to {}", UNITS.0, UNITS.1)));
    }
    if point.turn.iter().flatten().any(|v| !v.is_finite() || v.abs() > TURNS) {
        return Err(invalid(format!("follow: turn is [x, y, z] in degrees, as the turn of a part, each from -{TURNS} to {TURNS}: [-90, 0, 0] lies flat, as on a table")));
    }
    Ok(())
}

/// Whether position keys are among these.
fn placed(lanes: &[Keyframes]) -> bool {
    lanes.iter().any(|l| l.property == Animated::Position)
}

/// Whether something that followed a clip can hold on to a scene: the position keys measured for the clip
/// would go on moving it there.
pub(crate) fn unmeasured(who: &str, was: &Option<Follow>, now: &Option<Follow>, lanes: &[Keyframes]) -> Result<()> {
    if matches!((was, now), (Some(Follow::Clip(_)), Some(Follow::Scene(_)))) && placed(lanes) {
        let clear = if who.starts_with("group") { "with position keys [] in the same set_group" } else { "with clear_keyframes before this in the same edit" };
        return Err(invalid(format!("{who} follows a clip, and its position keys, which were measured there, would move it away from the point of the scene: clear them {clear}")));
    }
    Ok(())
}

/// `point` with the unit that leaves what holds on the size it has when it first shows, `first` seconds
/// into the film. `camera` says where that of a scene's layer is so many seconds after the layer appears.
pub(crate) fn with_unit(state: &State, point: &ScenePoint, who: &str, path: Option<&str>, first: Time, camera: impl Fn(&crate::contract::Scene, Time) -> Result<Camera>) -> Result<ScenePoint> {
    valid(point)?;
    let id = &point.scene;
    let layer = state.layers.iter().find(|l| l.id() == id);
    let Some(Layer::Scene(scene)) = layer else {
        let why = if layer.is_some() { "is no 3D scene" } else { "is not there" };
        return Err(invalid(format!("{who} can hold on to a layer made with set_scene, and {id:?} {why}. Make the scene before this, in the same edit or an earlier one")));
    };
    let tl = timeline::of(state).map_err(|_| invalid("follow needs a timeline, and this project has none. Create the project with frame_rate"))?;
    if point.unit.is_some() {
        return Ok(point.clone());
    }
    let k = timeline::frame_at_or_after(tl, first)?;
    let t = Time::int(k).over(tl.frame_rate)?;
    let seen = camera(scene, t.minus(scene.staging.start)?)?;
    let Some((_, one)) = project(&seen, point.at, state.canvas) else {
        return Err(invalid(format!("follow: at {:?} is behind the camera of {id:?} when {who} first shows, at {:.2} s, so its size can't be told from there. Give unit: how many canvas pixels of it are 1 in the scene", point.at, t.as_f64())));
    };
    let (w, h) = (state.canvas.width as f64, state.canvas.height as f64);
    let lies = Poser::new(layer.expect("found"), Rect { x0: 0.0, y0: 0.0, x1: w, y1: h }, tl.frame_rate).grouped(state, layer.expect("found"));
    let around: Vec<String> = groups::around(state, path).filter(|g| groups::of(layer.expect("found")).is_some_and(|p| groups::within(p, &g.group))).map(|g| g.group.clone()).collect();
    let (_, size) = lies.carries(t, t, &around)?;
    // Six digits are finer than anybody sees, and can be read.
    let unit = one * if size > 0.0 { size } else { 1.0 };
    let unit = format!("{unit:.5e}").parse::<f64>().expect("a number").clamp(UNITS.0, UNITS.1);
    Ok(ScenePoint { unit: Some(unit), ..point.clone() })
}

/// Whether everything that holds on can, asked at the end of an edit: a scene and what holds on to it may
/// come and go in one, in any order.
pub fn settled(state: &State) -> Result<()> {
    let groups = || state.layer_groups.iter().filter_map(|g| Some((g, of_group(g)?)));
    // One with nothing in it shows nothing, and is asked again when something comes into it.
    let filled = |g: &LayerGroup| state.layers.iter().any(|l| groups::of(l).is_some_and(|p| groups::within(p, &g.group)));
    let all = state.layers.iter().filter_map(|l| Some((format!("layer {:?}", l.id()), of_layer(l)?))).chain(groups().filter(|(g, _)| filled(g)).map(|(g, p)| (format!("group {:?}", g.group), p)));
    let mut gone: Vec<(&str, &str, Vec<String>)> = Vec::new();
    for (who, p) in all {
        valid(p).map_err(|e| invalid(format!("{who}: {}", e.message)))?;
        let why = match state.layers.iter().find(|l| *l.id() == p.scene) {
            Some(Layer::Scene(_)) => continue,
            Some(_) => "which is no 3D scene",
            None => "and there is no such layer",
        };
        match gone.iter_mut().find(|(scene, ..)| *scene == p.scene) {
            Some((.., held)) => held.push(who),
            None => gone.push((&p.scene, why, vec![who])),
        }
    }
    if let Some((scene, why, held)) = gone.first() {
        let (named, more) = (held[..held.len().min(6)].join(", "), if held.len() > 6 { format!(" and {} more", held.len() - 6) } else { String::new() });
        return Err(invalid(format!("{named}{more} {} on to a point of {scene:?}, {why}. In the same edit let go of it with set_layer or set_group and follow null, give it a point of another scene, or remove it", if held.len() == 1 { "holds" } else { "hold" })));
    }
    if let Some(l) = state.layers.iter().find(|l| matches!(l, Layer::Scene(_)) && of_layer(l).is_some()) {
        return Err(invalid(format!("{:?} is a 3D scene itself, which can't hold on to another. Put what is in both into one scene", l.id())));
    }
    for (g, _) in groups() {
        let path = &g.group;
        let inside = |l: &&Layer| groups::of(l).is_some_and(|p| groups::within(p, path));
        let scene = state.layers.iter().filter(inside).find(|l| matches!(l, Layer::Scene(_))).map(|l| format!("the 3D scene {:?}", l.id()));
        let clip = || footage::clips_in(state, path).next().map(|c| format!("clip {:?}", c.id));
        let cue = || footage::cues_in(state, path).next().map(|_| "a caption".to_string());
        if let Some(what) = scene.or_else(clip).or_else(cue) {
            return Err(invalid(format!("group {path:?} holds on to a point of a 3D scene, and only texts and drawings can do that: {what} is in it. Take that out with group_range, or let go with set_group and follow null")));
        }
        let layer = state.layers.iter().filter(inside).find(|l| of_layer(l).is_some()).map(|l| format!("layer {:?}", l.id()));
        let inner = || groups().find(|(o, _)| o.group != *path && groups::within(&o.group, path)).map(|(o, _)| format!("group {:?}", o.group));
        if let Some(what) = layer.or_else(inner) {
            return Err(invalid(format!("group {path:?} holds on to a point of a 3D scene, and so does {what} in it: one of the two has to let go, with follow null")));
        }
        let measured = |f: &Option<Follow>, lanes: &[Keyframes]| matches!(f, Some(Follow::Clip(_))) && placed(lanes);
        let layer = state.layers.iter().filter(inside).find(|l| l.staging().is_some_and(|s| measured(&s.follow, &s.keyframes))).map(|l| format!("layer {:?}", l.id()));
        let inner = || state.layer_groups.iter().find(|o| o.group != *path && groups::within(&o.group, path) && measured(&o.follow, &o.keyframes)).map(|o| format!("group {:?}", o.group));
        if let Some(what) = layer.or_else(inner) {
            return Err(invalid(format!("group {path:?} holds on to a point of a 3D scene, and {what} in it follows a clip: its position keys, which were measured there, would move it away. Clear them in the same edit, or take it out of the group")));
        }
    }
    Ok(())
}

/// What is said of an edit that made something hold on, or put it or its scene at another time.
pub fn notes(before: &State, after: &State) -> Vec<String> {
    let all = |state: &State| -> Vec<(String, ScenePoint, (Time, Option<Time>))> {
        let layers = state.layers.iter().filter_map(|l| Some((format!("layer {:?}", l.id()), of_layer(l)?.clone(), groups::times(l).ok()?)));
        layers.chain(state.layer_groups.iter().filter_map(|g| Some((format!("group {:?}", g.group), of_group(g)?.clone(), groups::span(state, &g.group).ok()??)))).collect()
    };
    let keyed = |who: &str| {
        let layer = after.layers.iter().filter(|l| of_layer(l).is_some()).find(|l| format!("layer {:?}", l.id()) == who);
        let group = after.layer_groups.iter().filter(|g| of_group(g).is_some()).find(|g| format!("group {:?}", g.group) == who);
        layer.and_then(|l| l.staging()).is_some_and(|s| placed(&s.keyframes)) || group.is_some_and(|g| placed(&g.keyframes))
    };
    let now = all(after);
    if now.is_empty() {
        return Vec::new();
    }
    let was = all(before);
    let over = |state: &State, p: &ScenePoint, (start, end): (Time, Option<Time>)| {
        let (from, until) = state.layers.iter().find(|l| *l.id() == p.scene).and_then(|l| groups::times(l).ok())?;
        let late = until.is_some_and(|u| end.is_none_or(|e| e > u));
        (start < from || late).then_some((from, until))
    };
    let (mut fresh, mut beside) = (Vec::new(), Vec::new());
    let mut scenes = BTreeSet::new();
    for (who, p, span) in &now {
        // One that only has another name is no new one.
        let renamed = || was.iter().find(|(w, q, _)| q == p && !now.iter().any(|(n, ..)| n == w));
        let old = was.iter().find(|(w, ..)| w == who).or_else(renamed);
        if old.is_none_or(|(_, q, _)| q.scene != p.scene) {
            fresh.push(who.clone());
            scenes.insert(p.scene.clone());
        }
        let Some((from, until)) = over(after, p, *span) else { continue };
        if old.is_none_or(|(_, q, s)| over(before, q, *s).is_none()) {
            let to = until.map_or("the end".to_string(), |u| format!("{:.2} s", u.as_f64()));
            beside.push(format!("{who} is there at times when the 3D scene {:?}, from {:.2} s to {to}, is not: there the camera stands as at its first or last moment", p.scene, from.as_f64()));
        }
    }
    let mut out = Vec::new();
    if !fresh.is_empty() {
        // In a group that goes as one, they say where its layers are to each other.
        let layers = fresh.iter().filter(|who| who.starts_with("layer")).count();
        let place = if layers == 0 { "" } else if layers == fresh.len() { ", and x and y do not count" } else { ", and x and y of a layer that holds on itself do not count" };
        let named = |all: Vec<String>| all[..all.len().min(3)].join(", ") + &if all.len() > 3 { format!(" and {} more", all.len() - 3) } else { String::new() };
        out.push(format!("{} now {} with the camera of {}{place}. It is drawn OVER the scene: a part in front of the point does not hide it. What has to go behind something is a word part of the scene", named(fresh.clone()), if fresh.len() == 1 { "goes" } else { "go" }, named(scenes.iter().map(|s| format!("{s:?}")).collect())));
    }
    let moved: Vec<String> = fresh.iter().filter(|who| keyed(who)).cloned().collect();
    if !moved.is_empty() {
        let more = if moved.len() > 3 { format!(" and {} more", moved.len() - 3) } else { String::new() };
        out.push(format!("{}{more} still {} position keys, which go on moving it from the point. If they were made for something else, such as a clip it followed, clear them", moved[..moved.len().min(3)].join(", "), if moved.len() == 1 { "has" } else { "have" }));
    }
    out.extend(beside.into_iter().take(3));
    out.extend(unmoved(before, after));
    out
}

/// Layers that an edit gave another x or y, which does nothing while they hold on.
fn unmoved(before: &State, after: &State) -> Option<String> {
    // Another canvas shifts every layer.
    if before.canvas != after.canvas {
        return None;
    }
    let lies = |l: &Layer| {
        let place = crate::state::place_of(l);
        // Its position keys count from there.
        (place.x, place.y, place.positions.first().and_then(|p| match p {
            KeyValue::Point { x, y } => Some((x - place.x, y - place.y)),
            _ => None,
        }))
    };
    let still = |l: &&Layer| {
        let old = of_layer(l).and_then(|_| before.layers.iter().find(|b| b.id() == l.id())).filter(|b| of_layer(b).is_some());
        old.is_some_and(|b| {
            let ((x, y, off), (u, v, was)) = (lies(l), lies(b));
            (x, y) != (u, v) && off.zip(was).map_or(off.is_none() && was.is_none(), |(a, b)| (a.0 - b.0).abs() + (a.1 - b.1).abs() < 1.0e-6)
        })
    };
    let all: Vec<String> = after.layers.iter().filter(still).map(|l| format!("{:?}", l.id())).collect();
    let more = if all.len() > 3 { format!(" and {} more", all.len() - 3) } else { String::new() };
    (!all.is_empty()).then(|| format!("Another x or y does not move {}{more}: a layer that holds on to a point of a 3D scene lies there. Move the point with set_layer and follow, or the layer on it with position keys", all[..all.len().min(3)].join(", ")))
}

/// Whether a group lies in a 3D scene: all of it is one flat picture there.
pub fn lies(g: &LayerGroup) -> bool {
    of_group(g).is_some_and(|p| p.turn.is_some())
}

/// Whether keys of its own, or a point it holds on to, move a group.
pub fn moves(g: &LayerGroup) -> bool {
    of_group(g).is_some() || g.keyframes.iter().any(|l| crate::shutter::moves(l.property))
}

/// Whether keys that are not about its effects, or a point it holds on to, change how what is in a group lies or shows.
pub fn poses(g: &LayerGroup) -> bool {
    of_group(g).is_some() || g.keyframes.iter().any(|l| l.property != Animated::Effect)
}
