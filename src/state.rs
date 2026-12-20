//! Pure state transitions. Applying an operation yields the stored (resolved)
//! form and its inverse. Replay applies stored operations with no lookups.

use sha2::{Digest, Sha256};

use crate::contract::{AssetKind, Clip, Code, Error, MediaInfo, Op, Result, State, Stream, Time, Timeline, Title};

/// What validation needs to know about embedded assets. Absent during replay.
pub trait AssetCheck {
    fn kind(&self, hash: &str) -> Result<Option<AssetKind>>;
    /// Characters of `text` the font cannot draw.
    fn missing_glyphs(&self, font: &str, text: &str) -> Result<Vec<char>>;
    /// An imported media file, by hash.
    fn media(&self, hash: &str) -> Result<Option<MediaInfo>>;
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

pub const MAX_TRACK: u32 = 63;

fn timeline(state: &mut State) -> Result<&mut Timeline> {
    state.timeline.as_mut().ok_or_else(|| invalid("this project has no timeline; create a project with frame_rate to place clips"))
}

fn find_clip(tl: &Timeline, id: &str) -> Result<usize> {
    tl.clips.iter().position(|c| c.id == id).ok_or_else(|| invalid(format!("no clip with id {id:?}")))
}

/// Structural rules, then the canonical order. Pure: replay runs it too.
fn place_clip(tl: &mut Timeline, clip: Clip) -> Result<()> {
    if clip.start.is_negative() || clip.source_in.is_negative() {
        return Err(invalid("start and source_in must not be negative"));
    }
    if !clip.duration.is_positive() {
        return Err(invalid("duration must be greater than zero"));
    }
    if clip.track > MAX_TRACK {
        return Err(invalid(format!("track must be between 0 and {MAX_TRACK}")));
    }
    let end = clip.start.plus(clip.duration)?;
    clip.source_in.plus(clip.duration)?;
    for other in tl.clips.iter().filter(|o| o.stream == clip.stream && o.track == clip.track) {
        let other_end = other.start.plus(other.duration)?;
        if clip.start < other_end && other.start < end {
            return Err(invalid(format!(
                "clip {:?} would overlap {:?} ({} .. {}) on {:?} track {}; use another track or move it",
                clip.id, other.id, other.start, other_end, clip.stream, clip.track
            )));
        }
    }
    tl.clips.push(clip);
    tl.clips.sort_by(|a, b| (a.stream, a.track, a.start, &a.id).cmp(&(b.stream, b.track, b.start, &b.id)));
    Ok(())
}

/// Rules that need the media index. Skipped during replay.
fn check_media(tl: &Timeline, clip: &Clip, check: &dyn AssetCheck) -> Result<()> {
    let Some(media) = check.media(&clip.media)? else {
        return Err(invalid(format!("media {:?} is not imported; call media_import first", clip.media)));
    };
    let source_end = clip.source_in.plus(clip.duration)?;
    let (what, end) = match clip.stream {
        Stream::Video => {
            let v = media.video.as_ref().ok_or_else(|| invalid(format!("{:?} has no video stream", media.name)))?;
            ("video", v.end)
        }
        Stream::Audio => {
            let a = media.audio.as_ref().ok_or_else(|| invalid(format!("{:?} has no audio stream", media.name)))?;
            if a.sample_rate != tl.audio_rate {
                return Err(invalid(format!("{:?} has {} Hz audio and the timeline is {} Hz; resampling is not supported yet", media.name, a.sample_rate, tl.audio_rate)));
            }
            if a.channels > 2 {
                return Err(invalid(format!("{:?} has {} audio channels; only mono and stereo are supported", media.name, a.channels)));
            }
            ("audio", a.end)
        }
    };
    if source_end > end {
        return Err(invalid(format!(
            "source_in + duration is {source_end} s but the {what} of {:?} ends at {end} s ({:.6}); shorten the clip to at most {} s",
            media.name,
            end.as_f64(),
            end.minus(clip.source_in)?
        )));
    }
    Ok(())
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
        Op::AddClip { id, media, stream, track, start, source_in, duration } => {
            let id = id.clone().unwrap_or_else(|| format!("clip-{rev}-{index_in_batch}"));
            if !valid_id(&id) {
                return Err(invalid("id must be 1 to 64 characters of a-z, A-Z, 0-9, '-' or '_'"));
            }
            let tl = timeline(state)?;
            if tl.clips.iter().any(|c| c.id == id) {
                return Err(invalid(format!("a clip with id {id:?} already exists")));
            }
            let clip = Clip { id: id.clone(), media: media.clone(), stream: *stream, track: *track, start: *start, source_in: *source_in, duration: *duration };
            if let Some(check) = check {
                check_media(tl, &clip, check)?;
            }
            place_clip(tl, clip)?;
            let stored =
                Op::AddClip { id: Some(id.clone()), media: media.clone(), stream: *stream, track: *track, start: *start, source_in: *source_in, duration: *duration };
            Ok((stored, Op::RemoveClip { id }))
        }
        Op::MoveClip { id, start, delta_frames } => {
            let tl = timeline(state)?;
            let i = find_clip(tl, id)?;
            let old = tl.clips[i].start;
            let new = match (start, delta_frames) {
                (Some(start), None) => *start,
                (None, Some(frames)) => old.plus(Time::int(*frames).over(tl.frame_rate)?)?,
                _ => return Err(invalid("move_clip needs exactly one of start and delta_frames")),
            };
            if new == old {
                return Err(invalid("move_clip changes nothing"));
            }
            if new.is_negative() {
                return Err(invalid(format!("clip {id:?} would start at {new} s, before the start of the timeline")));
            }
            let mut clip = tl.clips.remove(i);
            clip.start = new;
            place_clip(tl, clip)?;
            let moved = |start| Op::MoveClip { id: id.clone(), start: Some(start), delta_frames: None };
            Ok((moved(new), moved(old)))
        }
        Op::RemoveClip { id } => {
            let tl = timeline(state)?;
            let c = tl.clips.remove(find_clip(tl, id)?);
            let inverse = Op::AddClip { id: Some(c.id), media: c.media, stream: c.stream, track: c.track, start: c.start, source_in: c.source_in, duration: c.duration };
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
        let mut s = State { canvas: Canvas { width: 64, height: 64 }, background: None, layers: vec![], timeline: None };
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
        let mut s = State { canvas: Canvas { width: 64, height: 64 }, background: None, layers: vec![], timeline: None };
        assert!(apply(&mut s, &add(""), 1, 0, None).is_err());
        assert!(apply(&mut s, &add("two\nlines"), 1, 0, None).is_err());
        assert!(apply(&mut s, &Op::RemoveLayer { id: "nope".into() }, 1, 0, None).is_err());
        let unknown: std::result::Result<Op, _> = serde_json::from_str(r#"{"op":"remove_layer","id":"a","extra":1}"#);
        assert!(unknown.is_err(), "unknown fields are refused");
    }

    #[test]
    fn a_move_keeps_the_source_and_is_undone_exactly() {
        let t = |n, d| Time::new(n, d).unwrap();
        let mut s = State {
            canvas: Canvas { width: 64, height: 64 },
            background: None,
            layers: vec![],
            timeline: Some(Timeline { frame_rate: t(30000, 1001), audio_rate: 48000, clips: vec![] }),
        };
        let clip = |id: &str, stream, track, start: Time, source_in: Time, duration: Time| Op::AddClip { id: Some(id.into()), media: "m".into(), stream, track, start, source_in, duration };
        apply(&mut s, &clip("talk", Stream::Video, 0, Time::ZERO, Time::ZERO, Time::int(4)), 1, 0, None).unwrap();
        apply(&mut s, &clip("insert", Stream::Video, 1, t(3, 2), t(1, 3), Time::int(1)), 1, 1, None).unwrap();
        let before = state_hash(&s);
        let (stored, inverse) = apply(&mut s, &Op::MoveClip { id: "insert".into(), start: None, delta_frames: Some(-6) }, 2, 0, None).unwrap();
        let moved = s.timeline.as_ref().unwrap().clips.iter().find(|c| c.id == "insert").unwrap().clone();
        assert_eq!(moved.start, t(3, 2).minus(t(6 * 1001, 30000)).unwrap());
        assert_eq!((moved.source_in, moved.duration), (t(1, 3), Time::int(1)));
        assert_eq!(stored, Op::MoveClip { id: "insert".into(), start: Some(moved.start), delta_frames: None }, "the stored form is resolved");
        apply(&mut s, &inverse, 3, 0, None).unwrap();
        assert_eq!(state_hash(&s), before);

        // Same track: touching is fine, overlapping is not, and a refused move leaves a copy untouched.
        apply(&mut s, &clip("next", Stream::Video, 1, t(5, 2), Time::ZERO, Time::int(1)), 4, 0, None).unwrap();
        let mut copy = s.clone();
        assert!(apply(&mut copy, &Op::MoveClip { id: "next".into(), start: Some(t(12, 5)), delta_frames: None }, 5, 0, None).is_err());
        assert!(apply(&mut s, &Op::MoveClip { id: "insert".into(), start: Some(t(-1, 2)), delta_frames: None }, 5, 0, None).is_err());
        assert!(apply(&mut s.clone(), &Op::MoveClip { id: "next".into(), start: None, delta_frames: None }, 5, 0, None).is_err());
        let mut still = State { canvas: Canvas { width: 64, height: 64 }, background: None, layers: vec![], timeline: None };
        assert!(apply(&mut still, &clip("x", Stream::Audio, 0, Time::ZERO, Time::ZERO, Time::int(1)), 1, 0, None).is_err(), "no timeline, no clips");
    }
}
