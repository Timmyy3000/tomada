//! Keys out of a table, for movement that something else worked out: motion capture, or a
//! client's own script. One column for each value and one row for each time, as `load_keys` takes it.
//!
//! The file may come from anybody, and it may not be what the client thinks it is. So every
//! number is read and judged here, there is a limit on all of it before anything is kept, and where
//! it is wrong the reply says the row and the column, never what stands there.

use crate::contract::{Animated, Code, EffectParam, Error, KeyEase, KeyValue, Keyframe, Op, Result, Time, MAX_LANE_KEYS, MAX_LAYER_KEYS};
use crate::paths::Root;

/// The largest file, in bytes.
pub const MOST: u64 = 8 << 20;
/// Most columns, the one of the times with them.
const MOST_COLUMNS: usize = 1024;

/// `ops` with each `load_keys` as the `set_keyframes` it comes to.
pub(crate) fn read(root: &Root, ops: Vec<Op>) -> Result<Vec<Op>> {
    if !ops.iter().any(|op| matches!(op, Op::LoadKeys { .. })) {
        return Ok(ops);
    }
    let mut out = Vec::with_capacity(ops.len());
    // Of all the files of one edit together.
    let mut left = MAX_LAYER_KEYS;
    for op in ops {
        let Op::LoadKeys { layer, file, fps, start } = &op else {
            out.push(op);
            continue;
        };
        let wrong = |why: String| Error::new(Code::InvalidRequest, format!("load_keys, file {file:?}: {why}. Nothing was committed"));
        let bytes = crate::edits::held(&root.existing(file, "csv")?, MOST, "leave out columns or rows").map_err(|why| wrong(why.to_string()))?;
        let made = lanes(&bytes, *fps, start.unwrap_or(Time::ZERO), &mut left).map_err(wrong)?;
        out.extend(made.into_iter().map(|(at, keys)| Op::SetKeyframes { clip: None, layer: Some(layer.clone()), property: at.property, effect: None, param: at.param, keys, part: at.part, repeat: None }));
    }
    Ok(out)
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

/// What the column called `name` is of: `rotation` and `x` of the layer, `arm.rotation` of a part,
/// `ball.turn.y` of a 3D scene.
fn column(name: &str) -> Option<(Lane, Axis)> {
    let of = |part: Option<&str>, property, axis| Some((Lane { part: part.map(str::to_string), property, param: None }, axis));
    let (before, last) = name.rsplit_once('.').map_or((None, name), |(a, b)| (Some(a), b));
    let axis = ["x", "y", "z"].iter().position(|a| *a == last);
    // Three numbers of a scene: thing.at.x, thing.turn.y, camera.eye.z.
    if let (Some(axis), Some((_, "at" | "turn" | "eye"))) = (axis, before.and_then(|b| b.rsplit_once('.'))) {
        let param = EffectParam(crate::effects::types::Name::new(before?)?);
        return Some((Lane { part: None, property: Animated::Scene, param: Some(param) }, Axis::One(axis, 3)));
    }
    if before.is_some_and(str::is_empty) {
        return None;
    }
    match last {
        "x" | "y" => of(before, Animated::Position, Axis::One(axis?, 2)),
        "scale" => of(before, Animated::Scale, Axis::Whole),
        "rotation" => of(before, Animated::Rotation, Axis::Whole),
        "opacity" => of(before, Animated::Opacity, Axis::Whole),
        "trim" if before.is_some() => of(before, Animated::Trim, Axis::Whole),
        "fov" | "blur" | "strength" | "metal" | "rough" | "coat" | "glow" if before.is_some() => Some((Lane { part: None, property: Animated::Scene, param: Some(EffectParam(crate::effects::types::Name::new(name)?)) }, Axis::Whole)),
        _ => None,
    }
}

const COLUMNS: &str = "a column is x, y, scale, rotation or opacity for the layer, with a part of an SVG in front such as arm.rotation, or of a 3D scene such as ball.at.x, ball.turn.y, camera.eye.z or camera.fov";

/// The lanes in a table, in the order of their first columns.
fn lanes(bytes: &[u8], fps: Option<Time>, start: Time, left: &mut usize) -> std::result::Result<Vec<(Lane, Vec<Keyframe>)>, String> {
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
        let (lane, axis) = column(name).ok_or_else(|| format!("line 1, column {}: {COLUMNS}", i + 2))?;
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
    let mut last = None;
    let mut values: Vec<Option<f64>> = Vec::with_capacity(columns);
    for (line, row) in rows {
        let mut cells = row.split(',').map(str::trim);
        let first = number(cells.next().unwrap_or_default()).ok_or_else(|| format!("line {line}, column 1: a number belongs there, the {}", if step.is_some() { "frame" } else { "time in seconds" }))?;
        let at = match step {
            Some(step) if first.fract() == 0.0 && first.abs() <= 1e6 => Time::int(first as i64).times(step),
            Some(_) => return Err(format!("line {line}, column 1: a frame is a whole number")),
            // To a millionth of a second, the finest a key's time is.
            None if first.abs() <= 1e6 => Ok(Time::new((first * 1e6).round() as i64, 1_000_000).expect("not over nothing")),
            None => return Err(format!("line {line}, column 1: a time is within a million seconds")),
        };
        let at = at.and_then(|t| t.plus(start)).map_err(|e| format!("line {line}, column 1: {}", e.message))?;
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
        for ((lane, from), keys) in found.iter().zip(&mut out) {
            let own = from.iter().map(|c| values[c.expect("checked above")]);
            let some = own.clone().flatten().count();
            if some == 0 {
                continue;
            }
            if some < from.len() {
                return Err(format!("line {line}, column {}: x and y, or x, y and z, are all given or all left out", from[0].expect("checked above") + 2));
            }
            if keys.len() == MAX_LANE_KEYS {
                return Err(format!("line {line}: one property holds at most {MAX_LANE_KEYS} keys"));
            }
            *left = left.checked_sub(1).ok_or_else(|| format!("line {line}: with this row it is more than {MAX_LAYER_KEYS} keys, the most a layer holds"))?;
            let v: Vec<f64> = own.flatten().collect();
            let value = match v[..] {
                [v] => KeyValue::Number(v),
                [x, y] => KeyValue::Point { x, y },
                [x, y, z] => KeyValue::Space([x, y, z]),
                _ => unreachable!("one, two or three"),
            };
            // What a scene's values may be, the scene says, with the time of the key.
            if lane.property != Animated::Scene {
                crate::figure::valid(lane.property, value).map_err(|e| format!("line {line}, column {}: {}", from[0].expect("checked above") + 2, e.message.split(", not ").next().unwrap_or_default()))?;
            }
            keys.push(Keyframe { at, value, ease: KeyEase::Linear, on: None });
        }
    }
    if let Some(at) = out.iter().position(Vec::is_empty) {
        return Err(format!("column {} has no value in any row", found[at].1[0].expect("checked above") + 2));
    }
    Ok(found.into_iter().map(|f| f.0).zip(out).collect())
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

    fn read(text: &str, fps: Option<i64>) -> std::result::Result<Vec<(Lane, Vec<Keyframe>)>, String> {
        lanes(text.as_bytes(), fps.map(Time::int), Time::ZERO, &mut MAX_LAYER_KEYS.clone())
    }

    #[test]
    fn a_table_is_lanes_of_keys() {
        let all = read("\u{feff}frame, arm.rotation,arm.x,arm.y,x,y,ball.turn.x,ball.turn.y,ball.turn.z\r\n0,-0,1,2,3,4,5,6,7\r\n\r\n12,90,,,30,40,,,\r\n", Some(24)).unwrap();
        let said: Vec<(Option<&str>, Animated, Option<&str>, usize)> = all.iter().map(|(l, k)| (l.part.as_deref(), l.property, l.param.as_ref().map(|p| p.as_str()), k.len())).collect();
        assert_eq!(said, [(Some("arm"), Animated::Rotation, None, 2), (Some("arm"), Animated::Position, None, 1), (None, Animated::Position, None, 2), (None, Animated::Scene, Some("ball.turn"), 1)]);
        assert_eq!(all[0].1[1], Keyframe { at: Time::new(1, 2).unwrap(), value: KeyValue::Number(90.0), ease: KeyEase::Linear, on: None });
        assert!(matches!(all[0].1[0].value, KeyValue::Number(v) if v.is_sign_positive()));
        assert_eq!(all[2].1[1].value, KeyValue::Point { x: 30.0, y: 40.0 });
        assert_eq!(all[3].1[0].value, KeyValue::Space([5.0, 6.0, 7.0]));
        assert_eq!(read("time,opacity\n0.0416667,1", None).unwrap()[0].1[0].at, Time::new(41667, 1_000_000).unwrap());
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
        assert!(lanes(b"time,x\xff", None, Time::ZERO, &mut 9).is_err_and(|e| e.contains("UTF-8")));
        assert!(read(&format!("time{}", ",scale".repeat(MOST_COLUMNS)), None).is_err_and(|e| e.contains("columns")));
        let long: String = (0..=MAX_LANE_KEYS).map(|i| format!("{i},1\n")).collect();
        assert!(read(&format!("frame,scale\n{long}"), Some(60)).is_err_and(|e| e.contains("one property")));
        assert!(lanes(b"time,scale,opacity\n0,1,1\n1,1,1", None, Time::ZERO, &mut 3).is_err_and(|e| e.starts_with("line 3: with this row")));
    }
}
