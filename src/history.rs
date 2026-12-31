//! What a person reads of a project's history: when each step was made, how
//! much it added, removed and changed, and a way back to any of them that is
//! itself a step.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::contract::{Change, Changes, Clip, Code, Cue, Error, Layer, Op, Result, State, Stream, Timeline, Transition};

/// The moment now, as stored: milliseconds since 1970. None before that.
pub(crate) fn now() -> Option<i64> {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?;
    i64::try_from(since.as_millis()).ok()
}

/// A stored moment in UTC as RFC 3339, such as `2026-12-22T14:03:11.250Z`.
pub(crate) fn moment(ms: i64) -> Option<String> {
    // Past the year 9999 it is no moment a step was made at.
    if !(0..253_402_300_800_000).contains(&ms) {
        return None;
    }
    let (days, ms) = (ms / 86_400_000, ms % 86_400_000);
    // Days to a date, counted in eras of 400 years that begin in March.
    let z = days + 719_468;
    let (era, of_era) = (z / 146_097, z % 146_097);
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let day_of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let (day, month) = (day_of_year - (153 * shifted + 2) / 5 + 1, if shifted < 10 { shifted + 3 } else { shifted - 9 });
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let (h, m, s) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60);
    Some(format!("{year:04}-{month:02}-{day:02}T{h:02}:{m:02}:{s:02}.{:03}Z", ms % 1000))
}

fn count<'a, T: PartialEq + 'a>(before: impl Iterator<Item = (&'a str, &'a T)>, after: impl Iterator<Item = (&'a str, &'a T)>) -> Change {
    let mut was: HashMap<&str, &T> = before.collect();
    let mut out = Change::default();
    for (id, now) in after {
        match was.remove(id) {
            None => out.added += 1,
            Some(old) if old != now => out.changed += 1,
            Some(_) => {}
        }
    }
    out.removed = was.len() as u32;
    out
}

fn clips(s: &State, stream: Stream) -> impl Iterator<Item = (&str, &Clip)> {
    let all = s.timeline.iter().flat_map(|t| &t.clips);
    all.filter(move |c| c.stream == stream).map(|c| (c.id.as_str(), c))
}

fn cues(s: &State) -> impl Iterator<Item = (&str, &Cue)> {
    let tracks = s.timeline.iter().filter_map(|t| t.captions.as_ref());
    tracks.flat_map(|c| &c.cues).map(|c| (c.id.as_str(), c))
}

fn transitions(s: &State) -> impl Iterator<Item = (&str, &Transition)> {
    s.timeline.iter().flat_map(|t| &t.transitions).map(|t| (t.id.as_str(), t))
}

fn layers(s: &State) -> impl Iterator<Item = (&str, &Layer)> {
    s.layers.iter().map(|l| (l.id(), l))
}

/// The layers of `s` that `other` has too, in paint order.
fn stay<'a>(s: &'a State, other: &State) -> Vec<&'a str> {
    let there: HashSet<&str> = layers(other).map(|l| l.0).collect();
    layers(s).map(|l| l.0).filter(|id| there.contains(id)).collect()
}

/// The scenes that are not the same in both, by id: those of `after` first.
pub(crate) fn scenes(before: &State, after: &State) -> Vec<String> {
    let find = |s: &State, id: &str| s.sequences.iter().find(|s| s.id == id).cloned();
    let changed = after.sequences.iter().filter(|s| find(before, &s.id).is_none_or(|was| !was.same(s) && was != **s));
    let gone = before.sequences.iter().filter(|s| find(after, &s.id).is_none());
    changed.chain(gone).map(|s| s.id.clone()).collect()
}

/// How much differs between two states.
pub(crate) fn changes(before: &State, after: &State) -> Changes {
    let mut out = own_changes(before, after);
    out.sequences = scenes(before, after);
    for id in &out.sequences {
        // One that is not there is as an empty one.
        let of = |film: &State| crate::sequence::inside(film, id).or_else(|_| crate::sequence::opened(film, Default::default()));
        let (Ok(a), Ok(b)) = (of(before), of(after)) else { continue };
        let inner = own_changes(&a, &b);
        for (sum, more) in [(&mut out.video_clips, inner.video_clips), (&mut out.audio_clips, inner.audio_clips), (&mut out.layers, inner.layers), (&mut out.cues, inner.cues), (&mut out.transitions, inner.transitions)] {
            (sum.added, sum.removed, sum.changed) = (sum.added + more.added, sum.removed + more.removed, sum.changed + more.changed);
        }
        // The size and rates are the film's, and counted there.
        for name in inner.other {
            if !["canvas", "timeline"].contains(&name.as_str()) && !out.other.contains(&name) {
                out.other.push(name);
            }
        }
    }
    out
}

fn own_changes(before: &State, after: &State) -> Changes {
    let (a, b) = (before.timeline.as_ref(), after.timeline.as_ref());
    let rates = |t: &Timeline| (t.frame_rate, t.audio_rate, t.master_gain_db, t.target_duration);
    let captions = |t: &Timeline| t.captions.as_ref().map(|c| (c.style.clone(), c.hidden, c.locked));
    let other = [
        ("name", before.name != after.name),
        ("canvas", before.canvas != after.canvas),
        ("background", before.background != after.background),
        ("layer_groups", before.layer_groups != after.layer_groups),
        ("layer_order", stay(before, after) != stay(after, before)),
        ("timeline", a.map(rates) != b.map(rates)),
        ("audio_tracks", a.map(|t| &t.audio_tracks) != b.map(|t| &t.audio_tracks)),
        ("video_tracks", a.map(|t| &t.video_tracks) != b.map(|t| &t.video_tracks)),
        ("moments", before.moments != after.moments),
        ("caption_track", a.map(captions) != b.map(captions)),
    ];
    Changes {
        video_clips: count(clips(before, Stream::Video), clips(after, Stream::Video)),
        audio_clips: count(clips(before, Stream::Audio), clips(after, Stream::Audio)),
        layers: count(layers(before), layers(after)),
        cues: count(cues(before), cues(after)),
        transitions: count(transitions(before), transitions(after)),
        sequences: Vec::new(),
        other: other.into_iter().filter(|(_, differs)| *differs).map(|(name, _)| name.to_string()).collect(),
    }
}

/// Most operations named of one step.
const NAMED: usize = 8;

/// The first operations of a step, each by name with what it was for and, of
/// one that changes something, the fields it changed. `undo` is what takes the
/// step back, as stored: a field that has the same value there did not change.
pub(crate) fn did(ops: &[Op], undo: &[Value]) -> Vec<String> {
    // One by one the same way, or it says nothing of which belongs to which.
    let back = |i: usize| undo.get(undo.len().checked_sub(i + 1)?).filter(|_| undo.len() == ops.len());
    // The keys of one layer are often many ops in a row.
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    let mut seen = 0;
    for (i, op) in ops.iter().enumerate() {
        let v = serde_json::to_value(op).expect("an op serialises");
        let of = OF.iter().find_map(|k| Some((*k, name(&v, k)?)));
        let op = v["op"].as_str().unwrap_or_default();
        let called = of.as_ref().map_or_else(|| op.to_string(), |(_, of)| format!("{op} {of}"));
        let fields = changed(op, &v, of.map(|o| o.0), back(i).filter(|b| b["op"] == v["op"]));
        let full = out.len() == NAMED;
        match out.last_mut().filter(|(last, _)| *last == called) {
            Some((_, all)) => fields.into_iter().for_each(|f| {
                if !all.contains(&f) {
                    all.push(f);
                }
            }),
            None if full => break,
            None => out.push((called, fields)),
        }
        seen += 1;
    }
    let shown = |(called, fields): (String, Vec<String>)| if fields.is_empty() { called } else { format!("{called} ({})", fields.join(", ")) };
    let mut out: Vec<String> = out.into_iter().map(shown).collect();
    if seen < ops.len() {
        out.push(format!("and {} more", ops.len() - seen));
    }
    out
}

/// The fields that say what an operation is for, the first it has counts.
const OF: [&str; 6] = ["layer", "clip", "group", "id", "cue", "track"];

/// The fields `op` changed, by name. None of one that adds, removes or moves:
/// its name says it.
fn changed(op: &str, v: &Value, of: Option<&str>, back: Option<&Value>) -> Vec<String> {
    if op.ends_with("_keyframe") || op.ends_with("_keyframes") {
        // Of an effect or a mask, which of its values.
        let param = v["param"].as_str().or(v["property"].as_str());
        return param.map(str::to_string).into_iter().collect();
    }
    if !op.starts_with("update_") && !op.starts_with("set_") {
        return Vec::new();
    }
    let was = |k: &str| back.and_then(|b| b.get(k));
    let differs = |k: &str, now: &Value| match was(k) {
        // Taken away, where there was one; otherwise only not spoken of.
        old if now.is_null() => old.is_some_and(|old| !old.is_null()),
        Some(old) => !same(old, now),
        None => true,
    };
    let places = ["op", "id", "stream", "range", "path", "index"];
    let own = v.as_object().into_iter().flatten().filter(|(k, now)| Some(k.as_str()) != of && !places.contains(&k.as_str()) && differs(k, now));
    let mut out = Vec::new();
    for (k, now) in own {
        match (k.as_str(), now.as_object()) {
            // The values of an effect, each by its own name.
            ("params", Some(params)) => out.extend(params.iter().filter(|(p, now)| was("params").and_then(|w| w.get(p.as_str())).is_none_or(|old| !same(old, now))).map(|(p, _)| p.clone())),
            // `set_mask (mask)` says nothing more than `set_mask`.
            (k, _) if op.strip_prefix("set_") != Some(k) => out.push(k.to_string()),
            _ => {}
        }
    }
    out
}

/// What turns one value into another, no larger than what differs.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Patch {
    /// Another value altogether.
    To(Value),
    /// The same object with other fields.
    Fields {
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        set: BTreeMap<String, Patch>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        gone: Vec<String>,
    },
    /// The same list of things known by a name of their own.
    Items {
        /// The field that names each.
        by: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        gone: Vec<String>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        change: BTreeMap<String, Patch>,
        /// New ones, each with its place in the list as it comes out.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        put: Vec<(usize, Value)>,
        /// Every name in order, when the ones that stay change places.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        order: Vec<String>,
    },
}

/// The field each thing of a list is named by, when all are, each differently.
fn named(list: &[Value]) -> Option<&'static str> {
    ["id", "track", "group"].into_iter().find(|by| {
        let names: Option<Vec<String>> = list.iter().map(|v| name(v, by)).collect();
        names.is_some_and(|n| n.len() == n.iter().collect::<HashSet<_>>().len())
    })
}

fn name(v: &Value, by: &str) -> Option<String> {
    match v.as_object()?.get(by)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Whether two values are written alike, as the hash of a state sees them:
/// 0.0 and -0.0 are equal numbers and not the same text.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x == y && x.as_f64().map(f64::to_bits) == y.as_f64().map(f64::to_bits),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, x)| y.get(k).is_some_and(|y| same(x, y))),
        _ => a == b,
    }
}

/// What turns `from` into `to`. None: they are the same.
fn patch(from: &Value, to: &Value) -> Option<Patch> {
    if same(from, to) {
        return None;
    }
    match (from, to) {
        (Value::Object(a), Value::Object(b)) => Some(Patch::Fields {
            set: b
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), a.get(k).map_or_else(|| Some(Patch::To(v.clone())), |was| patch(was, v))?)))
                .collect(),
            gone: a.keys().filter(|k| !b.contains_key(*k)).cloned().collect(),
        }),
        (Value::Array(a), Value::Array(b)) if !a.is_empty() && !b.is_empty() => {
            let Some(by) = named(a).filter(|by| named(b) == Some(by)) else {
                return Some(Patch::To(to.clone()));
            };
            let names = |list: &[Value]| list.iter().filter_map(|v| name(v, by)).collect::<Vec<_>>();
            let (was, is) = (names(a), names(b));
            let old: HashMap<&str, &Value> = was.iter().map(String::as_str).zip(a).collect();
            let new: HashSet<&str> = is.iter().map(String::as_str).collect();
            let stay = |list: &[String], other: &dyn Fn(&str) -> bool| list.iter().filter(|n| other(n)).cloned().collect::<Vec<_>>();
            let moved = stay(&was, &|n| new.contains(n)) != stay(&is, &|n| old.contains_key(n));
            Some(Patch::Items {
                by: by.into(),
                gone: was.iter().filter(|n| !new.contains(n.as_str())).cloned().collect(),
                change: is
                    .iter()
                    .zip(b)
                    .filter_map(|(n, v)| Some((n.clone(), patch(old.get(n.as_str())?, v)?)))
                    .collect(),
                put: is
                    .iter()
                    .zip(b)
                    .enumerate()
                    .filter(|(_, (n, _))| !old.contains_key(n.as_str()))
                    .map(|(i, (_, v))| (i, v.clone()))
                    .collect(),
                order: if moved { is } else { Vec::new() },
            })
        }
        _ => Some(Patch::To(to.clone())),
    }
}

fn unfit() -> Error {
    Error::new(Code::InvalidOp, "restore_state does not fit the state it is applied to")
}

impl Patch {
    /// How deep a patch goes at most: a state is shallower.
    const DEEPEST: usize = 32;

    fn apply(&self, v: &mut Value, deep: usize) -> Result<()> {
        if deep > Self::DEEPEST {
            return Err(unfit());
        }
        match self {
            Patch::To(to) => *v = to.clone(),
            Patch::Fields { set, gone } => {
                let o: &mut Map<String, Value> = v.as_object_mut().ok_or_else(unfit)?;
                gone.iter().for_each(|k| drop(o.remove(k)));
                for (k, p) in set {
                    match (o.get_mut(k), p) {
                        (Some(v), p) => p.apply(v, deep + 1)?,
                        (None, Patch::To(to)) => drop(o.insert(k.clone(), to.clone())),
                        _ => return Err(unfit()),
                    }
                }
            }
            Patch::Items { by, gone, change, put, order } => {
                let list = v.as_array_mut().ok_or_else(unfit)?;
                let gone: HashSet<&str> = gone.iter().map(String::as_str).collect();
                list.retain(|v| !name(v, by).is_some_and(|n| gone.contains(n.as_str())));
                let mut left = change.len();
                for v in list.iter_mut() {
                    if let Some(p) = name(v, by).and_then(|n| change.get(&n)) {
                        p.apply(v, deep + 1)?;
                        left -= 1;
                    }
                }
                if left > 0 {
                    return Err(unfit());
                }
                if order.is_empty() {
                    for (i, v) in put {
                        if *i > list.len() {
                            return Err(unfit());
                        }
                        list.insert(*i, v.clone());
                    }
                } else {
                    let mut all: HashMap<String, Value> = list
                        .drain(..)
                        .chain(put.iter().map(|(_, v)| v.clone()))
                        .filter_map(|v| Some((name(&v, by)?, v)))
                        .collect();
                    *list = order.iter().map(|n| all.remove(n).ok_or_else(unfit)).collect::<Result<_>>()?;
                }
            }
        }
        Ok(())
    }
}

/// What turns state `from` into state `to`. None: they are the same.
pub(crate) fn between(from: &State, to: &State) -> Option<Patch> {
    let value = |s: &State| serde_json::to_value(s).expect("state serialises");
    patch(&value(from), &value(to))
}

/// The state a patch leads to.
pub(crate) fn patched(state: &State, patch: &Patch) -> Result<State> {
    let mut value = serde_json::to_value(state).expect("state serialises");
    patch.apply(&mut value, 0)?;
    serde_json::from_value(value).map_err(|e| Error::new(Code::InvalidOp, format!("restore_state leads to no state: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_moment_is_written_as_a_date() {
        for (ms, text) in [
            (0, "1970-01-01T00:00:00.000Z"),
            (951_782_400_000, "2000-02-29T00:00:00.000Z"),
            (1_798_077_791_250, "2026-12-24T02:03:11.250Z"),
            (4_107_542_399_999, "2100-02-28T23:59:59.999Z"),
            (4_107_542_400_000, "2100-03-01T00:00:00.000Z"),
        ] {
            assert_eq!(moment(ms).as_deref(), Some(text));
        }
        assert_eq!((moment(-1), moment(i64::MAX)), (None, None));
    }

    #[test]
    fn a_patch_leads_there_and_says_no_more_than_it_must() {
        let from = json!({ "a": 1, "b": { "c": [1, 2], "d": 1.0 }, "list": [{ "id": "x", "v": 1 }, { "id": "y", "v": 2, "w": 3 }, { "id": "z" }], "t": [{ "track": 1 }, { "track": 2, "m": true }] });
        for to in [
            json!({ "b": { "c": [1, 3], "d": 1.0 }, "list": [{ "id": "n" }, { "id": "y", "v": 5 }, { "id": "z" }, { "id": "m" }], "t": [{ "track": 1, "m": false }], "new": null }),
            json!({ "a": 1, "b": { "c": [1, 2], "d": 1.0 }, "list": [{ "id": "z" }, { "id": "k" }, { "id": "x", "v": 1 }], "t": [] }),
            json!({ "a": "text", "b": 3, "list": [1, 2], "t": [{ "track": 2, "m": true }, { "track": 1 }] }),
        ] {
            for (from, to) in [(&from, &to), (&to, &from)] {
                let p = patch(from, to).unwrap();
                let p: Patch = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
                let mut got = from.clone();
                p.apply(&mut got, 0).unwrap();
                assert_eq!(&got, to);
            }
        }
        assert_eq!(patch(&from, &from), None);
        let mut near = from.clone();
        near["list"][1]["v"] = json!(9);
        assert_eq!(
            serde_json::to_string(&patch(&from, &near)).unwrap(),
            r#"{"fields":{"set":{"list":{"items":{"by":"id","change":{"y":{"fields":{"set":{"v":{"to":9}}}}}}}}}}"#
        );
        // One that does not fit is refused, whatever it asks for.
        for bad in [
            r#"{"items":{"by":"id","gone":["x"]}}"#,
            r#"{"fields":{"set":{"none":{"fields":{}}}}}"#,
            r#"{"fields":{"set":{"list":{"items":{"by":"id","change":{"q":{"to":1}}}}}}}"#,
            r#"{"fields":{"set":{"list":{"items":{"by":"id","put":[[9,{}]]}}}}}"#,
        ] {
            assert!(serde_json::from_str::<Patch>(bad).unwrap().apply(&mut from.clone(), 0).is_err(), "{bad}");
        }
    }
}
