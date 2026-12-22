//! How an effect is stored on a clip: what an edit asks for made whole and
//! checked, so that replay needs to look nothing up.

use super::file::Manifest;
use super::types::{EffectKind, EffectParam, EffectParams, ParamValue};
use crate::contract::{Clip, Code, Effect, Error, KeyValue, Result, BLUR_RADIUS};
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
    if kind.as_str() != found.1.name && kind.as_str() != found.0 {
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

/// The effect `add_effect` stores.
pub fn added(id: String, asked: &Asked, check: Option<&dyn AssetCheck>) -> Result<Effect> {
    let none = EffectParams::new();
    let kind = asked.effect.unwrap_or(EffectKind::Blur);
    let given = asked.params.unwrap_or(&none);
    let bypass = asked.bypass.unwrap_or(false);
    if kind == EffectKind::Blur {
        if asked.hash.is_some() || !given.is_empty() {
            return Err(invalid("a blur takes a radius, and no hash or params"));
        }
        return Ok(Effect {
            id,
            effect: kind,
            hash: None,
            radius: radius(asked.radius)?,
            params: none,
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
            bypass,
        });
    };
    let (hash, m) = named(kind, asked.hash, check)?;
    Ok(Effect {
        id,
        effect: file_kind(&m)?,
        hash: Some(hash),
        radius: None,
        params: filled(&m, &none, given)?,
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
        if asked.effect.is_some() || asked.hash.is_some() || asked.params.is_some() {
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
    if m.name != before.effect.as_str() {
        return Err(another(&m.name));
    }
    Ok(Effect {
        hash: Some(hash),
        params: filled(&m, &before.params, given)?,
        bypass,
        ..before.clone()
    })
}

/// What every stored effect must be, whether or not its file can be looked
/// up: a blur with a radius, or a file by hash with values that are finite.
pub fn well_formed(clip: &Clip, e: &Effect) -> Result<()> {
    let lanes = || clip.keyframes.iter().filter(|l| l.effect.as_ref() == Some(&e.id));
    if e.effect == EffectKind::Blur {
        radius(e.radius)?;
        if e.hash.is_some() || !e.params.is_empty() {
            return Err(invalid("a blur takes a radius, and no hash or params"));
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
    if !e
        .hash
        .as_ref()
        .is_some_and(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
    {
        return Err(invalid(format!("effect {:?} names no version of {:?}", e.id, e.effect.as_str())));
    }
    let finite = |v: &ParamValue| match v {
        ParamValue::Number(v) => v.is_finite(),
        ParamValue::Point { x, y } => x.is_finite() && y.is_finite(),
        _ => true,
    };
    if !e.params.values().all(finite) {
        return Err(invalid(format!("effect {:?} has a value that is not a number", e.id)));
    }
    Ok(())
}

/// A clip's effects checked against their files: every value and every key
/// is one its effect takes.
pub fn checked(clip: &Clip, check: &dyn AssetCheck) -> Result<()> {
    for e in clip.effects.iter().filter(|e| e.effect != EffectKind::Blur) {
        let (_, m) = named(e.effect, e.hash.as_ref(), check)?;
        if filled(&m, &e.params, &EffectParams::new())? != e.params {
            return Err(invalid(format!("effect {:?} does not have exactly the params of {:?}", e.id, m.name)));
        }
        for lane in clip.keyframes.iter().filter(|l| l.effect.as_ref() == Some(&e.id)) {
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

impl From<KeyValue> for ParamValue {
    fn from(v: KeyValue) -> ParamValue {
        match v {
            KeyValue::Number(v) => ParamValue::Number(v),
            KeyValue::Point { x, y } => ParamValue::Point { x, y },
            KeyValue::Color(c) => ParamValue::Color(c),
        }
    }
}
