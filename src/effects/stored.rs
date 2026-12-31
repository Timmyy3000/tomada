//! How an effect is stored on a clip: what an edit asks for made whole and
//! checked, so that replay needs to look nothing up.

use super::file::{Input, Kind, Manifest};
use super::types::{EffectKind, EffectParam, EffectParams, ParamValue};
use crate::contract::{Code, Effect, Error, KeyValue, Keyframes, Layer, Op, Result, State, Transition, TransitionKind, BLUR_RADIUS, MAX_EFFECTS, MAX_STACKED_BLUR};
use crate::state::AssetCheck;

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

/// What `add_effect` or `update_effect` says about an effect.
#[derive(Default)]
pub struct Asked<'a> {
    pub effect: Option<EffectKind>,
    pub hash: Option<&'a String>,
    pub radius: Option<f64>,
    pub params: Option<&'a EffectParams>,
    pub follow: Option<Option<&'a String>>,
    pub bypass: Option<bool>,
}

fn radius(asked: Option<f64>) -> Result<Option<f64>> {
    let radius = asked.ok_or_else(|| invalid("a blur needs a radius"))?;
    if radius.is_finite() && (BLUR_RADIUS.0..=BLUR_RADIUS.1).contains(&radius) {
        Ok(Some(radius + 0.0))
    } else {
        Err(invalid(format!(
            "a blur radius must be from {} to {} pixels, not {radius}",
            BLUR_RADIUS.0, BLUR_RADIUS.1
        )))
    }
}

/// The effect file an edit names, by name or by hash.
fn named(kind: EffectKind, hash: Option<&String>, check: &dyn AssetCheck) -> Result<(String, Manifest)> {
    let asked = hash.map(String::as_str).unwrap_or(kind.as_str());
    let found = check.effect(asked)?.ok_or_else(|| {
        invalid(format!(
            "the project has no effect {asked:?}. effect_list shows those it has; effect_create puts one in the project"
        ))
    })?;
    if hash.is_some() && kind.as_str() != found.1.name && kind.as_str() != found.0 {
        return Err(invalid(format!("effect {} is named {:?}, not {:?}", found.0, found.1.name, kind.as_str())));
    }
    Ok(found)
}

/// Every parameter's value: those given, over `held`, over the defaults.
fn filled(m: &Manifest, held: &EffectParams, given: &EffectParams) -> Result<EffectParams> {
    if let Some(unknown) = given.keys().find(|name| m.param(name).is_none()) {
        let names: Vec<&str> = m.params.iter().map(|p| p.name()).collect();
        return Err(invalid(format!("effect {:?} has no param {unknown:?}; it has {names:?}", m.name)));
    }
    m.params
        .iter()
        .map(|p| {
            let value = given.get(p.name()).or(held.get(p.name())).cloned().unwrap_or_else(|| p.default());
            Ok((p.name().to_string(), p.valid(&value).map_err(invalid)?))
        })
        .collect()
}

/// The scene an effect of this file follows: one that takes a camera needs one, and no other has any.
fn followed_by(m: &Manifest, follow: Option<&String>) -> Result<Option<String>> {
    match (m.takes(Input::Camera), follow) {
        (true, None) => Err(invalid(format!("{:?} sees through the camera of a 3D scene: say which with follow, the id of a layer made with set_scene", m.name))),
        (false, Some(_)) => Err(invalid(format!("{:?} takes no camera, so it can follow none: its file has to list \"camera\" in inputs", m.name))),
        (_, follow) => Ok(follow.cloned()),
    }
}

/// The scenes these effects follow, as far as they are drawn.
pub fn leaders<'a>(effects: impl Iterator<Item = &'a Effect>) -> std::collections::BTreeSet<String> {
    effects.filter(|e| !e.bypass).filter_map(|e| e.follow.clone()).collect()
}

/// The same of all effects there are, and of what holds on to a point of a scene.
pub fn all_leaders(state: &State) -> std::collections::BTreeSet<String> {
    let of_layers = state.layers.iter().filter_map(Layer::staging).flat_map(|s| &s.effects);
    let of_groups = state.layer_groups.iter().flat_map(|g| &g.effects);
    let of_clips = state.timeline.iter().flat_map(|tl| &tl.clips).flat_map(|c| &c.effects);
    let mut out = leaders(of_layers.chain(of_groups).chain(of_clips));
    out.extend(crate::hold::leaders(state).cloned());
    out
}

/// Whether what effects follow is there, asked at the end of an edit: a scene and what follows it may come
/// and go in one, in any order.
pub fn followed(state: &State) -> Result<()> {
    let of_clips = state.timeline.iter().flat_map(|tl| &tl.clips).map(|c| ("clip", &c.id, &c.effects));
    let of_layers = state.layers.iter().filter_map(|l| Some(("layer", l.id(), &l.staging()?.effects))).map(|(what, id, effects)| (what, id.to_string(), effects));
    let of_groups = state.layer_groups.iter().map(|g| ("group", g.group.clone(), &g.effects));
    for (what, id, effects) in of_clips.map(|(what, id, effects)| (what, id.clone(), effects)).chain(of_layers).chain(of_groups) {
        for (e, scene) in effects.iter().filter_map(|e| Some((e, e.follow.as_ref()?))) {
            let why = match state.layers.iter().find(|l| l.id() == scene) {
                Some(Layer::Scene(_)) => continue,
                Some(_) => "which is no 3D scene",
                None => "and there is no such layer",
            };
            return Err(invalid(format!("effect {:?} of {what} {id:?} follows the camera of {scene:?}, {why}. In the same edit remove the effect with remove_effect, or give it another scene with update_effect and follow", e.id)));
        }
    }
    Ok(())
}

/// A transition is made of both pictures of a cut, and a filter of one.
fn is_filter(m: &Manifest) -> Result<()> {
    if m.kind == Kind::Transition {
        return Err(invalid(format!("{:?} is a transition: put it on a cut with add_transition", m.name)));
    }
    Ok(())
}

/// What `add_transition` stores of the effect it names.
pub fn transition(
    kind: TransitionKind,
    hash: Option<&String>,
    params: Option<&EffectParams>,
    check: Option<&dyn AssetCheck>,
) -> Result<(TransitionKind, Option<String>, EffectParams)> {
    let none = EffectParams::new();
    let given = params.unwrap_or(&none);
    let TransitionKind::File(name) = kind else {
        if hash.is_some() || !given.is_empty() {
            return Err(invalid("a dissolve has no hash or params"));
        }
        return Ok((kind, None, none));
    };
    let Some(check) = check else {
        return Ok((kind, hash.cloned(), given.clone()));
    };
    let (hash, m) = named(EffectKind::File(name), hash, check)?;
    if m.kind != Kind::Transition {
        return Err(invalid(format!(
            "{:?} is no transition but a filter: put it on a clip or a layer with add_effect. effect_list shows the kind of each",
            m.name
        )));
    }
    let EffectKind::File(name) = file_kind(&m)? else {
        return Err(invalid("blur is no transition"));
    };
    Ok((TransitionKind::File(name), Some(hash), filled(&m, &none, given)?))
}

/// The values `update_transition` leaves.
pub fn transition_params(was: &Transition, given: &EffectParams, check: Option<&dyn AssetCheck>) -> Result<EffectParams> {
    let TransitionKind::File(name) = was.transition else {
        return Err(invalid("a dissolve has no params"));
    };
    let Some(check) = check else { return Ok(given.clone()) };
    let (_, m) = named(EffectKind::File(name), was.hash.as_ref(), check)?;
    filled(&m, &was.params, given)
}

/// What a stored transition must be, without its file.
pub fn valid_transition(t: &Transition) -> Result<()> {
    if t.transition == TransitionKind::Dissolve {
        return if t.hash.is_none() && t.params.is_empty() {
            Ok(())
        } else {
            Err(invalid("a dissolve has no hash or params"))
        };
    }
    if !t.hash.as_deref().is_some_and(is_hash) {
        return Err(invalid(format!("transition {:?} names no version of {:?}", t.id, t.transition.as_str())));
    }
    if !t.params.values().all(finite) {
        return Err(invalid(format!("transition {:?} has a value that is not a number", t.id)));
    }
    Ok(())
}

fn is_hash(h: &str) -> bool {
    h.len() == 64 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn finite(v: &ParamValue) -> bool {
    match v {
        ParamValue::Number(v) => v.is_finite(),
        ParamValue::Point { x, y } => x.is_finite() && y.is_finite(),
        _ => true,
    }
}

/// The effect `add_effect` stores.
pub fn added(id: String, asked: &Asked, check: Option<&dyn AssetCheck>) -> Result<Effect> {
    let none = EffectParams::new();
    let kind = asked.effect.unwrap_or(EffectKind::Blur);
    let given = asked.params.unwrap_or(&none);
    let bypass = asked.bypass.unwrap_or(false);
    let follow = asked.follow.flatten();
    if kind == EffectKind::Blur {
        if asked.hash.is_some() || !given.is_empty() || follow.is_some() {
            return Err(invalid("a blur takes a radius, and no hash, params or follow"));
        }
        return Ok(Effect {
            id,
            effect: kind,
            hash: None,
            radius: radius(asked.radius)?,
            params: none,
            follow: None,
            bypass,
        });
    }
    if asked.radius.is_some() {
        return Err(invalid("radius belongs to blur; give the values of this effect in params"));
    }
    let Some(check) = check else {
        // Replay: the stored form is whole.
        return Ok(Effect {
            id,
            effect: kind,
            hash: asked.hash.cloned(),
            radius: None,
            params: given.clone(),
            follow: follow.cloned(),
            bypass,
        });
    };
    let (hash, m) = named(kind, asked.hash, check)?;
    is_filter(&m)?;
    Ok(Effect {
        id,
        effect: file_kind(&m)?,
        hash: Some(hash),
        radius: None,
        params: filled(&m, &none, given)?,
        follow: followed_by(&m, follow)?,
        bypass,
    })
}

fn file_kind(m: &Manifest) -> Result<EffectKind> {
    super::types::Name::new(&m.name)
        .map(EffectKind::File)
        .ok_or_else(|| invalid(format!("{:?} is not a name", m.name)))
}

/// The effect `update_effect` leaves: only what is asked for changes. Naming
/// an effect takes that version of it, keeps the values the two have in
/// common, and gives what is new its default.
pub fn updated(before: &Effect, asked: &Asked, check: Option<&dyn AssetCheck>) -> Result<Effect> {
    let bypass = asked.bypass.unwrap_or(before.bypass);
    if before.effect == EffectKind::Blur {
        if asked.effect.is_some() || asked.hash.is_some() || asked.params.is_some() || asked.follow.is_some() {
            return Err(invalid(
                "a blur has a radius, and no version or params to change; to use another effect, add it and remove this one",
            ));
        }
        let radius = if asked.radius.is_some() { radius(asked.radius)? } else { before.radius };
        return Ok(Effect {
            radius,
            bypass,
            ..before.clone()
        });
    }
    if asked.radius.is_some() {
        return Err(invalid("radius belongs to blur; give the values of this effect in params"));
    }
    let Some(check) = check else {
        return Ok(Effect {
            effect: asked.effect.unwrap_or(before.effect),
            hash: asked.hash.cloned().or(before.hash.clone()),
            params: asked.params.cloned().unwrap_or(before.params.clone()),
            follow: asked.follow.map_or(before.follow.clone(), |f| f.cloned()),
            bypass,
            ..before.clone()
        });
    };
    let none = EffectParams::new();
    let given = asked.params.unwrap_or(&none);
    let another = |name: &str| {
        invalid(format!(
            "effect {:?} is {:?}; update_effect takes another version of it, not {name:?}. Add that one and remove this one",
            before.id,
            before.effect.as_str()
        ))
    };
    if asked.effect == Some(EffectKind::Blur) {
        return Err(another("blur"));
    }
    let (hash, m) = match (asked.effect, asked.hash) {
        (None, None) => named(before.effect, before.hash.as_ref(), check)?,
        (kind, hash) => named(kind.unwrap_or(before.effect), hash, check)?,
    };
    is_filter(&m)?;
    if m.name != before.effect.as_str() {
        return Err(another(&m.name));
    }
    let params = filled(&m, &before.params, given).map_err(|e| match super::builtin::renewed(&hash, &m.name) {
        // What the version of today takes, this effect can have by naming it.
        Some(new) if filled(&new.manifest, &before.params, given).is_ok() => {
            invalid(format!("{}. That is version {} of it, which this effect keeps; version {} takes it: give effect {:?} in the same update_effect", e.message, m.version, new.manifest.version, m.name))
        }
        _ => e,
    })?;
    // A version that takes no camera lets go of the scene the last one followed.
    let held = before.follow.as_ref().filter(|_| m.takes(Input::Camera));
    let follow = followed_by(&m, asked.follow.map_or(held, |f| f))?;
    Ok(Effect {
        hash: Some(hash),
        params,
        follow,
        bypass,
        ..before.clone()
    })
}

/// The rules of a stack of effects and its lanes of keys, whether it is on a
/// clip or a layer: `what` names it. Pure: replay runs it too.
pub fn valid(what: &str, effects: &[Effect], lanes: &[Keyframes]) -> Result<()> {
    if effects.len() > MAX_EFFECTS {
        return Err(invalid(format!("{what} can hold at most {MAX_EFFECTS} effects")));
    }
    for (i, e) in effects.iter().enumerate() {
        if super::types::Name::new(&e.id).is_none() {
            return Err(invalid("an effect id must be 1 to 64 characters of a-z, A-Z, 0-9, '-' or '_'"));
        }
        if effects[..i].iter().any(|o| o.id == e.id) {
            return Err(invalid(format!("{what} already has an effect with id {:?}", e.id)));
        }
        well_formed(lanes, e)?;
    }
    // Counted with the bypassed ones, so turning one on never goes past it,
    // and at the largest value each takes, static or keyed.
    let widest = |e: &Effect| {
        let keys = lanes.iter().filter(|l| l.effect.as_ref() == Some(&e.id)).flat_map(|l| &l.keys);
        let keyed = keys.filter_map(|k| if let KeyValue::Number(v) = k.value { Some(v) } else { None });
        keyed.fold(e.radius.unwrap_or(0.0), f64::max)
    };
    let blurs = effects.iter().filter(|e| e.effect == EffectKind::Blur);
    let stacked = blurs.map(|e| widest(e).powi(2)).sum::<f64>().sqrt();
    if stacked > MAX_STACKED_BLUR {
        return Err(invalid(format!("the blurs of {what} add up to a radius of {stacked:.1} (the square root of the sum of their squares, bypassed ones included); at most {MAX_STACKED_BLUR} is drawn")));
    }
    Ok(())
}

/// Lanes in one order: by property, then as their effects are stacked, then
/// by the names of the parameters.
pub fn sort_lanes(effects: &[Effect], lanes: &mut [Keyframes]) {
    lanes.sort_by(|a, b| {
        let place = |l: &Keyframes| (l.property, l.effect.as_ref().and_then(|id| effects.iter().position(|e| &e.id == id)));
        let param = |l: &Keyframes| l.param.map(|p| p.as_str().to_string());
        place(a).cmp(&place(b)).then_with(|| param(a).cmp(&param(b)))
    });
}

/// What every stored effect must be, whether or not its file can be looked
/// up: a blur with a radius, or a file by hash with values that are finite.
fn well_formed(all: &[Keyframes], e: &Effect) -> Result<()> {
    let lanes = || all.iter().filter(|l| l.effect.as_ref() == Some(&e.id));
    if e.effect == EffectKind::Blur {
        radius(e.radius)?;
        if e.hash.is_some() || !e.params.is_empty() || e.follow.is_some() {
            return Err(invalid("a blur takes a radius, and no hash, params or follow"));
        }
        for lane in lanes() {
            if lane.param != Some(EffectParam::Radius) {
                return Err(invalid(format!(
                    "a blur has the param radius, and no {:?}",
                    lane.param.as_ref().map_or("", |p| p.as_str())
                )));
            }
            for k in &lane.keys {
                match k.value {
                    KeyValue::Number(v) if (BLUR_RADIUS.0..=BLUR_RADIUS.1).contains(&v) => {}
                    KeyValue::Number(v) => return Err(invalid(format!("a radius key must be from {} to {}, not {v}", BLUR_RADIUS.0, BLUR_RADIUS.1))),
                    _ => return Err(invalid("a radius key is a number")),
                }
            }
        }
        return Ok(());
    }
    if e.radius.is_some() {
        return Err(invalid("radius belongs to blur; the values of an effect file are its params"));
    }
    if !e.hash.as_deref().is_some_and(is_hash) {
        return Err(invalid(format!("effect {:?} names no version of {:?}", e.id, e.effect.as_str())));
    }
    if !e.params.values().all(finite) {
        return Err(invalid(format!("effect {:?} has a value that is not a number", e.id)));
    }
    Ok(())
}

/// A stack checked against its files: every value and every key is one its
/// effect takes.
pub fn checked(effects: &[Effect], lanes: &[Keyframes], check: &dyn AssetCheck) -> Result<()> {
    for e in effects.iter().filter(|e| e.effect != EffectKind::Blur) {
        let (_, m) = named(e.effect, e.hash.as_ref(), check)?;
        if filled(&m, &e.params, &EffectParams::new())? != e.params {
            return Err(invalid(format!("effect {:?} does not have exactly the params of {:?}", e.id, m.name)));
        }
        followed_by(&m, e.follow.as_ref())?;
        for lane in lanes.iter().filter(|l| l.effect.as_ref() == Some(&e.id)) {
            let name = lane.param.as_ref().map_or("", |p| p.as_str());
            let keyed: Vec<&str> = m.params.iter().filter(|p| p.keyed()).map(|p| p.name()).collect();
            let param = m.param(name).filter(|p| p.keyed()).ok_or_else(|| {
                invalid(format!(
                    "{:?} has no param {name:?} that keys can set; those it has are {keyed:?}. Clear the keys of a param before taking a version without it",
                    m.name
                ))
            })?;
            for k in &lane.keys {
                param.valid(&k.value.into()).map_err(|e| invalid(format!("a key at {} s: {e}", k.at)))?;
            }
        }
    }
    Ok(())
}

/// The value of an effect's lane at one moment, inside what its param takes.
pub(crate) fn held_key(effects: &[Effect], lane: &Keyframes, value: KeyValue, check: &dyn AssetCheck) -> Result<KeyValue> {
    let Some(e) = effects.iter().find(|e| Some(&e.id) == lane.effect.as_ref()) else { return Ok(value) };
    if let (EffectKind::Blur, KeyValue::Number(v)) = (e.effect, value) {
        return Ok(KeyValue::Number(v.clamp(BLUR_RADIUS.0, BLUR_RADIUS.1)));
    }
    let (_, m) = named(e.effect, e.hash.as_ref(), check)?;
    let held = lane.param.as_ref().and_then(|p| m.param(p.as_str())).map(|p| p.held(value.into()));
    Ok(match held {
        Some(ParamValue::Number(v)) => KeyValue::Number(v),
        Some(ParamValue::Point { x, y }) => KeyValue::Point { x, y },
        Some(ParamValue::Color(c)) => KeyValue::Color(c),
        _ => value,
    })
}

/// Apply an effect op to a stack, wherever it is. The stored form of the op
/// is `op` made whole; its inverse is the caller's to know. `new_id` is for
/// an effect added without one.
pub fn apply(what: &str, effects: &mut Vec<Effect>, lanes: &mut Vec<Keyframes>, op: &Op, new_id: String, check: Option<&dyn AssetCheck>) -> Result<Op> {
    let find = |effects: &[Effect], id: &str| {
        effects
            .iter()
            .position(|e| e.id == id)
            .ok_or_else(|| invalid(format!("{what} has no effect {id:?}")))
    };
    let done = match op {
        Op::AddEffect {
            clip,
            layer,
            group: _,
            effect,
            hash,
            radius,
            params,
            follow,
            id,
            index,
            bypass,
            keyframes,
        } => {
            let id = id.clone().unwrap_or(new_id);
            let index = index.unwrap_or(effects.len() as u32);
            if index as usize > effects.len() {
                return Err(invalid(format!("index {index} is past the end of the {} effects of {what}", effects.len())));
            }
            let asked = Asked {
                effect: Some(*effect),
                hash: hash.as_ref(),
                radius: *radius,
                params: params.as_ref(),
                follow: follow.as_ref().map(Some),
                bypass: Some(*bypass),
            };
            let new = added(id.clone(), &asked, check)?;
            effects.insert(index as usize, new.clone());
            if !keyframes.is_empty() {
                if check.is_some() {
                    return Err(invalid(
                        "keyframes is set by the engine when it undoes remove_effect; add keys with set_keyframe",
                    ));
                }
                if keyframes.iter().any(|l| l.effect.as_ref() != Some(&id)) {
                    return Err(invalid(format!("the keyframes of effect {id:?} are its own lanes")));
                }
                lanes.extend(keyframes.iter().cloned());
            }
            add_op((clip.clone(), layer.clone()), new, index, keyframes.clone())
        }
        Op::UpdateEffect {
            clip,
            layer,
            group: _,
            id,
            effect,
            hash,
            params,
            follow,
            radius,
            bypass,
            index,
        } => {
            if effect.is_none() && hash.is_none() && params.is_none() && follow.is_none() && radius.is_none() && bypass.is_none() && index.is_none() {
                return Err(invalid("update_effect needs at least one of effect, params, follow, radius, bypass and index"));
            }
            let was = find(effects, id)?;
            let before = effects.remove(was);
            let to = index.unwrap_or(was as u32);
            if to as usize > effects.len() {
                return Err(invalid(format!("index {to} is past the end of the {} effects of {what}", effects.len() + 1)));
            }
            let after = updated(
                &before,
                &Asked {
                    effect: *effect,
                    hash: hash.as_ref(),
                    radius: *radius,
                    params: params.as_ref(),
                    follow: follow.as_ref().map(Option::as_ref),
                    bypass: *bypass,
                },
                check,
            )?;
            if after == before && to as usize == was {
                return Err(invalid("update_effect changes nothing"));
            }
            effects.insert(to as usize, after.clone());
            update_op((clip.clone(), layer.clone()), &after, to, before.follow != after.follow)
        }
        Op::RemoveEffect { id, .. } => {
            effects.remove(find(effects, id)?);
            lanes.retain(|l| l.effect.as_ref() != Some(id));
            op.clone()
        }
        _ => unreachable!("only effect ops come here"),
    };
    sort_lanes(effects, lanes);
    valid(what, effects, lanes)?;
    Ok(done)
}

/// The op that puts `e` in a stack, whole, with its lanes. `on` is the clip
/// or the layer.
pub fn add_op(on: (Option<String>, Option<String>), e: Effect, index: u32, keyframes: Vec<Keyframes>) -> Op {
    let params = (e.effect != EffectKind::Blur).then_some(e.params);
    Op::AddEffect {
        clip: on.0,
        layer: on.1,
        group: None,
        effect: e.effect,
        hash: e.hash,
        radius: e.radius,
        params,
        follow: e.follow,
        id: Some(e.id),
        index: Some(index),
        bypass: e.bypass,
        keyframes,
    }
}

/// The op that gives the effect with `e`'s id all of `e`'s values and place. `led`: also the scene it follows,
/// which is said only where it changes.
pub fn update_op(on: (Option<String>, Option<String>), e: &Effect, index: u32, led: bool) -> Op {
    let file = e.effect != EffectKind::Blur;
    Op::UpdateEffect {
        clip: on.0,
        layer: on.1,
        group: None,
        id: e.id.clone(),
        effect: file.then_some(e.effect),
        hash: e.hash.clone(),
        params: file.then(|| e.params.clone()),
        follow: led.then(|| e.follow.clone()),
        radius: e.radius,
        bypass: Some(e.bypass),
        index: Some(index),
    }
}

impl From<KeyValue> for ParamValue {
    fn from(v: KeyValue) -> ParamValue {
        match v {
            KeyValue::Number(v) => ParamValue::Number(v),
            KeyValue::Point { x, y } => ParamValue::Point { x, y },
            KeyValue::Color(c) => ParamValue::Color(c),
            // No effect takes three numbers, so what it is held to refuses this.
            KeyValue::Space(_) => ParamValue::Toggle(false),
            // Refused where the key is read.
            KeyValue::Name(_) => ParamValue::Number(f64::NAN),
        }
    }
}
