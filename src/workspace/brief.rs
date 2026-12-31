//! What a reply says of the edits a `take_out` comes to. It puts every later
//! clip and every caption in its new place, and what is stored has all of them:
//! the reply says how many, and not each.

use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};

use crate::contract::{Commit, Cue, Op};
use crate::store::Seen;

/// New clips named in one reply. The rest are counted.
const NEW: usize = 20;
/// Keys written out in one reply. Of a lane there is no room for any more, it says how many keys it
/// has: a file of them can hold a value for every frame of every joint.
const KEYS: usize = 400;

/// The ops of a reply, with one row for each `take_out` that was asked for.
/// `None`: none was, and they are told as they are stored.
pub(super) fn ops(asked: &[Op], commit: &Commit, seen: Option<&Seen>) -> Option<Value> {
    // What moments did is in the notes; its stored form is for the engine.
    let left = std::cell::Cell::new(KEYS);
    let row = |op: &Op| match op {
        Op::FollowMoments { .. } => json!({ "op": "follow_moments" }),
        Op::SetKeyframes { clip, layer, property, effect, param, keys, part, repeat } if left.get().checked_sub(keys.len()).map(|n| left.set(n)).is_none() => {
            let mut short = json!(Op::SetKeyframes { clip: clip.clone(), layer: layer.clone(), property: *property, effect: effect.clone(), param: *param, keys: Vec::new(), part: part.clone(), repeat: *repeat });
            short["keys"] = json!(format!("{} keys", keys.len()));
            short
        }
        Op::SetSequence { holds: Some(scene), .. } => {
            // All of a project: said by how much there is.
            let mut short = json!(op);
            short["holds"] = json!(format!("{} layers, {} clips", scene.layers.len(), scene.clips.len()));
            short
        }
        // The film as it is then is in the state; the op says which scene.
        Op::SetSequence { patch: Some(_), .. } | Op::RemoveSequence { patch: Some(_), .. } => {
            let mut short = json!(op);
            short.as_object_mut().expect("an op is an object").remove("patch");
            short
        }
        _ => json!(op),
    };
    if !asked.iter().any(|op| matches!(op, Op::TakeOut { .. } | Op::SetPlot { .. } | Op::ShiftFrom { .. })) {
        let keys: usize = commit.ops.iter().map(|op| if let Op::SetKeyframes { keys, .. } = op { keys.len() } else { 0 }).sum();
        if keys > KEYS || commit.ops.iter().any(|op| matches!(op, Op::FollowMoments { .. } | Op::SetSequence { holds: Some(_), .. } | Op::SetSequence { patch: Some(_), .. } | Op::RemoveSequence { patch: Some(_), .. })) {
            return Some(commit.ops.iter().map(row).collect());
        }
        return None;
    }
    // A retry was answered in full the first time, and is only confirmed.
    let Some(((before, _), came_of)) = seen else { return Some(asked.iter().map(row).collect()) };
    let of = |c: &crate::contract::Captions| -> HashMap<String, Cue> { c.cues.iter().map(|q| (q.id.clone(), q.clone())).collect() };
    let mut cues = before.timeline.as_ref().and_then(|tl| tl.captions.as_ref()).map(of).unwrap_or_default();
    let mut out = Vec::new();
    let mut at = 0;
    while at < commit.ops.len() {
        let i = came_of[at];
        let until = at + came_of[at..].iter().take_while(|n| **n == i).count();
        let steps = &commit.ops[at..until];
        at = until;
        if matches!(asked[i], Op::SetPlot { .. }) {
            let made: Vec<&String> = steps.iter().filter_map(|op| if let Op::AddText { id: Some(id), .. } | Op::AddVector { id: Some(id), .. } = op { Some(id) } else { None }).collect();
            let mut one = row(&asked[i]);
            one["layers"] = json!(made);
            out.push(one);
            out.extend(steps.iter().filter(|op| matches!(op, Op::FollowMoments { .. })).map(row));
            continue;
        }
        if matches!(asked[i], Op::ShiftFrom { .. }) {
            // All of a long film can move.
            let (mut clips, mut captions, mut layers, mut in_groups) = (0, 0, 0, Vec::new());
            for op in steps {
                match op {
                    Op::ShiftClips { clips: all, .. } => clips += all.len(),
                    Op::ShiftBeside { cues, layers: all, groups, .. } => {
                        (captions, layers) = (captions + cues.len(), layers + all.len());
                        in_groups.extend(groups.iter().take(10).cloned());
                    }
                    _ => {}
                }
            }
            let mut one = row(&asked[i]);
            one["moved"] = json!({ "clips": clips, "captions": captions, "layers": layers, "groups": in_groups });
            out.push(one);
            out.extend(steps.iter().filter(|op| matches!(op, Op::FollowMoments { .. })).map(row));
            continue;
        }
        if !matches!(asked[i], Op::TakeOut { .. }) {
            out.extend(steps.iter().map(row));
            continue;
        }
        let (mut clips, mut new, mut layers, mut captions) = (HashSet::new(), Vec::new(), HashSet::new(), 0);
        for op in steps {
            match op {
                Op::SplitClip { new_id: Some(id), .. } => new.push(id.clone()),
                Op::ReplaceClips { clips: all } => clips.extend(all.iter().map(|c| c.id.as_str())),
                Op::SetLayer { layer, .. } | Op::SetKeyframes { layer: Some(layer), .. } | Op::SetMotion { layer, .. } => drop(layers.insert(layer.as_str())),
                Op::UpdateText { id, .. } => drop(layers.insert(id.as_str())),
                Op::SetCaptions { captions: Some(now) } => {
                    let now = of(now);
                    captions = now.values().filter(|q| cues.get(&q.id) != Some(*q)).count() + cues.keys().filter(|id| !now.contains_key(*id)).count();
                    cues = now;
                }
                _ => {}
            }
        }
        let mut one = row(&asked[i]);
        one["changed"] = json!({ "clips": clips.len(), "captions": captions, "layers": layers.len() });
        if new.len() > NEW {
            one["more_new_clips"] = json!(new.len() - NEW);
            new.truncate(NEW);
        }
        one["new_clips"] = json!(new);
        out.push(one);
    }
    Some(json!(out))
}
