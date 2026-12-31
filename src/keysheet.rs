//! Keys out of a table, for movement that something else worked out: motion capture, or a
//! client's own script. One column for each value and one row for each time, as `load_keys` takes it.
//!
//! The file may come from anybody, and it may not be what the client thinks it is. So every
//! number is read and judged here, there is a limit on all of it before anything is kept, and where
//! it is wrong the reply says the row and the column, never what stands there.

use std::sync::Arc;

use crate::contract::{Animated, Code, EffectParam, Error, KeyEase, KeyValue, Keyframe, Keyframes, Layer, Op, Result, State, Time, MAX_LANE_KEYS, MAX_LAYER_KEYS};
use crate::paths::Root;
use crate::solid::Space;
use crate::state::AssetCheck;

/// The largest file, in bytes, and all of one edit together.
pub const MOST: u64 = 8 << 20;
const MOST_TOGETHER: usize = 4 * MOST as usize;
/// Most columns, the one of the times with them.
const MOST_COLUMNS: usize = 1024;

/// `ops`, and each `load_keys` with what its file holds. What that comes to, [`steps`] says once
/// the edits before it are made.
pub(crate) fn read(root: &Root, mut ops: Vec<Op>) -> Result<Vec<Op>> {
    let mut all = 0;
    for op in &mut ops {
        let Op::LoadKeys { file, table, .. } = op else { continue };
        let wrong = |why: String| Error::new(Code::InvalidRequest, format!("load_keys, file {file:?}: {why}. Nothing was committed"));
        let bytes = crate::edits::held(&root.existing(file, "csv")?, MOST, "leave out columns or rows").map_err(|why| wrong(why.to_string()))?;
        all += bytes.len();
        if all > MOST_TOGETHER {
            return Err(wrong(format!("the files of one edit are more than {} MB together; make it several edits", MOST_TOGETHER >> 20)));
        }
        *table = Some(Arc::new(bytes));
    }
    Ok(ops)
}

/// The `set_keyframes` that a `load_keys` comes to on the layer as it is now. Lanes that have
/// these keys already are left out.
pub(crate) fn steps(state: &State, op: &Op, check: &dyn AssetCheck) -> Result<Vec<Op>> {
    let Op::LoadKeys { layer, file, fps, start, table } = op else { return Ok(Vec::new()) };
    let table = table.as_ref().ok_or_else(|| Error::new(Code::InvalidOp, "load_keys is an edit of edit_apply, which reads its file"))?;
    let i = crate::state::find(state, layer)?;
    let on = &state.layers[i];
    let scene = if let Layer::Scene(l) = on { Some(&l.scene) } else { None };
    let wrong = |why: String| Error::new(Code::InvalidRequest, format!("load_keys, file {file:?}: {why}"));
    let made = lanes(table, *fps, start.unwrap_or(Time::ZERO), scene).map_err(wrong)?;

    // Whether the layer has the parts, on a copy of it without its keys: there may be very many.
    let mut trial = State { layers: vec![on.clone()], ..state.clone() };
    crate::staging::take_keys(&mut trial.layers[0]);
    if let Layer::Vector(v) = &mut trial.layers[0] {
        // A part that had nothing but keys is none.
        v.figure = v.figure.take().map(|mut f| {
            f.parts.retain(|_, p| *p != Default::default());
            f
        }).filter(|f| *f != Default::default());
    }
    let set = |lane: &Lane, keys: Vec<Keyframe>| Op::SetKeyframes { clip: None, layer: Some(layer.clone()), property: lane.property, effect: None, param: lane.param, keys, part: lane.part.clone(), repeat: None };
    let mut seen = std::collections::HashSet::new();
    for (lane, column, keys) in &made {
        if seen.insert((lane.part.as_deref(), lane.part.is_none().then(|| lane.property as u32))) {
            crate::state::apply_new(&mut trial, &set(lane, keys[..1].to_vec()), 1, 0, check, &mut Default::default()).map_err(|e| wrong(format!("line 1, column {column}: {}", nameless(&e.message, lane))))?;
        }
    }

    let ops: Vec<Op> = made.into_iter().filter(|(lane, _, keys)| held(on, lane) != Some(keys)).map(|(lane, _, keys)| set(&lane, keys)).collect();
    if ops.is_empty() {
        return Err(Error::new(Code::InvalidOp, "load_keys changes nothing"));
    }
    Ok(ops)
}

/// The keys the layer has in this lane.
fn held<'a>(layer: &'a Layer, lane: &Lane) -> Option<&'a Vec<Keyframe>> {
    let all: &[Keyframes] = match (&lane.part, layer) {
        (Some(part), Layer::Vector(v)) => &v.figure.as_ref()?.parts.get(part)?.keyframes,
        (Some(_), _) => return None,
        (None, _) => &layer.staging()?.keyframes,
    };
    all.iter().find(|l| l.property == lane.property && l.param == lane.param && l.effect.is_none()).map(|l| &l.keys)
}

/// What the engine says of a lane, without the name the table has for it and without a value of it.
fn nameless(said: &str, lane: &Lane) -> String {
    let param = lane.param.as_ref().map(|p| p.as_str());
    let thing = param.and_then(|p| p.split_once('.')).map(|(thing, _)| thing);
    let mut out = said.split(", not ").next().unwrap_or_default().to_string();
    for name in [param, thing, lane.part.as_deref()].into_iter().flatten() {
        out = out.replace(&format!("{name:?}"), "<the name in that column>");
    }
    out
}

/// What a lane is of.
#[derive(Clone, PartialEq)]
struct Lane {
    part: Option<String>,
    property: Animated,
    param: Option<EffectParam>,
}

/// Which number of a key a column gives.
#[derive(Clone, Copy, PartialEq)]
enum Axis {
    Whole,
    /// Of so many: a point has 2 and a place in a scene 3.
    One(usize, usize),
}

/// What the column called `name` is of: `rotation` and `x` of the layer, `arm.rotation` of a part of
/// a drawing, and of a 3D scene what its keys go by, such as `ball.scale`, or a number of three, as
/// `ball.turn.y`.
fn column(name: &str, scene: bool) -> Option<(Lane, Axis)> {
    let (before, last) = name.rsplit_once('.').map_or((None, name), |(a, b)| (Some(a), b));
    let axis = ["x", "y", "z"].iter().position(|a| *a == last);
    if before.is_some_and(str::is_empty) {
        return None;
    }
    if let (true, Some(before)) = (scene, before) {
        let of = |param: &str| Some(Lane { part: None, property: Animated::Scene, param: Some(EffectParam::new(param)?) });
        return match (axis, before.rsplit_once('.')) {
            (Some(axis), Some((_, "at" | "turn" | "eye"))) => Some((of(before)?, Axis::One(axis, 3))),
            _ => Some((of(name)?, Axis::Whole)),
        };
    }
    let of = |property, axis| Some((Lane { part: before.map(str::to_string), property, param: None }, axis));
    match last {
        "x" | "y" => of(Animated::Position, Axis::One(axis?, 2)),
        "scale" => of(Animated::Scale, Axis::Whole),
        "rotation" => of(Animated::Rotation, Axis::Whole),
        "opacity" => of(Animated::Opacity, Axis::Whole),
        "trim" if before.is_some() => of(Animated::Trim, Axis::Whole),
        _ => None,
    }
}

const COLUMNS: &str = "a column is x, y, scale, rotation or opacity for the layer, with a part of an SVG in front such as arm.rotation, or of a 3D scene such as ball.at.x, ball.scale, camera.eye.z or camera.fov";

/// A lane, the first column it is in as a person counts them, and its keys.
type Read = (Lane, usize, Vec<Keyframe>);

/// The lanes in a table, in the order of their first columns. `scene`: that of the layer, where it is one.
fn lanes(bytes: &[u8], fps: Option<Time>, start: Time, scene: Option<&Space>) -> std::result::Result<Vec<Read>, String> {
    // Some editors put a mark in front of what they write.
    let text = std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)).map_err(|_| "it is not text in UTF-8".to_string())?;
    let mut rows = text.lines().enumerate().map(|(i, l)| (i + 1, l.trim())).filter(|(_, l)| !l.is_empty());
    let (_, head) = rows.next().ok_or("it is empty; the first line names the columns, such as frame,arm.rotation,arm.x,arm.y")?;
    if head.bytes().filter(|b| *b == b',').count() >= MOST_COLUMNS {
        return Err(format!("it has more than {MOST_COLUMNS} columns, the most that are read"));
    }
    let mut names = head.split(',').map(str::trim);
    let step = match (names.next().unwrap_or_default(), fps) {
        ("time", None) => None,
        ("time", Some(_)) => return Err("fps is for a first column frame, and this one is time, in seconds".into()),
        ("frame", Some(fps)) if fps.is_positive() => Some(Time::int(1).over(fps).map_err(|e| e.message)?),
        ("frame", Some(_)) => return Err("fps must be more than 0".into()),
        ("frame", None) => return Err("its first column is frame, so give fps: how many of them make a second".into()),
        _ => return Err("the first column has to be time, in seconds from when the layer appears, or frame, with fps".into()),
    };
    // Each lane, and the columns its numbers stand in.
    let mut found: Vec<(Lane, Vec<Option<usize>>)> = Vec::new();
    for (i, name) in names.enumerate() {
        let (lane, axis) = column(name, scene.is_some()).ok_or_else(|| format!("line 1, column {}: {COLUMNS}", i + 2))?;
        let (n, many) = if let Axis::One(n, many) = axis { (n, many) } else { (0, 1) };
        let at = found.iter().position(|f| f.0 == lane).unwrap_or_else(|| {
            found.push((lane, vec![None; many]));
            found.len() - 1
        });
        if found[at].1[n].replace(i).is_some() {
            return Err(format!("line 1, column {}: an earlier column is of the same value", i + 2));
        }
    }
    if found.is_empty() {
        return Err(format!("it has times and no values: {COLUMNS}"));
    }
    for (_, columns) in &found {
        if let (Some(one), true) = (columns.iter().flatten().next(), columns.contains(&None)) {
            return Err(format!("line 1, column {}: {} go together, so give a column for each", one + 2, if columns.len() == 2 { "x and y" } else { "x, y and z" }));
        }
    }
    let columns = found.iter().map(|f| f.1.len()).sum::<usize>();
    let mut out: Vec<Vec<Keyframe>> = vec![Vec::new(); found.len()];
    // The line each key stands on.
    let mut lines: Vec<Vec<usize>> = vec![Vec::new(); found.len()];
    let mut left = MAX_LAYER_KEYS;
    let mut last = None;
    let mut values: Vec<Option<f64>> = Vec::with_capacity(columns);
    for (n, (line, row)) in rows.enumerate() {
        if n == MAX_LANE_KEYS {
            return Err(format!("line {line}: a table has at most {MAX_LANE_KEYS} rows under its names, as many as one property holds keys"));
        }
        let mut cells = row.split(',').map(str::trim);
        let first = number(cells.next().unwrap_or_default()).ok_or_else(|| format!("line {line}, column 1: a number belongs there, the {}", if step.is_some() { "frame" } else { "time in seconds" }))?;
        let at = match step {
            Some(step) if first.fract() == 0.0 && first.abs() <= 1e6 => Time::int(first as i64).times(step),
            Some(_) => return Err(format!("line {line}, column 1: a frame is a whole number")),
            // To a millionth of a second, the finest a key's time is.
            None if first.abs() <= 1e6 => Ok(finest(first)),
            None => return Err(format!("line {line}, column 1: a time is within a million seconds")),
        };
        let at = at.and_then(|t| t.plus(start)).map(|t| if step.is_none() && t.den() > 1_000_000 { finest(t.as_f64()) } else { t }).map_err(|e| format!("line {line}, column 1: {}", e.message))?;
        if crate::state::valid_key_time(at).is_err() {
            return Err(format!("line {line}, column 1: with fps and start it is no time a key can have: within a million seconds, as a fraction whose denominator is at most 1000000"));
        }
        if last.is_some_and(|l| l >= at) {
            return Err(format!("line {line}, column 1: each row is later than the one before it"));
        }
        last = Some(at);
        values.clear();
        for (i, cell) in cells.enumerate() {
            if i >= columns {
                return Err(format!("line {line} has more columns than line 1 names"));
            }
            values.push(if cell.is_empty() { None } else { Some(number(cell).ok_or_else(|| format!("line {line}, column {}: a number belongs there, or nothing", i + 2))?) });
        }
        values.resize(columns, None);
        for (((lane, from), keys), lines) in found.iter().zip(&mut out).zip(&mut lines) {
            let own = from.iter().map(|c| values[c.expect("checked above")]);
            let some = own.clone().flatten().count();
            if some == 0 {
                continue;
            }
            if some < from.len() {
                return Err(format!("line {line}, column {}: x and y, or x, y and z, are all given or all left out", from[0].expect("checked above") + 2));
            }
            left = left.checked_sub(1).ok_or_else(|| format!("line {line}: with this row it is more than {MAX_LAYER_KEYS} keys, the most a layer holds"))?;
            let v: Vec<f64> = own.flatten().collect();
            let value = match v[..] {
                [v] => KeyValue::Number(v),
                [x, y] => KeyValue::Point { x, y },
                [x, y, z] => KeyValue::Space([x, y, z]),
                _ => unreachable!("one, two or three"),
            };
            // What a scene's values may be, the scene says, below.
            if lane.property != Animated::Scene {
                crate::figure::valid(lane.property, value).map_err(|e| format!("line {line}, column {}: {}", from[0].expect("checked above") + 2, e.message.split(", not ").next().unwrap_or_default()))?;
            }
            keys.push(Keyframe { at, value, ease: KeyEase::Linear, on: None });
            lines.push(line);
        }
    }
    if let Some(at) = out.iter().position(Vec::is_empty) {
        return Err(format!("column {} has no value in any row", found[at].1[0].expect("checked above") + 2));
    }
    let made: Vec<Read> = found.into_iter().zip(out).map(|((lane, from), keys)| (lane, from[0].expect("checked above") + 2, keys)).collect();
    if let Some(scene) = scene {
        let small = scene.light();
        for ((lane, column, keys), lines) in made.iter().zip(&lines) {
            let Some(param) = &lane.param else { continue };
            small.takes(param.as_str(), keys).map_err(|(i, e)| format!("line {}, column {column}: {}", lines[i], nameless(&e.message, lane)))?;
        }
    }
    Ok(made)
}

/// To a millionth of a second, the finest a key's time is.
fn finest(seconds: f64) -> Time {
    Time::new((seconds * 1e6).round() as i64, 1_000_000).expect("not over nothing")
}

/// A number as a table has it. Words that Rust reads as one, such as `inf`, are none.
fn number(cell: &str) -> Option<f64> {
    let plain = cell.len() <= 40 && cell.bytes().all(|b| b.is_ascii_digit() || b"+-.eE".contains(&b));
    // A zero with a minus is a zero.
    cell.parse::<f64>().ok().filter(|v| plain && v.is_finite()).map(|v| v + 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str, fps: Option<i64>) -> std::result::Result<Vec<Read>, String> {
        lanes(text.as_bytes(), fps.map(Time::int), Time::ZERO, None)
    }

    fn ball() -> Space {
        crate::solid::patched(&Space::default(), &serde_json::json!({ "parts": { "ball": { "shape": "ball" } } })).unwrap()
    }

    #[test]
    fn a_table_is_lanes_of_keys() {
        let all = read("\u{feff}frame, arm.rotation,arm.x,arm.y,x,y,a.at.scale\r\n0,-0,1,2,3,4,5\r\n\r\n12,90,,,30,40,\r\n", Some(24)).unwrap();
        let said: Vec<(Option<&str>, Animated, Option<&str>, usize)> = all.iter().map(|(l, _, k)| (l.part.as_deref(), l.property, l.param.as_ref().map(|p| p.as_str()), k.len())).collect();
        assert_eq!(said, [(Some("arm"), Animated::Rotation, None, 2), (Some("arm"), Animated::Position, None, 1), (None, Animated::Position, None, 2), (Some("a.at"), Animated::Scale, None, 1)]);
        assert_eq!(all[0].2[1], Keyframe { at: Time::new(1, 2).unwrap(), value: KeyValue::Number(90.0), ease: KeyEase::Linear, on: None });
        assert!(matches!(all[0].2[0].value, KeyValue::Number(v) if v.is_sign_positive()));
        assert_eq!(all[2].2[1].value, KeyValue::Point { x: 30.0, y: 40.0 });
        assert_eq!(all.iter().map(|a| a.1).collect::<Vec<_>>(), [2, 3, 5, 7]);
        assert_eq!(read("time,opacity\n0.0416667,1", None).unwrap()[0].2[0].at, Time::new(41667, 1_000_000).unwrap());
        // Later than a key can be, once start is added.
        assert!(lanes(b"time,opacity\n0,1\n1000000,1", None, Time::int(1), None).is_err_and(|e| e.starts_with("line 3, column 1") && !e.contains("1000001")));
        // With a start whose fraction is none of a millionth.
        let late = lanes(b"time,opacity\n0.123457,1", None, Time::new(1, 24).unwrap(), None).unwrap();
        assert!(late[0].2[0].at.den() <= 1_000_000 && (late[0].2[0].at.as_f64() - 0.165124).abs() < 1e-6);
    }

    #[test]
    fn in_a_scene_a_column_is_what_its_keys_go_by() {
        let all = lanes(b"time,ball.scale,ball.turn.x,ball.turn.y,ball.turn.z,light.turn,camera.fov\n0,1,5,6,7,8,40\n1,2,,,,,", None, Time::ZERO, Some(&ball())).unwrap();
        let said: Vec<(&str, usize)> = all.iter().map(|(l, _, k)| (l.param.as_ref().unwrap().as_str(), k.len())).collect();
        assert_eq!(said, [("ball.scale", 2), ("ball.turn", 1), ("light.turn", 1), ("camera.fov", 1)]);
        assert_eq!(all[1].2[0].value, KeyValue::Space([5.0, 6.0, 7.0]));
        for (text, place) in [
            ("time,ball.at.x,ball.at.y,ball.at.z\n0,1,1,1\n1,1,1,98765432100", "line 3, column 2"),
            ("time,ball.metal\n0,98765432100", "line 2, column 2"),
            ("time,SECRET.scale\n0,1", "line 2, column 2"),
            ("time,ball.SECRET\n0,1", "line 2, column 2"),
            ("time,ball.color\n0,1", "line 2, column 2"),
            ("time,SECRET ignore.scale\n0,1", "line 1, column 2"),
        ] {
            let said = lanes(text.as_bytes(), None, Time::ZERO, Some(&ball())).err().unwrap_or_else(|| panic!("{text:?} was read"));
            assert!(said.contains(place) && !said.contains("SECRET") && !said.contains("98765"), "{text:?}: {said}");
        }
    }

    #[test]
    fn a_table_that_is_wrong_says_where_and_not_what() {
        for (text, fps, place) in [
            ("", None, "it is empty"),
            ("SECRET\n1", None, "first column"),
            ("frame,x,y\n0,1,1", None, "give fps"),
            ("time,x,y\n0,1,1", Some(24), "fps is for"),
            ("frame,x,y\n0,1,1", Some(0), "more than 0"),
            ("time,SECRET\n0,1", None, "line 1, column 2"),
            ("time,.x,.y\n0,1,1", None, "line 1, column 2"),
            ("time,x\n0,1", None, "x and y go together"),
            ("time,scale,scale\n0,1,1", None, "line 1, column 3"),
            ("time\n0", None, "no values"),
            ("time,scale,opacity\n0,1,1\n1,1,7", None, "line 3, column 3"),
            ("time,arm.x,arm.y\n0,1,1e9", None, "line 2, column 2"),
            ("time,scale\n0,SECRET", None, "line 2, column 2"),
            ("time,scale\n0,nan", None, "line 2, column 2"),
            ("time,scale\n0,inf", None, "line 2, column 2"),
            ("time,scale\n0,1e999", None, "line 2, column 2"),
            ("time,scale\nSECRET,1", None, "line 2, column 1"),
            ("time,scale\n1e300,1", None, "line 2, column 1"),
            ("frame,scale\n0.5,1", Some(24), "whole number"),
            ("time,scale\n1,1\n1,2", None, "line 3, column 1"),
            ("time,scale\n0,1,SECRET", None, "line 2 has more"),
            ("time,x,y\n0,1,", None, "line 2, column 2"),
            ("time,scale,opacity\n0,1,", None, "column 3 has no value"),
        ] {
            let said = read(text, fps).err().unwrap_or_else(|| panic!("{text:?} was read"));
            assert!(said.contains(place) && !said.contains("SECRET"), "{text:?}: {said}");
        }
        assert!(lanes(b"time,x\xff", None, Time::ZERO, None).is_err_and(|e| e.contains("UTF-8")));
        assert!(read(&format!("time{}", ",scale".repeat(MOST_COLUMNS)), None).is_err_and(|e| e.contains("columns")));
        let long: String = (0..=MAX_LANE_KEYS).map(|i| format!("{i},1\n")).collect();
        assert!(read(&format!("frame,scale\n{long}"), Some(60)).is_err_and(|e| e.contains("rows under its names")));
        // As many rows as it may have and one property more than the layer has room for.
        let names: String = (0..9).map(|i| format!(",p{i}.scale")).collect();
        let wide: String = (0..MAX_LANE_KEYS).map(|i| format!("{i}{}\n", ",1".repeat(9))).collect();
        assert!(read(&format!("frame{names}\n{wide}"), Some(60)).is_err_and(|e| e.contains("with this row it is more than")));
    }
}
