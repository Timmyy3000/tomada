//! Pure state transitions. Applying an operation yields the stored (resolved)
//! form and its inverse. Replay applies stored operations with no lookups.

use sha2::{Digest, Sha256};

use crate::contract::{AssetKind, Code, Error, Op, Result, State, Title};

/// What validation needs to know about embedded assets. Absent during replay.
pub trait AssetCheck {
    fn kind(&self, hash: &str) -> Result<Option<AssetKind>>;
    /// Characters of `text` the font cannot draw.
    fn missing_glyphs(&self, font: &str, text: &str) -> Result<Vec<char>>;
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// SHA-256 of the state's canonical JSON (fixed field order, shortest
/// round-trip floats).
pub fn state_hash(state: &State) -> String {
    sha256_hex(&serde_json::to_vec(state).expect("state serialises"))
}

pub fn parse_color(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([c(0)?, c(2)?, c(4)?])
}

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn validate_title(t: &Title, check: Option<&dyn AssetCheck>) -> Result<()> {
    let n = t.text.chars().count();
    if n == 0 || n > 512 {
        return Err(invalid("text must have 1 to 512 characters"));
    }
    if t.text.chars().any(|c| c.is_control()) {
        return Err(invalid("text must be a single line without control characters"));
    }
    if !(t.size_px.is_finite() && t.size_px >= 1.0 && t.size_px <= 4096.0) {
        return Err(invalid("size_px must be between 1 and 4096"));
    }
    let coord = |v: f64| v.is_finite() && v.abs() <= 1.0e6;
    if !coord(t.x) || !coord(t.y) || !coord(t.tracking_px) {
        return Err(invalid("x, y and tracking_px must be finite numbers within ±1e6"));
    }
    if !(t.opacity >= 0.0 && t.opacity <= 1.0) {
        return Err(invalid("opacity must be between 0 and 1"));
    }
    if parse_color(&t.color).is_none() {
        return Err(invalid(format!("color must be #rrggbb, got {:?}", t.color)));
    }
    if let Some(check) = check {
        if check.kind(&t.font)? != Some(AssetKind::Font) {
            return Err(invalid(format!("font {:?} is not an imported font asset; call asset_import first", t.font)));
        }
        let missing = check.missing_glyphs(&t.font, &t.text)?;
        if !missing.is_empty() {
            return Err(invalid(format!("the font has no glyph for {missing:?}")));
        }
    }
    Ok(())
}

fn find(state: &State, id: &str) -> Result<usize> {
    state.layers.iter().position(|l| l.id == id).ok_or_else(|| invalid(format!("no layer with id {id:?}")))
}

/// Apply `op` to `state`. Returns the stored form and the operation that
/// undoes it. `rev` and `index_in_batch` name engine-assigned ids. On error
/// `state` may be partly changed; callers work on a copy.
pub fn apply(state: &mut State, op: &Op, rev: i64, index_in_batch: usize, check: Option<&dyn AssetCheck>) -> Result<(Op, Op)> {
    match op {
        Op::SetBackground { asset } => {
            if let (Some(hash), Some(check)) = (asset, check) {
                if check.kind(hash)? != Some(AssetKind::Image) {
                    return Err(invalid(format!("background {hash:?} is not an imported image asset; call asset_import first")));
                }
            }
            let before = std::mem::replace(&mut state.background, asset.clone());
            Ok((op.clone(), Op::SetBackground { asset: before }))
        }
        Op::AddTitle { id, index, text, font, size_px, x, y, align, color, opacity, tracking_px } => {
            let id = id.clone().unwrap_or_else(|| format!("title-{rev}-{index_in_batch}"));
            if !valid_id(&id) {
                return Err(invalid("id must be 1 to 64 characters of a-z, A-Z, 0-9, '-' or '_'"));
            }
            if state.layers.iter().any(|l| l.id == id) {
                return Err(invalid(format!("a layer with id {id:?} already exists")));
            }
            let index = index.unwrap_or(state.layers.len());
            if index > state.layers.len() {
                return Err(invalid(format!("index {index} is past the top of {} layers", state.layers.len())));
            }
            let title = Title {
                id: id.clone(),
                text: text.clone(),
                font: font.clone(),
                size_px: *size_px,
                x: *x,
                y: *y,
                align: *align,
                color: color.to_ascii_lowercase(),
                opacity: *opacity,
                tracking_px: *tracking_px,
            };
            validate_title(&title, check)?;
            let stored = Op::AddTitle {
                id: Some(id.clone()),
                index: Some(index),
                text: title.text.clone(),
                font: title.font.clone(),
                size_px: title.size_px,
                x: title.x,
                y: title.y,
                align: title.align,
                color: title.color.clone(),
                opacity: title.opacity,
                tracking_px: title.tracking_px,
            };
            state.layers.insert(index, title);
            Ok((stored, Op::RemoveLayer { id }))
        }
        Op::UpdateTitle { id, text, font, size_px, x, y, align, color, opacity, tracking_px } => {
            let i = find(state, id)?;
            let old = state.layers[i].clone();
            let mut new = old.clone();
            // Set `field` when present and record the previous value for the inverse.
            macro_rules! set {
                ($field:ident, $value:expr) => {
                    $field.as_ref().map(|v| {
                        new.$field = ($value)(v);
                        old.$field.clone()
                    })
                };
            }
            let inverse = Op::UpdateTitle {
                id: id.clone(),
                text: set!(text, |v: &String| v.clone()),
                font: set!(font, |v: &String| v.clone()),
                size_px: set!(size_px, |v: &f64| *v),
                x: set!(x, |v: &f64| *v),
                y: set!(y, |v: &f64| *v),
                align: set!(align, |v: &crate::contract::Align| *v),
                color: set!(color, |v: &String| v.to_ascii_lowercase()),
                opacity: set!(opacity, |v: &f64| *v),
                tracking_px: set!(tracking_px, |v: &f64| *v),
            };
            if new == old {
                return Err(invalid("update_title changes nothing"));
            }
            validate_title(&new, check)?;
            state.layers[i] = new;
            Ok((op.clone(), inverse))
        }
        Op::RemoveLayer { id } => {
            let i = find(state, id)?;
            let t = state.layers.remove(i);
            let inverse = Op::AddTitle {
                id: Some(t.id),
                index: Some(i),
                text: t.text,
                font: t.font,
                size_px: t.size_px,
                x: t.x,
                y: t.y,
                align: t.align,
                color: t.color,
                opacity: t.opacity,
                tracking_px: t.tracking_px,
            };
            Ok((op.clone(), inverse))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::{Align, Canvas};

    fn add(text: &str) -> Op {
        Op::AddTitle {
            id: None,
            index: None,
            text: text.into(),
            font: "f".into(),
            size_px: 80.0,
            x: 10.0,
            y: 100.0,
            align: Align::Left,
            color: "#FFFFFF".into(),
            opacity: 1.0,
            tracking_px: 0.0,
        }
    }

    #[test]
    fn every_op_is_undone_by_its_inverse() {
        let mut s = State { canvas: Canvas { width: 64, height: 64 }, background: None, layers: vec![] };
        let ops = [
            add("A"),
            add("B"),
            Op::SetBackground { asset: Some("img".into()) },
            Op::UpdateTitle {
                id: "title-1-0".into(),
                text: Some("C".into()),
                font: None,
                size_px: None,
                x: Some(3.5),
                y: None,
                align: Some(Align::Center),
                color: None,
                opacity: None,
                tracking_px: None,
            },
            Op::RemoveLayer { id: "title-1-0".into() },
        ];
        let mut replayed = s.clone();
        let mut inverses = Vec::new();
        let mut hashes = vec![state_hash(&s)];
        for (i, op) in ops.iter().enumerate() {
            let (stored, inverse) = apply(&mut s, op, 1, i, None).unwrap();
            // The stored form replays to the same state with no lookups.
            apply(&mut replayed, &stored, 99, 99, None).unwrap();
            assert_eq!(state_hash(&replayed), state_hash(&s));
            inverses.push(inverse);
            hashes.push(state_hash(&s));
        }
        assert_eq!(s.layers.len(), 1);
        assert_eq!(s.layers[0].id, "title-1-1");
        for (i, inverse) in inverses.iter().enumerate().rev() {
            apply(&mut s, inverse, 2, 0, None).unwrap();
            assert_eq!(state_hash(&s), hashes[i], "inverse of op {i}");
        }
    }

    #[test]
    fn invalid_ops_are_refused() {
        let mut s = State { canvas: Canvas { width: 64, height: 64 }, background: None, layers: vec![] };
        assert!(apply(&mut s, &add(""), 1, 0, None).is_err());
        assert!(apply(&mut s, &add("two\nlines"), 1, 0, None).is_err());
        assert!(apply(&mut s, &Op::RemoveLayer { id: "nope".into() }, 1, 0, None).is_err());
        let unknown: std::result::Result<Op, _> = serde_json::from_str(r#"{"op":"remove_layer","id":"a","extra":1}"#);
        assert!(unknown.is_err(), "unknown fields are refused");
    }
}
