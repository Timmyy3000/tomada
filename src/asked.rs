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
        "set_layer" | "set_range" | "remove_range" | "update_path" | "set_motion" => &["layer"],
        "set_clip_gain" | "set_fade" | "set_transform" | "set_mask" | "set_speed" => &["clip"],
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

/// The operations of a call.
pub(crate) fn ops<'de, D: Deserializer<'de>>(from: D) -> std::result::Result<Vec<Op>, D::Error> {
    use serde::de::Error as _;
    let op = |v: Value| own_names(v).and_then(|v| serde_json::from_value(v).map_err(|e| e.to_string())).map_err(D::Error::custom);
    Vec::<Value>::deserialize(from)?.into_iter().map(op).collect()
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
