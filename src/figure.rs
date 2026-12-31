//! A drawing that moves inside itself: the elements of an SVG that have an id
//! are its parts, and a part takes what is in it along, so a hand goes with its
//! arm. What a part does comes from keys of its own, or from a pose: a name for
//! how many parts lie at once, which a key can name and the next one blend to.
//!
//! A frame is worked out from the keys and its time alone.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::contract::{Animated, Code, Error, KeyValue, Keyframe, Keyframes, Op, Rect, Result, State, Time, Vector, MAX_LANE_KEYS, MAX_LAYER_KEYS, MAX_SCALE};
use crate::ink::{self, Tint};
use crate::motion::sin_turns;
use crate::state::AssetCheck;
use crate::svg::{self, compose, Affine, Doc, Placed, IDENTITY};
use crate::text::Cmd;

/// The name of the drawing as it is: a pose and a shape every part has.
pub const REST: &str = "rest";
const MAX_NAME: usize = 24;
const MAX_POSES: usize = 256;
const MAX_REPEAT: u32 = 1000;
/// Bytes of path data in all the shapes of a layer.
const MAX_SHAPES: usize = 512 * 1024;

/// A short name that is copied like a number, as a key's value is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Name([u8; MAX_NAME], u8);

impl Name {
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0[..self.1 as usize]).unwrap_or(REST)
    }
}

impl std::fmt::Debug for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.as_str())
    }
}

impl TryFrom<String> for Name {
    type Error = String;
    fn try_from(s: String) -> std::result::Result<Name, String> {
        // One that begins with a digit is a number in quotes.
        if s.len() > MAX_NAME || !s.starts_with(char::is_alphabetic) {
            return Err(format!("a name begins with a letter and has at most {MAX_NAME} bytes"));
        }
        let mut out = [0; MAX_NAME];
        out[..s.len()].copy_from_slice(s.as_bytes());
        Ok(Name(out, s.len() as u8))
    }
}

impl From<Name> for String {
    fn from(n: Name) -> String {
        n.as_str().into()
    }
}

impl Serialize for Name {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Name {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Name, D::Error> {
        Name::try_from(String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

/// A place in the drawing, in the units of its viewBox.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub x: f64,
    pub y: f64,
}

/// What a vector layer has of parts and poses.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Figure {
    /// Those with something set on them, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parts: BTreeMap<String, Part>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub poses: BTreeMap<String, BTreeMap<String, Held>>,
    /// The poses the whole drawing goes through: one lane, or none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keyframes: Vec<Keyframes>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Part {
    /// The joint: what it scales and turns about. Absent: its middle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pivot: Option<Place>,
    /// Other path data for a path, by name. `rest` is what is drawn.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shapes: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keyframes: Vec<Keyframes>,
}

/// What `set_figure` changes of a part.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct PartSet {
    /// `null` is the middle again.
    #[serde(default, deserialize_with = "crate::contract::present", skip_serializing_if = "Option::is_none")]
    pub pivot: Option<Option<Place>>,
    /// Path data by name; `null` takes a shape away.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shapes: BTreeMap<String, Option<String>>,
}

/// How one part lies in a pose. What is left out is as drawn.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Held {
    /// How far it is moved, in viewBox units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<KeyValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<KeyValue>,
    /// Degrees clockwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<KeyValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<KeyValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim: Option<KeyValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<KeyValue>,
}

/// What keys can set of a part. A pose holds those before `pose`.
const OF_PART: [Animated; 9] = [Animated::Position, Animated::Scale, Animated::Rotation, Animated::Opacity, Animated::Trim, Animated::Shape, Animated::Pose, Animated::Fill, Animated::Stroke];

impl Held {
    fn get(&self, p: Animated) -> Option<KeyValue> {
        match p {
            Animated::Position => self.position,
            Animated::Scale => self.scale,
            Animated::Rotation => self.rotation,
            Animated::Opacity => self.opacity,
            Animated::Trim => self.trim,
            Animated::Shape => self.shape,
            _ => None,
        }
    }
}

impl Figure {
    /// Every lane of keys there is, and the part it is of. `None`: the poses of the whole.
    pub fn lanes(&self) -> impl Iterator<Item = (Option<&String>, &Keyframes)> {
        self.keyframes.iter().map(|l| (None, l)).chain(self.parts.iter().flat_map(|(name, p)| p.keyframes.iter().map(move |l| (Some(name), l))))
    }

    /// The largest a part is ever drawn, with what is round it, to judge its outlines by.
    pub fn largest(&self, doc: &Doc) -> f64 {
        // Any lane of poses may be the one a part follows.
        let poses: Vec<&Keyframes> = self.lanes().map(|(_, l)| l).filter(|l| l.property == Animated::Pose).collect();
        let posed = |part: &str| {
            // Most parts are never scaled by a pose.
            if !self.poses.values().any(|p| p.get(part).is_some_and(|h| h.scale.is_some())) {
                return 1.0;
            }
            let scale = |k: &Keyframe| match k.value {
                KeyValue::Name(n) => self.poses.get(n.as_str()).and_then(|p| p.get(part)?.scale).unwrap_or(KeyValue::Number(1.0)),
                _ => KeyValue::Number(1.0),
            };
            let lanes: Vec<Keyframes> = poses.iter().map(|l| Keyframes { property: Animated::Scale, effect: None, param: None, keys: l.keys.iter().map(|k| Keyframe { value: scale(k), ..k.clone() }).collect() }).collect();
            crate::staging::largest_of(&lanes)
        };
        let mut all: Vec<f64> = Vec::with_capacity(doc.parts.len());
        for n in &doc.parts {
            let own = self.parts.get(&n.id).map_or(1.0, |p| crate::staging::largest_of(&p.keyframes)).max(posed(&n.id));
            // As `at` holds it.
            all.push((n.inside.map_or(1.0, |i| all[i]) * own).min(MAX_SCALE));
        }
        all.into_iter().fold(1.0, f64::max)
    }
}

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

fn named(name: &str) -> Result<()> {
    Name::try_from(name.to_string()).map(drop).map_err(|e| invalid(format!("{name:?}: {e}")))
}

fn listed<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let all: Vec<&str> = names.collect();
    let shown = all.iter().take(40).copied().collect::<Vec<_>>().join(", ");
    if all.len() > 40 { format!("{shown} and {} more", all.len() - 40) } else { shown }
}

pub(crate) fn valid(p: Animated, v: KeyValue) -> Result<KeyValue> {
    match (p, v) {
        (Animated::Trim, KeyValue::Number(n)) if (0.0..=1.0).contains(&n) => Ok(v),
        (Animated::Trim, _) => Err(invalid("trim is how much of its strokes is drawn, from 0 to 1")),
        (Animated::Shape, KeyValue::Name(_)) => Ok(v),
        (Animated::Shape, _) => Err(invalid("a shape key is the name of one of the part's shapes, or \"rest\"")),
        (Animated::Pose, KeyValue::Name(_)) => Ok(v),
        (Animated::Pose, _) => Err(invalid("a pose key is the name of a pose, or \"rest\"")),
        _ => crate::staging::valid_value(p, v),
    }
}

/// The rules of a figure that need no file. Replay runs them too, and what is
/// drawn relies on them: every lane has keys in order, each of its kind, and
/// every name is one there is.
pub(crate) fn sound(id: &str, f: &Figure) -> Result<()> {
    let shape = |part: &str, k: KeyValue| match k {
        KeyValue::Name(n) if n.as_str() != REST && f.parts.get(part).is_none_or(|p| !p.shapes.contains_key(n.as_str())) => Err(invalid(format!(
            "part {part:?} has no shape {:?}; it has rest{}. Give it one with set_figure",
            n.as_str(),
            f.parts.get(part).map_or(String::new(), |p| p.shapes.keys().map(|s| format!(", {s}")).collect())
        ))),
        _ => Ok(()),
    };
    let pose = |k: &Keyframe| match k.value {
        KeyValue::Name(n) if n.as_str() != REST && !f.poses.contains_key(n.as_str()) => Err(invalid(format!("layer {id:?} has no pose {:?}; it has rest{}. Make one with set_figure", n.as_str(), f.poses.keys().map(|s| format!(", {s}")).collect::<String>()))),
        _ => Ok(()),
    };
    if f.keyframes.iter().any(|l| l.property != Animated::Pose) {
        return Err(invalid(format!("the whole of layer {id:?} has keys of poses and no others")));
    }
    let lanes = std::iter::once((None, &f.keyframes)).chain(f.parts.iter().map(|(name, p)| (Some(name.as_str()), &p.keyframes)));
    for (part, lanes) in lanes {
        for (i, l) in lanes.iter().enumerate() {
            if !OF_PART.contains(&l.property) || l.keys.is_empty() || l.effect.is_some() || l.param.is_some() || !l.keys.is_sorted_by(|a, b| a.at < b.at) || lanes[..i].iter().any(|o| o.property == l.property) {
                return Err(invalid(format!("the keys of the parts of layer {id:?} are one lane for each property, with keys in order of time")));
            }
            for k in &l.keys {
                valid(l.property, k.value)?;
                crate::easing::valid_ease(k.ease)?;
                match (l.property, part) {
                    (Animated::Pose, _) => pose(k)?,
                    (Animated::Shape, Some(part)) => shape(part, k.value)?,
                    _ => {}
                }
            }
        }
    }
    if let Some((_, l)) = f.lanes().find(|(_, l)| l.keys.len() > MAX_LANE_KEYS) {
        return Err(invalid(format!("one property of a part holds at most {MAX_LANE_KEYS} keys, and this has {}", l.keys.len())));
    }
    if f.lanes().map(|(_, l)| l.keys.len()).sum::<usize>() > MAX_LAYER_KEYS {
        return Err(invalid(format!("the parts of a layer hold at most {MAX_LAYER_KEYS} keys")));
    }
    for (name, held) in &f.poses {
        for (part, h) in held {
            for p in OF_PART {
                h.get(p).map_or(Ok(()), |v| valid(p, v).map(drop)).map_err(|e| invalid(format!("pose {name:?}, part {part:?}: {}", e.message)))?;
            }
            h.shape.map_or(Ok(()), |s| shape(part, s))?;
        }
    }
    let many = f.poses.len().max(f.parts.values().map(|p| p.shapes.len()).max().unwrap_or(0));
    if many > MAX_POSES {
        return Err(invalid(format!("a layer has at most {MAX_POSES} poses, and a part as many shapes")));
    }
    let far = |p: &Place| ![p.x, p.y].iter().all(|v| v.is_finite() && v.abs() <= crate::staging::MAX_COORDINATE);
    if let Some((name, _)) = f.parts.iter().find(|(_, p)| p.pivot.as_ref().is_some_and(far)) {
        return Err(invalid(format!("the pivot of part {name:?} is too far away")));
    }
    Ok(())
}

/// Whether the parts it speaks of are in this drawing, and whether all of it
/// can be drawn `outer` times as large as it is placed.
pub fn judge(doc: &Doc, v: &Vector, outer: f64) -> Result<()> {
    let Some(f) = &v.figure else { return Ok(()) };
    let known = |part: &str| match doc.parts.iter().any(|n| n.id == part) {
        true => Ok(()),
        false => Err(invalid(format!("layer {:?} has no part {part:?}. A part is an element of the SVG with an id: {}", v.id, listed(doc.parts.iter().map(|n| n.id.as_str()))))),
    };
    f.parts.keys().chain(f.poses.values().flat_map(|p| p.keys())).try_for_each(|name| known(name))?;
    // One inside another of its name would do everything twice.
    let twice = |n: &svg::Node| std::iter::successors(n.inside, |i| doc.parts[*i].inside).any(|i| doc.parts[i].id == n.id);
    if let Some(n) = doc.parts.iter().find(|n| (f.parts.contains_key(&n.id) || f.poses.values().any(|p| p.contains_key(&n.id))) && twice(n)) {
        return Err(invalid(format!("the SVG has an element {:?} inside another of that id: give each its own", n.id)));
    }
    // The paths that change, each with the shapes it takes.
    let own = |p: &svg::SvgPath| p.part.map(|i| &doc.parts[i]).filter(|n| n.path).and_then(|n| f.parts.get(&n.id)).filter(|p| !p.shapes.is_empty());
    let mut much = 0;
    for p in &doc.paths {
        let Some(part) = own(p) else { continue };
        if !p.clips.is_empty() {
            return Err(invalid(format!("path {:?} is cut by a clip path, and does not change its shape", p.id)));
        }
        if p.stroke.as_ref().is_some_and(|s| s.path_length.is_some() && !s.dashes.is_empty()) {
            return Err(invalid(format!("the dashes of path {:?} are counted in its pathLength, and it does not change its shape: leave pathLength out", p.id)));
        }
        let drawn = v.paths.iter().find(|e| e.path == p.id).and_then(|e| e.d.as_ref()).unwrap_or(&p.d);
        if part.shapes.values().chain([drawn]).any(|d| d.len() > svg::MAX_PATH_DATA) {
            return Err(invalid(format!("a path that changes its shape, and each shape of it, is at most {} bytes of path data", svg::MAX_PATH_DATA)));
        }
        much += part.shapes.values().map(String::len).sum::<usize>();
    }
    if much > MAX_SHAPES {
        return Err(invalid(format!("the shapes of a layer are {much} bytes of path data; the most is {MAX_SHAPES}")));
    }
    if let Some(name) = f.parts.iter().filter(|(_, p)| !p.shapes.is_empty()).map(|(n, _)| n).find(|name| !doc.parts.iter().any(|n| n.path && n.id == **name)) {
        return Err(invalid(format!("part {name:?} is a group or a copy: only a path or a shape such as a circle has shapes")));
    }
    if much == 0 {
        return Ok(());
    }
    // At rest what one placing may be, and enlarged what a frame shows only a part of, as for a
    // drawing without shapes. On the way from one shape to another there is as much as in both.
    let bare = Vector { paths: Vec::new(), figure: None, motion: None, ..v.clone() };
    let empty = Doc { view: doc.view, paths: Vec::new(), parts: Vec::new() };
    let zoomed = if doc.paths.iter().any(|p| !p.clips.is_empty()) { 1 } else { 8 };
    for (size, times) in [(1.0, 1), (outer, zoomed)].into_iter().take(if outer > 1.0 { 2 } else { 1 }) {
        let at = |v: &Vector| Vector { scale: v.scale * size, figure: None, ..v.clone() };
        let (all, one) = (svg::weights(doc, &at(v), times)?, at(&bare));
        let (total, tried) = (svg::work::Work::placing(times), svg::work::Work::placing(2 * times));
        for (p, drawn) in doc.paths.iter().zip(all) {
            let mut most = [drawn, 0];
            for d in own(p).into_iter().flat_map(|o| o.shapes.values()) {
                let one_path = Doc { paths: vec![svg::SvgPath { d: d.clone(), ..p.clone() }], ..empty.clone() };
                let w = svg::weights(&one_path, &one, times)?[0];
                tried.take(w)?;
                if w > most[0] {
                    most = [w, most[0]];
                } else if w > most[1] {
                    most[1] = w;
                }
            }
            total.take(most[0] + most[1])?;
        }
    }
    Ok(())
}

/// Whether there is something for every lane of colours to colour. A drawing without a fill has none to key.
pub fn coloured(doc: &Doc, v: &Vector) -> Result<()> {
    let edited = |p: &svg::SvgPath| v.paths.iter().find(|e| e.path == p.id).and_then(|e| e.fill.as_deref());
    let filled = |p: &svg::SvgPath| edited(p).map_or(p.fill.is_some(), |f| f != "none");
    let inside = |p: &svg::SvgPath, part: &str| std::iter::successors(p.part, |i| doc.parts[*i].inside).any(|i| doc.parts[i].id == part);
    let has = |property: Animated, part: Option<&str>| doc.paths.iter().filter(|p| part.is_none_or(|part| inside(p, part))).any(|p| if property == Animated::Fill { filled(p) } else { p.stroke.is_some() });
    let own = v.staging.keyframes.iter().map(|l| (None, l));
    let parts = v.figure.iter().flat_map(|f| &f.parts).flat_map(|(name, p)| p.keyframes.iter().map(move |l| (Some(name.as_str()), l)));
    for (part, lane) in own.chain(parts).filter(|(_, l)| ink::colours(l.property)) {
        if !has(lane.property, part) {
            let what = part.map_or(format!("layer {:?}", v.id), |p| format!("part {p:?} of layer {:?}", v.id));
            let (none, other) = if lane.property == Animated::Fill { ("fill", "stroke") } else { ("stroke", "fill") };
            let hint = if has(if lane.property == Animated::Fill { Animated::Stroke } else { Animated::Fill }, part) { format!(": it has a {other}, which keys of property {other} colour") } else { String::new() };
            return Err(invalid(format!("{what} has no {none} for keys of property {none} to colour{hint}")));
        }
    }
    Ok(())
}

/// The keys of `keys`, `times` times one after another: each round begins where the one before ended.
fn repeated(keys: Vec<Keyframe>, times: u32) -> Result<Vec<Keyframe>> {
    if times <= 1 || keys.len() < 2 {
        return match times {
            0 => Err(invalid("repeat is how often the keys are played, 1 or more")),
            1 => Ok(keys),
            _ => Err(invalid("repeat needs two keys at least: a round is from the first to the last")),
        };
    }
    if times > MAX_REPEAT || keys.len().saturating_mul(times as usize) > MAX_LANE_KEYS {
        return Err(invalid(format!("repeat makes more than {MAX_LANE_KEYS} keys")));
    }
    if keys[0].value != keys[keys.len() - 1].value {
        return Err(invalid("repeat goes from the last key straight on to the second, so the last one has the value of the first"));
    }
    let round = keys[keys.len() - 1].at.minus(keys[0].at)?;
    if keys.iter().any(|k| k.on.as_ref().map(|t| &t.moment) != keys[0].on.as_ref().map(|t| &t.moment)) {
        return Err(invalid("repeat plays keys that hang together: all of them on one moment, or none on any"));
    }
    let mut out = vec![keys[0].clone()];
    for n in 0..times {
        let later = round.times(Time::int(n as i64))?;
        for k in &keys[1..] {
            let mut k = k.clone();
            k.at = k.at.plus(later)?;
            if let Some(tie) = &mut k.on {
                tie.offset = tie.offset.plus(later)?;
            }
            out.push(k);
        }
    }
    Ok(out)
}

/// The ops on parts and poses. `None`: it is some other op.
pub(crate) fn apply(state: &mut State, op: &Op, check: Option<&dyn AssetCheck>) -> Result<Option<(Op, Op)>> {
    let id = match op {
        Op::SetFigure { layer, .. } => layer,
        Op::SetKeyframes { layer: Some(layer), part, property, .. } if part.is_some() || matches!(property, Animated::Pose | Animated::Shape | Animated::Trim) => layer,
        _ => return Ok(None),
    };
    let i = crate::state::find(state, id)?;
    let crate::contract::Layer::Vector(old) = &state.layers[i] else { return Err(invalid(format!("layer {id:?} is no drawing: parts and poses are an SVG's"))) };
    if state.timeline.is_none() {
        return Err(invalid("parts and poses need a timeline, and this project has none. Create the project with frame_rate"));
    }
    let mut new = old.clone();
    let f = new.figure.get_or_insert_with(Default::default);
    let mut stored = op.clone();
    // Keys are taken back as keys. With the whole layer for each, the undo of a minute of
    // movement of many parts would hold all of it once for each of them.
    let mut back = None;
    match op {
        Op::SetFigure { parts, poses, .. } => {
            for (part, set) in parts {
                let p = f.parts.entry(part.clone()).or_default();
                let Some(set) = set else {
                    // Its keys are set_keyframes' to take away.
                    (p.pivot, p.shapes) = (None, BTreeMap::new());
                    continue;
                };
                if let Some(pivot) = set.pivot {
                    p.pivot = pivot;
                }
                for (name, d) in &set.shapes {
                    if name == REST {
                        return Err(invalid("rest is the shape as drawn: change that with update_path"));
                    }
                    named(name)?;
                    match d {
                        Some(d) => p.shapes.insert(name.clone(), d.clone()),
                        None => p.shapes.remove(name),
                    };
                }
            }
            for (pose, parts) in poses {
                if pose == REST {
                    return Err(invalid("rest is the drawing as it is; give the pose another name"));
                }
                named(pose)?;
                let Some(parts) = parts else {
                    f.poses.remove(pose).ok_or_else(|| invalid(format!("there is no pose {pose:?}")))?;
                    continue;
                };
                f.poses.insert(pose.clone(), parts.clone());
            }
        }
        Op::SetKeyframes { clip, layer, part, property, effect, param, keys, repeat } => {
            if clip.is_some() || effect.is_some() || param.is_some() {
                return Err(invalid("keys of a part take layer, part, property and keys"));
            }
            if part.is_none() && *property != Animated::Pose {
                return Err(invalid(format!("{property:?} is a part's: name it with part").to_lowercase()));
            }
            if !OF_PART.contains(property) {
                return Err(invalid(format!("a part has no {property:?}: position, scale, rotation, opacity, trim, shape, pose, fill or stroke").to_lowercase()));
            }
            let mut all = keys.iter().map(|k| Ok(Keyframe { value: valid(*property, k.value)?, ..k.clone() })).collect::<Result<Vec<_>>>()?;
            all.sort_by(|a, b| a.at.cmp(&b.at));
            crate::staging::apart(*property, &all)?;
            let all = repeated(all, repeat.unwrap_or(1))?;
            // Of what is stored, and only when it is new: a film is played again as it was kept.
            if check.is_some() {
                all.iter().try_for_each(|k| crate::state::valid_key_time(k.at))?;
            }
            stored = Op::SetKeyframes { clip: None, layer: layer.clone(), part: part.clone(), property: *property, effect: None, param: None, keys: all.clone(), repeat: None };
            let lanes = match part {
                None => &mut f.keyframes,
                Some(part) => &mut f.parts.entry(part.clone()).or_default().keyframes,
            };
            let was = lanes.iter().position(|l| l.property == *property).map(|i| lanes.remove(i).keys);
            back = Some(Op::SetKeyframes { clip: None, layer: layer.clone(), part: part.clone(), property: *property, effect: None, param: None, keys: was.unwrap_or_default(), repeat: None });
            if !all.is_empty() {
                lanes.push(Keyframes { property: *property, effect: None, param: None, keys: all });
                lanes.sort_by_key(|l| l.property);
            }
        }
        _ => unreachable!("matched above"),
    }
    f.parts.retain(|_, p| *p != Part::default());
    sound(id, f)?;
    if *f == Figure::default() {
        new.figure = None;
    }
    if new == *old {
        return Err(invalid("that changes nothing"));
    }
    if let Some(check) = check {
        check.place_vector(&new, 1.0).map_err(|e| invalid(e.message))?;
    }
    let was = std::mem::replace(&mut state.layers[i], crate::contract::Layer::Vector(new));
    Ok(Some((stored, back.unwrap_or_else(|| Op::RestoreLayer { index: i, layer: Box::new(was), keys_kept: false }))))
}

// ------------------------------------------------------------------ a frame

/// What one property comes to: between two values, so far.
#[derive(Clone, Copy)]
struct Mix(Option<KeyValue>, Option<KeyValue>, f64);

/// The two values a lane is between at `at`, and how far it is on the way.
pub(crate) fn between(keys: &[Keyframe], at: Time) -> Result<(KeyValue, KeyValue, f64)> {
    let i = keys.partition_point(|k| k.at <= at);
    if i == 0 {
        return Ok((keys[0].value, keys[0].value, 0.0));
    }
    let Some(b) = keys.get(i) else { return Ok((keys[i - 1].value, keys[i - 1].value, 0.0)) };
    let a = &keys[i - 1];
    // Exact where it fits, as [`value_at`](crate::timeline::value_at) has it.
    let p = match (at.minus(a.at), b.at.minus(a.at)) {
        (Ok(into), Ok(span)) => into.as_f64() / span.as_f64(),
        _ => (at.as_f64() - a.at.as_f64()) / (b.at.as_f64() - a.at.as_f64()),
    };
    Ok((a.value, b.value, b.ease.weight(if p.is_finite() { p.clamp(0.0, 1.0) } else { 0.0 })))
}

/// One part at one frame.
#[derive(Clone)]
pub struct At {
    /// From where it is drawn to where it is, in canvas pixels.
    pub map: Affine,
    pub opacity: f64,
    pub trim: f64,
    /// Its path instead of the one drawn.
    pub cmds: Option<Vec<Cmd>>,
    /// Its colours instead of its own.
    pub tint: Tint,
}

/// A drawing ready to be posed at any frame.
pub struct Rig {
    figure: Figure,
    /// Each part of the drawing: its name, the one round it and its joint on the canvas.
    parts: Vec<(String, Option<usize>, (f64, f64))>,
    /// The part each path is or is in, and the shapes it can take.
    of: Vec<Option<usize>>,
    shapes: Vec<BTreeMap<String, Vec<Cmd>>>,
    scale: f64,
}

impl Rig {
    pub fn new(doc: &Doc, v: &Vector, placed: &[Placed]) -> Result<Option<Rig>> {
        let Some(figure) = v.figure.clone() else { return Ok(None) };
        let to_canvas = svg::placement(doc, v.x, v.y, v.scale);
        let mut boxes: Vec<Option<Rect>> = vec![None; doc.parts.len()];
        for (path, p) in doc.paths.iter().zip(placed) {
            let mut at = path.part;
            while let Some(n) = at {
                for shape in [Some(&p.shape).filter(|_| p.fill.is_some()), p.stroke.as_ref().map(|s| &s.shape)].into_iter().flatten().filter(|s| !s.is_empty()) {
                    let b = shape.bounds;
                    boxes[n] = Some(boxes[n].map_or(b, |a| Rect { x0: a.x0.min(b.x0), y0: a.y0.min(b.y0), x1: a.x1.max(b.x1), y1: a.y1.max(b.y1) }));
                }
                at = doc.parts[n].inside;
            }
        }
        let parts = doc
            .parts
            .iter()
            .zip(boxes)
            .map(|(n, b)| {
                let joint = match (figure.parts.get(&n.id).and_then(|p| p.pivot), b) {
                    (Some(p), _) => svg::point(to_canvas, p.x, p.y),
                    (None, Some(b)) => ((b.x0 + b.x1) / 2.0, (b.y0 + b.y1) / 2.0),
                    _ => (0.0, 0.0),
                };
                (n.id.clone(), n.inside, joint)
            })
            .collect();
        let mut shapes = Vec::new();
        for (path, p) in doc.paths.iter().zip(placed) {
            let mut all = BTreeMap::new();
            let own = path.part.map(|i| &doc.parts[i]).filter(|n| n.path).and_then(|n| figure.parts.get(&n.id));
            if let Some(own) = own.filter(|o| !o.shapes.is_empty()) {
                all.insert(REST.to_string(), p.cmds.clone());
                for (name, d) in &own.shapes {
                    all.insert(name.clone(), svg::parse_path(d)?);
                }
            }
            shapes.push(all);
        }
        Ok(Some(Rig { figure, parts, of: doc.paths.iter().map(|p| p.part).collect(), shapes, scale: v.scale }))
    }

    fn value(&self, part: usize, posed: &Option<(Name, Name, f64)>, property: Animated, at: Time) -> Result<Mix> {
        let name = &self.parts[part].0;
        if let Some(lane) = self.figure.parts.get(name).and_then(|p| p.keyframes.iter().find(|l| l.property == property)) {
            let (a, b, w) = between(&lane.keys, at)?;
            return Ok(Mix(Some(a), Some(b), w));
        }
        let Some((a, b, w)) = posed else { return Ok(Mix(None, None, 0.0)) };
        let of = |pose: &Name| self.figure.poses.get(pose.as_str()).and_then(|p| p.get(name)).and_then(|h| h.get(property));
        Ok(Mix(of(a), of(b), *w))
    }

    /// Every path at `at`, seconds from the moment the layer appears.
    pub fn at(&self, at: Time) -> Result<Vec<At>> {
        type Posed = Option<(Name, Name, f64)>;
        let named = |keys: &[Keyframe]| -> Result<Posed> {
            if keys.is_empty() {
                return Ok(None);
            }
            Ok(match between(keys, at)? {
                (KeyValue::Name(a), KeyValue::Name(b), w) => Some((a, b, w)),
                _ => None,
            })
        };
        let whole = self.figure.keyframes.first().map_or(Ok(None), |l| named(&l.keys))?;
        // What is round a part comes before it.
        let mut tints: Vec<Tint> = Vec::with_capacity(self.parts.len());
        let mut done: Vec<(Posed, Affine, f64, f64, f64)> = Vec::with_capacity(self.parts.len());
        for (i, (name, inside, joint)) in self.parts.iter().enumerate() {
            let (outer, map, opacity, trim, size) = inside.map_or((whole, IDENTITY, 1.0, 1.0, 1.0), |n| done[n]);
            let lanes = self.figure.parts.get(name).map_or(&[][..], |p| &p.keyframes);
            // The colour nearest to a path is the one it has.
            tints.push(ink::tint(lanes, at)?.or(inside.map_or(Tint::default(), |n| tints[n])));
            let own = lanes.iter().find(|l| l.property == Animated::Pose);
            let posed = own.map_or(Ok(outer), |l| named(&l.keys))?;
            let number = |p, rest: f64| -> Result<f64> {
                let Mix(a, b, w) = self.value(i, &posed, p, at)?;
                let of = |v| if let Some(KeyValue::Number(n)) = v { n } else { rest };
                Ok(of(a) + (of(b) - of(a)) * w)
            };
            let pair = |p, rest: f64| -> Result<(f64, f64)> {
                let Mix(a, b, w) = self.value(i, &posed, p, at)?;
                let of = |v| match v {
                    Some(KeyValue::Number(n)) => (n, n),
                    Some(KeyValue::Point { x, y }) => (x, y),
                    _ => (rest, rest),
                };
                let (a, b) = (of(a), of(b));
                Ok((a.0 + (b.0 - a.0) * w, a.1 + (b.1 - a.1) * w))
            };
            let (dx, dy) = pair(Animated::Position, 0.0)?;
            let (sx, sy) = pair(Animated::Scale, 1.0)?;
            // However parts are nested, no more than one layer may.
            let most = MAX_SCALE / size;
            let (sx, sy) = (sx.clamp(0.0, most), sy.clamp(0.0, most));
            let turns = number(Animated::Rotation, 0.0)? / 360.0;
            let (sin, cos) = (sin_turns(turns), sin_turns(turns + 0.25));
            let (a, b, c, d) = (cos * sx, sin * sx, -sin * sy, cos * sy);
            let own: Affine = [a, b, c, d, joint.0 + dx * self.scale - (a * joint.0 + c * joint.1), joint.1 + dy * self.scale - (b * joint.0 + d * joint.1)];
            let own = if (a, b, c, d) == (1.0, 0.0, 0.0, 1.0) { [1.0, 0.0, 0.0, 1.0, dx * self.scale, dy * self.scale] } else { own };
            let faded = opacity * number(Animated::Opacity, 1.0)?.clamp(0.0, 1.0);
            done.push((posed, compose(map, own), faded, trim * number(Animated::Trim, 1.0)?.clamp(0.0, 1.0), size * sx.max(sy).max(1.0)));
        }
        let mut out = Vec::with_capacity(self.of.len());
        for (of, shapes) in self.of.iter().zip(&self.shapes) {
            // One without a part stays where it is.
            let Some(n) = *of else {
                out.push(At { map: IDENTITY, opacity: 1.0, trim: 1.0, cmds: None, tint: Tint::default() });
                continue;
            };
            let (posed, map, opacity, trim, _) = done[n];
            let mut cmds = None;
            if !shapes.is_empty() {
                let Mix(a, b, w) = self.value(n, &posed, Animated::Shape, at)?;
                let of = |v: Option<KeyValue>| if let Some(KeyValue::Name(n)) = v { shapes.get(n.as_str()) } else { None }.or_else(|| shapes.get(REST));
                let (Some(a), Some(b)) = (of(a), of(b)) else { return Err(Error::new(Code::Corrupt, "a part has shapes and none is as drawn")) };
                cmds = Some(if w == 0.0 || a == b { a.clone() } else if w == 1.0 { b.clone() } else { morph(a, b, w.clamp(-0.25, 1.25)) });
            }
            out.push(At { map, opacity, trim, cmds, tint: tints[n] });
        }
        Ok(out)
    }
}

// ------------------------------------------------------------------ one shape into another

type P = (f64, f64);
type Curve = [P; 4];

fn mix(a: P, b: P, w: f64) -> P {
    (a.0 + (b.0 - a.0) * w, a.1 + (b.1 - a.1) * w)
}

/// Subpaths as cubic curves, and whether each is closed.
fn curves(cmds: &[Cmd]) -> Vec<(Vec<Curve>, bool)> {
    let mut out: Vec<(Vec<Curve>, bool)> = Vec::new();
    let (mut start, mut cur) = ((0.0, 0.0), (0.0, 0.0));
    let line = |a: P, b: P| [a, mix(a, b, 1.0 / 3.0), mix(a, b, 2.0 / 3.0), b];
    for c in cmds {
        let next = match *c {
            Cmd::Move(x, y) => {
                (start, cur) = ((x, y), (x, y));
                out.push((Vec::new(), false));
                continue;
            }
            Cmd::Close => {
                if let Some(last) = out.last_mut() {
                    if cur != start {
                        last.0.push(line(cur, start));
                    }
                    last.1 = true;
                }
                cur = start;
                continue;
            }
            Cmd::Line(x, y) => line(cur, (x, y)),
            Cmd::Quad(x1, y1, x, y) => [cur, mix(cur, (x1, y1), 2.0 / 3.0), mix((x, y), (x1, y1), 2.0 / 3.0), (x, y)],
            Cmd::Cubic(x1, y1, x2, y2, x, y) => [cur, (x1, y1), (x2, y2), (x, y)],
        };
        if out.last().is_none_or(|l| l.1) {
            out.push((Vec::new(), false));
        }
        cur = next[3];
        out.last_mut().expect("just made").0.push(next);
    }
    out.retain(|(c, _)| !c.is_empty());
    out
}

fn reach(c: &Curve) -> f64 {
    c.windows(2).map(|w| (w[1].0 - w[0].0).abs() + (w[1].1 - w[0].1).abs()).sum()
}

/// The part of a curve from `from` to `to` of its way.
fn piece(c: &Curve, from: f64, to: f64) -> Curve {
    let split = |c: &Curve, t: f64| {
        let [a, b, c, d] = *c;
        let (ab, bc, cd) = (mix(a, b, t), mix(b, c, t), mix(c, d, t));
        let (abc, bcd) = (mix(ab, bc, t), mix(bc, cd, t));
        let on = mix(abc, bcd, t);
        ([a, ab, abc, on], [on, bcd, cd, d])
    };
    let rest = if from > 0.0 { split(c, from).1 } else { *c };
    if to < 1.0 { split(&rest, (to - from) / (1.0 - from)).0 } else { rest }
}

/// As many curves as `n`: each new cut goes to the one whose pieces are the longest.
fn divided(all: Vec<Curve>, n: usize) -> Vec<Curve> {
    if all.len() >= n {
        return all;
    }
    // Positive numbers compare as their bits do, on every machine alike.
    let long = |i: usize, cut: usize| (reach(&all[i]) / cut as f64).to_bits();
    let mut heap: std::collections::BinaryHeap<_> = (0..all.len()).map(|i| (long(i, 1), std::cmp::Reverse(i), 1usize)).collect();
    let mut cuts = vec![1usize; all.len()];
    for _ in all.len()..n {
        let (_, std::cmp::Reverse(i), cut) = heap.pop().expect("there is a curve");
        cuts[i] = cut + 1;
        heap.push((long(i, cut + 1), std::cmp::Reverse(i), cut + 1));
    }
    all.iter().zip(cuts).flat_map(|(c, k)| (0..k).map(move |j| if k == 1 { *c } else { piece(c, j as f64 / k as f64, (j + 1) as f64 / k as f64) })).collect()
}

fn area(all: &[Curve]) -> f64 {
    all.iter().map(|c| c[0].0 * c[3].1 - c[3].0 * c[0].1).sum()
}

fn middle(all: &[Curve]) -> P {
    let n = all.len() as f64;
    (all.iter().map(|c| c[0].0).sum::<f64>() / n, all.iter().map(|c| c[0].1).sum::<f64>() / n)
}

/// `b` begun where it lies best on `a`, and run the same way round.
fn aligned(a: &[Curve], mut b: Vec<Curve>) -> Vec<Curve> {
    if area(a) * area(&b) < 0.0 {
        b.reverse();
        b.iter_mut().for_each(|c| c.reverse());
    }
    let (ma, mb) = (middle(a), middle(&b));
    let apart = |by: usize| -> f64 {
        (0..a.len())
            .map(|i| {
                let (p, q) = (a[i][0], b[(i + by) % b.len()][0]);
                let (x, y) = (p.0 - ma.0 - q.0 + mb.0, p.1 - ma.1 - q.1 + mb.1);
                x * x + y * y
            })
            .sum()
    };
    // Only so many are tried: a drawing is not a place to spend minutes.
    let step = (b.len() / 256).max(1);
    let best = (0..b.len()).step_by(step).fold((0, f64::INFINITY), |m, by| {
        let d = apart(by);
        if d < m.1 { (by, d) } else { m }
    });
    b.rotate_left(best.0);
    b
}

/// `w` of the way from one path to another. Paths written with the same
/// commands go point by point; others are cut into as many curves first.
fn morph(a: &[Cmd], b: &[Cmd], w: f64) -> Vec<Cmd> {
    let same = a.len() == b.len() && a.iter().zip(b).all(|(a, b)| std::mem::discriminant(a) == std::mem::discriminant(b));
    if same {
        let m = |x: f64, y: f64| x + (y - x) * w;
        return a
            .iter()
            .zip(b)
            .map(|(a, b)| match (*a, *b) {
                (Cmd::Move(x, y), Cmd::Move(p, q)) => Cmd::Move(m(x, p), m(y, q)),
                (Cmd::Line(x, y), Cmd::Line(p, q)) => Cmd::Line(m(x, p), m(y, q)),
                (Cmd::Quad(x, y, z, u), Cmd::Quad(p, q, r, s)) => Cmd::Quad(m(x, p), m(y, q), m(z, r), m(u, s)),
                (Cmd::Cubic(x, y, z, u, v, t), Cmd::Cubic(p, q, r, s, o, n)) => Cmd::Cubic(m(x, p), m(y, q), m(z, r), m(u, s), m(v, o), m(t, n)),
                _ => Cmd::Close,
            })
            .collect();
    }
    let (from, to) = (curves(a), curves(b));
    let mut out = Vec::new();
    for i in 0..from.len().max(to.len()) {
        // One that is in only one of them grows out of its middle, or shrinks into it.
        let point = |all: &[Curve]| vec![[middle(all); 4]];
        let (mut x, mut y, closed) = match (from.get(i), to.get(i)) {
            (Some(x), Some(y)) => (x.0.clone(), y.0.clone(), x.1 && y.1),
            (Some(x), None) => (x.0.clone(), point(&x.0), x.1),
            (None, Some(y)) => (point(&y.0), y.0.clone(), y.1),
            (None, None) => continue,
        };
        let n = x.len().max(y.len());
        (x, y) = (divided(x, n), divided(y, n));
        if closed {
            y = aligned(&x, y);
        }
        for (k, (p, q)) in x.iter().zip(&y).enumerate() {
            let at = |j: usize| mix(p[j], q[j], w);
            if k == 0 {
                out.push(Cmd::Move(at(0).0, at(0).1));
            }
            let (b, c, d) = (at(1), at(2), at(3));
            out.push(Cmd::Cubic(b.0, b.1, c.0, c.1, d.0, d.1));
        }
        if closed {
            out.push(Cmd::Close);
        }
    }
    out
}
