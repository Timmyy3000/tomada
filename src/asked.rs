//! Operations as a client writes them. Some name the clip or layer they act on
//! `id` and others `clip` or `layer`; whoever writes `id` where the other is
//! meant is understood. What is stored has the operation's own names.

use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::contract::{Code, Error, Op, Result, State};
use crate::time::Time;

/// What an operation calls the one thing it acts on, where that is not `id`.
/// Not those whose `id` is another thing: a level change or an effect.
pub(crate) fn names(op: &str) -> &'static [&'static str] {
    match op {
        "set_layer" | "set_range" | "remove_range" | "update_path" | "set_motion" | "set_scene" | "set_figure" | "load_keys" => &["layer"],
        "set_clip_gain" | "set_fade" | "set_transform" | "set_mask" | "set_speed" | "replace_media" => &["clip"],
        "set_keyframe" | "set_keyframes" | "move_keyframe" | "remove_keyframe" | "clear_keyframes" | "set_shutter" => &["clip", "layer"],
        _ => &[],
    }
}

/// `op` with its own name for what it calls `id`. Of keys, which a clip and a
/// layer both have, it is given as both: see [`of_one`].
pub(crate) fn own_names(mut op: Value) -> std::result::Result<Value, String> {
    let own = op.get("op").and_then(Value::as_str).map_or(&[][..], names);
    let Some(fields) = op.as_object_mut().filter(|o| !own.is_empty() && o.contains_key("id")) else { return Ok(op) };
    let id = fields.remove("id").unwrap_or_default();
    let given: Vec<&str> = own.iter().copied().filter(|name| fields.get(*name).is_some_and(|v| !v.is_null())).collect();
    for name in &given {
        if fields[*name] != id {
            return Err(format!("id {id} and {name} {} are two different things; give {name} alone", fields[*name]));
        }
    }
    if given.is_empty() {
        own.iter().for_each(|name| drop(fields.insert(name.to_string(), id.clone())));
    }
    Ok(op)
}

/// A moment written where a time goes, `{ "moment": .., "offset": .. }`, in the
/// field that says what the time hangs on. The time itself is worked out later.
pub(crate) fn moments(mut op: Value) -> std::result::Result<Value, String> {
    let name = op.get("op").and_then(Value::as_str).unwrap_or_default().to_string();
    let Some(fields) = op.as_object_mut() else { return Ok(op) };
    match name.as_str() {
        "set_keyframe" => hangs(fields, "at", "on"),
        "set_layer" | "add_text" | "add_vector" | "set_sound" => {
            hangs(fields, "start", "start_on");
            if let Some(end) = (name != "set_sound").then(|| fields.remove("end")).flatten() {
                if end.get("moment").is_none() {
                    return Err(format!("{name}: end is a moment, {{ \"moment\": .., \"offset\": .. }}. To end at a time give duration, in seconds from the start"));
                }
                if fields.contains_key("duration") || fields.contains_key("end_on") {
                    return Err(format!("{name}: end says how long the layer stays, so leave out duration"));
                }
                fields.insert("end_on".into(), end);
            }
        }
        "set_keyframes" => {
            let whole = fields.remove("on").filter(|v| !v.is_null());
            for key in fields.get_mut("keys").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
                hangs(key, "at", "on");
                let Some(on) = &whole else { continue };
                if key.contains_key("on") {
                    return Err("set_keyframes has on for all its keys, so each key's at is seconds from that moment; leave on out to hang keys on moments of their own".into());
                }
                // Its keys count from the moment.
                let time = |v: Option<&Value>| serde_json::from_value::<Time>(v.cloned().unwrap_or(Value::from(0))).map_err(|e| e.to_string());
                let mut tie = on.clone();
                let from = time(on.get("offset"))?.plus(time(Some(key.get("at").ok_or("each key needs at")?))?).map_err(|e| e.message)?;
                tie.as_object_mut().ok_or("on is a moment: { \"moment\": .., \"offset\": .. }")?.insert("offset".into(), Value::from(from.to_string()));
                key.insert("on".into(), tie);
                key.insert("at".into(), Value::from(0));
            }
        }
        "set_group" | "add_effect" => {
            let lanes = fields.get_mut("keyframes").and_then(Value::as_array_mut).into_iter().flatten();
            for key in lanes.filter_map(|l| l.get_mut("keys")?.as_array_mut()).flatten().filter_map(Value::as_object_mut) {
                hangs(key, "at", "on");
            }
        }
        _ => {}
    }
    Ok(op)
}

fn hangs(of: &mut serde_json::Map<String, Value>, time: &str, on: &str) {
    if of.get(time).is_some_and(|v| v.get("moment").is_some()) {
        let tie = of.insert(time.into(), Value::from(0)).unwrap_or_default();
        of.insert(on.into(), tie);
    } else if of.get(on).is_some_and(|v| !v.is_null()) {
        of.entry(time).or_insert(Value::from(0));
    }
}

/// One operation as a client writes it.
pub(crate) fn op(given: Value) -> std::result::Result<Op, String> {
    own_names(given).and_then(moments).and_then(|v| serde_json::from_value(v).map_err(|e| e.to_string()))
}

/// The operations of a call.
pub(crate) fn ops<'de, D: Deserializer<'de>>(from: D) -> std::result::Result<Vec<Op>, D::Error> {
    use serde::de::Error as _;
    Vec::<Value>::deserialize(from)?.into_iter().map(|v| op(v).map_err(D::Error::custom)).collect()
}

/// Where to go on from. Agents copy it out of a reply with its quotes, which
/// is understood, or write the name of the field for what is in it.
pub(crate) fn go_on<'de, D: Deserializer<'de>>(from: D) -> std::result::Result<Option<Time>, D::Error> {
    use serde::de::Error as _;
    let mut given = Value::deserialize(from)?;
    if let Value::String(text) = &mut given {
        let bare = text.trim_matches(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '\\'));
        if bare == "next_start" {
            return Err(D::Error::custom("next_start is the name of a field in the last reply: pass the number that stands there, such as \"25/2\""));
        }
        *text = bare.into();
    }
    serde_json::from_value(given).map_err(D::Error::custom)
}

/// Keys of one thing that was only called by its id: of the clip or of the
/// layer, whichever has it. `None`: the operation says which itself.
pub(crate) fn of_one(state: &State, op: &Op) -> Result<Option<Op>> {
    let mut made = op.clone();
    let (Op::SetKeyframe { clip, layer, .. } | Op::SetKeyframes { clip, layer, .. } | Op::MoveKeyframe { clip, layer, .. } | Op::RemoveKeyframe { clip, layer, .. } | Op::ClearKeyframes { clip, layer, .. } | Op::SetShutter { clip, layer, .. }) = &mut made else {
        return Ok(None);
    };
    let Some(id) = clip.clone().filter(|id| layer.as_ref() == Some(id)) else { return Ok(None) };
    let of_clip = state.timeline.as_ref().is_some_and(|tl| tl.clips.iter().any(|c| c.id == id));
    match (of_clip, state.layers.iter().any(|l| l.id() == id)) {
        (true, false) => *layer = None,
        (false, true) => *clip = None,
        (true, true) => return Err(Error::new(Code::InvalidOp, format!("a clip and a layer are both called {id:?}; say which with clip or layer"))),
        (false, false) => return Err(Error::new(Code::InvalidOp, format!("no clip or layer with id {id:?}"))),
    }
    Ok(Some(made))
}
