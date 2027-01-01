//! Pure state transitions. Applying an operation yields the stored (resolved)
//! form and its inverse. Replay applies stored operations with no lookups.

use sha2::{Digest, Sha256};

use crate::contract::{Tie, AssetKind, Captions, CaptionStyle, CaptionStyleField, Cue, CueStyle, Clip, Code, Error, Gain, Layer, LayerKind, MediaInfo, Motion, Op, PathEdit, Result, State, Stream, Text, TextKind, TextRange, Time, Timeline, Title, Vector, VectorKind, GAIN_DB, LINE_HEIGHT, MAX_GAINS, AudioTrack, Duck, Edge, Role, MAX_DUCK_RAMP, Transform, MAX_OFFSET, MAX_ROTATION, MAX_SCALE, MIN_SCALE, Framing, Canvas, LayerPlace, ClipResampler, Animated, EffectParam, KeyValue, Keyframe, Keyframes, MAX_KEYS, Transition, TransitionKind};
use crate::effects::file::Manifest;
use crate::effects::stored;
use crate::motion::rig;
use crate::{groups, locks, mask};
use crate::staging::{self, Staging};
use crate::easing::valid_ease;
use crate::{shape, svg};

mod anew;
pub(crate) use anew::anew;

/// What validation needs to know about embedded assets. Absent during replay.
pub trait AssetCheck {
    fn kind(&self, hash: &str) -> Result<Option<AssetKind>>;
    /// Characters of `text` the font cannot draw.
    fn missing_glyphs(&self, font: &str, text: &str) -> Result<Vec<char>>;
    /// An imported media file, by hash.
    fn media(&self, hash: &str) -> Result<Option<MediaInfo>>;
    /// Shape a text layer with its font chain and find its camera target.
    /// An error names what cannot be drawn or found.
    fn shape_text(&self, text: &Text) -> Result<()>;
    /// The selectable path ids of an imported SVG, in paint order.
    fn svg_paths(&self, hash: &str) -> Result<Vec<String>>;
    /// Place a vector layer's paths on the canvas. An error names a path
    /// that cannot be drawn at this size, or a trim with no stroke to draw.
    /// `outer`: how much larger the groups it is in ever make it.
    fn place_vector(&self, vector: &Vector, outer: f64) -> Result<()>;
    /// An effect file of the project with its hash, by hash, or by name for
    /// the version stored last.
    fn effect(&self, name: &str) -> Result<Option<(String, Manifest)>>;
    /// The bytes of an imported SVG.
    fn svg(&self, hash: &str) -> Result<Vec<u8>>;
    /// Make the shapes of a 3D scene from its files. An error names what cannot be made.
    /// Whether an engine from before it could be larger has no room for it.
    fn lay_scene(&self, scene: &crate::solid::Space) -> Result<crate::solid::Past>;
    /// Where the camera of a 3D scene is so many seconds after its layer appears.
    fn camera(&self, scene: &crate::contract::Scene, t: Time) -> Result<crate::effects::look::Camera>;
    /// A sound that is made, by its name or hash, with `given` over what `held` has of its
    /// params: what a clip stores of it, and its media, which the project knows from then on.
    fn sound(&self, name: &str, hash: Option<&str>, held: &crate::effects::EffectParams, given: &crate::effects::EffectParams) -> Result<crate::sounds::file::Ready>;
}

/// The effects there are for a clip's sound, which have names of their own: one for pictures
/// that the project has under the same name is another.
struct OnSound<'a>(&'a dyn AssetCheck);

impl AssetCheck for OnSound<'_> {
    fn effect(&self, name: &str) -> Result<Option<(String, Manifest)>> {
        let known = crate::sounds::shape::find(name).ok_or_else(|| invalid(format!("{name:?} is no effect for sound; there are {}", crate::sounds::shape::names())))?;
        Ok(Some((known.hash.clone(), known.manifest.clone())))
    }
    fn kind(&self, hash: &str) -> Result<Option<AssetKind>> {
        self.0.kind(hash)
    }
    fn missing_glyphs(&self, font: &str, text: &str) -> Result<Vec<char>> {
        self.0.missing_glyphs(font, text)
    }
    fn media(&self, hash: &str) -> Result<Option<MediaInfo>> {
        self.0.media(hash)
    }
    fn shape_text(&self, text: &Text) -> Result<()> {
        self.0.shape_text(text)
    }
    fn svg_paths(&self, hash: &str) -> Result<Vec<String>> {
        self.0.svg_paths(hash)
    }
    fn place_vector(&self, vector: &Vector, outer: f64) -> Result<()> {
        self.0.place_vector(vector, outer)
    }
    fn svg(&self, hash: &str) -> Result<Vec<u8>> {
        self.0.svg(hash)
    }
    fn lay_scene(&self, scene: &crate::solid::Space) -> Result<crate::solid::Past> {
        self.0.lay_scene(scene)
    }
    fn camera(&self, scene: &crate::contract::Scene, t: Time) -> Result<crate::effects::look::Camera> {
        self.0.camera(scene, t)
    }
    fn sound(&self, name: &str, hash: Option<&str>, held: &crate::effects::EffectParams, given: &crate::effects::EffectParams) -> Result<crate::sounds::file::Ready> {
        self.0.sound(name, hash, held, given)
    }
}

/// `check` for what is on this kind of clip.
fn on_stream<T>(stream: Stream, check: &dyn AssetCheck, with: impl FnOnce(&dyn AssetCheck) -> T) -> T {
    match stream {
        Stream::Video => with(check),
        Stream::Audio => with(&OnSound(check)),
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// SHA-256 of the state's canonical JSON (fixed field order, shortest
/// round-trip floats). Of a scene its own hash stands there, so an edit in one
/// writes out that one alone.
pub fn state_hash(state: &State) -> String {
    if state.sequences.is_empty() {
        return sha256_hex(&serde_json::to_vec(state).expect("state serialises"));
    }
    // Every field by name: a new one has to be put here too.
    let State { name, canvas, background, layers, timeline, layer_groups, moments, sequences } = state;
    let scenes: Vec<&str> = sequences.iter().map(|s| s.hash()).collect();
    sha256_hex(&serde_json::to_vec(&((name, canvas, background, layers), (timeline, layer_groups, moments), scenes)).expect("state serialises"))
}

pub fn parse_color(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([c(0)?, c(2)?, c(4)?])
}

/// What a trim of clip `id` shortened or removed beyond its own edge, in
/// timeline seconds, for the commit's notes.
pub fn trim_notes(before: &State, after: &State, id: &str) -> Vec<String> {
    let find = |s: &State| s.timeline.as_ref().and_then(|tl| tl.clips.iter().find(|c| c.id == id).cloned());
    let (Some(was), Some(now)) = (find(before), find(after)) else { return Vec::new() };
    let span = |c: &Clip, g: &Gain| -> Option<String> { Some(format!("{} .. {} s", c.start.plus(g.offset).ok()?, c.start.plus(g.offset).ok()?.plus(g.duration).ok()?)) };
    let mut out = Vec::new();
    for g in &was.gains {
        match now.gains.iter().find(|n| n.id == g.id) {
            None => out.push(format!("level change {:?} of clip {id:?} was removed: nothing of it is left in the clip", g.id)),
            Some(n) if (n.offset, n.duration, n.ramp, n.cut_before, n.cut_after) != (g.offset, g.duration, g.ramp, g.cut_before, g.cut_after) || was.start != now.start => {
                let (a, b) = (span(&was, g).unwrap_or_default(), span(&now, n).unwrap_or_default());
                if a != b || n.ramp != g.ramp {
                    let ramp = if n.ramp != g.ramp { format!(", its ramps {} s instead of {} s", n.ramp, g.ramp) } else { String::new() };
                    out.push(format!("level change {:?} of clip {id:?} now covers {b}{ramp} (was {a})", g.id));
                }
            }
            Some(_) => {}
        }
    }
    if was.fade_in != now.fade_in {
        out.push(format!("the fade in of clip {id:?} is now {} s (was {} s)", now.fade_in, was.fade_in));
    }
    if was.fade_out != now.fade_out {
        out.push(format!("the fade out of clip {id:?} is now {} s (was {} s)", now.fade_out, was.fade_out));
    }
    out
}

/// Longest target duration, in seconds: 24 hours.
const MAX_TARGET_SECONDS: i64 = 86_400;

/// Whether a clip's half-open interval holds the start of at least one tick
/// of a clock at `rate` per second: a frame, or a sample.
fn holds_a_tick(c: &Clip, rate: Time) -> Result<bool> {
    let first = c.start.times(rate)?.ceil();
    Ok(Time::int(first).over(rate)? < c.start.plus(c.duration)?)
}

/// Where every layer is, for the inverse of set_canvas.
fn places_of(state: &State) -> Vec<LayerPlace> {
    state.layers.iter().map(place_of).collect()
}

pub(crate) fn place_of(l: &Layer) -> LayerPlace {
    let (x, y, vanish) = match l {
        Layer::Title(t) => (t.x, t.y, None),
        Layer::Text(t) => (t.x, t.y, t.motion.as_ref().and_then(|m| m.projection).map(|p| (p.vanish_x, p.vanish_y))),
        Layer::Vector(v) => (v.x, v.y, None),
        Layer::Scene(_) => (0.0, 0.0, None),
    };
    LayerPlace { layer: l.id().to_string(), x, y, vanish_x: vanish.map(|v| v.0), vanish_y: vanish.map(|v| v.1), positions: staging::positions(l) }
}

pub(crate) fn shift_layer(layer: &mut Layer, dx: f64, dy: f64) {
    match layer {
        Layer::Title(t) => (t.x, t.y) = (t.x + dx, t.y + dy),
        Layer::Text(t) => {
            (t.x, t.y) = (t.x + dx, t.y + dy);
            if let Some(p) = t.motion.as_mut().and_then(|m| m.projection.as_mut()) {
                (p.vanish_x, p.vanish_y) = (p.vanish_x + dx, p.vanish_y + dy);
            }
        }
        Layer::Vector(v) => (v.x, v.y) = (v.x + dx, v.y + dy),
        // Its picture is always as large as the canvas.
        Layer::Scene(_) => {}
    }
    staging::shift_positions(layer, dx, dy);
}

pub(crate) fn put_layer(layer: &mut Layer, place: &LayerPlace) {
    match layer {
        Layer::Title(t) => (t.x, t.y) = (place.x, place.y),
        Layer::Text(t) => {
            (t.x, t.y) = (place.x, place.y);
            if let (Some(p), Some(x), Some(y)) = (t.motion.as_mut().and_then(|m| m.projection.as_mut()), place.vanish_x, place.vanish_y) {
                (p.vanish_x, p.vanish_y) = (x, y);
            }
        }
        Layer::Vector(v) => (v.x, v.y) = (place.x, place.y),
        Layer::Scene(_) => {}
    }
    staging::put_positions(layer, &place.positions);
}

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

/// Whether an op was refused only because what it asks for is so already. In
/// a batch that changes something else it is left out, with a note. Every such
/// refusal ends in these words.
pub fn unchanged(e: &Error) -> bool {
    e.code == Code::InvalidOp && [" changes nothing", " changes nothing in the captions"].iter().any(|end| e.message.ends_with(end))
}

pub(crate) fn valid_id(id: &str) -> bool {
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
            return Err(invalid(format!("font {:?} is not an imported font asset; call asset_import first. {}", t.font, crate::captions::BUNDLED)));
        }
        let missing = check.missing_glyphs(&t.font, &t.text)?;
        if !missing.is_empty() {
            return Err(crate::unwritten::refused("the font has no", "Use a font that covers them", &missing));
        }
        // A title is drawn one character at a time. Text that only reads
        // correctly when shaped would come out wrong without any error.
        if let Some(c) = t.text.chars().find(|c| shape::needs_shaping(*c)) {
            return Err(invalid(format!("{c:?} (U+{:04X}) needs shaping (a combining mark, a joining script or right-to-left text) and a title is not shaped; use add_text", c as u32)));
        }
    }
    Ok(())
}

pub(crate) fn find(state: &State, id: &str) -> Result<usize> {
    state.layers.iter().position(|l| l.id() == id).ok_or_else(|| {
        let ids: Vec<&str> = state.layers.iter().map(|l| l.id()).collect();
        invalid(format!("no layer with id {id:?}; layers are {ids:?}"))
    })
}

fn find_title(state: &State, id: &str) -> Result<usize> {
    let i = find(state, id)?;
    match &state.layers[i] {
        Layer::Title(_) => Ok(i),
        other => Err(invalid(format!("layer {id:?} is a {:?} layer, not a title; use update_text, edit_text, update_vector or update_path", other.kind()))),
    }
}

fn find_text(state: &State, id: &str) -> Result<(usize, Text)> {
    let i = find(state, id)?;
    match &state.layers[i] {
        Layer::Text(t) => Ok((i, t.clone())),
        other => Err(invalid(format!("layer {id:?} is a {:?} layer, not a text layer (ranges and text edits need one made with add_text)", other.kind()))),
    }
}

fn find_vector(state: &State, id: &str) -> Result<(usize, Vector)> {
    let i = find(state, id)?;
    match &state.layers[i] {
        Layer::Vector(v) => Ok((i, v.clone())),
        other => Err(invalid(format!("layer {id:?} is a {:?} layer, not a vector layer", other.kind()))),
    }
}

/// Where each range lands after characters `start .. end` are replaced by
/// `inserted` characters. A range before the span stays, one after it shifts,
/// one containing it grows or shrinks. `Err` lists the ranges the edit would
/// cut through or empty. Pure arithmetic: replay needs no Unicode tables.
pub fn remap_ranges(ranges: &[TextRange], start: u32, end: u32, inserted: u32) -> std::result::Result<Vec<TextRange>, Vec<TextRange>> {
    let (mut kept, mut cut) = (Vec::new(), Vec::new());
    for r in ranges {
        let moved = |v: u32| v - (end - start) + inserted;
        if r.end <= start {
            kept.push(r.clone());
        } else if r.start >= end {
            kept.push(TextRange { id: r.id.clone(), start: moved(r.start), end: moved(r.end) });
        } else if r.start <= start && r.end >= end && moved(r.end) > r.start {
            kept.push(TextRange { id: r.id.clone(), start: r.start, end: moved(r.end) });
        } else {
            cut.push(r.clone());
        }
    }
    if cut.is_empty() {
        Ok(kept)
    } else {
        Err(cut)
    }
}

fn cut_error(cut: &[TextRange], start: u32, end: u32) -> Error {
    let list: Vec<String> = cut.iter().map(|r| format!("{:?} ({}..{})", r.id, r.start, r.end)).collect();
    invalid(format!(
        "replacing characters {start}..{end} would cut through or empty the named range{} {}. Edit only the characters that change with edit_text, or give update_text the new ranges, or remove_range first",
        if cut.len() == 1 { "" } else { "s" },
        list.join(", ")
    ))
}

/// The smallest replacement that turns `old` into `new`, in whole graphemes:
/// `(start, end, inserted)` in characters of `old`.
fn smallest_edit(old: &str, new: &str) -> (u32, u32, u32) {
    use unicode_segmentation::UnicodeSegmentation;
    let (a, b): (Vec<&str>, Vec<&str>) = (old.graphemes(true).collect(), new.graphemes(true).collect());
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suffix = a[prefix..].iter().rev().zip(b[prefix..].iter().rev()).take_while(|(x, y)| x == y).count();
    let count = |g: &[&str]| g.iter().map(|s| s.chars().count() as u32).sum::<u32>();
    (count(&a[..prefix]), count(&a[..a.len() - suffix]), count(&b[prefix..b.len() - suffix]))
}

fn sort_ranges(ranges: &mut [TextRange]) {
    ranges.sort_by(|a, b| a.id.cmp(&b.id));
}

/// `live` is false during replay, which trusts what was committed and so
/// needs neither the fonts nor this build's Unicode tables.
fn validate_text(t: &Text, check: Option<&dyn AssetCheck>) -> Result<()> {
    shape::check_string(&t.text)?;
    if !(t.size_px.is_finite() && t.size_px >= 1.0 && t.size_px <= 4096.0) {
        return Err(invalid("size_px must be between 1 and 4096"));
    }
    let coord = |v: f64| v.is_finite() && v.abs() <= 1.0e6;
    if !coord(t.x) || !coord(t.y) || !coord(t.tracking_px) {
        return Err(invalid("x, y and tracking_px must be finite numbers within ±1e6"));
    }
    if t.line_height.is_some_and(|h| !(0.1..=10.0).contains(&h)) {
        return Err(invalid(format!("line_height is from one line to the next in times size_px, between 0.1 and 10; left out it is {LINE_HEIGHT}")));
    }
    if !(t.opacity >= 0.0 && t.opacity <= 1.0) {
        return Err(invalid("opacity must be between 0 and 1"));
    }
    if parse_color(&t.color).is_none() {
        return Err(invalid(format!("color must be #rrggbb, got {:?}", t.color)));
    }
    if t.fallback.len() > shape::MAX_FALLBACK {
        return Err(invalid(format!("a text layer takes at most {} fallback fonts", shape::MAX_FALLBACK)));
    }
    if t.fallback.iter().enumerate().any(|(i, f)| *f == t.font || t.fallback[..i].contains(f)) {
        return Err(invalid("fallback must not repeat a font"));
    }
    if t.ranges.len() > shape::MAX_RANGES {
        return Err(invalid(format!("a text layer takes at most {} named ranges", shape::MAX_RANGES)));
    }
    let length = t.text.chars().count() as u32;
    for (i, r) in t.ranges.iter().enumerate() {
        if !valid_id(&r.id) {
            return Err(invalid("a range id must be 1 to 64 characters of a-z, A-Z, 0-9, '-' or '_'"));
        }
        if t.ranges[..i].iter().any(|o| o.id == r.id) {
            return Err(invalid(format!("two ranges are named {:?}", r.id)));
        }
        if r.start >= r.end || r.end > length {
            return Err(invalid(format!("range {:?} is {}..{}; it must hold at least one character and end by {length}, the length of the text", r.id, r.start, r.end)));
        }
    }
    rig::check_ranges(t)?;
    crate::telling::check(t)?;
    if let Some(check) = check {
        crate::telling::check_new(t)?;
        let bounds = shape::boundaries(&t.text);
        for r in &t.ranges {
            for edge in [r.start, r.end] {
                if bounds.binary_search(&edge).is_err() {
                    return Err(invalid(format!("range {:?} would {}", r.id, splits(&t.text, &bounds, edge))));
                }
            }
        }
        for font in std::iter::once(&t.font).chain(&t.fallback) {
            if check.kind(font)? != Some(AssetKind::Font) {
                return Err(invalid(format!("font {font:?} is not an imported font asset; call asset_import first. {}", crate::captions::BUNDLED)));
            }
        }
        check.shape_text(t)?;
    }
    Ok(())
}

/// Describes an offset that falls inside a grapheme.
fn splits(text: &str, bounds: &[u32], at: u32) -> String {
    let i = bounds.partition_point(|b| *b < at);
    let (g0, g1) = (bounds[i - 1], bounds[i]);
    format!("split {:?} at character {at}: characters {g0}..{g1} are drawn as one. Use {g0} or {g1}", shape::slice(text, g0, g1))
}

fn validate_path_edit(e: &PathEdit) -> Result<()> {
    if !svg_selector(&e.path) {
        return Err(invalid(format!("{:?} is not a path id", e.path)));
    }
    if let Some(d) = &e.d {
        if d.len() > svg::MAX_PATH_DATA {
            return Err(invalid(format!("path data is {} bytes; the limit for an edit is {}", d.len(), svg::MAX_PATH_DATA)));
        }
        svg::parse_path(d).map_err(|err| invalid(err.message))?;
    }
    if let Some(fill) = &e.fill {
        if svg::parse_fill(fill).ok().map(svg::fill_text).as_deref() != Some(fill.as_str()) {
            return Err(invalid(format!("fill must be #rrggbb in lower case or none, got {fill:?}")));
        }
    }
    if e.opacity.is_some_and(|o| !(0.0..=1.0).contains(&o)) {
        return Err(invalid("opacity must be between 0 and 1"));
    }
    Ok(())
}

fn svg_selector(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
}

fn known_path(check: &dyn AssetCheck, svg: &str, path: &str) -> Result<()> {
    let ids = check.svg_paths(svg)?;
    if ids.iter().any(|id| id == path) {
        return Ok(());
    }
    let shown: Vec<&str> = ids.iter().take(24).map(String::as_str).collect();
    let more = if ids.len() > shown.len() { format!(" and {} more; layer_inspect lists them all", ids.len() - shown.len()) } else { String::new() };
    Err(invalid(format!("the SVG has no path {path:?}; its paths are {shown:?}{more}")))
}

fn validate_vector(v: &Vector, check: Option<&dyn AssetCheck>) -> Result<()> {
    let coord = |c: f64| c.is_finite() && c.abs() <= 1.0e6;
    if !coord(v.x) || !coord(v.y) {
        return Err(invalid("x and y must be finite numbers within ±1e6"));
    }
    if !(v.scale.is_finite() && v.scale > 0.0 && v.scale <= 1.0e4) {
        return Err(invalid("scale must be greater than 0 and at most 10000"));
    }
    if !(v.opacity >= 0.0 && v.opacity <= 1.0) {
        return Err(invalid("opacity must be between 0 and 1"));
    }
    for (i, e) in v.paths.iter().enumerate() {
        validate_path_edit(e)?;
        if e.is_empty() || (i > 0 && v.paths[i - 1].path >= e.path) {
            return Err(invalid("path edits must be sorted by path, one per path, each changing something"));
        }
    }
    if let Some(check) = check {
        if check.kind(&v.svg)? != Some(AssetKind::Svg) {
            return Err(invalid(format!("svg {:?} is not an imported SVG asset; call asset_import with kind svg first. A PNG, JPEG or WebP goes over video as a clip: media_import, then add_clip on a higher track", v.svg)));
        }
        for e in &v.paths {
            known_path(check, &v.svg, &e.path)?;
        }
        check.place_vector(v, 1.0).map_err(|e| invalid(e.message))?;
    }
    Ok(())
}

fn new_layer_id(state: &State, id: &Option<String>, prefix: &str, rev: i64, index_in_batch: usize, index: &Option<usize>) -> Result<(String, usize)> {
    let id = id.clone().unwrap_or_else(|| format!("{prefix}-{rev}-{index_in_batch}"));
    if !valid_id(&id) {
        return Err(invalid("id must be 1 to 64 characters of a-z, A-Z, 0-9, '-' or '_'"));
    }
    if state.layers.iter().any(|l| l.id() == id) {
        return Err(invalid(format!("a layer with id {id:?} already exists")));
    }
    let index = index.unwrap_or(state.layers.len());
    if index > state.layers.len() {
        return Err(invalid(format!("index {index} is past the top of {} layers", state.layers.len())));
    }
    Ok((id, index))
}

/// A 3D scene as it may be stored, with whether it is a large one.
fn checked_scene(state: &State, mut new: crate::solid::Space, old: &crate::solid::Space, check: Option<&dyn AssetCheck>) -> Result<crate::solid::Space> {
    new.valid()?;
    if let Some(check) = check {
        for (name, part) in &new.parts {
            for (hash, kind) in part.files() {
                if check.kind(hash)? != Some(kind) {
                    return Err(invalid(format!("part {name:?}: {hash:?} is not an imported file of kind {}; call asset_import with that kind first", format!("{kind:?}").to_lowercase())));
                }
            }
        }
        let mut pixels = 0;
        for (name, video) in new.videos() {
            let said = |m: String| invalid(format!("part {name:?}: {m}"));
            if state.timeline.is_none() {
                return Err(said("a video needs a timeline, and this project has none. Create the project with frame_rate".into()));
            }
            let media = check.media(&video.media)?.ok_or_else(|| said(format!("media {:?} is not imported; call media_import with the file first", video.media)))?;
            let of = media.video.as_ref().ok_or_else(|| said(format!("{:?} has no picture", media.name)))?;
            if of.still.is_some() {
                return Err(said(format!("{:?} is a picture: import it with asset_import, kind image, and give it as picture", media.name)));
            }
            if video.from >= of.end {
                return Err(said(format!("video.from is {} s, and {:?} ends at {} s", video.from, media.name, of.end)));
            }
            pixels += of.width as u64 * of.height as u64;
        }
        crate::solid::videos_fit(new.videos().count(), pixels)?;
        crate::unwritten::words(old, &new, |font, word| check.missing_glyphs(font, word))?;
        let past = check.lay_scene(&new)?;
        (new.large, new.more_pictures) = (past.large, past.more_pictures);
    }
    Ok(new)
}

/// What a motion needs of the project and of the kind of layer it is put on.
fn validate_motion(state: &State, motion: &Option<Motion>, kind: LayerKind) -> Result<()> {
    let Some(m) = motion else { return Ok(()) };
    if state.timeline.is_none() {
        return Err(invalid("motion needs time: this project has no timeline. Create the project with frame_rate"));
    }
    rig::validate(m, kind)
}

/// The time of its own and the place a layer is added with.
fn staged(state: &State, (start, start_on): (Time, &Option<Tie>), (duration, end_on): (Option<Time>, &Option<Tie>), below_track: Option<u32>, group: &Option<String>) -> Result<Staging> {
    let staging = Staging { start, start_on: start_on.clone(), duration, end_on: end_on.clone(), below_track, group: group.clone(), ..Default::default() };
    if (staging.timed() || below_track.is_some()) && state.timeline.is_none() {
        return Err(invalid("a layer's start, duration and below_track need a timeline, and this project has none. Create the project with frame_rate"));
    }
    Ok(staging)
}

/// The distance of its lines as it is stored: said whenever there is more than one, also where it is the usual one.
/// An engine that knows no lines takes a stored state for its own if every field in it is known to it, and only
/// finds out when it draws the text. So a field it doesn't know is there with every break.
fn lines_apart(text: &str, given: Option<f64>) -> Option<f64> {
    if text.contains('\n') { given.or(Some(LINE_HEIGHT)) } else { given.filter(|h| *h != LINE_HEIGHT) }
}

fn add_text_op(t: &Text, index: usize) -> Op {
    Op::AddText {
        number: t.number,
        word_times: t.word_times.clone(),
        id: Some(t.id.clone()),
        index: Some(index),
        text: t.text.clone(),
        font: t.font.clone(),
        fallback: t.fallback.clone(),
        size_px: t.size_px,
        x: t.x,
        y: t.y,
        align: t.align,
        direction: t.direction,
        color: t.color.clone(),
        opacity: t.opacity,
        tracking_px: t.tracking_px,
        line_height: t.line_height,
        ranges: t.ranges.clone(),
        motion: t.motion.clone(),
        start: t.staging.start,
        start_on: t.staging.start_on.clone(),
        duration: t.staging.duration,
        end_on: t.staging.end_on.clone(),
        below_track: t.staging.below_track,
        group: t.staging.group.clone(),
    }
}

fn add_vector_op(v: &Vector, index: usize) -> Op {
    Op::AddVector { id: Some(v.id.clone()), index: Some(index), svg: v.svg.clone(), path: None, fill: None, effect: None, params: None, follow: None, x: v.x, y: v.y, scale: v.scale, opacity: v.opacity, paths: v.paths.clone(), motion: v.motion.clone(), start: v.staging.start, start_on: v.staging.start_on.clone(), duration: v.staging.duration, end_on: v.staging.end_on.clone(), below_track: v.staging.below_track, group: v.staging.group.clone() }
}

pub const MAX_TRACK: u32 = 63;

fn timeline(state: &mut State) -> Result<&mut Timeline> {
    state.timeline.as_mut().ok_or_else(|| invalid("this project has no timeline; create a project with frame_rate to place clips"))
}

fn find_clip(tl: &Timeline, id: &str) -> Result<usize> {
    tl.clips.iter().position(|c| c.id == id).ok_or_else(|| invalid(format!("no clip with id {id:?}")))
}

/// The source time of a clip `by` seconds after its start, where a trim or a
/// cut begins it. A picture's own clock goes on too, `live`; replayed, it is
/// what was `stored`, and older engines, which stored nothing, began it again.
fn clock_at(was: &Clip, by: Time, stored: Option<Time>, live: bool) -> Result<Time> {
    match was.still && !live {
        true => Ok(stored.unwrap_or(Time::ZERO)),
        false => was.source_at(by),
    }
}

/// Structural rules, then the canonical order. Pure: replay runs it too.
pub(crate) fn place_clip(tl: &mut Timeline, clip: Clip) -> Result<()> {
    if clip.start.is_negative() || clip.source_in.is_negative() && !clip.still {
        return Err(invalid("start and source_in must not be negative"));
    }
    if !clip.duration.is_positive() {
        return Err(invalid("duration must be greater than zero"));
    }
    if clip.track > MAX_TRACK {
        return Err(invalid(format!("track must be between 0 and {MAX_TRACK}")));
    }
    let end = clip.start.plus(clip.duration)?;
    crate::speed::check(&clip)?;
    if clip.source_at(clip.duration)?.is_negative() && clip.backwards() {
        return Err(invalid(format!("clip {:?} plays backwards from {} s of its source and would be past its beginning: it can last at most {} s", clip.id, clip.source_in, clip.source_in.over(Time::ZERO.minus(clip.pace())?)?)));
    }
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

fn valid_gain(clip: &Clip, g: &Gain) -> Result<()> {
    if clip.stream != Stream::Audio {
        return Err(invalid(format!("clip {:?} is a video clip; a level change needs an audio clip", clip.id)));
    }
    if !valid_id(&g.id) {
        return Err(invalid("a gain id must be 1 to 64 characters of a-z, A-Z, 0-9, '-' or '_'"));
    }
    if !g.gain_db.is_finite() || g.gain_db < GAIN_DB.0 || g.gain_db > GAIN_DB.1 {
        return Err(invalid(format!("gain_db must be between {} and {}", GAIN_DB.0, GAIN_DB.1)));
    }
    if g.offset.is_negative() || !g.duration.is_positive() {
        return Err(invalid(format!("gain {:?} must start inside clip {:?} and last longer than zero", g.id, clip.id)));
    }
    let end = g.offset.plus(g.duration)?;
    if end > clip.duration {
        return Err(invalid(format!("gain {:?} would cover {} .. {} s of clip {:?}, which is {} s long", g.id, g.offset, end, clip.id, clip.duration)));
    }
    if g.cut_before.is_negative() || g.cut_after.is_negative() {
        return Err(invalid(format!("cut_before and cut_after of gain {:?} cannot be negative", g.id)));
    }
    if g.ramp.is_zero() && !(g.cut_before.is_zero() && g.cut_after.is_zero()) {
        return Err(invalid(format!("gain {:?} has no ramp, so it has no cut_before or cut_after: a level change without a ramp is the same in every part", g.id)));
    }
    let whole = g.cut_before.plus(g.duration)?.plus(g.cut_after)?;
    if g.ramp.is_negative() || g.ramp.plus(g.ramp)? > whole {
        return Err(invalid(format!("the two ramps of gain {:?} ({} s each) must fit inside its {} s", g.id, g.ramp, whole)));
    }
    Ok(())
}

/// What is set on an audio track, or what a track with nothing set has.
pub(crate) fn audio_track(tl: &Timeline, track: u32) -> AudioTrack {
    tl.audio_tracks.iter().find(|t| t.track == track).cloned().unwrap_or(AudioTrack { track, role: Role::Audio, muted: false, solo: false, gain_db: 0.0, duck: None, locked: false })
}

/// Store what is set on an audio track. A track with nothing set has no entry.
pub(crate) fn put_audio_track(tl: &mut Timeline, after: AudioTrack) {
    tl.audio_tracks.retain(|t| t.track != after.track);
    if after != audio_track(tl, after.track) {
        tl.audio_tracks.push(after);
        tl.audio_tracks.sort_by_key(|t| t.track);
    }
}

/// A duck as it is stored: its roles in order, each once.
fn valid_duck(mut d: Duck) -> Result<Duck> {
    d.by.sort();
    d.by.dedup();
    if d.by.is_empty() {
        return Err(invalid("set_duck needs at least one role in by: the track ducks under the clips of tracks with those roles. Give tracks a role with set_track"));
    }
    if !d.depth_db.is_finite() || d.depth_db >= 0.0 || d.depth_db < GAIN_DB.0 {
        return Err(invalid(format!("depth_db must be below 0 and no lower than {}; it is how far the track goes down", GAIN_DB.0)));
    }
    if [d.attack, d.recovery].iter().any(|t| *t < Time::ZERO || *t > Time::int(MAX_DUCK_RAMP)) {
        return Err(invalid(format!("attack and recovery must be between 0 and {MAX_DUCK_RAMP} seconds")));
    }
    Ok(d)
}

/// A transform is kept only when it changes something, on a video clip,
/// within the limits. `NONE` is never stored: the clip has no transform.
fn valid_transform(clip: &Clip) -> Result<()> {
    crate::shutter::valid(clip.shutter)?;
    if clip.shutter.is_some() && clip.stream != Stream::Video {
        return Err(invalid(format!("clip {:?} is an audio clip; motion blur needs a video clip", clip.id)));
    }
    match clip.framing {
        None => {}
        Some(_) if clip.stream != Stream::Video => return Err(invalid(format!("clip {:?} is an audio clip; framing needs a video clip", clip.id))),
        Some(Framing::Stretch) => return Err(invalid(format!("the framing of clip {:?} is stretch, which is what a clip has without one; leave it out", clip.id))),
        Some(_) => {}
    }
    let Some(t) = &clip.transform else { return Ok(()) };
    if clip.stream != Stream::Video {
        return Err(invalid(format!("clip {:?} is an audio clip; a transform needs a video clip", clip.id)));
    }
    if *t == Transform::NONE {
        return Err(invalid(format!("the transform of clip {:?} changes nothing; leave it out", clip.id)));
    }
    let within = |name: &str, v: f64, lo: f64, hi: f64| if v.is_finite() && (lo..=hi).contains(&v) { Ok(()) } else { Err(invalid(format!("{name} must be from {lo} to {hi}, not {v}"))) };
    within("x", t.x, -MAX_OFFSET, MAX_OFFSET)?;
    within("y", t.y, -MAX_OFFSET, MAX_OFFSET)?;
    within("scale", t.scale, MIN_SCALE, MAX_SCALE)?;
    within("rotation", t.rotation, -MAX_ROTATION, MAX_ROTATION)?;
    within("opacity", t.opacity, 0.0, 1.0)
}

/// A lane as a request names it, checked against the clip: an effect lane
/// names an effect of the clip and its parameter, a transform lane neither.
/// An audio clip has the lane of its level and no other.
fn lane_of(c: &Clip, property: Animated, effect: &Option<String>, param: &Option<EffectParam>) -> Result<(Animated, Option<String>, Option<EffectParam>)> {
    match (c.stream, property == Animated::Gain) {
        (Stream::Audio, true) | (Stream::Video, false) => {}
        (Stream::Audio, false) if property == Animated::Effect => {}
        (Stream::Audio, false) => return Err(invalid(format!("clip {:?} is an audio clip: its keys set its level, property gain, in decibels, or the amount of one of its effects, property effect", c.id))),
        (Stream::Video, true) => return Err(invalid(format!("clip {:?} is a video clip and has no level: put the gain keys on the clip of its sound", c.id))),
    }
    match (property, effect, param) {
        (Animated::Effect, Some(id), Some(param)) => {
            if !c.effects.iter().any(|e| &e.id == id) {
                return Err(invalid(format!("clip {:?} has no effect {id:?}", c.id)));
            }
            Ok((property, Some(id.clone()), Some(*param)))
        }
        (Animated::Mask, effect, param) => Ok((property, None, Some(mask::check_lane(c, effect, *param)?))),
        (Animated::Effect, ..) => Err(invalid("an effect lane needs effect (the effect's id) and param")),
        (_, None, None) => Ok((property, None, None)),
        _ => Err(invalid(format!("effect and param name an effect's lane; leave them out for {property:?}").to_lowercase())),
    }
}

fn find_lane(c: &Clip, lane: &(Animated, Option<String>, Option<EffectParam>)) -> Option<usize> {
    c.keyframes.iter().position(|l| (l.property, &l.effect, l.param) == (lane.0, &lane.1, lane.2))
}

/// A key's value as it may be stored: of the lane's form, in the range its
/// property's static value takes, negative zero made zero.
pub(crate) fn valid_key_value(property: Animated, param: Option<EffectParam>, value: KeyValue) -> Result<KeyValue> {
    if let (Animated::Mask, Some(param)) = (property, param) {
        return mask::valid_value(param, value);
    }
    let within = |name: &str, v: f64, lo: f64, hi: f64| if v.is_finite() && (lo..=hi).contains(&v) { Ok(v + 0.0) } else { Err(invalid(format!("a {name} key must be from {lo} to {hi}, not {v}"))) };
    Ok(match (property, value) {
        (Animated::Position, KeyValue::Point { x, y }) => KeyValue::Point { x: within("position x", x, -MAX_OFFSET, MAX_OFFSET)?, y: within("position y", y, -MAX_OFFSET, MAX_OFFSET)? },
        (Animated::Position, _) => return Err(invalid("a position key is a point: { \"x\": .., \"y\": .. }")),
        // The effect says what range its parameter takes: see `stored::well_formed` and `stored::checked`.
        (Animated::Effect, KeyValue::Number(v)) => KeyValue::Number(within("effect", v, f64::MIN, f64::MAX)?),
        (Animated::Effect, KeyValue::Point { x, y }) => KeyValue::Point { x: within("effect x", x, f64::MIN, f64::MAX)?, y: within("effect y", y, f64::MIN, f64::MAX)? },
        (Animated::Effect, KeyValue::Color(c)) => KeyValue::Color(c),
        (Animated::Color | Animated::Fill | Animated::Stroke, _) => return Err(invalid("a clip has no colour of its own: keys of property color are for a text layer, of fill and stroke for a drawing")),
        (Animated::Trim | Animated::Shape | Animated::Pose, _) | (_, KeyValue::Name(_)) => return Err(invalid("trim, shape and pose are of a part of a vector layer: name layer and part")),
        (_, KeyValue::Point { .. } | KeyValue::Color(_) | KeyValue::Space(_)) => return Err(invalid(format!("a {} key is a number", format!("{property:?}").to_lowercase()))),
        (Animated::Scale, KeyValue::Number(v)) => KeyValue::Number(within("scale", v, MIN_SCALE, MAX_SCALE)?),
        (Animated::Rotation, KeyValue::Number(v)) => KeyValue::Number(within("rotation", v, -MAX_ROTATION, MAX_ROTATION)?),
        (Animated::Opacity, KeyValue::Number(v)) => KeyValue::Number(within("opacity", v, 0.0, 1.0)?),
        (Animated::Gain, KeyValue::Number(v)) => KeyValue::Number(within("gain", v, GAIN_DB.0, GAIN_DB.1)?),
        (Animated::Mask, _) => return Err(invalid("a mask lane needs param")),
        (Animated::Scene, _) => return Err(invalid("a clip is no 3D scene: keys of property scene are for a layer made with set_scene")),
        (Animated::Number, _) => return Err(invalid("a clip has no number to count: keys of property number are for a text layer with number")),
    })
}

/// A value of a lane of keys brought into the range [`valid_key_value`] and the effect's file hold it to.
pub(crate) fn held_key_value(c: &Clip, lane: &Keyframes, value: KeyValue, check: &dyn AssetCheck) -> Result<KeyValue> {
    let (lo, hi) = match (lane.property, lane.param) {
        (Animated::Effect, _) => return on_stream(c.stream, check, |check| stored::held_key(&c.effects, lane, value, check)),
        (Animated::Mask, Some(param)) => mask::range(param)?,
        (Animated::Position, _) => (-MAX_OFFSET, MAX_OFFSET),
        (Animated::Scale, _) => (MIN_SCALE, MAX_SCALE),
        (Animated::Rotation, _) => (-MAX_ROTATION, MAX_ROTATION),
        (Animated::Opacity, _) => (0.0, 1.0),
        (Animated::Gain, _) => GAIN_DB,
        (Animated::Mask, None) | (Animated::Number | Animated::Scene | Animated::Trim | Animated::Shape | Animated::Pose | Animated::Color | Animated::Fill | Animated::Stroke, _) => return Ok(value),
    };
    Ok(match value {
        KeyValue::Number(v) => KeyValue::Number(v.clamp(lo, hi) + 0.0),
        KeyValue::Point { x, y } => KeyValue::Point { x: x.clamp(lo, hi) + 0.0, y: y.clamp(lo, hi) + 0.0 },
        color => color,
    })
}

/// Lanes in one order: by property, and effect lanes as their effects are stacked.
fn sort_lanes(c: &mut Clip) {
    stored::sort_lanes(&c.effects, &mut c.keyframes);
}

/// Lanes put in order and checked, after something else about the clip changed.
pub(crate) fn settle_lanes(c: &mut Clip) -> Result<()> {
    sort_lanes(c);
    valid_keyframes(c)?;
    valid_effects(c)
}

/// A clip's keys as they may be stored.
fn valid_keyframes(c: &Clip) -> Result<()> {
    if c.keyframes.is_empty() {
        return Ok(());
    }
    let mut total = 0;
    for (i, lane) in c.keyframes.iter().enumerate() {
        let name = lane_of(c, lane.property, &lane.effect, &lane.param)?;
        if find_lane(c, &name) != Some(i) {
            return Err(invalid(format!("clip {:?} has two lanes for one property", c.id)));
        }
        if lane.keys.is_empty() {
            return Err(invalid(format!("clip {:?} has a lane with no keys; leave it out", c.id)));
        }
        for (j, k) in lane.keys.iter().enumerate() {
            valid_ease(k.ease)?;
            if valid_key_value(lane.property, lane.param, k.value)? != k.value {
                return Err(invalid("a key's value has a negative zero; write it as zero"));
            }
            if j > 0 && lane.keys[j - 1].at >= k.at {
                return Err(invalid(format!("the keys of a lane of clip {:?} must be in order of time, never two at one time", c.id)));
            }
        }
        total += lane.keys.len();
    }
    if total > MAX_KEYS {
        return Err(invalid(format!("a clip holds at most {MAX_KEYS} keys")));
    }
    Ok(())
}

/// Longest time from a clip's start a key may be asked for, either way, in
/// seconds, and the finest fraction of a second: so that the arithmetic
/// between any key and any frame stays exact.
const KEY_TIME_LIMIT: i64 = 1_000_000;

/// A key time an edit asks for: within [`KEY_TIME_LIMIT`] seconds of the clip's
/// start, as a fraction with a denominator of at most [`KEY_TIME_LIMIT`].
pub(crate) fn valid_key_time(at: Time) -> Result<()> {
    if at.num().unsigned_abs() > (KEY_TIME_LIMIT as u64).saturating_mul(at.den() as u64) || at.den() > KEY_TIME_LIMIT {
        return Err(invalid(format!("a key time must be within {KEY_TIME_LIMIT} s of the start of its clip or layer, as a fraction whose denominator is at most {KEY_TIME_LIMIT}; {at} s is not")));
    }
    Ok(())
}

/// Every key of a clip moved by `by` seconds of the clip.
fn shift_keys(c: &mut Clip, by: Time) -> Result<()> {
    for k in c.keyframes.iter_mut().flat_map(|l| l.keys.iter_mut()) {
        k.at = k.at.plus(by)?;
    }
    Ok(())
}

/// A clip's effects as they may be stored: on a video clip, with ids that
/// are well formed and differ, and values in range.
fn valid_effects(clip: &Clip) -> Result<()> {
    if clip.effects.is_empty() {
        return Ok(());
    }
    if clip.stream == Stream::Audio {
        crate::sounds::shape::valid(clip)?;
    }
    stored::valid(&format!("clip {:?}", clip.id), &clip.effects, &clip.keyframes)
}

/// A level of a track or of the whole mix, inside [`GAIN_DB`], with negative
/// zero made zero so one level has one stored form.
pub(crate) fn valid_level(db: f64) -> Result<f64> {
    if !db.is_finite() || db < GAIN_DB.0 || db > GAIN_DB.1 {
        return Err(invalid(format!("gain_db must be between {} and {}", GAIN_DB.0, GAIN_DB.1)));
    }
    Ok(db + 0.0)
}

/// The level of a whole clip: an audio clip's alone, inside [`GAIN_DB`].
/// Negative zero becomes zero, so one level has one stored form.
fn valid_clip_gain(clip: &mut Clip) -> Result<()> {
    if !clip.gain_db.is_finite() || clip.gain_db < GAIN_DB.0 || clip.gain_db > GAIN_DB.1 {
        return Err(invalid(format!("gain_db must be between {} and {}", GAIN_DB.0, GAIN_DB.1)));
    }
    clip.gain_db += 0.0;
    if clip.gain_db != 0.0 && clip.stream != Stream::Audio {
        return Err(invalid(format!("clip {:?} is a video clip; a level needs an audio clip", clip.id)));
    }
    Ok(())
}

fn valid_fades(clip: &Clip) -> Result<()> {
    if clip.fade_in.is_zero() && clip.fade_out.is_zero() {
        return Ok(());
    }
    if clip.stream != Stream::Audio {
        return Err(invalid(format!("clip {:?} is a video clip; a fade needs an audio clip", clip.id)));
    }
    if clip.fade_in.is_negative() || clip.fade_out.is_negative() {
        return Err(invalid("fade_in and fade_out must not be negative"));
    }
    if clip.fade_in.plus(clip.fade_out)? > clip.duration {
        return Err(invalid(format!("the fades of clip {:?} ({} s in, {} s out) must fit inside its {} s", clip.id, clip.fade_in, clip.fade_out, clip.duration)));
    }
    Ok(())
}

/// Fades and level changes of a clip that got shorter at its end, kept inside it.
fn fit_to_end(clip: &mut Clip) -> Result<()> {
    clip.gains.retain(|g| g.offset < clip.duration);
    for g in &mut clip.gains {
        if g.offset.plus(g.duration)? > clip.duration {
            (g.duration, g.cut_after) = (clip.duration.minus(g.offset)?, Time::ZERO);
            let half = g.cut_before.plus(g.duration)?.over(Time::int(2))?;
            g.ramp = g.ramp.min(half);
        }
    }
    clip.fade_out = clip.fade_out.min(clip.duration);
    clip.fade_in = clip.fade_in.min(clip.duration.minus(clip.fade_out)?);
    Ok(())
}

/// Validates every level change of a clip and puts them in order.
/// The op that puts level change `g` back on `clip` as it is: set_gain for
/// a whole change, restore_gain for part of a divided one.
fn set_gain_op(clip: &str, g: Gain) -> Op {
    if g.cut_before.is_zero() && g.cut_after.is_zero() {
        Op::SetGain { clip: clip.to_string(), id: Some(g.id), start: None, end: None, offset: Some(g.offset), duration: Some(g.duration), gain_db: g.gain_db, ramp: g.ramp }
    } else {
        Op::RestoreGain { clip: clip.to_string(), gain: g }
    }
}

fn place_gains(clip: &mut Clip) -> Result<()> {
    if clip.gains.len() > MAX_GAINS {
        return Err(invalid(format!("a clip holds at most {MAX_GAINS} level changes")));
    }
    for g in &clip.gains {
        valid_gain(clip, g)?;
    }
    clip.gains.sort_by(|a, b| (a.offset, &a.id).cmp(&(b.offset, &b.id)));
    if let Some(twice) = clip.gains.iter().find(|g| clip.gains.iter().filter(|o| o.id == g.id).count() > 1) {
        return Err(invalid(format!("clip {:?} already has a gain with id {:?}", clip.id, twice.id)));
    }
    for pair in clip.gains.windows(2) {
        let end = pair[0].offset.plus(pair[0].duration)?;
        if pair[1].offset < end {
            return Err(invalid(format!(
                "gain {:?} ({} .. {} s of the clip) would overlap gain {:?}, which starts at {} s; change that one, or choose an interval that does not meet it",
                pair[0].id, pair[0].offset, end, pair[1].id, pair[1].offset
            )));
        }
    }
    Ok(())
}

/// Refuse what stands for a made sound where a file is asked for: the clip would not know what it was made of.
pub(crate) fn no_recipe(media: &MediaInfo) -> Result<()> {
    if crate::sounds::file::made(media) {
        return Err(invalid(format!("that is the sound {:?} made by set_sound, and no file: set_sound with a new id makes another", media.name)));
    }
    Ok(())
}

/// A clip that names the sound it was made of plays that one, with those values: whole clips can
/// come from anybody, and `set_sound` goes on from what is said here.
fn says_what_it_plays(clip: &mut Clip, check: &dyn AssetCheck) -> Result<()> {
    let Some(sound) = &clip.sound else { return Ok(()) };
    if clip.stream != Stream::Audio {
        return Err(invalid(format!("clip {:?} is a video clip and names the sound {:?}; only an audio clip can be made by set_sound", clip.id, sound.name)));
    }
    let mut ready = check.sound(&sound.name, Some(&sound.hash), &Default::default(), &sound.params)?;
    if ready.media.hash != clip.media {
        return Err(invalid(format!("clip {:?} names the sound {:?} and does not play it with these values: change it with set_sound, or leave sound out for a file", clip.id, sound.name)));
    }
    (ready.made.point, ready.made.start_on) = (sound.point.clone(), sound.start_on.clone());
    // Refused when there is no such point.
    ready.point()?;
    clip.sound = Some(ready.made);
    Ok(())
}

/// Rules that need the media index. Skipped during replay. Fills in the
/// clip's resampler: the engine's own when the source is at another rate.
/// A clip marked `clear` stays so only where its media has transparency, and
/// whether it is `still` is what its media says.
fn check_media(tl: &Timeline, clip: &mut Clip, check: &dyn AssetCheck) -> Result<()> {
    let clear = std::mem::take(&mut clip.clear);
    clip.still = false;
    // Whether there is such a scene is asked when the edit is done: it may be made in the same one.
    if clip.sequence().is_some() {
        clip.clear = clip.stream == Stream::Video;
        clip.resampler = None;
        return Ok(());
    }
    says_what_it_plays(clip, check)?;
    let Some(media) = check.media(&clip.media)? else {
        let asset = check.kind(&clip.media)?.map(|_| "that is an asset, and a clip plays media: ").unwrap_or_default();
        return Err(invalid(format!("media {:?} is not imported; {asset}call media_import with the file first, a video, a sound or a picture", clip.media)));
    };
    if clip.sound.is_none() {
        no_recipe(&media)?;
    }
    let source_end = clip.source_at(clip.duration)?;
    let mut needs = None;
    let (what, end) = match clip.stream {
        Stream::Video => {
            let v = media.video.as_ref().ok_or_else(|| invalid(format!("{:?} has no video stream", media.name)))?;
            if v.still.is_some() {
                // The same picture at every time: as long as it is wanted.
                clip.still = true;
                clip.resampler = None;
                return Ok(());
            }
            clip.clear = clear && v.clear == Some(true);
            ("video", v.end)
        }
        Stream::Audio => {
            let a = media.audio.as_ref().ok_or_else(|| invalid(format!("{:?} has no audio stream", media.name)))?;
            if a.channels > 2 {
                return Err(invalid(format!(
                    "{:?} has {} audio channels and only mono and stereo can be placed; there is no downmix, so make a stereo copy of the file and import that",
                    media.name, a.channels
                )));
            }
            let (low, high) = crate::resample::RATES;
            if a.sample_rate != tl.audio_rate && !(low..=high).contains(&a.sample_rate) {
                return Err(invalid(format!(
                    "{:?} has {} Hz audio and the timeline is {} Hz; only sound between {low} and {high} Hz can be resampled",
                    media.name, a.sample_rate, tl.audio_rate
                )));
            }
            needs = crate::ramp::resampler(clip, a.sample_rate, tl.audio_rate).map(String::from);
            ("audio", a.end)
        }
    };
    if clip.backwards() {
        if clip.source_in > end {
            return Err(invalid(format!("clip {:?} would play backwards from {} s, and the {what} of {:?} ends at {end} s ({:.6}): it can start no earlier than {} s", clip.id, clip.source_in, media.name, end.as_f64(), clip.shows_at(end)?)));
        }
    } else if clip.source_in >= end {
        return Err(invalid(format!("source_in is {} s and the {what} of {:?} ends at {end} s ({:.6}): it must begin before that", clip.source_in, media.name, end.as_f64())));
    }
    if source_end > end && !clip.backwards() {
        return Err(invalid(format!(
            "source_in + duration is {source_end} s but the {what} of {:?} ends at {end} s ({:.6}); shorten the clip to at most {} s",
            media.name,
            end.as_f64(),
            clip.shows_at(end)?.minus(clip.start)?
        )));
    }
    match (&clip.resampler, &needs) {
        (Some(given), Some(ours)) if given != ours => {
            return Err(invalid(format!("the clip names the resampler {given:?} and this engine resamples with {ours:?}; leave resampler out")));
        }
        (Some(given), None) => return Err(invalid(format!("the clip names the resampler {given:?} and nothing about it is resampled; leave resampler out"))),
        _ => clip.resampler = needs,
    }
    Ok(())
}

/// A clip that is given whole, checked as an edit of each of its parts would be.
fn whole_clip(tl: &Timeline, clip: &Clip, check: Option<&dyn AssetCheck>) -> Result<Clip> {
    let mut clip = clip.clone();
    groups::check_path(clip.group.as_deref())?;
    place_gains(&mut clip)?;
    valid_fades(&clip)?;
    valid_clip_gain(&mut clip)?;
    valid_transform(&clip)?;
    valid_effects(&clip)?;
    mask::check_clip(&clip, check)?;
    valid_keyframes(&clip)?;
    if let Some(check) = check {
        clip.keyframes.iter().flat_map(|l| &l.keys).try_for_each(|k| valid_key_time(k.at))?;
        check_media(tl, &mut clip, check)?;
        on_stream(clip.stream, check, |check| stored::checked(&clip.effects, &clip.keyframes, check))?;
        mask::settle(&mut clip);
    }
    Ok(clip)
}

/// `replace_clips`: put clips in the place of those with the same ids, all at
/// once, so that what meets at a cut still does.
fn replace_clips(tl: &mut Timeline, clips: &[Clip], check: Option<&dyn AssetCheck>) -> Result<(Op, Op)> {
    let (mut was, mut now) = (Vec::new(), Vec::new());
    for c in clips {
        let i = find_clip(tl, &c.id)?;
        now.push(whole_clip(tl, c, check)?);
        was.push(tl.clips.remove(i));
    }
    if now == was {
        return Err(invalid("replace_clips changes nothing"));
    }
    for c in &now {
        place_clip(tl, c.clone())?;
    }
    Ok((Op::ReplaceClips { clips: now }, Op::ReplaceClips { clips: was }))
}

/// Apply `op` to `state`. Returns the stored form and the operation that
/// undoes it. `rev` and `index_in_batch` name engine-assigned ids. On error
/// `state` may be partly changed; callers work on a copy.
pub fn apply(state: &mut State, op: &Op, rev: i64, index_in_batch: usize, check: Option<&dyn AssetCheck>) -> Result<(Op, Op)> {
    match check {
        Some(check) => {
            let done = apply_new(state, op, rev, index_in_batch, check, &mut locks::Held::default())?;
            crate::captions::apart(state)?;
            crate::footage::settled(state)?;
            Ok(done)
        }
        None => apply_whole(state, op, rev, index_in_batch, None),
    }
}

/// [`apply`] for one op of a new edit, the only kind that meets a lock. The
/// ops of one batch share `held`, which knows what is locked as they go. When
/// all are done the edit is held to [`apart`](crate::captions::apart).
pub fn apply_new(state: &mut State, op: &Op, rev: i64, index_in_batch: usize, check: &dyn AssetCheck, held: &mut locks::Held) -> Result<(Op, Op)> {
    held.see(state);
    let done = apply_whole(state, op, rev, index_in_batch, Some(check))?;
    groups::judge(state, &done.0, check)?;
    // Judged now, when transitions have followed their clips.
    held.check(op, state)?;
    Ok(done)
}

fn apply_whole(state: &mut State, op: &Op, rev: i64, index_in_batch: usize, check: Option<&dyn AssetCheck>) -> Result<(Op, Op)> {
    // The whole state at once, transitions too. The store holds it to the hash of the revision it names.
    if let Op::RestoreState { patch, .. } = op {
        if check.is_some() {
            return Err(invalid("restore_state is what the engine stores; use edit_undo with to"));
        }
        let was = std::mem::replace(state, crate::history::patched(state, patch)?);
        let back = crate::history::between(state, &was).ok_or_else(|| invalid("restore_state changes nothing"))?;
        // The store names the revision before it when it keeps this.
        return Ok((op.clone(), Op::RestoreState { revision: rev, branch: None, patch: Box::new(back) }));
    }
    if let Some(done) = crate::sequence::apply(state, op, rev, index_in_batch, check)? {
        return Ok(done);
    }
    let before = state.timeline.as_ref().map(|t| t.transitions.clone()).unwrap_or_default();
    let (stored, inverse) = apply_one(state, op, rev, index_in_batch, check)?;
    staging::count_keys(state);
    let inverse = staging::lighter(state, inverse);
    if let (Some(check), Some(clip)) = (check, sets_effects(op)) {
        // Every value is one its effect file takes. Replay trusts what was stored.
        let tl = timeline(state)?;
        let c = &tl.clips[find_clip(tl, clip)?];
        on_stream(c.stream, check, |check| stored::checked(&c.effects, &c.keyframes, check))?;
    }
    if before.is_empty() || matches!(op, Op::AddTransition { .. } | Op::UpdateTransition { .. } | Op::RemoveTransition { .. } | Op::RestoreTransitions { .. }) {
        return Ok((stored, inverse));
    }
    // Whatever the edit did to the clips, the transitions follow: a transition
    // whose clips no longer meet goes, a side that no longer fits is shortened.
    let tl = timeline(state)?;
    reconcile_transitions(tl)?;
    if tl.transitions == before {
        return Ok((stored, inverse));
    }
    Ok((stored, Op::RestoreTransitions { transitions: before, then: Box::new(inverse) }))
}

/// The clip whose effects or their keys an op sets, if it does.
fn sets_effects(op: &Op) -> Option<&str> {
    match op {
        // Those of a layer name no clip; `staging` checks them.
        Op::AddEffect { clip, .. } | Op::UpdateEffect { clip, .. } | Op::SetKeyframe { clip, .. } | Op::SetKeyframes { clip, .. } => clip.as_deref(),
        Op::RestoreClip { clip } => Some(&clip.id),
        _ => None,
    }
}

/// The notes a commit gives for what an edit did to the transitions.
pub fn transition_notes(before: &[Transition], after: &[Transition]) -> Vec<String> {
    let mut notes = Vec::new();
    for t in before {
        match after.iter().find(|u| u.id == t.id) {
            None => notes.push(format!("transition {:?} between clips {:?} and {:?} was removed: they no longer meet at a cut", t.id, t.from, t.to)),
            Some(u) if (u.before, u.after) != (t.before, t.after) => notes.push(format!("transition {:?} was shortened to {} s before and {} s after its cut, to fit its clips", t.id, u.before, u.after)),
            Some(_) => {}
        }
    }
    notes
}

fn find_transition(tl: &Timeline, id: &str) -> Result<usize> {
    tl.transitions.iter().position(|t| t.id == id).ok_or_else(|| invalid(format!("no transition with id {id:?}")))
}

/// The cut a transition is on, and the two clips that meet there, when they do.
fn cut_of<'a>(tl: &'a Timeline, t: &Transition) -> Option<(Time, &'a Clip, &'a Clip)> {
    let from = tl.clips.iter().find(|c| c.id == t.from)?;
    let to = tl.clips.iter().find(|c| c.id == t.to)?;
    let cut = from.start.plus(from.duration).ok()?;
    (from.stream == Stream::Video && to.stream == Stream::Video && from.track == to.track && cut == to.start).then_some((cut, from, to))
}

/// Transitions as they may be stored: on cuts, one to a cut, sides that fit
/// their clips, and two on one clip never overlapping.
fn valid_transitions(tl: &Timeline) -> Result<()> {
    for (i, t) in tl.transitions.iter().enumerate() {
        if !valid_id(&t.id) {
            return Err(invalid("a transition id must be 1 to 64 characters of a-z, A-Z, 0-9, '-' or '_'"));
        }
        if tl.transitions[..i].iter().any(|u| u.id == t.id) {
            return Err(invalid(format!("a transition with id {:?} already exists", t.id)));
        }
        stored::valid_transition(t)?;
        let (_, from, to) = cut_of(tl, t).ok_or_else(|| invalid(format!("clips {:?} and {:?} do not meet at a cut: a transition needs two video clips on one track, the first ending exactly where the second starts", t.from, t.to)))?;
        if tl.transitions[..i].iter().any(|u| u.from == t.from || u.to == t.to) {
            return Err(invalid(format!("the cut between {:?} and {:?} already has a transition", t.from, t.to)));
        }
        if t.before.is_negative() || t.after.is_negative() || (t.before.is_zero() && t.after.is_zero()) {
            return Err(invalid("before and after are seconds, neither negative and not both 0"));
        }
        if t.before > from.duration {
            return Err(invalid(format!("before ({} s) is longer than clip {:?} ({} s)", t.before, from.id, from.duration)));
        }
        if t.after > to.duration {
            return Err(invalid(format!("after ({} s) is longer than clip {:?} ({} s)", t.after, to.id, to.duration)));
        }
    }
    for c in &tl.clips {
        let into = tl.transitions.iter().find(|t| t.to == c.id).map_or(Time::ZERO, |t| t.after);
        let out = tl.transitions.iter().find(|t| t.from == c.id).map_or(Time::ZERO, |t| t.before);
        if into.plus(out)? > c.duration {
            return Err(invalid(format!("clip {:?} ({} s) cannot hold {} s of the transition into it and {} s of the one out of it; they would overlap", c.id, c.duration, into, out)));
        }
    }
    Ok(())
}

pub(crate) fn sort_transitions(tl: &mut Timeline) {
    let cut = |t: &Transition| tl.clips.iter().find(|c| c.id == t.to).map(|c| (c.start, c.track));
    let mut keyed: Vec<_> = tl.transitions.drain(..).map(|t| (cut(&t), t)).collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.id.cmp(&b.1.id)));
    tl.transitions = keyed.into_iter().map(|(_, t)| t).collect();
}

/// Transitions made to fit the clips again after an edit: one whose clips no
/// longer meet is removed; a side longer than its clip is cut to it; two on
/// one clip that would overlap are shortened in proportion so they meet.
fn reconcile_transitions(tl: &mut Timeline) -> Result<()> {
    let mut kept = Vec::new();
    for mut t in std::mem::take(&mut tl.transitions) {
        let Some((_, from, to)) = cut_of(tl, &t) else { continue };
        t.before = if t.before > from.duration { from.duration } else { t.before };
        t.after = if t.after > to.duration { to.duration } else { t.after };
        kept.push(t);
    }
    tl.transitions = kept;
    for c in tl.clips.clone() {
        let (Some(i), Some(o)) = (tl.transitions.iter().position(|t| t.to == c.id), tl.transitions.iter().position(|t| t.from == c.id)) else { continue };
        let (into, out) = (tl.transitions[i].after, tl.transitions[o].before);
        let total = into.plus(out)?;
        if total > c.duration {
            let into_fit = into.times(c.duration)?.over(total)?;
            tl.transitions[i].after = into_fit;
            tl.transitions[o].before = c.duration.minus(into_fit)?;
        }
    }
    tl.transitions.retain(|t| !(t.before.is_zero() && t.after.is_zero()));
    sort_transitions(tl);
    Ok(())
}

fn track(tl: &mut Timeline) -> Result<&mut Captions> {
    tl.captions.as_mut().ok_or_else(|| invalid("the timeline has no caption track"))
}

/// A caption op. Its inverse puts the whole track back as it was.
fn caption_op(state: &mut State, op: &Op, rev: i64, index_in_batch: usize, check: Option<&dyn AssetCheck>) -> Result<(Op, Op)> {
    let tl = timeline(state)?;
    let before = tl.captions.clone();
    if check.is_some() && before.as_ref().is_some_and(|c| c.locked) && !matches!(op, Op::SetCaptionTrack { .. }) {
        return Err(invalid("the caption track is locked; unlock it with set_caption_track first"));
    }
    let cue_at = |c: &Captions, id: &str| -> Result<usize> { c.cues.iter().position(|q| q.id == id).ok_or_else(|| invalid(format!("there is no cue {id:?}"))) };
    // The cues whose glyphs to check: by id, or all.
    let mut checked: Option<Vec<String>> = None;
    let stored = match op {
        Op::SetCaptions { captions } => {
            let mut captions = captions.clone();
            // Cues given without an id take one, after the ids given.
            if let Some(c) = captions.as_mut() {
                let mut n = 0;
                for i in 0..c.cues.len() {
                    if c.cues[i].id.is_empty() {
                        let id = loop {
                            let id = format!("cue-{rev}-{index_in_batch}-{n}");
                            n += 1;
                            if !c.cues.iter().any(|q| q.id == id) {
                                break id;
                            }
                        };
                        c.cues[i].id = id;
                    }
                }
            }
            if check.is_some() {
                // One that was there stays in its group: what sends the track whole may know nothing of groups.
                let was: std::collections::HashMap<&str, &Option<String>> = before.iter().flat_map(|c| &c.cues).map(|q| (q.id.as_str(), &q.group)).collect();
                for q in captions.iter_mut().flat_map(|c| &mut c.cues).filter(|q| q.group.is_none()) {
                    q.group = was.get(q.id.as_str()).and_then(|g| (*g).clone());
                }
                // Nor of when its words are spoken.
                let was: std::collections::HashMap<&str, &Cue> = before.iter().flat_map(|c| &c.cues).filter(|q| !q.words.is_empty()).map(|q| (q.id.as_str(), q)).collect();
                for q in captions.iter_mut().flat_map(|c| &mut c.cues).filter(|q| q.words.is_empty() && q.start < q.end) {
                    if let Some(old) = was.get(q.id.as_str()).filter(|old| crate::spoken::akin(&old.text, &q.text)) {
                        let mut old = (*old).clone();
                        crate::spoken::retimed(&mut old, q.start, q.end)?;
                        crate::spoken::reworded(&mut old, &q.text)?;
                        q.words = old.words;
                    }
                }
            }
            tl.captions = captions;
            // Stored as it is kept: ids assigned, cues sorted (below).
            Op::SetCaptions { captions: None }
        }
        Op::AddCue { start, end, text, id, words } => {
            let id = id.clone().unwrap_or_else(|| format!("cue-{rev}-{index_in_batch}"));
            let c = tl.captions.get_or_insert_with(Captions::default);
            if c.cues.iter().any(|q| q.id == id) {
                return Err(invalid(format!("there is a cue {id:?} already")));
            }
            c.cues.push(Cue { id: id.clone(), start: *start, end: *end, text: text.clone(), heard: None, style: None, group: None, words: words.clone().unwrap_or_default() });
            if check.is_some() && words.is_some() {
                crate::spoken::given(c.cues.last().expect("just put there"))?;
            }
            checked = Some(vec![id.clone()]);
            Op::AddCue { start: *start, end: *end, text: text.clone(), id: Some(id), words: words.clone() }
        }
        Op::UpdateCue { id, start, end, text, words } => {
            if start.is_none() && end.is_none() && text.is_none() && words.is_none() {
                return Err(invalid("update_cue needs start, end, text or words"));
            }
            let c = track(tl)?;
            let i = cue_at(c, id)?;
            let q = &mut c.cues[i];
            crate::spoken::retimed(q, start.unwrap_or(q.start), end.unwrap_or(q.end))?;
            if let Some(text) = text {
                crate::spoken::reworded(q, text)?;
            }
            if let Some(words) = words {
                q.words = words.clone();
                if check.is_some() {
                    crate::spoken::given(q)?;
                }
            }
            checked = Some(vec![id.clone()]);
            op.clone()
        }
        Op::RemoveCue { id } => {
            let c = track(tl)?;
            let i = cue_at(c, id)?;
            c.cues.remove(i);
            checked = Some(Vec::new());
            op.clone()
        }
        Op::SetCaptionStyle { cue, font, weight, size, position, background, color, outline_color, outline_width, look, highlight, clear, reset } => {
            let c = track(tl)?;
            // Each field: set to a value, cleared (null or listed in clear), or left.
            let mut cleared: Vec<CaptionStyleField> = clear.clone();
            for (field, null) in [(CaptionStyleField::Font, font == &Some(None)), (CaptionStyleField::Weight, weight == &Some(None)), (CaptionStyleField::Size, size == &Some(None)), (CaptionStyleField::Position, position == &Some(None)), (CaptionStyleField::Background, background == &Some(None)), (CaptionStyleField::Color, color == &Some(None)), (CaptionStyleField::OutlineColor, outline_color == &Some(None)), (CaptionStyleField::OutlineWidth, outline_width == &Some(None)), (CaptionStyleField::Look, look == &Some(None)), (CaptionStyleField::Highlight, highlight == &Some(None))] {
                if null {
                    cleared.push(field);
                }
            }
            cleared.sort();
            cleared.dedup();
            let (font, weight, size, position, background) = (font.clone().flatten(), weight.flatten(), size.flatten(), position.flatten(), background.flatten());
            let (color, outline_color, outline_width) = (color.clone().flatten(), outline_color.clone().flatten(), outline_width.flatten());
            let (look, highlight) = (look.flatten(), highlight.clone().flatten());
            let given = [(CaptionStyleField::Font, font.is_some()), (CaptionStyleField::Weight, weight.is_some()), (CaptionStyleField::Size, size.is_some()), (CaptionStyleField::Position, position.is_some()), (CaptionStyleField::Background, background.is_some()), (CaptionStyleField::Color, color.is_some()), (CaptionStyleField::OutlineColor, outline_color.is_some()), (CaptionStyleField::OutlineWidth, outline_width.is_some()), (CaptionStyleField::Look, look.is_some()), (CaptionStyleField::Highlight, highlight.is_some())];
            for (field, set) in given {
                if set && cleared.contains(&field) {
                    return Err(invalid(format!("set_caption_style both sets and clears {}", serde_json::to_value(field).unwrap().as_str().unwrap())));
                }
            }
            if given.iter().all(|(_, set)| !set) && cleared.is_empty() && !reset {
                return Err(invalid("set_caption_style needs a style field, a field to clear, or reset"));
            }
            let clears = |f: CaptionStyleField| cleared.contains(&f);
            match cue {
                Some(id) => {
                    let i = cue_at(c, id)?;
                    let q = &mut c.cues[i];
                    let mut own = if *reset { CueStyle::default() } else { q.style.clone().unwrap_or_default() };
                    // A cleared field of a cue inherits the track's.
                    own.font = if clears(CaptionStyleField::Font) { None } else { font.clone().or(own.font) };
                    own.weight = if clears(CaptionStyleField::Weight) { None } else { weight.or(own.weight) };
                    own.size = if clears(CaptionStyleField::Size) { None } else { size.or(own.size) };
                    own.position = if clears(CaptionStyleField::Position) { None } else { position.or(own.position) };
                    own.background = if clears(CaptionStyleField::Background) { None } else { background.or(own.background) };
                    own.color = if clears(CaptionStyleField::Color) { None } else { color.clone().or(own.color) };
                    own.outline_color = if clears(CaptionStyleField::OutlineColor) { None } else { outline_color.clone().or(own.outline_color) };
                    own.outline_width = if clears(CaptionStyleField::OutlineWidth) { None } else { outline_width.or(own.outline_width) };
                    own.look = if clears(CaptionStyleField::Look) { None } else { look.or(own.look) };
                    own.highlight = if clears(CaptionStyleField::Highlight) { None } else { highlight.clone().or(own.highlight) };
                    q.style = (own != CueStyle::default()).then_some(own);
                    checked = Some(vec![id.clone()]);
                }
                None => {
                    // A cleared field of the track goes back to its default.
                    let base = CaptionStyle::default();
                    let mut st = if *reset { CaptionStyle::default() } else { c.style.clone() };
                    st.font = if clears(CaptionStyleField::Font) { None } else { font.clone().or(st.font) };
                    st.weight = if clears(CaptionStyleField::Weight) { base.weight } else { weight.unwrap_or(st.weight) };
                    st.size = if clears(CaptionStyleField::Size) { base.size } else { size.unwrap_or(st.size) };
                    st.position = if clears(CaptionStyleField::Position) { base.position } else { position.unwrap_or(st.position) };
                    st.background = if clears(CaptionStyleField::Background) { base.background } else { background.unwrap_or(st.background) };
                    st.color = if clears(CaptionStyleField::Color) { None } else { color.clone().or(st.color) };
                    st.outline_color = if clears(CaptionStyleField::OutlineColor) { None } else { outline_color.clone().or(st.outline_color) };
                    st.outline_width = if clears(CaptionStyleField::OutlineWidth) { None } else { outline_width.or(st.outline_width) };
                    st.look = if clears(CaptionStyleField::Look) { None } else { look.or(st.look) };
                    st.highlight = if clears(CaptionStyleField::Highlight) { None } else { highlight.clone().or(st.highlight) };
                    c.style = st;
                }
            }
            // Stored with nulls as a clear list, which older engines refuse rather than misread.
            Op::SetCaptionStyle { cue: cue.clone(), font: font.map(Some), weight: weight.map(Some), size: size.map(Some), position: position.map(Some), background: background.map(Some), color: color.map(Some), outline_color: outline_color.map(Some), outline_width: outline_width.map(Some), look: look.map(Some), highlight: highlight.map(Some), clear: cleared, reset: *reset }
        }
        Op::SetCaptionTrack { hidden, locked } => {
            if hidden.is_none() && locked.is_none() {
                return Err(invalid("set_caption_track needs hidden or locked"));
            }
            let c = track(tl)?;
            c.hidden = hidden.unwrap_or(c.hidden);
            c.locked = locked.unwrap_or(c.locked);
            checked = Some(Vec::new());
            op.clone()
        }
        _ => unreachable!("caption_op is called for caption ops"),
    };
    if let Some(c) = tl.captions.as_mut() {
        // Live edits bound the cues they give times or text to.
        let touched: Option<Vec<&str>> = match op {
            _ if check.is_none() => Some(Vec::new()),
            Op::SetCaptions { .. } => None,
            Op::AddCue { .. } => match &stored {
                Op::AddCue { id: Some(id), .. } => Some(vec![id.as_str()]),
                _ => Some(Vec::new()),
            },
            Op::UpdateCue { id, .. } => Some(vec![id.as_str()]),
            _ => Some(Vec::new()),
        };
        crate::captions::valid(c, valid_id, |q| touched.as_ref().is_none_or(|ids| ids.contains(&q.id.as_str())))?;
        if let Some(check) = check {
            crate::captions::check_glyphs(c, |q| checked.as_ref().is_none_or(|ids| ids.contains(&q.id)), check)?;
        }
    }
    if tl.captions == before {
        return Err(invalid("the edit changes nothing in the captions"));
    }
    let stored = match stored {
        Op::SetCaptions { .. } => Op::SetCaptions { captions: tl.captions.clone() },
        other => other,
    };
    Ok((stored, Op::SetCaptions { captions: before }))
}

/// The op that puts a transition there, whole.
fn add_transition(t: Transition) -> Op {
    let params = (t.transition != TransitionKind::Dissolve).then_some(t.params);
    Op::AddTransition { transition: t.transition, from: t.from, to: t.to, before: t.before, after: t.after, hash: t.hash, params, id: Some(t.id) }
}

fn apply_one(state: &mut State, op: &Op, rev: i64, index_in_batch: usize, check: Option<&dyn AssetCheck>) -> Result<(Op, Op)> {
    if let Some(done) = mask::apply(state, op, check)? {
        return Ok(done);
    }
    if let Some(done) = crate::figure::apply(state, op, check)? {
        return Ok(done);
    }
    if let Some(done) = staging::apply(state, op, rev, index_in_batch, check)? {
        return Ok(done);
    }
    if let Some(done) = groups::apply(state, op, format!("fx-{rev}-{index_in_batch}"), check)? {
        return Ok(done);
    }
    if let Some(done) = crate::shutter::apply(state, op)? {
        return Ok(done);
    }
    match op {
        Op::AddTransition { transition, from, to, before, after, hash, params, id } => {
            let id = id.clone().unwrap_or_else(|| format!("tr-{rev}-{index_in_batch}"));
            let (transition, hash, params) = stored::transition(*transition, hash.as_ref(), params.as_ref(), check)?;
            let new = Transition { id: id.clone(), transition, from: from.clone(), to: to.clone(), before: *before, after: *after, hash, params };
            let tl = timeline(state)?;
            tl.transitions.push(new.clone());
            sort_transitions(tl);
            valid_transitions(tl)?;
            Ok((add_transition(new), Op::RemoveTransition { id }))
        }
        Op::UpdateTransition { id, before, after, params } => {
            let tl = timeline(state)?;
            let i = find_transition(tl, id)?;
            if before.is_none() && after.is_none() && params.is_none() {
                return Err(invalid("update_transition needs before, after or params"));
            }
            let was = tl.transitions[i].clone();
            let mut now = Transition { before: before.unwrap_or(was.before), after: after.unwrap_or(was.after), ..was.clone() };
            if let Some(given) = params {
                now.params = stored::transition_params(&was, given, check)?;
            }
            if now == was {
                return Err(invalid("update_transition changes nothing"));
            }
            tl.transitions[i] = now.clone();
            valid_transitions(tl)?;
            let whole = |t: &Transition| Op::UpdateTransition { id: id.clone(), before: Some(t.before), after: Some(t.after), params: params.as_ref().map(|_| t.params.clone()) };
            Ok((whole(&now), whole(&was)))
        }
        Op::RemoveTransition { id } => {
            let tl = timeline(state)?;
            let t = tl.transitions.remove(find_transition(tl, id)?);
            Ok((op.clone(), add_transition(t)))
        }
        Op::SetCaptions { .. } | Op::AddCue { .. } | Op::UpdateCue { .. } | Op::RemoveCue { .. } | Op::SetCaptionStyle { .. } | Op::SetCaptionTrack { .. } => caption_op(state, op, rev, index_in_batch, check),
        Op::RestoreTransitions { transitions, then } => {
            if check.is_some() {
                return Err(invalid("restore_transitions is what the engine stores to undo an edit; leave it out"));
            }
            let (_, undone) = apply_one(state, then, rev, index_in_batch, None)?;
            let tl = timeline(state)?;
            let was = std::mem::replace(&mut tl.transitions, transitions.clone());
            valid_transitions(tl)?;
            Ok((op.clone(), Op::RestoreTransitions { transitions: was, then: Box::new(undone) }))
        }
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
            let (id, index) = new_layer_id(state, id, "title", rev, index_in_batch, index)?;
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
            state.layers.insert(index, Layer::Title(title));
            Ok((stored, Op::RemoveLayer { id }))
        }
        Op::UpdateTitle { id, text, font, size_px, x, y, align, color, opacity, tracking_px } => {
            let i = find_title(state, id)?;
            let Layer::Title(old) = state.layers[i].clone() else { unreachable!() };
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
            state.layers[i] = Layer::Title(new);
            Ok((op.clone(), inverse))
        }
        Op::RemoveLayer { id } => {
            let i = find(state, id)?;
            let inverse = match state.layers.remove(i) {
                // Its op says all a title has. Taken apart by name, so a new field cannot be missed.
                Layer::Title(crate::contract::Title { id, text, font, size_px, x, y, align, color, opacity, tracking_px }) => {
                    Op::AddTitle { id: Some(id), index: Some(i), text, font, size_px, x, y, align, color, opacity, tracking_px }
                }
                // The add ops of the others cannot say everything, so they are put back whole.
                layer => Op::RestoreLayer { index: i, layer: Box::new(layer), keys_kept: false },
            };
            Ok((op.clone(), inverse))
        }
        Op::AddText { id, index, text, font, fallback, size_px, x, y, align, direction, color, opacity, tracking_px, line_height, ranges, number, word_times, motion, start, start_on, duration, end_on, below_track, group } => {
            let (id, index) = new_layer_id(state, id, "text", rev, index_in_batch, index)?;
            validate_motion(state, motion, LayerKind::Text)?;
            let mut t = Text {
                kind: TextKind::Text,
                id: id.clone(),
                text: text.clone(),
                font: font.clone(),
                fallback: fallback.clone(),
                size_px: *size_px,
                x: *x,
                y: *y,
                align: *align,
                direction: *direction,
                color: color.to_ascii_lowercase(),
                opacity: *opacity,
                tracking_px: *tracking_px,
                line_height: lines_apart(text, *line_height),
                ranges: ranges.clone(),
                motion: motion.clone(),
                number: *number,
                word_times: word_times.clone(),
                staging: staged(state, (*start, start_on), (*duration, end_on), *below_track, group)?,
            };
            sort_ranges(&mut t.ranges);
            validate_text(&t, check)?;
            let stored = add_text_op(&t, index);
            let layer = Layer::Text(t);
            staging::check(&layer)?;
            state.layers.insert(index, layer);
            Ok((stored, Op::RemoveLayer { id }))
        }
        Op::UpdateText { id, text, font, fallback, size_px, x, y, align, direction, color, opacity, tracking_px, line_height, ranges, number, word_times } => {
            let (i, old) = find_text(state, id)?;
            let mut new = old.clone();
            macro_rules! set {
                ($field:ident, $value:expr) => {
                    $field.as_ref().map(|v| {
                        new.$field = ($value)(v);
                        old.$field.clone()
                    })
                };
            }
            let mut inverse = Op::UpdateText {
                number: set!(number, |v: &Option<crate::contract::TextNumber>| *v),
                word_times: set!(word_times, |v: &Vec<Time>| v.clone()),
                id: id.clone(),
                text: None,
                font: set!(font, |v: &String| v.clone()),
                fallback: set!(fallback, |v: &Vec<String>| v.clone()),
                size_px: set!(size_px, |v: &f64| *v),
                x: set!(x, |v: &f64| *v),
                y: set!(y, |v: &f64| *v),
                align: set!(align, |v: &crate::contract::Align| *v),
                direction: set!(direction, |v: &crate::contract::Direction| *v),
                color: set!(color, |v: &String| v.to_ascii_lowercase()),
                opacity: set!(opacity, |v: &f64| *v),
                tracking_px: set!(tracking_px, |v: &f64| *v),
                line_height: set!(line_height, |v: &f64| Some(*v)).map(|was| was.unwrap_or(LINE_HEIGHT)),
                ranges: None,
            };
            let mut stored = op.clone();
            if let Some(text) = text {
                new.text = text.clone();
                if ranges.is_none() && !old.ranges.is_empty() {
                    // Ranges follow the smallest replacement. The stored form holds
                    // where they landed, so replay does not work it out again.
                    let (start, end, inserted) = smallest_edit(&old.text, text);
                    new.ranges = remap_ranges(&old.ranges, start, end, inserted).map_err(|cut| cut_error(&cut, start, end))?;
                    if let Op::UpdateText { ranges, .. } = &mut stored {
                        *ranges = Some(new.ranges.clone());
                    }
                }
            }
            if let Some(ranges) = ranges {
                new.ranges = ranges.clone();
                sort_ranges(&mut new.ranges);
                if let Op::UpdateText { ranges, .. } = &mut stored {
                    *ranges = Some(new.ranges.clone());
                }
            }
            if let Op::UpdateText { text: inverse_text, ranges: inverse_ranges, .. } = &mut inverse {
                *inverse_text = text.as_ref().map(|_| old.text.clone());
                *inverse_ranges = (new.ranges != old.ranges).then(|| old.ranges.clone());
            }
            new.line_height = lines_apart(&new.text, new.line_height);
            if new == old {
                return Err(invalid("update_text changes nothing"));
            }
            validate_text(&new, check)?;
            let new = Layer::Text(new);
            staging::check(&new)?;
            state.layers[i] = new;
            Ok((stored, inverse))
        }
        Op::EditText { id, start, end, text } => {
            let (i, old) = find_text(state, id)?;
            let length = old.text.chars().count() as u32;
            if start > end || *end > length {
                return Err(invalid(format!("edit_text replaces characters start..end; {start}..{end} is not inside 0..{length}, the length of the text")));
            }
            if check.is_some() {
                let bounds = shape::boundaries(&old.text);
                for edge in [*start, *end] {
                    if bounds.binary_search(&edge).is_err() {
                        return Err(invalid(format!("edit_text would {}", splits(&old.text, &bounds, edge))));
                    }
                }
            }
            if shape::slice(&old.text, *start, *end) == *text {
                return Err(invalid("edit_text changes nothing"));
            }
            let mut new = old.clone();
            new.text = format!("{}{}{}", shape::slice(&old.text, 0, *start), text, shape::slice(&old.text, *end, length));
            new.line_height = lines_apart(&new.text, new.line_height);
            new.ranges = remap_ranges(&old.ranges, *start, *end, text.chars().count() as u32).map_err(|cut| cut_error(&cut, *start, *end))?;
            validate_text(&new, check)?;
            let ranges = (new.ranges != old.ranges).then(|| old.ranges.clone());
            let inverse =
                Op::UpdateText { number: None, word_times: None, id: id.clone(), text: Some(old.text), font: None, fallback: None, size_px: None, x: None, y: None, align: None, direction: None, color: None, opacity: None, tracking_px: None, line_height: None, ranges };
            state.layers[i] = Layer::Text(new);
            Ok((op.clone(), inverse))
        }
        Op::SetRange { layer, range, start, end } => {
            let (i, mut t) = find_text(state, layer)?;
            let named = TextRange { id: range.clone(), start: *start, end: *end };
            let before = t.ranges.iter().position(|r| r.id == *range).map(|at| t.ranges.remove(at));
            if before.as_ref() == Some(&named) {
                return Err(invalid("set_range changes nothing"));
            }
            t.ranges.push(named);
            sort_ranges(&mut t.ranges);
            validate_text(&t, check)?;
            state.layers[i] = Layer::Text(t);
            let inverse = match before {
                Some(r) => Op::SetRange { layer: layer.clone(), range: r.id, start: r.start, end: r.end },
                None => Op::RemoveRange { layer: layer.clone(), range: range.clone() },
            };
            Ok((op.clone(), inverse))
        }
        Op::RemoveRange { layer, range } => {
            let (i, mut t) = find_text(state, layer)?;
            let at = t.ranges.iter().position(|r| r.id == *range).ok_or_else(|| {
                let ids: Vec<&str> = t.ranges.iter().map(|r| r.id.as_str()).collect();
                invalid(format!("layer {layer:?} has no range {range:?}; its ranges are {ids:?}"))
            })?;
            let r = t.ranges.remove(at);
            rig::check_ranges(&t)?;
            state.layers[i] = Layer::Text(t);
            Ok((op.clone(), Op::SetRange { layer: layer.clone(), range: r.id, start: r.start, end: r.end }))
        }
        Op::SetScene { layer: id, scene, index } => {
            let checked = |new, old: &crate::solid::Space| checked_scene(state, new, old, check);
            // Whether it is large is worked out here and stored with the edit: whoever makes the project again
            // from its edits has no files to work it out from.
            let stored = |was: &crate::solid::Space, is: &crate::solid::Space| {
                let mut scene = scene.clone();
                if let Some(said) = scene.as_object_mut().filter(|_| check.is_some()) {
                    for (name, was, is) in [("large", was.large, is.large), ("more_pictures", was.more_pictures, is.more_pictures)] {
                        said.remove(name);
                        if was || is {
                            said.insert(name.into(), if is { true.into() } else { serde_json::Value::Null });
                        }
                    }
                }
                Op::SetScene { layer: id.clone(), scene, index: *index }
            };
            let Some(i) = state.layers.iter().position(|l| l.id() == id) else {
                let (id, index) = new_layer_id(state, &Some(id.clone()), "scene", rev, index_in_batch, index)?;
                let made = checked(crate::solid::patched(&Default::default(), scene)?, &Default::default())?;
                let told = stored(&Default::default(), &made);
                let layer = Layer::Scene(crate::contract::Scene { kind: crate::contract::SceneKind::Scene, id: id.clone(), scene: made, staging: Default::default() });
                staging::check(&layer)?;
                state.layers.insert(index, layer);
                return Ok((told, Op::RemoveLayer { id }));
            };
            if index.is_some() {
                return Err(invalid("a scene there is moves in the order with set_layer"));
            }
            let Layer::Scene(old) = &state.layers[i] else {
                return Err(invalid(format!("layer {id:?} is a {:?} layer, not a 3D scene; give the scene a name of its own", state.layers[i].kind())));
            };
            let (old, mut new) = (old.clone(), old.clone());
            new.scene = checked(crate::solid::patched(&old.scene, scene)?, &old.scene)?;
            // The keys of a part go with it.
            let gone = |l: &Keyframes| l.param.as_ref().and_then(|p| p.as_str().split_once('.')).is_some_and(|(part, _)| old.scene.parts.contains_key(part) && !new.scene.parts.contains_key(part));
            let keyframes = new.staging.keyframes.iter().filter(|l| l.property != Animated::Scene || !gone(l)).cloned().collect();
            new.staging.keyframes = keyframes;
            if new == old {
                return Err(invalid("set_scene changes nothing"));
            }
            let told = stored(&old.scene, &new.scene);
            let layer = Layer::Scene(new);
            staging::check(&layer)?;
            state.layers[i] = layer;
            Ok((told, Op::RestoreLayer { index: i, layer: Box::new(Layer::Scene(old)), keys_kept: false }))
        }
        Op::AddVector { path, fill, .. } if path.is_some() || fill.is_some() => Err(invalid("a path is made into an SVG of the project before it is added")),
        Op::AddVector { effect, params, follow, .. } if effect.is_some() || params.is_some() || follow.is_some() => Err(invalid("a layer needs a timeline to have effects: create the project with frame_rate")),
        Op::AddVector { id, index, svg, path: _, fill: _, effect: _, params: _, follow: _, x, y, scale, opacity, paths, motion, start, start_on, duration, end_on, below_track, group } => {
            let (id, index) = new_layer_id(state, id, "vector", rev, index_in_batch, index)?;
            validate_motion(state, motion, LayerKind::Vector)?;
            let v = Vector { kind: VectorKind::Vector, id: id.clone(), svg: svg.clone(), x: *x, y: *y, scale: *scale, opacity: *opacity, paths: paths.clone(), motion: motion.clone(), figure: None, staging: staged(state, (*start, start_on), (*duration, end_on), *below_track, group)? };
            validate_vector(&v, check)?;
            let stored = add_vector_op(&v, index);
            let layer = Layer::Vector(v);
            staging::check(&layer)?;
            state.layers.insert(index, layer);
            Ok((stored, Op::RemoveLayer { id }))
        }
        Op::UpdateVector { id, x, y, scale, opacity } => {
            let (i, old) = find_vector(state, id)?;
            let mut new = old.clone();
            macro_rules! set {
                ($field:ident) => {
                    $field.map(|v| {
                        new.$field = v;
                        old.$field
                    })
                };
            }
            let inverse = Op::UpdateVector { id: id.clone(), x: set!(x), y: set!(y), scale: set!(scale), opacity: set!(opacity) };
            if new == old {
                return Err(invalid("update_vector changes nothing"));
            }
            validate_vector(&new, check)?;
            state.layers[i] = Layer::Vector(new);
            Ok((op.clone(), inverse))
        }
        Op::UpdatePath { layer, path, d, fill, opacity } => {
            let (i, mut v) = find_vector(state, layer)?;
            if let Some(check) = check {
                known_path(check, &v.svg, path)?;
            }
            let at = v.paths.iter().position(|e| e.path == *path);
            let old = at.map(|at| v.paths.remove(at)).unwrap_or(PathEdit { path: path.clone(), d: None, fill: None, opacity: None });
            let mut new = old.clone();
            // Colours are stored in one spelling so equal fills hash equally.
            let fill = match fill {
                Some(Some(f)) => Some(Some(svg::parse_fill(f).map(svg::fill_text).map_err(|e| invalid(e.message))?)),
                other => other.clone(),
            };
            if let Some(d) = d {
                new.d = d.clone();
            }
            if let Some(fill) = &fill {
                new.fill = fill.clone();
            }
            if let Some(opacity) = opacity {
                new.opacity = *opacity;
            }
            if new == old {
                return Err(invalid("update_path changes nothing"));
            }
            validate_path_edit(&new)?;
            if !new.is_empty() {
                v.paths.push(new);
                v.paths.sort_by(|a, b| a.path.cmp(&b.path));
            }
            validate_vector(&v, check)?;
            state.layers[i] = Layer::Vector(v);
            let stored = Op::UpdatePath { layer: layer.clone(), path: path.clone(), d: d.clone(), fill, opacity: *opacity };
            let inverse = Op::UpdatePath {
                layer: layer.clone(),
                path: path.clone(),
                d: d.as_ref().map(|_| old.d.clone()),
                fill: match &stored {
                    Op::UpdatePath { fill: Some(_), .. } => Some(old.fill.clone()),
                    _ => None,
                },
                opacity: opacity.map(|_| old.opacity),
            };
            Ok((stored, inverse))
        }
        Op::SetMotion { layer, motion } => {
            let i = find(state, layer)?;
            validate_motion(state, motion, state.layers[i].kind())?;
            let before = match &state.layers[i] {
                Layer::Text(old) => {
                    let mut new = old.clone();
                    new.motion = motion.clone();
                    if new == *old {
                        return Err(invalid("set_motion changes nothing"));
                    }
                    validate_text(&new, check)?;
                    let before = old.motion.clone();
                    state.layers[i] = Layer::Text(new);
                    before
                }
                Layer::Vector(old) => {
                    let mut new = old.clone();
                    new.motion = motion.clone();
                    if new == *old {
                        return Err(invalid("set_motion changes nothing"));
                    }
                    validate_vector(&new, check)?;
                    let before = old.motion.clone();
                    state.layers[i] = Layer::Vector(new);
                    before
                }
                // `validate_motion` refuses a motion on a title; this is `null` on a title.
                Layer::Title(_) | Layer::Scene(_) => return Err(invalid("set_motion changes nothing: the layer has no motion")),
            };
            staging::check(&state.layers[i])?;
            Ok((op.clone(), Op::SetMotion { layer: layer.clone(), motion: before }))
        }
        Op::AddClip { id, media, stream, track, start, source_in, duration, gains, resampler, framing, still, clear, sound: _, link } => {
            let track = track.unwrap_or(0);
            let id = id.clone().unwrap_or_else(|| format!("clip-{rev}-{index_in_batch}"));
            if !valid_id(&id) {
                return Err(invalid("id must be 1 to 64 characters of a-z, A-Z, 0-9, '-' or '_'"));
            }
            let tl = timeline(state)?;
            if tl.clips.iter().any(|c| c.id == id) {
                return Err(invalid(format!("a clip with id {id:?} already exists")));
            }
            let mut clip = Clip { id: id.clone(), media: media.clone(), stream: *stream, track, start: *start, source_in: *source_in, duration: *duration, gain_db: 0.0, gains: gains.clone(), fade_in: Time::ZERO, fade_out: Time::ZERO, resampler: resampler.clone(), transform: None, framing: framing.filter(|f| *f != Framing::Stretch), effects: Vec::new(), keyframes: Vec::new(), mask: None, still: *still, clear: *clear, link: link.clone(), speed: None, ramps: Vec::new(), shutter: None, group: None, sound: None };
            if framing.is_some() && *stream != Stream::Video {
                return Err(invalid(format!("clip {id:?} is an audio clip; framing needs a video clip")));
            }
            if check.is_some() && *still {
                return Err(invalid("still is set by the engine for a picture; leave it out"));
            }
            if check.is_some() && *clear {
                return Err(invalid("clear is set by the engine for a video with transparency; leave it out"));
            }
            place_gains(&mut clip)?;
            let gains = clip.gains.clone();
            if let Some(check) = check {
                // Where its media has transparency, a new clip shows it.
                clip.clear = true;
                check_media(tl, &mut clip, check)?;
                // From no place in particular: its own clock starts with it.
                if clip.still {
                    clip.source_in = Time::ZERO;
                }
                // A photo or a logo keeps its shape unless it is asked to fill or stretch.
                if clip.still && framing.is_none() {
                    clip.framing = Some(Framing::Fit);
                }
            }
            let (framing, still, clear, source_in) = (clip.framing, clip.still, clip.clear, clip.source_in);
            let resampler = clip.resampler.clone();
            place_clip(tl, clip)?;
            let stored =
                Op::AddClip { id: Some(id.clone()), media: media.clone(), stream: *stream, track: Some(track), start: *start, source_in, duration: *duration, gains, resampler, framing, still, clear, sound: None, link: link.clone() };
            Ok((stored, Op::RemoveClip { id, alone: false }))
        }
        Op::SetSound { id, made: Some(made), .. } => {
            if check.is_some() {
                return Err(invalid("made is set by the engine; leave it out"));
            }
            let tl = timeline(state)?;
            let now = (**made).clone();
            let was = tl.clips.iter().position(|c| c.id == now.id).map(|i| tl.clips.remove(i));
            place_clip(tl, now)?;
            let inverse = was.map_or(Op::RemoveClip { id: id.clone().unwrap_or_default(), alone: false }, |was| Op::ReplaceClips { clips: vec![was] });
            Ok((op.clone(), inverse))
        }
        Op::SetSound { id, sound, hash, track, start, start_on, point, duration, params, made: None } => {
            let check = check.ok_or_else(|| invalid("a stored sound has its clip in made"))?;
            let tl = timeline(state)?;
            let id = id.clone().unwrap_or_else(|| format!("sound-{rev}-{index_in_batch}"));
            if !valid_id(&id) {
                return Err(invalid("id must be 1 to 64 characters of a-z, A-Z, 0-9, '-' or '_'"));
            }
            let was = tl.clips.iter().find(|c| c.id == id).cloned();
            let before = match &was {
                Some(was) => Some(was.sound.clone().ok_or_else(|| invalid(format!("clip {id:?} plays a file; set_sound changes a clip that it made, or makes one with a new id")))?),
                None => None,
            };
            let name = match (sound, &before) {
                (Some(name), _) => name.as_str(),
                (None, Some(before)) => &before.name,
                (None, None) => return Err(invalid(format!("there is no sound {id:?} to change; a new one needs sound and start"))),
            };
            let none = Default::default();
            // Without a word on it, the version it has.
            let version = hash.as_deref().or(before.as_ref().filter(|_| sound.is_none()).map(|b| b.hash.as_str()));
            // Another sound begins with its own values, whatever its params are called.
            let had = before.as_ref().filter(|b| b.name == name).map_or(&none, |b| &b.params);
            let mut new = check.sound(name, version, had, params.as_ref().unwrap_or(&none))?;
            new.made.point = point.clone().or_else(|| before.as_ref()?.point.clone().filter(|p| new.has(p)));
            // How far into its clip a sound's point is. `None`: it was cut off the front.
            let into = |of: &crate::sounds::file::Ready, clip: &Clip| -> Result<Option<Time>> {
                if of.made.point.is_none() {
                    return Ok(Some(Time::ZERO));
                }
                Ok(Some(clip.shows_at(of.point()?)?.minus(clip.start)?).filter(|at| !at.is_negative()))
            };
            let mut now = match (&was, &before) {
                (Some(was), Some(before)) => {
                    let mut old = check.sound(&before.name, Some(&before.hash), &before.params, &none)?;
                    old.made.point = before.point.clone();
                    let whole = was.source_in.is_zero() && was.speed.is_none() && !was.ramped() && old.length == was.duration;
                    let mut now = Clip { media: new.media.hash.clone(), track: track.unwrap_or(was.track), resampler: None, ..was.clone() };
                    let end = new.media.audio.as_ref().map_or(new.length, |a| a.end);
                    if whole {
                        now.duration = new.length;
                    } else if !now.backwards() && now.source_at(now.duration)? > end && now.source_in < end {
                        now.duration = now.shows_at(end)?.minus(now.start)?;
                    }
                    new.made.start_on = before.start_on.clone();
                    // Its point stays where it was, however long the way there is now.
                    if let (None, Some(old), Some(new_into)) = (point, into(&old, was)?, into(&new, &now)?) {
                        let by = old.minus(new_into)?;
                        now.start = was.start.plus(by)?;
                        new.made.moved(by)?;
                    }
                    now
                }
                _ => {
                    if start.is_none() {
                        return Err(invalid(format!("a new sound needs start, and there is no {id:?} to change")));
                    }
                    Clip { id: id.clone(), media: new.media.hash.clone(), stream: Stream::Audio, track: track.unwrap_or(0), start: Time::ZERO, source_in: Time::ZERO, duration: new.length, gain_db: 0.0, gains: Vec::new(), fade_in: Time::ZERO, fade_out: Time::ZERO, resampler: None, transform: None, framing: None, effects: Vec::new(), keyframes: Vec::new(), mask: None, still: false, clear: false, link: None, speed: None, ramps: Vec::new(), shutter: None, group: None, sound: None }
                }
            };
            let named = new.made.point.clone().unwrap_or_else(|| "start".into());
            if let Some(start) = start {
                let into = into(&new, &now)?.ok_or_else(|| invalid(format!("the point {named:?} was cut off the front of the sound {id:?}: give it its front back with trim_clip, or place it with move_clip")))?;
                now.start = start.minus(into)?;
                new.made.start_on = start_on.clone();
                new.made.moved(Time::ZERO.minus(into)?)?;
            }
            if now.start.is_negative() {
                return Err(invalid(format!("the sound {id:?} would start at {} s, before the film, for its point {named:?} to be where it is wanted", now.start)));
            }
            if let Some(duration) = duration {
                now.duration = *duration;
            } else if let Some(next) = tl.clips.iter().filter(|c| c.id != id && c.stream == Stream::Audio && c.track == now.track && c.start > now.start).map(|c| c.start).min() {
                // Up to the next clip on its track.
                if was.is_some() && now.start.plus(now.duration)? > next {
                    now.duration = next.minus(now.start)?;
                }
            }
            now.sound = Some(new.made);
            fit_to_end(&mut now)?;
            check_media(tl, &mut now, check)?;
            if was.as_ref() == Some(&now) {
                return Err(invalid("set_sound changes nothing"));
            }
            tl.clips.retain(|c| c.id != id);
            place_clip(tl, now.clone())?;
            let of = now.sound.clone().expect("it was just set");
            let stored = Op::SetSound { id: Some(id.clone()), sound: Some(of.name), hash: Some(of.hash), track: Some(now.track), start: Some(now.start), start_on: of.start_on, point: of.point, duration: Some(now.duration), params: Some(of.params), made: Some(Box::new(now)) };
            Ok((stored, was.map_or(Op::RemoveClip { id, alone: false }, |was| Op::ReplaceClips { clips: vec![was] })))
        }
        Op::MoveClip { id, start, delta_frames, track, alone: _ } => {
            let tl = timeline(state)?;
            let i = find_clip(tl, id)?;
            let old = (tl.clips[i].start, tl.clips[i].track);
            let new_start = match (start, delta_frames) {
                (Some(start), None) => *start,
                (None, Some(frames)) => old.0.plus(Time::int(*frames).over(tl.frame_rate)?)?,
                (None, None) if track.is_some() => old.0,
                (None, None) => return Err(invalid("move_clip needs start or delta_frames to move in time, track to change track, or both")),
                _ => return Err(invalid("move_clip takes start or delta_frames, not both")),
            };
            let new = (new_start, track.unwrap_or(old.1));
            if new == old {
                return Err(invalid("move_clip changes nothing"));
            }
            if new.0.is_negative() {
                return Err(invalid(format!("clip {id:?} would start at {} s, before the start of the timeline", new.0)));
            }
            // The clip is taken out so that it is not in its own way, and put back if it cannot land.
            let was = tl.clips.remove(i);
            let moved = Clip { start: new.0, track: new.1, ..was.clone() };
            if let Err(e) = place_clip(tl, moved) {
                tl.clips.insert(i, was);
                return Err(e);
            }
            // A move that names no track is stored without one, as it was before a clip could change track.
            let op = |(start, on): (Time, u32)| Op::MoveClip { id: id.clone(), start: Some(start), delta_frames: None, track: track.map(|_| on), alone: false };
            Ok((op(new), op(old)))
        }
        Op::TrimClip { id, edge, to, delta_frames, restore, shortens: _, source_in, alone: _ } => {
            let tl = timeline(state)?;
            let i = find_clip(tl, id)?;
            let was = tl.clips[i].clone();
            if check.is_some() && source_in.is_some() {
                return Err(invalid("source_in is set by the engine when it trims a picture; leave it out"));
            }
            // What puts the clock of a picture back.
            let clock = (was.still && *edge == Edge::Start).then_some(was.source_in);
            if let Some(clip) = restore {
                // The stored inverse of a trim that shortened what the clip held: put it back whole.
                if check.is_some() {
                    return Err(invalid("restore is set by the engine when it undoes a trim; leave it out"));
                }
                if clip.id != *id {
                    return Err(invalid(format!("restore holds clip {:?}, not {id:?}", clip.id)));
                }
                tl.clips.remove(i);
                if let Err(e) = place_clip(tl, (**clip).clone()) {
                    tl.clips.insert(i, was);
                    return Err(e);
                }
                let back = if *edge == Edge::Start { was.start } else { was.start.plus(was.duration)? };
                return Ok((op.clone(), Op::TrimClip { id: id.clone(), edge: *edge, to: Some(back), delta_frames: None, restore: None, shortens: false, source_in: clock, alone: false }));
            }
            let (start, end) = (was.start, was.start.plus(was.duration)?);
            let old = if *edge == Edge::Start { start } else { end };
            let new = match (to, delta_frames) {
                (Some(to), None) => *to,
                (None, Some(frames)) => old.plus(Time::int(*frames).over(tl.frame_rate)?)?,
                _ => return Err(invalid("trim_clip needs exactly one of to and delta_frames")),
            };
            if new == old {
                return Err(invalid("trim_clip changes nothing"));
            }
            let mut clip = was.clone();
            match edge {
                Edge::Start => {
                    if new >= end {
                        return Err(invalid(format!("the start of clip {id:?} would be at {new} s, at or after its end at {end} s; nothing of the clip would be left")));
                    }
                    if new.is_negative() {
                        return Err(invalid(format!("clip {id:?} would start at {new} s, before the start of the timeline")));
                    }
                    let by = new.minus(start)?;
                    clip.start = new;
                    clip.source_in = clock_at(&was, by, *source_in, check.is_some())?;
                    clip.shift_ramps(by)?;
                    clip.duration = was.duration.minus(by)?;
                    if clip.source_in.is_negative() && !was.still {
                        return Err(invalid(format!(
                            "clip {id:?} plays its source from {} s, so its start can go back no further than {} s on the timeline; {new} s is before the source begins",
                            was.source_in,
                            was.shows_at(Time::ZERO)?
                        )));
                    }
                    for g in &mut clip.gains {
                        g.offset = g.offset.minus(by)?;
                    }
                    // Keys stay on their source frames; those now before the clip are kept.
                    shift_keys(&mut clip, Time::ZERO.minus(by)?)?;
                }
                Edge::End => {
                    if new <= start {
                        return Err(invalid(format!("the end of clip {id:?} would be at {new} s, at or before its start at {start} s; nothing of the clip would be left")));
                    }
                    clip.duration = new.minus(start)?;
                }
            }
            // What the new edge cuts into is shortened to fit, never refused (founder rule):
            // level changes to the clip, dropped when nothing is left; fades, the trimmed edge's first.
            let mut kept = Vec::new();
            for g in &clip.gains {
                let from = if g.offset.is_negative() { Time::ZERO } else { g.offset };
                let until = if g.offset.plus(g.duration)? > clip.duration { clip.duration } else { g.offset.plus(g.duration)? };
                if until <= from {
                    continue;
                }
                if (from, until) == (g.offset, g.offset.plus(g.duration)?) {
                    kept.push(g.clone());
                    continue;
                }
                // Shortened: its ramp sits at the new edge; a side the trim did not
                // touch keeps what lies past it, so a part of a divided change keeps its shape there.
                let duration = until.minus(from)?;
                let cut_before = if from == g.offset { g.cut_before } else { Time::ZERO };
                let cut_after = if until == g.offset.plus(g.duration)? { g.cut_after } else { Time::ZERO };
                let half = cut_before.plus(duration)?.plus(cut_after)?.over(Time::int(2))?;
                kept.push(Gain { offset: from, duration, ramp: if g.ramp > half { half } else { g.ramp }, cut_before, cut_after, ..g.clone() });
            }
            clip.gains = kept;
            if clip.fade_in.plus(clip.fade_out)? > clip.duration {
                let room = |other: Time| -> Result<Time> { Ok(if other > clip.duration { Time::ZERO } else { clip.duration.minus(other)? }) };
                if *edge == Edge::Start {
                    clip.fade_in = std::cmp::min(clip.fade_in, room(clip.fade_out)?);
                    clip.fade_out = std::cmp::min(clip.fade_out, room(clip.fade_in)?);
                } else {
                    clip.fade_out = std::cmp::min(clip.fade_out, room(clip.fade_in)?);
                    clip.fade_in = std::cmp::min(clip.fade_in, room(clip.fade_out)?);
                }
            }
            if let Some(check) = check {
                // Only the checks: a trim never changes how a clip is resampled.
                check_media(tl, &mut clip.clone(), check)?;
            }
            tl.clips.remove(i);
            if let Err(e) = place_clip(tl, clip) {
                tl.clips.insert(i, was);
                return Err(e);
            }
            // Shortened something it held: the inverse carries the clip as it was, for an exact undo.
            let now = &tl.clips[find_clip(tl, id)?];
            let shortened = now.gains.len() != was.gains.len() || now.gains.iter().zip(&was.gains).any(|(a, b)| (a.duration, a.ramp) != (b.duration, b.ramp)) || (now.fade_in, now.fade_out) != (was.fade_in, was.fade_out);
            let restore = shortened.then(|| Box::new(was.clone()));
            let goes_on = if check.is_some() { clock.map(|_| now.source_in) } else { *source_in };
            Ok((
                Op::TrimClip { id: id.clone(), edge: *edge, to: Some(new), delta_frames: None, restore: None, shortens: shortened, source_in: goes_on, alone: false },
                Op::TrimClip { id: id.clone(), edge: *edge, to: Some(old), delta_frames: None, restore, shortens: false, source_in: clock.filter(|c| goes_on.is_some() || !c.is_zero()), alone: false },
            ))
        }
        Op::SplitClip { id, at, frame, new_id, source_in, alone: _, links } => {
            let tl = timeline(state)?;
            let i = find_clip(tl, id)?;
            let was = tl.clips[i].clone();
            let at = match (at, frame) {
                (Some(at), None) => *at,
                (None, Some(frame)) => Time::int(*frame).over(tl.frame_rate)?,
                _ => return Err(invalid("split_clip needs exactly one of at and frame")),
            };
            if check.is_some() && source_in.is_some() {
                return Err(invalid("source_in is set by the engine when it cuts a picture; leave it out"));
            }
            let end = was.start.plus(was.duration)?;
            if at <= was.start || at >= end {
                return Err(invalid(format!("clip {id:?} covers {} .. {end} s; a cut at {at} s is not inside it", was.start)));
            }
            let new_id = new_id.clone().unwrap_or_else(|| format!("clip-{rev}-{index_in_batch}"));
            if !valid_id(&new_id) {
                return Err(invalid("new_id must be 1 to 64 characters of a-z, A-Z, 0-9, '-' or '_'"));
            }
            if tl.clips.iter().any(|c| c.id == new_id) {
                return Err(invalid(format!("a clip with id {new_id:?} already exists")));
            }
            // Seconds of the clip before the cut.
            let by = at.minus(was.start)?;
            if was.fade_in > by {
                return Err(invalid(format!("a cut at {at} s is inside the fade in of clip {id:?}, which lasts until {} s; cut after it, or shorten it with set_fade first", was.start.plus(was.fade_in)?)));
            }
            if was.fade_out > end.minus(at)? {
                return Err(invalid(format!("a cut at {at} s is inside the fade out of clip {id:?}, which begins at {} s; cut before it, or shorten it with set_fade first", end.minus(was.fade_out)?)));
            }
            // A clip that no other goes with is cut as ever; its link means nothing.
            let [link, link_behind] = links.clone().unwrap_or([was.link.clone(), None]);
            let mut first = Clip { link, duration: by, fade_out: Time::ZERO, gains: Vec::new(), ..was.clone() };
            let mut second = Clip { link: link_behind, id: new_id.clone(), start: at, source_in: clock_at(&was, by, *source_in, check.is_some())?, duration: was.duration.minus(by)?, fade_in: Time::ZERO, gains: Vec::new(), ..was.clone() };
            for g in &was.gains {
                let until = g.offset.plus(g.duration)?;
                if until <= by {
                    first.gains.push(g.clone());
                } else if g.offset >= by {
                    second.gains.push(Gain { offset: g.offset.minus(by)?, ..g.clone() });
                } else if g.ramp.is_zero() {
                    // One level throughout: the same samples at the same level, in two parts.
                    first.gains.push(Gain { duration: by.minus(g.offset)?, ..g.clone() });
                    second.gains.push(Gain { offset: Time::ZERO, duration: until.minus(by)?, ..g.clone() });
                } else {
                    // A ramped change: each part keeps the whole shape, so every sample keeps its level.
                    first.gains.push(Gain { duration: by.minus(g.offset)?, cut_after: g.cut_after.plus(until.minus(by)?)?, ..g.clone() });
                    second.gains.push(Gain { offset: Time::ZERO, duration: until.minus(by)?, cut_before: g.cut_before.plus(by.minus(g.offset)?)?, ..g.clone() });
                }
            }
            place_gains(&mut first)?;
            place_gains(&mut second)?;
            // Where it is now, it is so much further from the moment, and joined again they are one.
            if let Some(sound) = &mut second.sound {
                sound.moved(by)?;
            }
            second.shift_ramps(by)?;
            let goes_on = if check.is_some() { was.still.then_some(second.source_in) } else { *source_in };
            // Both halves keep every key, each on its own picture.
            shift_keys(&mut second, Time::ZERO.minus(by)?)?;
            // Every other clip stays where it is, so that a film cut a thousand times is not copied as often.
            tl.clips.remove(i);
            if let Err(e) = place_clip(tl, first).and_then(|_| place_clip(tl, second)) {
                tl.clips.retain(|c| c.id != *id && c.id != new_id);
                tl.clips.insert(i, was);
                return Err(e);
            }
            // The transition out of the clip now leaves from its second half.
            for t in tl.transitions.iter_mut().filter(|t| t.from == *id) {
                t.from = new_id.clone();
            }
            Ok((Op::SplitClip { id: id.clone(), at: Some(at), frame: None, new_id: Some(new_id.clone()), source_in: goes_on, alone: false, links: links.clone() }, Op::JoinClips { id: id.clone(), next: new_id, alone: false, link: was.link }))
        }
        Op::JoinClips { id, next, alone: _, link } => {
            let tl = timeline(state)?;
            let (i, j) = (find_clip(tl, id)?, find_clip(tl, next)?);
            let (a, b) = (tl.clips[i].clone(), tl.clips[j].clone());
            let at = a.start.plus(a.duration)?;
            let apart = |why: String| invalid(format!("clips {id:?} and {next:?} cannot be joined: {why}"));
            if i == j {
                return Err(apart("they are the same clip".into()));
            }
            if (a.stream, a.track) != (b.stream, b.track) {
                return Err(apart("they are not on the same track".into()));
            }
            if b.start != at {
                return Err(apart(format!("{id:?} ends at {at} s and {next:?} starts at {} s; the second must start where the first ends", b.start)));
            }
            if a.media != b.media || !(a.still && b.still) && b.source_in != a.source_at(a.duration)? {
                return Err(apart(format!("{id:?} stops at {} s of its source and {next:?} does not go on from there in the same media", a.source_at(a.duration)?)));
            }
            let tie = |c: &Clip, by: Time| c.sound.as_ref().and_then(|s| s.start_on.as_ref()).map(|t| Ok::<_, Error>((t.moment.clone(), t.offset.plus(by)?))).transpose();
            if tie(&a, a.duration)? != tie(&b, Time::ZERO)? {
                return Err(apart("they hang on different moments, or at different distances from one".into()));
            }
            // An older history replays as it was written.
            let times = |hash: &String| match check.map(|c| c.effect(hash)) {
                Some(Ok(Some((_, file)))) => file.inputs.contains(&crate::effects::file::Input::Time),
                _ => true,
            };
            let by_clock = a.effects.iter().filter_map(|e| e.hash.as_ref()).any(times) || a.mask.as_ref().is_some_and(|m| m.on_picture);
            if check.is_some() && a.still && by_clock && b.source_in != a.source_in.plus(a.duration)? {
                return Err(apart(format!("{next:?} does not go on in time from {id:?}, and an effect or a matte on them goes by the time")));
            }
            if check.is_some() && a.group != b.group {
                let of = |c: &Clip| c.group.as_ref().map_or("in no group".to_string(), |g| format!("in group {g:?}"));
                return Err(apart(format!("{id:?} is {} and {next:?} {}; put both in one with group_range and clips, or take them out with group null, first", of(&a), of(&b))));
            }
            if a.speed != b.speed {
                return Err(apart("they play at different speeds; give both the same with set_speed first".into()));
            }
            // A cut leaves both parts all the ramps.
            if !a.alike(&b)? || a.ramps.iter().zip(&b.ramps).any(|(a, b)| a.from != b.from) {
                return Err(apart("their speed ramps differ: one was changed after the cut. Give both one speed with set_speed and no at first".into()));
            }
            if a.clear != b.clear {
                return Err(apart("one shows the transparency of its video and the other, from an older Tomada, the whole rectangle. Remove the older one and add it again first".into()));
            }
            if (a.transform, a.framing) != (b.transform, b.framing) {
                return Err(apart("their pictures are not drawn alike: the transform or the framing differs. Give both the same with set_transform first".into()));
            }
            if a.shutter != b.shutter {
                return Err(apart("their motion blur differs; give both the same with set_shutter first".into()));
            }
            if a.effects != b.effects {
                return Err(apart("their effects differ; give both the same effects first".into()));
            }
            if a.mask != b.mask {
                return Err(apart("their masks differ; give both the same mask with set_mask first".into()));
            }
            if !a.fade_out.is_zero() || !b.fade_in.is_zero() {
                return Err(apart("there is a fade at the cut; remove it with set_fade first".into()));
            }
            if a.gain_db != b.gain_db {
                return Err(apart(format!("their levels differ ({} dB and {} dB); give both the same with set_clip_gain first", a.gain_db, b.gain_db)));
            }
            // As a split left them: the second's keys are the first's, moved by the first's length.
            let mut shifted = b.clone();
            shift_keys(&mut shifted, a.duration)?;
            // One that hangs on a moment is the same one wherever that puts it in either half.
            let same = |a: &Keyframe, b: &Keyframe| a == b || a.on.is_some() && (&a.on, a.value, a.ease) == (&b.on, b.value, b.ease);
            let lanes = |a: &Keyframes, b: &Keyframes| (a.property, &a.effect, a.param) == (b.property, &b.effect, b.param) && a.keys.len() == b.keys.len() && a.keys.iter().zip(&b.keys).all(|(a, b)| same(a, b));
            if a.keyframes.len() != shifted.keyframes.len() || !a.keyframes.iter().zip(&shifted.keyframes).all(|(a, b)| lanes(a, b)) {
                return Err(apart("their keyframes differ; a split leaves both halves the same keys, and these have been changed since".into()));
            }
            let mut joined = Clip { link: link.clone().or(a.link.clone()), duration: a.duration.plus(b.duration)?, fade_out: b.fade_out, ..a.clone() };
            for g in &b.gains {
                let moved = Gain { offset: g.offset.plus(a.duration)?, ..g.clone() };
                match joined.gains.iter_mut().find(|held| held.id == g.id) {
                    None => joined.gains.push(moved),
                    // One level change that a cut divided: the two parts meet at the cut at one level.
                    Some(held) if held.ramp.is_zero() && g.ramp.is_zero() && held.gain_db == g.gain_db && held.offset.plus(held.duration)? == a.duration && g.offset.is_zero() => {
                        held.duration = held.duration.plus(g.duration)?;
                    }
                    // Two parts of one ramped change: the first's cut after is the second, and the reverse.
                    Some(held)
                        if !held.ramp.is_zero()
                            && (held.ramp, held.gain_db) == (g.ramp, g.gain_db)
                            && held.offset.plus(held.duration)? == a.duration
                            && g.offset.is_zero()
                            && held.cut_after == g.duration.plus(g.cut_after)?
                            && g.cut_before == held.cut_before.plus(held.duration)? =>
                    {
                        held.duration = held.duration.plus(g.duration)?;
                        held.cut_after = g.cut_after;
                    }
                    Some(_) => return Err(apart(format!("both have a level change with id {:?}, and the two are not one level change divided at the cut; remove or rename one with set_gain and remove_gain first", g.id))),
                }
            }
            place_gains(&mut joined)?;
            valid_fades(&joined)?;
            let before = tl.clips.clone();
            tl.clips.retain(|c| c.id != *id && c.id != *next);
            if let Err(e) = place_clip(tl, joined) {
                tl.clips = before;
                return Err(e);
            }
            // The transition out of the second now leaves from the joined clip; one on the cut goes.
            for t in tl.transitions.iter_mut().filter(|t| t.from == *next) {
                t.from = id.clone();
            }
            let links = (a.link.is_some() || b.link.is_some()).then(|| [a.link.clone(), b.link.clone()]);
            let stored = Op::JoinClips { id: id.clone(), next: next.clone(), alone: false, link: link.clone() };
            Ok((stored, Op::SplitClip { id: id.clone(), at: Some(at), frame: None, new_id: Some(next.clone()), source_in: (b.still && !b.source_in.is_zero()).then_some(b.source_in), alone: false, links }))
        }
        Op::SetTrack { stream, track, role, muted, gain_db, solo, hidden, locked } => {
            let tl = timeline(state)?;
            if *track > MAX_TRACK {
                return Err(invalid(format!("track must be between 0 and {MAX_TRACK}")));
            }
            if *stream == Some(Stream::Video) {
                if role.is_some() || muted.is_some() || gain_db.is_some() || solo.is_some() {
                    return Err(invalid("role, muted, gain_db and solo are for audio tracks; a video track takes hidden and locked"));
                }
                return locks::set_video_track(tl, *track, *hidden, *locked);
            }
            if hidden.is_some() {
                return Err(invalid("an audio track is left out with muted; hidden is for a video track (stream video)"));
            }
            if role.is_none() && muted.is_none() && gain_db.is_none() && solo.is_none() && locked.is_none() {
                return Err(invalid("set_track needs role, muted, gain_db or locked, or stream video with hidden or locked"));
            }
            let gain_db = gain_db.map(valid_level).transpose()?;
            // An old history replays as it was written; a new edit cannot store a solo.
            if check.is_some() && *solo == Some(true) {
                return Err(invalid("solo is no longer stored: it is for listening in the app, and never changes a mix, render or export. To hear some tracks alone, pass tracks to render_audio, render_range or audio_measure. solo false clears a solo an older Tomada stored"));
            }
            let before = audio_track(tl, *track);
            let after = AudioTrack { track: *track, role: role.unwrap_or(before.role), muted: muted.unwrap_or(before.muted), solo: solo.unwrap_or(before.solo), gain_db: gain_db.unwrap_or(before.gain_db), duck: before.duck.clone(), locked: locked.unwrap_or(before.locked) };
            if after == before {
                return Err(invalid("set_track changes nothing"));
            }
            put_audio_track(tl, after.clone());
            // The stored form has every field, the level only when either
            // side has one, so a history without levels reads as it always has.
            let leveled = before.gain_db != 0.0 || after.gain_db != 0.0;
            let latched = before.locked || after.locked;
            let whole = |t: AudioTrack| Op::SetTrack { stream: None, hidden: None, locked: latched.then_some(t.locked), track: t.track, role: Some(t.role), muted: Some(t.muted), gain_db: leveled.then_some(t.gain_db), solo: Some(t.solo) };
            Ok((whole(after), whole(before)))
        }
        Op::MoveTrack { stream, from, to } => {
            let tl = timeline(state)?;
            if *from > MAX_TRACK || *to > MAX_TRACK {
                return Err(invalid(format!("tracks are numbered 0 to {MAX_TRACK}")));
            }
            if from == to {
                return Err(invalid("move_track changes nothing: from and to are the same track"));
            }
            let used = tl.clips.iter().any(|c| c.stream == *stream && c.track == *from) || (*stream == Stream::Audio && tl.audio_tracks.iter().any(|t| t.track == *from)) || (*stream == Stream::Video && tl.video_tracks.iter().any(|t| t.track == *from));
            if !used {
                return Err(invalid(format!("{stream:?} track {from} has no clips or settings to move")));
            }
            // Where each track of this kind lands: `from` to `to`, the ones between one step toward `from`.
            let (f, t) = (*from, *to);
            let place = |n: u32| -> u32 {
                if n == f {
                    t
                } else if f < t && n > f && n <= t {
                    n - 1
                } else if t < f && n >= t && n < f {
                    n + 1
                } else {
                    n
                }
            };
            for c in tl.clips.iter_mut().filter(|c| c.stream == *stream) {
                c.track = place(c.track);
            }
            tl.clips.sort_by(|a, b| (a.stream, a.track, a.start, &a.id).cmp(&(b.stream, b.track, b.start, &b.id)));
            if *stream == Stream::Audio {
                for s in tl.audio_tracks.iter_mut() {
                    s.track = place(s.track);
                }
                tl.audio_tracks.sort_by_key(|s| s.track);
            } else {
                for s in tl.video_tracks.iter_mut() {
                    s.track = place(s.track);
                }
                tl.video_tracks.sort_by_key(|s| s.track);
                // A layer stays below the track it was put below.
                for track in state.layers.iter_mut().filter_map(|l| l.staging_mut()?.below_track.as_mut()) {
                    *track = place(*track);
                }
            }
            Ok((op.clone(), Op::MoveTrack { stream: *stream, from: *to, to: *from }))
        }
        Op::SetCanvas { width, height, places } => {
            if check.is_some() && !places.is_empty() {
                return Err(invalid("places is set by the engine when it undoes set_canvas; leave it out"));
            }
            let ok = |v: u32| (16..=crate::store::MAX_CANVAS).contains(&v);
            if !ok(*width) || !ok(*height) {
                return Err(invalid(format!("width and height must be between 16 and {}", crate::store::MAX_CANVAS)));
            }
            let before = state.canvas;
            let after = Canvas { width: *width, height: *height };
            if after == before {
                return Err(invalid("set_canvas changes nothing"));
            }
            let was = places_of(state);
            if places.is_empty() {
                // Keep each layer's offset from the centre: half the change each way.
                let dx = (after.width as f64 - before.width as f64) / 2.0;
                let dy = (after.height as f64 - before.height as f64) / 2.0;
                for layer in &mut state.layers {
                    shift_layer(layer, dx, dy);
                }
            } else {
                for place in places {
                    let layer = state.layers.iter_mut().find(|l| l.id() == place.layer).ok_or_else(|| invalid(format!("no layer {:?} to put back", place.layer)))?;
                    put_layer(layer, place);
                }
            }
            state.canvas = after;
            Ok((Op::SetCanvas { width: after.width, height: after.height, places: Vec::new() }, Op::SetCanvas { width: before.width, height: before.height, places: was }))
        }
        Op::SetTimelineRates { frame_rate, audio_rate, resamplers } => {
            if check.is_some() && !resamplers.is_empty() {
                return Err(invalid("resamplers is set by the engine; leave it out"));
            }
            let tl = timeline(state)?;
            let (fps, rate) = (frame_rate.unwrap_or(tl.frame_rate), audio_rate.unwrap_or(tl.audio_rate));
            if fps < Time::int(1) || fps > Time::int(240) || fps.den() > 1_000_000 || !(8000..=192_000).contains(&rate) {
                return Err(invalid("frame_rate must be between 1 and 240 (for example 30 or \"30000/1001\") and audio_rate between 8000 and 192000"));
            }
            if (fps, rate) == (tl.frame_rate, tl.audio_rate) {
                return Err(invalid("set_timeline_rates changes nothing"));
            }
            // A new edit only: an undo or replay of a stored one goes back exactly as it came.
            for c in tl.clips.iter().filter(|_| check.is_some()) {
                let (old, new) = match c.stream {
                    Stream::Video => (tl.frame_rate, fps),
                    Stream::Audio => (Time::int(tl.audio_rate as i64), Time::int(rate as i64)),
                };
                if holds_a_tick(c, old)? && !holds_a_tick(c, new)? {
                    let what = if c.stream == Stream::Video { format!("frame at {fps} fps") } else { format!("sample at {rate} Hz") };
                    return Err(invalid(format!("clip {:?} is {} s long and would hold no {what}; lengthen or remove it first", c.id, c.duration)));
                }
            }
            let was: Vec<ClipResampler> = tl.clips.iter().filter(|c| c.stream == Stream::Audio).map(|c| ClipResampler { clip: c.id.clone(), resampler: c.resampler.clone() }).collect();
            let now: Vec<ClipResampler> = match check {
                Some(check) => {
                    let mut now = Vec::new();
                    for c in tl.clips.iter().filter(|c| c.stream == Stream::Audio) {
                        let media = check.media(&c.media)?.ok_or_else(|| invalid(format!("clip {:?} uses media {} which is not imported", c.id, c.media)))?;
                        let source = media.audio.as_ref().map_or(rate, |a| a.sample_rate);
                        let (low, high) = crate::resample::RATES;
                        if source != rate && !(low..=high).contains(&source) {
                            return Err(invalid(format!("clip {:?} has {source} Hz audio; at {rate} Hz it would need resampling, and only sound between {low} and {high} Hz can be resampled", c.id)));
                        }
                        now.push(ClipResampler { clip: c.id.clone(), resampler: crate::ramp::resampler(c, source, rate).map(String::from) });
                    }
                    now
                }
                None if audio_rate.is_some() => resamplers.clone(),
                None => was.clone(),
            };
            for r in &now {
                let c = tl.clips.iter_mut().find(|c| c.id == r.clip && c.stream == Stream::Audio).ok_or_else(|| invalid(format!("no audio clip {:?}", r.clip)))?;
                c.resampler = r.resampler.clone();
            }
            let (old_fps, old_rate) = (tl.frame_rate, tl.audio_rate);
            tl.frame_rate = fps;
            tl.audio_rate = rate;
            let stored = Op::SetTimelineRates {
                frame_rate: (fps != old_fps).then_some(fps),
                audio_rate: (rate != old_rate).then_some(rate),
                resamplers: if rate != old_rate { now } else { Vec::new() },
            };
            let inverse = Op::SetTimelineRates {
                frame_rate: (fps != old_fps).then_some(old_fps),
                audio_rate: (rate != old_rate).then_some(old_rate),
                resamplers: if rate != old_rate { was } else { Vec::new() },
            };
            Ok((stored, inverse))
        }
        Op::SetTargetDuration { duration, frames } => {
            let tl = timeline(state)?;
            let after = match (duration, frames) {
                (Some(_), Some(_)) => return Err(invalid("give duration or frames, not both")),
                (Some(d), None) => Some(*d),
                (None, Some(f)) => Some(Time::int(*f).over(tl.frame_rate)?),
                (None, None) => None,
            };
            if after.is_some_and(|d| !d.is_positive() || d > Time::int(MAX_TARGET_SECONDS)) {
                return Err(invalid(format!("a target duration is more than 0 and at most {MAX_TARGET_SECONDS} s")));
            }
            if after == tl.target_duration {
                return Err(invalid("set_target_duration changes nothing"));
            }
            let before = std::mem::replace(&mut tl.target_duration, after);
            Ok((Op::SetTargetDuration { duration: after, frames: None }, Op::SetTargetDuration { duration: before, frames: None }))
        }
        Op::SetProjectName { name } => {
            if let Some(n) = name {
                let count = n.chars().count();
                if count == 0 || count > 200 || n.chars().any(char::is_control) || n.trim() != n {
                    return Err(invalid("a project name is 1 to 200 characters, without control characters or space at either end"));
                }
            }
            if *name == state.name {
                return Err(invalid("set_project_name changes nothing"));
            }
            let before = std::mem::replace(&mut state.name, name.clone());
            Ok((op.clone(), Op::SetProjectName { name: before }))
        }
        Op::SetMasterGain { gain_db } => {
            let tl = timeline(state)?;
            let after = valid_level(*gain_db)?;
            let before = tl.master_gain_db;
            if after == before {
                return Err(invalid("set_master_gain changes nothing"));
            }
            tl.master_gain_db = after;
            Ok((Op::SetMasterGain { gain_db: after }, Op::SetMasterGain { gain_db: before }))
        }
        Op::SetDuck { track, by, depth_db, attack, recovery } => {
            let tl = timeline(state)?;
            if *track > MAX_TRACK {
                return Err(invalid(format!("track must be between 0 and {MAX_TRACK}")));
            }
            let duck = valid_duck(Duck { by: by.clone(), depth_db: *depth_db, attack: *attack, recovery: *recovery })?;
            let before = audio_track(tl, *track);
            if before.duck.as_ref() == Some(&duck) {
                return Err(invalid("set_duck changes nothing"));
            }
            put_audio_track(tl, AudioTrack { duck: Some(duck.clone()), ..before.clone() });
            let set = |d: Duck| Op::SetDuck { track: *track, by: d.by, depth_db: d.depth_db, attack: d.attack, recovery: d.recovery };
            Ok((set(duck), before.duck.map_or(Op::RemoveDuck { track: *track }, set)))
        }
        Op::RemoveDuck { track } => {
            let tl = timeline(state)?;
            let before = audio_track(tl, *track);
            let Some(d) = before.duck.clone() else {
                return Err(invalid(format!("audio track {track} has no duck to remove")));
            };
            put_audio_track(tl, AudioTrack { duck: None, ..before });
            Ok((Op::RemoveDuck { track: *track }, Op::SetDuck { track: *track, by: d.by, depth_db: d.depth_db, attack: d.attack, recovery: d.recovery }))
        }
        Op::RestoreClip { clip } => {
            if !valid_id(&clip.id) {
                return Err(invalid("id must be 1 to 64 characters of a-z, A-Z, 0-9, '-' or '_'"));
            }
            let tl = timeline(state)?;
            if tl.clips.iter().any(|c| c.id == clip.id) {
                return Err(invalid(format!("a clip with id {:?} already exists", clip.id)));
            }
            let clip = whole_clip(tl, clip, check)?;
            let id = clip.id.clone();
            place_clip(tl, clip.clone())?;
            Ok((Op::RestoreClip { clip }, Op::RemoveClip { id, alone: false }))
        }
        Op::SetClipGain { clip, gain_db } => {
            let tl = timeline(state)?;
            let at = find_clip(tl, clip)?;
            let c = &mut tl.clips[at];
            let before = c.gain_db;
            let mut leveled = Clip { gain_db: *gain_db, ..c.clone() };
            valid_clip_gain(&mut leveled)?;
            let after = leveled.gain_db;
            if after == before {
                return Err(invalid("set_clip_gain changes nothing"));
            }
            c.gain_db = after;
            Ok((Op::SetClipGain { clip: clip.clone(), gain_db: after }, Op::SetClipGain { clip: clip.clone(), gain_db: before }))
        }
        Op::SetFade { clip, fade_in, fade_out } => {
            let tl = timeline(state)?;
            let at = find_clip(tl, clip)?;
            let c = &mut tl.clips[at];
            let before = (c.fade_in, c.fade_out);
            if fade_in.is_none() && fade_out.is_none() {
                return Err(invalid("set_fade needs fade_in, fade_out or both"));
            }
            c.fade_in = fade_in.unwrap_or(c.fade_in);
            c.fade_out = fade_out.unwrap_or(c.fade_out);
            if (c.fade_in, c.fade_out) == before {
                return Err(invalid("set_fade changes nothing"));
            }
            valid_fades(c)?;
            let stored = Op::SetFade { clip: clip.clone(), fade_in: Some(c.fade_in), fade_out: Some(c.fade_out) };
            Ok((stored, Op::SetFade { clip: clip.clone(), fade_in: Some(before.0), fade_out: Some(before.1) }))
        }
        Op::SetTransform { clip, x, y, scale, rotation, opacity, framing, zoom } => {
            let tl = timeline(state)?;
            if zoom.is_some() {
                return Err(invalid("a zoom comes to keys; it is not stored itself"));
            }
            let at = find_clip(tl, clip)?;
            let c = &mut tl.clips[at];
            if x.is_none() && y.is_none() && scale.is_none() && rotation.is_none() && opacity.is_none() && framing.is_none() {
                return Err(invalid("set_transform needs at least one of x, y, scale, rotation, opacity, framing and zoom"));
            }
            if c.stream != Stream::Video {
                return Err(invalid(format!("clip {clip:?} is an audio clip; a transform needs a video clip")));
            }
            let before = c.transform.unwrap_or(Transform::NONE);
            let framed = c.framing.unwrap_or(Framing::Stretch);
            let reframed = framing.unwrap_or(framed);
            // Negative zero is zero: one stored form for one picture.
            let or = |given: &Option<f64>, held: f64| given.map_or(held, |v| v + 0.0);
            let after = Transform { x: or(x, before.x), y: or(y, before.y), scale: or(scale, before.scale), rotation: or(rotation, before.rotation), opacity: or(opacity, before.opacity) };
            if after == before && reframed == framed {
                return Err(invalid("set_transform changes nothing"));
            }
            let kept = (after != Transform::NONE).then_some(after);
            let kept_framing = Some(reframed).filter(|f| *f != Framing::Stretch);
            valid_transform(&Clip { transform: kept, framing: kept_framing, ..c.clone() })?;
            c.transform = kept;
            c.framing = kept_framing;
            let whole = |t: Transform, f: Framing| Op::SetTransform { clip: clip.clone(), x: Some(t.x), y: Some(t.y), scale: Some(t.scale), rotation: Some(t.rotation), opacity: Some(t.opacity), framing: Some(f), zoom: None };
            Ok((whole(after, reframed), whole(before, framed)))
        }
        Op::AddEffect { clip: Some(clip), .. } | Op::UpdateEffect { clip: Some(clip), .. } | Op::RemoveEffect { clip: Some(clip), .. } => {
            let tl = timeline(state)?;
            let at = find_clip(tl, clip)?;
            let c = &mut tl.clips[at];
            let (was, lanes) = (c.effects.clone(), c.keyframes.clone());
            let mut apply = |check: Option<&dyn AssetCheck>| stored::apply(&format!("clip {clip:?}"), &mut c.effects, &mut c.keyframes, op, format!("fx-{rev}-{index_in_batch}"), check);
            let done = match (check, c.stream) {
                (Some(check), Stream::Audio) => apply(Some(&OnSound(check))),
                _ => apply(check),
            }?;
            valid_keyframes(c)?;
            if c.stream == Stream::Audio {
                valid_effects(c)?;
            }
            let on = (Some(clip.clone()), None);
            let held = |id: &String| was.iter().enumerate().find(|(_, e)| &e.id == id).map(|(i, e)| (i as u32, e.clone())).expect("it was found");
            let followed = matches!(&done, Op::UpdateEffect { follow: Some(_), .. });
            let inverse = match &done {
                Op::AddEffect { id, .. } => Op::RemoveEffect { clip: Some(clip.clone()), layer: None, group: None, id: id.clone().expect("an id was given") },
                Op::UpdateEffect { id, .. } => {
                    let (i, e) = held(id);
                    stored::update_op(on, &e, i, followed)
                }
                Op::RemoveEffect { id, .. } => {
                    let (i, e) = held(id);
                    stored::add_op(on, e, i, lanes.into_iter().filter(|l| l.effect.as_ref() == Some(id)).collect())
                }
                _ => unreachable!("an effect op stays one"),
            };
            Ok((done, inverse))
        }
        Op::SetKeyframe { clip: Some(clip), layer: _, property, effect, param, at, value, ease, on } => {
            let tl = timeline(state)?;
            let i = find_clip(tl, clip)?;
            let c = &mut tl.clips[i];
            let lane = lane_of(c, *property, effect, param)?;
            let value = value.map(|v| valid_key_value(*property, lane.2, v)).transpose()?;
            let existing = find_lane(c, &lane).and_then(|l| c.keyframes[l].keys.iter().find(|k| k.at == *at).cloned());
            let new = match &existing {
                Some(k) => {
                    if value.is_none() && ease.is_none() && on.is_none() {
                        return Err(invalid("set_keyframe on a key that exists needs value or ease"));
                    }
                    Keyframe { at: *at, value: value.unwrap_or(k.value), ease: ease.unwrap_or(k.ease), on: on.clone().or_else(|| k.on.clone()) }
                }
                None => {
                    let value = value.ok_or_else(|| invalid(format!("there is no key at {at} s; a new key needs a value")))?;
                    if check.is_some() && (at.is_negative() || *at > c.duration) {
                        return Err(invalid(format!("a new key must be on the clip, from 0 to {} s; {at} s is not", c.duration)));
                    }
                    if check.is_some() {
                        valid_key_time(*at)?;
                    }
                    Keyframe { at: *at, value, ease: ease.unwrap_or_default(), on: on.clone() }
                }
            };
            if existing.as_ref() == Some(&new) {
                return Err(invalid("set_keyframe changes nothing"));
            }
            let l = match find_lane(c, &lane) {
                Some(l) => l,
                None => {
                    c.keyframes.push(Keyframes { property: lane.0, effect: lane.1.clone(), param: lane.2, keys: Vec::new() });
                    c.keyframes.len() - 1
                }
            };
            let keys = &mut c.keyframes[l].keys;
            let all = keys.clone();
            keys.retain(|k| k.at != *at);
            keys.push(new.clone());
            keys.sort_by(|a, b| a.at.cmp(&b.at));
            sort_lanes(c);
            valid_keyframes(c)?;
            valid_effects(c)?;
            let whole = |k: Keyframe| Op::SetKeyframe { clip: Some(clip.clone()), layer: None, property: lane.0, effect: lane.1.clone(), param: lane.2, at: k.at, value: Some(k.value), ease: Some(k.ease), on: k.on };
            let inverse = match existing {
                // set_keyframe without a moment leaves a key on the one it has.
                Some(k) if k.on.is_none() && new.on.is_some() => Op::SetKeyframes { clip: Some(clip.clone()), layer: None, property: lane.0, effect: lane.1.clone(), param: lane.2, keys: all, part: None, repeat: None },
                Some(k) => whole(k),
                None => Op::RemoveKeyframe { clip: Some(clip.clone()), layer: None, property: lane.0, effect: lane.1.clone(), param: lane.2, at: *at },
            };
            Ok((whole(new), inverse))
        }
        Op::MoveKeyframe { clip: Some(clip), layer: _, property, effect, param, from, to } => {
            let tl = timeline(state)?;
            let i = find_clip(tl, clip)?;
            let c = &mut tl.clips[i];
            let lane = lane_of(c, *property, effect, param)?;
            let l = find_lane(c, &lane).ok_or_else(|| invalid(format!("{property:?} of clip {clip:?} has no keys").to_lowercase()))?;
            if from == to {
                return Err(invalid("move_keyframe changes nothing"));
            }
            if check.is_some() && (to.is_negative() || *to > c.duration) {
                return Err(invalid(format!("a key moves to a time on the clip, from 0 to {} s; {to} s is not", c.duration)));
            }
            if check.is_some() {
                valid_key_time(*to)?;
            }
            let keys = &mut c.keyframes[l].keys;
            if keys.iter().any(|k| k.at == *to) {
                return Err(invalid(format!("there is a key at {to} s already; remove it first")));
            }
            let k = keys.iter_mut().find(|k| k.at == *from).ok_or_else(|| invalid(format!("there is no key at {from} s")))?;
            k.at = *to;
            keys.sort_by(|a, b| a.at.cmp(&b.at));
            let inverse = Op::MoveKeyframe { clip: Some(clip.clone()), layer: None, property: lane.0, effect: lane.1.clone(), param: lane.2, from: *to, to: *from };
            Ok((Op::MoveKeyframe { clip: Some(clip.clone()), layer: None, property: lane.0, effect: lane.1, param: lane.2, from: *from, to: *to }, inverse))
        }
        Op::RemoveKeyframe { clip: Some(clip), layer: _, property, effect, param, at } => {
            let tl = timeline(state)?;
            let i = find_clip(tl, clip)?;
            let c = &mut tl.clips[i];
            let lane = lane_of(c, *property, effect, param)?;
            let l = find_lane(c, &lane).ok_or_else(|| invalid(format!("{property:?} of clip {clip:?} has no keys").to_lowercase()))?;
            let keys = &mut c.keyframes[l].keys;
            let j = keys.iter().position(|k| k.at == *at).ok_or_else(|| invalid(format!("there is no key at {at} s")))?;
            let k = keys.remove(j);
            if keys.is_empty() {
                c.keyframes.remove(l);
            }
            let inverse = Op::SetKeyframe { clip: Some(clip.clone()), layer: None, property: lane.0, effect: lane.1.clone(), param: lane.2, at: k.at, value: Some(k.value), ease: Some(k.ease), on: k.on };
            Ok((Op::RemoveKeyframe { clip: Some(clip.clone()), layer: None, property: lane.0, effect: lane.1, param: lane.2, at: *at }, inverse))
        }
        Op::ClearKeyframes { clip: Some(clip), layer: _, property, effect, param } => {
            let tl = timeline(state)?;
            let i = find_clip(tl, clip)?;
            let c = &mut tl.clips[i];
            let lane = lane_of(c, *property, effect, param)?;
            let l = find_lane(c, &lane).ok_or_else(|| invalid(format!("{property:?} of clip {clip:?} has no keys to clear").to_lowercase()))?;
            let gone = c.keyframes.remove(l);
            let inverse = Op::SetKeyframes { clip: Some(clip.clone()), layer: None, property: lane.0, effect: lane.1.clone(), param: lane.2, keys: gone.keys, part: None, repeat: None };
            Ok((Op::ClearKeyframes { clip: Some(clip.clone()), layer: None, property: lane.0, effect: lane.1, param: lane.2 }, inverse))
        }
        Op::SetKeyframes { clip: Some(clip), layer: _, property, effect, param, keys, part, repeat } => {
            if part.is_some() || repeat.is_some() {
                return Err(invalid("part and repeat are for a vector layer"));
            }
            let tl = timeline(state)?;
            let i = find_clip(tl, clip)?;
            let c = &mut tl.clips[i];
            let lane = lane_of(c, *property, effect, param)?;
            if check.is_some() {
                keys.iter().try_for_each(|k| valid_key_time(k.at))?;
            }
            let mut new = keys.iter().map(|k| Ok(Keyframe { value: valid_key_value(*property, lane.2, k.value)?, ..k.clone() })).collect::<Result<Vec<_>>>()?;
            new.sort_by(|a, b| a.at.cmp(&b.at));
            staging::apart(*property, &new)?;
            let before = match find_lane(c, &lane) {
                Some(l) => c.keyframes.remove(l).keys,
                None => Vec::new(),
            };
            if before == new {
                return Err(invalid("set_keyframes changes nothing"));
            }
            if !new.is_empty() {
                c.keyframes.push(Keyframes { property: lane.0, effect: lane.1.clone(), param: lane.2, keys: new.clone() });
                sort_lanes(c);
            }
            valid_keyframes(c)?;
            valid_effects(c)?;
            let whole = |keys: Vec<Keyframe>| Op::SetKeyframes { clip: Some(clip.clone()), layer: None, property: lane.0, effect: lane.1.clone(), param: lane.2, keys, part: None, repeat: None };
            Ok((whole(new), whole(before)))
        }
        Op::RemoveClip { id, alone: _ } => {
            let tl = timeline(state)?;
            let c = tl.clips.remove(find_clip(tl, id)?);
            // A clip that holds no more than add_clip can say is put back by add_clip, as it always was.
            let inverse = if c.sound.is_none() && c.fade_in.is_zero() && c.fade_out.is_zero() && c.transform.is_none() && c.framing.is_none() && c.gain_db == 0.0 && c.effects.is_empty() && c.keyframes.is_empty() && c.mask.is_none() && c.speed.is_none() && !c.ramped() && c.shutter.is_none() && c.group.is_none() {
                Op::AddClip { id: Some(c.id), media: c.media, stream: c.stream, track: Some(c.track), start: c.start, source_in: c.source_in, duration: c.duration, gains: c.gains, resampler: c.resampler, framing: None, still: c.still, clear: c.clear, sound: None, link: c.link }
            } else {
                Op::RestoreClip { clip: c }
            };
            Ok((Op::RemoveClip { id: id.clone(), alone: false }, inverse))
        }
        Op::LoadKeys { .. } => Err(invalid("load_keys comes to other edits; it is not one itself")),
        Op::SetPlot { .. } => Err(invalid("set_plot comes to other edits; it is not one itself")),
        Op::ShiftFrom { .. } => Err(invalid("shift_from comes to other edits; it is not one itself")),
        Op::TakeOut { .. } => Err(invalid("take_out comes to other edits; it is not one itself")),
        Op::ReplaceMedia { .. } => Err(invalid("replace_media comes to another edit; it is not one itself")),
        Op::SetSpeed { .. } => Err(invalid("set_speed comes to other edits; it is not one itself")),
        Op::ReplaceClips { clips } => replace_clips(timeline(state)?, clips, check),
        Op::ShiftClips { clips, by } => crate::speed::shift(timeline(state)?, clips, *by),
        Op::LinkClips { clips, linked, links } => crate::links::apply(timeline(state)?, clips, *linked, links.as_deref(), format!("link-{rev}-{index_in_batch}")),
        Op::SetGain { clip, id, start, end, offset, duration, gain_db, ramp } => {
            let tl = timeline(state)?;
            let at = find_clip(tl, clip)?;
            let c = &mut tl.clips[at];
            let (offset, duration) = match (start, end, offset, duration) {
                (Some(start), Some(end), None, None) => (start.minus(c.start)?, end.minus(*start)?),
                (None, None, Some(offset), Some(duration)) => (*offset, *duration),
                _ => return Err(invalid("set_gain needs start and end (timeline seconds) or offset and duration (seconds of the clip), not a mix of them")),
            };
            let id = id.clone().unwrap_or_else(|| format!("gain-{rev}-{index_in_batch}"));
            let new = Gain { id: id.clone(), offset, duration, gain_db: *gain_db, ramp: *ramp, cut_before: Time::ZERO, cut_after: Time::ZERO };
            let before = c.gains.iter().position(|g| g.id == id).map(|i| c.gains.remove(i));
            if before.as_ref() == Some(&new) {
                return Err(invalid("set_gain changes nothing"));
            }
            c.gains.push(new);
            place_gains(c)?;
            let stored = Op::SetGain { clip: clip.clone(), id: Some(id.clone()), start: None, end: None, offset: Some(offset), duration: Some(duration), gain_db: *gain_db, ramp: *ramp };
            let inverse = match before {
                Some(g) => set_gain_op(clip, g),
                None => Op::RemoveGain { clip: clip.clone(), id },
            };
            Ok((stored, inverse))
        }
        Op::RestoreGain { clip, gain } => {
            if check.is_some() {
                return Err(invalid("restore_gain is what the engine stores to undo an edit; use set_gain"));
            }
            let tl = timeline(state)?;
            let at = find_clip(tl, clip)?;
            let c = &mut tl.clips[at];
            let before = c.gains.iter().position(|g| g.id == gain.id).map(|i| c.gains.remove(i));
            c.gains.push(gain.clone());
            place_gains(c)?;
            let inverse = match before {
                Some(g) => set_gain_op(clip, g),
                None => Op::RemoveGain { clip: clip.clone(), id: gain.id.clone() },
            };
            Ok((op.clone(), inverse))
        }
        Op::RemoveGain { clip, id } => {
            let tl = timeline(state)?;
            let at = find_clip(tl, clip)?;
            let c = &mut tl.clips[at];
            let i = c.gains.iter().position(|g| &g.id == id).ok_or_else(|| invalid(format!("clip {clip:?} has no gain with id {id:?}")))?;
            let g = c.gains.remove(i);
            Ok((op.clone(), set_gain_op(clip, g)))
        }
        Op::SetMask { .. } | Op::SetLayer { .. } | Op::RestoreLayer { .. } | Op::AddEffect { .. } | Op::UpdateEffect { .. } | Op::RemoveEffect { .. } | Op::SetKeyframe { .. } | Op::MoveKeyframe { .. } | Op::RemoveKeyframe { .. } | Op::ClearKeyframes { .. } | Op::SetKeyframes { .. } => unreachable!("mask::apply and staging::apply answer these first"),
        Op::SetFigure { .. } => unreachable!("figure::apply answers it first"),
        Op::SetShutter { .. } => unreachable!("shutter::apply answers it first"),
        Op::SetGroup { .. } | Op::MoveGroup { .. } | Op::TrimGroup { .. } | Op::RenameGroup { .. } | Op::RemoveGroup { .. } | Op::ShiftBeside { .. } | Op::GroupRange { .. } | Op::RestoreLayers { .. } => unreachable!("groups::apply answers these first"),
        Op::SetMoment { .. } | Op::RemoveMoment { .. } | Op::FollowMoments { .. } => crate::moments::apply(state, op),
        Op::SetSequence { .. } | Op::RemoveSequence { .. } | Op::RestoreSequence { .. } | Op::Within { .. } => unreachable!("apply_whole gave it to crate::sequence"),
        Op::RestoreState { .. } => unreachable!("apply_whole answers it"),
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

    /// Every asset is a font with every glyph.
    struct Fonts;
    impl AssetCheck for Fonts {
        fn effect(&self, _: &str) -> Result<Option<(String, Manifest)>> {
            Ok(None)
        }
        fn kind(&self, _: &str) -> Result<Option<AssetKind>> {
            Ok(Some(AssetKind::Font))
        }
        fn missing_glyphs(&self, _: &str, _: &str) -> Result<Vec<char>> {
            Ok(Vec::new())
        }
        fn media(&self, _: &str) -> Result<Option<MediaInfo>> {
            Ok(None)
        }
        fn shape_text(&self, _: &Text) -> Result<()> {
            Ok(())
        }
        fn svg_paths(&self, _: &str) -> Result<Vec<String>> {
            Ok(Vec::new())
        }
        fn place_vector(&self, _: &Vector, _: f64) -> Result<()> {
            Ok(())
        }
        fn svg(&self, _: &str) -> Result<Vec<u8>> {
            Ok(Vec::new())
        }
        fn lay_scene(&self, _: &crate::solid::Space) -> Result<crate::solid::Past> {
            Ok(Default::default())
        }
        fn camera(&self, _: &crate::contract::Scene, _: Time) -> Result<crate::effects::look::Camera> {
            Err(invalid("no cameras here"))
        }
        fn sound(&self, _: &str, _: Option<&str>, _: &crate::effects::EffectParams, _: &crate::effects::EffectParams) -> Result<crate::sounds::file::Ready> {
            Err(invalid("no sounds here"))
        }
    }

    /// Removing a layer and undoing it loses nothing. Every field is written out and none is left at its
    /// default, so a new one does not compile here until it is given a value too.
    #[test]
    fn a_removed_layer_comes_back_with_every_field() {
        use crate::contract::{Direction, PathEdit, TextKind, TextRange, Title, VectorKind};
        use crate::staging::Anchor;
        let staging = || Staging {
            start_on: Some(Tie { moment: "m".into(), offset: Time::int(1) }),
            start: Time::int(2),
            duration: Some(Time::int(3)),
            end_on: Some(Tie { moment: "m".into(), offset: Time::int(2) }),
            anchor: Some(Anchor { x: 0.0, y: 1.0 }),
            below_track: Some(2),
            hidden: true,
            locked: true,
            blend: crate::staging::Blend::Add,
            follow: Some(crate::staging::Follow::Clip(crate::staging::ClipPoint { clip: "c".into(), x: 1.0, y: 2.0, at: Time::int(1) })),
            shutter: Some(90),
            group: Some("a/b".into()),
            effects: vec![serde_json::from_str(r#"{ "id": "e", "effect": "blur", "radius": 3 }"#).unwrap()],
            keyframes: vec![crate::contract::Keyframes { property: Animated::Opacity, effect: None, param: None, keys: vec![Keyframe { at: Time::ZERO, value: KeyValue::Number(0.5), ease: Default::default(), on: None }] }],
            many_keys: false,
        };
        let motion = || serde_json::from_str::<Option<Motion>>(r#"{ "blur": { "base": 3 } }"#).unwrap();
        let layers = [
            Layer::Title(Title { id: "a".into(), text: "t".into(), font: "f".into(), size_px: 9.0, x: 1.0, y: 2.0, align: Align::Right, color: "#010203".into(), opacity: 0.5, tracking_px: 4.0 }),
            Layer::Text(Text {
                kind: TextKind::Text,
                id: "b".into(),
                text: "word".into(),
                font: "f".into(),
                fallback: vec!["g".into()],
                size_px: 9.0,
                x: 1.0,
                y: 2.0,
                align: Align::Right,
                direction: Direction::Rtl,
                color: "#010203".into(),
                opacity: 0.5,
                tracking_px: 4.0,
                line_height: None,
                ranges: vec![TextRange { id: "r".into(), start: 0, end: 2 }],
                motion: motion(),
                number: None,
                word_times: vec![Time::ZERO, Time::int(1)],
                staging: staging(),
            }),
            Layer::Vector(Vector {
                kind: VectorKind::Vector,
                id: "c".into(),
                svg: "s".into(),
                x: 1.0,
                y: 2.0,
                scale: 3.0,
                opacity: 0.5,
                paths: vec![PathEdit { path: "p".into(), d: Some("M0 0H1".into()), fill: Some("none".into()), opacity: Some(0.5) }],
                motion: motion(), figure: None,
                staging: staging(),
            }),
        ];
        // Alone, each field of the staging, so none is kept only because another is there.
        let alone: [fn(&mut Staging, Staging); 10] = [|s, f| s.end_on = f.end_on, |s, f| s.effects = f.effects, |s, f| s.group = f.group, |s, f| s.start = f.start, |s, f| s.duration = f.duration, |s, f| s.anchor = f.anchor, |s, f| s.below_track = f.below_track, |s, f| s.hidden = f.hidden, |s, f| s.locked = f.locked, |s, f| s.keyframes = f.keyframes];
        let mut cases = vec![layers.to_vec()];
        for set in alone {
            cases.push(layers.iter().cloned().map(|mut l| {
                if let Some(s) = l.staging_mut() {
                    *s = Staging::default();
                    set(s, staging());
                }
                l
            }).collect());
        }
        for layers in cases {
            let mut s = State { name: None, canvas: Canvas { width: 64, height: 64 }, background: None, layers: vec![], timeline: Some(Timeline { frame_rate: Time::int(30), audio_rate: 48000, clips: vec![], audio_tracks: vec![], video_tracks: vec![], master_gain_db: 0.0, target_duration: None, transitions: Vec::new(), captions: None, around: Vec::new(), began: Vec::new(), placed: Vec::new(), scenes: Vec::new(), lasts: None }), layer_groups: vec![], moments: Vec::new(), sequences: Vec::new() };
            s.layers = layers;
            let whole = state_hash(&s);
            for id in ["a", "b", "c"] {
                let (_, undo) = apply(&mut s, &Op::RemoveLayer { id: id.into() }, 1, 0, None).unwrap();
                assert_ne!(state_hash(&s), whole);
                let undo: Op = serde_json::from_str(&serde_json::to_string(&undo).unwrap()).unwrap();
                apply(&mut s, &undo, 2, 0, None).unwrap();
                assert_eq!(state_hash(&s), whole, "layer {id}");
            }
            // As older engines stored it for a layer with nothing more: still undone.
            let Layer::Text(b) = &s.layers[1] else { unreachable!() };
            let old = add_text_op(b, 1);
            apply(&mut s, &Op::RemoveLayer { id: "b".into() }, 3, 0, None).unwrap();
            apply(&mut s, &old, 4, 0, None).unwrap();
            assert_eq!(s.layers[1].id(), "b");
        }
    }

    /// A cue time past the bound that an earlier engine stored replays,
    /// undoes and redoes; a live edit is refused it, and a live edit of
    /// another part of the track still works.
    #[test]
    fn stored_cue_times_past_the_bound_replay_and_only_live_edits_are_refused() {
        let tl = Timeline { frame_rate: Time::int(30), audio_rate: 48000, clips: vec![], audio_tracks: vec![], video_tracks: vec![], master_gain_db: 0.0, target_duration: None, transitions: vec![], captions: None, around: Vec::new(), began: Vec::new(), placed: Vec::new(), scenes: Vec::new(), lasts: None };
        let mut s = State { name: None, canvas: Canvas { width: 64, height: 64 }, background: None, layers: vec![], timeline: Some(tl), layer_groups: vec![], moments: Vec::new(), sequences: Vec::new() };
        let far = Time::new(9_000_000_000_000_000_000, 1).unwrap();
        let big = Cue { id: "big".into(), start: Time::ZERO, end: far, text: "Far".into(), heard: None, style: None, group: None, words: Vec::new() };
        let stored = Op::SetCaptions { captions: Some(Captions { cues: vec![big], locked: true, ..Default::default() }) };
        let empty = s.clone();
        let (_, undo) = apply(&mut s, &stored, 1, 0, None).unwrap();
        let replayed = s.clone();
        apply(&mut s, &undo, 2, 0, None).unwrap();
        assert_eq!(state_hash(&s), state_hash(&empty));
        apply(&mut s, &stored, 3, 0, None).unwrap();
        assert_eq!(state_hash(&s), state_hash(&replayed));

        // Live: the same op is refused, and the locked track can still be unlocked and edited.
        let e = apply(&mut empty.clone(), &stored, 4, 0, Some(&Fonts)).unwrap_err();
        assert!(e.message.contains("at most 1000000 s"), "{}", e.message);
        apply(&mut s, &Op::SetCaptionTrack { hidden: None, locked: Some(false) }, 4, 0, Some(&Fonts)).unwrap();
        let add = Op::AddCue { start: Time::ZERO, end: Time::int(1), text: "x".into(), id: Some("a".into()), words: None };
        assert!(apply(&mut s.clone(), &add, 5, 0, Some(&Fonts)).unwrap_err().message.contains("overlap"));
        apply(&mut s, &Op::UpdateCue { id: "big".into(), start: None, end: Some(Time::int(5)), text: None, words: None }, 5, 0, Some(&Fonts)).unwrap();
        apply(&mut s, &Op::AddCue { start: Time::int(5), end: Time::int(6), text: "y".into(), id: Some("b".into()), words: None }, 6, 0, Some(&Fonts)).unwrap();
    }

    #[test]
    fn every_op_is_undone_by_its_inverse() {
        let mut s = State { name: None, canvas: Canvas { width: 64, height: 64 }, background: None, layers: vec![], timeline: None, layer_groups: vec![], moments: Vec::new(), sequences: Vec::new() };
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
        assert_eq!(s.layers[0].id(), "title-1-1");
        for (i, inverse) in inverses.iter().enumerate().rev() {
            apply(&mut s, inverse, 2, 0, None).unwrap();
            assert_eq!(state_hash(&s), hashes[i], "inverse of op {i}");
        }
    }

    #[test]
    fn invalid_ops_are_refused() {
        let mut s = State { name: None, canvas: Canvas { width: 64, height: 64 }, background: None, layers: vec![], timeline: None, layer_groups: vec![], moments: Vec::new(), sequences: Vec::new() };
        assert!(apply(&mut s, &add(""), 1, 0, None).is_err());
        assert!(apply(&mut s, &add("two\nlines"), 1, 0, None).is_err());
        assert!(apply(&mut s, &Op::RemoveLayer { id: "nope".into() }, 1, 0, None).is_err());
        let unknown: std::result::Result<Op, _> = serde_json::from_str(r#"{"op":"remove_layer","id":"a","extra":1}"#);
        assert!(unknown.is_err(), "unknown fields are refused");
    }

    #[test]
    fn ranges_follow_a_replacement_or_refuse_it() {
        let r = |id: &str, start, end| TextRange { id: id.into(), start, end };
        let ranges = [r("before", 0, 3), r("around", 2, 9), r("exact", 4, 7), r("inside", 5, 6), r("across", 6, 10), r("after", 7, 12), r("touch", 3, 4)];
        // Replace 4..7 with five characters.
        let (kept, cut) = (remap_ranges(&ranges[..3], 4, 7, 5).unwrap(), remap_ranges(&ranges, 4, 7, 5).unwrap_err());
        assert_eq!(kept, [r("before", 0, 3), r("around", 2, 11), r("exact", 4, 9)]);
        assert_eq!(cut, [r("inside", 5, 6), r("across", 6, 10)]);
        assert_eq!(remap_ranges(&ranges[5..], 4, 7, 5).unwrap(), [r("after", 9, 14), r("touch", 3, 4)]);
        // An insertion is before a range that starts there and after one that ends there.
        assert_eq!(remap_ranges(&ranges[..3], 4, 4, 2).unwrap(), [r("before", 0, 3), r("around", 2, 11), r("exact", 6, 9)]);
        assert_eq!(remap_ranges(&[r("exact", 4, 7)], 7, 7, 2).unwrap(), [r("exact", 4, 7)]);
        // Deleting everything a range holds would empty it.
        assert_eq!(remap_ranges(&[r("exact", 4, 7)], 4, 7, 0).unwrap_err(), [r("exact", 4, 7)]);
        assert_eq!(remap_ranges(&[r("around", 2, 9)], 4, 7, 0).unwrap(), [r("around", 2, 6)]);
        // The smallest replacement keeps whole graphemes: the accent goes with its letter.
        assert_eq!(smallest_edit("Open the first cut", "Open the final cut"), (11, 14, 3));
        assert_eq!(smallest_edit("cafe", "cafe\u{301}"), (3, 4, 2));
        assert_eq!(smallest_edit("aaa", "aa"), (2, 3, 0));
        assert_eq!(smallest_edit("same", "same"), (4, 4, 0));
    }

    #[test]
    fn text_and_vector_ops_are_undone_by_their_inverses() {
        let r = |id: &str, start, end| TextRange { id: id.into(), start, end };
        let mut s = State { name: None, canvas: Canvas { width: 64, height: 64 }, background: None, layers: vec![], timeline: None, layer_groups: vec![], moments: Vec::new(), sequences: Vec::new() };
        let update = |text: Option<&str>, ranges: Option<Vec<TextRange>>, x: Option<f64>| Op::UpdateText { number: None, word_times: None, 
            id: "t".into(),
            text: text.map(str::to_string),
            font: None,
            fallback: None,
            size_px: None,
            x,
            y: None,
            align: None,
            direction: None,
            color: None,
            opacity: None,
            tracking_px: None,
            line_height: None,
            ranges,
        };
        let path = |d: Option<Option<&str>>, fill: Option<Option<&str>>, opacity| Op::UpdatePath { layer: "v".into(), path: "p".into(), d: d.map(|v| v.map(str::to_string)), fill: fill.map(|v| v.map(str::to_string)), opacity };
        let ops = [
            Op::AddText { start_on: None, end_on: None, number: None, word_times: Vec::new(),
                id: Some("t".into()),
                index: None,
                text: "one two".into(),
                font: "f".into(),
                fallback: vec!["g".into()],
                size_px: 20.0,
                x: 1.0,
                y: 2.0,
                align: Align::Left,
                direction: crate::contract::Direction::Auto,
                color: "#ABCDEF".into(),
                opacity: 1.0,
                tracking_px: 0.0,
                line_height: None,
                ranges: vec![r("two", 4, 7), r("one", 0, 3)],
                motion: None,
                start: Time::ZERO,
                duration: None,
                below_track: None, group: None
            },
            Op::EditText { id: "t".into(), start: 0, end: 3, text: "".into() }, // refused below, replaced by the next
            Op::EditText { id: "t".into(), start: 3, end: 4, text: " and ".into() },
            update(Some("one or two"), None, Some(5.0)),
            update(Some("x"), Some(vec![r("x", 0, 1)]), None),
            Op::SetRange { layer: "t".into(), range: "x".into(), start: 0, end: 1 }, // changes nothing, refused
            Op::SetRange { layer: "t".into(), range: "y".into(), start: 0, end: 1 },
            Op::RemoveRange { layer: "t".into(), range: "x".into() },
            Op::AddVector { start_on: None, end_on: None, id: Some("v".into()), index: Some(0), svg: "s".into(), path: None, fill: None, effect: None, params: None, follow: None, x: 0.0, y: 0.0, scale: 2.0, opacity: 1.0, paths: vec![], motion: None, start: Time::ZERO, duration: None, below_track: None, group: None },
            path(Some(Some("M0 0h1v1z")), Some(Some("#FF0000")), Some(Some(0.5))),
            path(Some(None), Some(Some("none")), None),
            path(None, Some(None), Some(None)),
            Op::UpdateVector { id: "v".into(), x: Some(3.0), y: None, scale: Some(0.5), opacity: None },
            Op::RemoveLayer { id: "v".into() },
            Op::RemoveLayer { id: "t".into() },
        ];
        let mut replayed = s.clone();
        let (mut inverses, mut hashes) = (Vec::new(), vec![state_hash(&s)]);
        for (i, op) in ops.iter().enumerate() {
            let mut next = s.clone();
            let Ok((stored, inverse)) = apply(&mut next, op, 1, i, None) else {
                assert!([1, 5].contains(&i), "op {i} should apply");
                continue;
            };
            assert!(![1, 5].contains(&i), "op {i} should be refused");
            s = next;
            // The stored form replays to the same state, and survives the trip through JSON.
            let through_json: Op = serde_json::from_str(&serde_json::to_string(&stored).unwrap()).unwrap();
            assert_eq!(through_json, stored);
            apply(&mut replayed, &through_json, 99, 99, None).unwrap();
            assert_eq!(state_hash(&replayed), state_hash(&s), "op {i}");
            inverses.push(serde_json::from_str::<Op>(&serde_json::to_string(&inverse).unwrap()).unwrap());
            hashes.push(state_hash(&s));
        }
        assert!(s.layers.is_empty());
        for (i, inverse) in inverses.iter().enumerate().rev() {
            apply(&mut s, inverse, 2, 0, None).unwrap();
            assert_eq!(state_hash(&s), hashes[i], "inverse of applied op {i}");
        }
        // The state itself reads back from JSON, each layer as its own kind.
        apply(&mut s, &ops[0], 1, 0, None).unwrap();
        apply(&mut s, &ops[8], 1, 0, None).unwrap();
        apply(&mut s, &ops[9], 1, 0, None).unwrap();
        let back: State = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        assert!(matches!((&back.layers[0], &back.layers[1]), (Layer::Vector(v), Layer::Text(t)) if v.paths[0].fill.as_deref() == Some("#ff0000") && t.ranges[0].id == "one" && t.color == "#abcdef"));
        // null and absent are different things in update_path.
        let cleared: Op = serde_json::from_str(r#"{"op":"update_path","layer":"v","path":"p","d":null}"#).unwrap();
        assert_eq!(cleared, path(Some(None), None, None));
        assert_eq!(serde_json::to_string(&cleared).unwrap(), r#"{"op":"update_path","layer":"v","path":"p","d":null}"#);
    }

    /// 0.4.0 began a picture's clock again at each cut and said nothing of it.
    #[test]
    fn a_picture_cut_by_an_older_engine_keeps_its_clock_as_it_was() {
        let timeline = Timeline { frame_rate: Time::int(30), audio_rate: 48000, clips: vec![], audio_tracks: vec![], video_tracks: vec![], master_gain_db: 0.0, target_duration: None, transitions: Vec::new(), captions: None, around: Vec::new(), began: Vec::new(), placed: Vec::new(), scenes: Vec::new(), lasts: None };
        let mut s = State { name: None, canvas: Canvas { width: 64, height: 64 }, background: None, layers: vec![], timeline: Some(timeline), layer_groups: Vec::new(), moments: Vec::new(), sequences: Vec::new() };
        let clocks = |s: &State| s.timeline.as_ref().unwrap().clips.iter().map(|c| c.source_in).collect::<Vec<_>>();
        let mut undo = Vec::new();
        for op in [
            r#"{"op":"add_clip","id":"p","media":"m","stream":"video","track":0,"start":"2","source_in":"0","duration":"4","still":true}"#,
            r#"{"op":"split_clip","id":"p","at":"4","new_id":"q"}"#,
            r#"{"op":"trim_clip","id":"q","edge":"start","to":"5"}"#,
            r#"{"op":"trim_clip","id":"p","edge":"start","to":"1"}"#,
        ] {
            let op: Op = serde_json::from_str(op).unwrap();
            let before = state_hash(&s);
            let (stored, inverse) = apply(&mut s, &op, 1, 0, None).unwrap();
            assert_eq!(stored, op);
            assert!(!serde_json::to_string(&inverse).unwrap().contains("source_in"), "an older engine can undo it: {inverse:?}");
            undo.push((inverse, before));
        }
        assert_eq!(clocks(&s), [Time::ZERO; 2]);
        for (inverse, before) in undo.into_iter().rev() {
            apply(&mut s, &inverse, 2, 0, None).unwrap();
            assert_eq!(state_hash(&s), before);
        }
    }

    #[test]
    fn a_move_keeps_the_source_and_is_undone_exactly() {
        let t = |n, d| Time::new(n, d).unwrap();
        let mut s = State {
            moments: Vec::new(),
            name: None,
            canvas: Canvas { width: 64, height: 64 },
            background: None,
            layers: vec![],
            timeline: Some(Timeline { frame_rate: t(30000, 1001), audio_rate: 48000, clips: vec![], audio_tracks: vec![], video_tracks: vec![], master_gain_db: 0.0, target_duration: None, transitions: Vec::new(), captions: None, around: Vec::new(), began: Vec::new(), placed: Vec::new(), scenes: Vec::new(), lasts: None }),
            layer_groups: Vec::new(),
            sequences: Vec::new(),
        };
        let clip = |id: &str, stream, track: u32, start: Time, source_in: Time, duration: Time| Op::AddClip { id: Some(id.into()), media: "m".into(), stream, track: Some(track), start, source_in, duration, gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None };
        apply(&mut s, &clip("talk", Stream::Video, 0, Time::ZERO, Time::ZERO, Time::int(4)), 1, 0, None).unwrap();
        apply(&mut s, &clip("insert", Stream::Video, 1, t(3, 2), t(1, 3), Time::int(1)), 1, 1, None).unwrap();
        let before = state_hash(&s);
        let (stored, inverse) = apply(&mut s, &Op::MoveClip { id: "insert".into(), start: None, delta_frames: Some(-6), track: None, alone: false }, 2, 0, None).unwrap();
        let moved = s.timeline.as_ref().unwrap().clips.iter().find(|c| c.id == "insert").unwrap().clone();
        assert_eq!(moved.start, t(3, 2).minus(t(6 * 1001, 30000)).unwrap());
        assert_eq!((moved.source_in, moved.duration), (t(1, 3), Time::int(1)));
        assert_eq!(stored, Op::MoveClip { id: "insert".into(), start: Some(moved.start), delta_frames: None, track: None, alone: false }, "the stored form is resolved");
        apply(&mut s, &inverse, 3, 0, None).unwrap();
        assert_eq!(state_hash(&s), before);

        // Same track: touching is fine, overlapping is not, and a refused move leaves a copy untouched.
        apply(&mut s, &clip("next", Stream::Video, 1, t(5, 2), Time::ZERO, Time::int(1)), 4, 0, None).unwrap();
        let mut copy = s.clone();
        assert!(apply(&mut copy, &Op::MoveClip { id: "next".into(), start: Some(t(12, 5)), delta_frames: None, track: None, alone: false }, 5, 0, None).is_err());
        assert!(apply(&mut s, &Op::MoveClip { id: "insert".into(), start: Some(t(-1, 2)), delta_frames: None, track: None, alone: false }, 5, 0, None).is_err());
        assert!(apply(&mut s.clone(), &Op::MoveClip { id: "next".into(), start: None, delta_frames: None, track: None, alone: false }, 5, 0, None).is_err());
        let mut still = State { name: None, canvas: Canvas { width: 64, height: 64 }, background: None, layers: vec![], timeline: None, layer_groups: vec![], moments: Vec::new(), sequences: Vec::new() };
        assert!(apply(&mut still, &clip("x", Stream::Audio, 0, Time::ZERO, Time::ZERO, Time::int(1)), 1, 0, None).is_err(), "no timeline, no clips");
    }

    /// A cut that a half of it has no room for puts the clip back where it was, with all that is on it.
    #[test]
    fn a_refused_split_leaves_the_state_as_it_was() {
        let tl = Timeline { frame_rate: Time::int(30), audio_rate: 48000, clips: vec![], audio_tracks: vec![], video_tracks: vec![], master_gain_db: 0.0, target_duration: None, transitions: vec![], captions: None, around: Vec::new(), began: Vec::new(), placed: Vec::new(), scenes: Vec::new(), lasts: None };
        let mut s = State { name: None, canvas: Canvas { width: 64, height: 64 }, background: None, layers: vec![], timeline: Some(tl), layer_groups: vec![], moments: Vec::new(), sequences: Vec::new() };
        let op = |json: &str| serde_json::from_str::<Op>(json).unwrap();
        for (k, json) in [
            r#"{ "op": "add_clip", "id": "a", "media": "m", "stream": "video", "track": 0, "start": 0, "duration": 4 }"#,
            r#"{ "op": "add_clip", "id": "b", "media": "m", "stream": "video", "track": 0, "start": 4, "duration": 4 }"#,
            r#"{ "op": "add_clip", "id": "c", "media": "m", "stream": "video", "track": 0, "start": 8, "duration": 4 }"#,
            r#"{ "op": "add_clip", "id": "s", "media": "m", "stream": "audio", "track": 0, "start": 4, "duration": 4 }"#,
            r#"{ "op": "set_keyframes", "clip": "b", "property": "opacity", "keys": [{ "at": 0, "value": 0 }, { "at": 3, "value": 1 }] }"#,
            r#"{ "op": "add_transition", "id": "in", "transition": "dissolve", "from": "a", "to": "b", "before": "1/2", "after": "1/2" }"#,
            r#"{ "op": "add_transition", "id": "out", "transition": "dissolve", "from": "b", "to": "c", "before": "1/2", "after": "1/2" }"#,
        ]
        .iter()
        .enumerate()
        {
            apply(&mut s, &op(json), 1, k, None).unwrap();
        }
        let cut = op(r#"{ "op": "split_clip", "id": "b", "at": 6, "new_id": "b2" }"#);
        // Nothing an edit can do leaves two clips over each other, so one is put there by hand:
        // over the second half, when the first is placed already, and over the first.
        for (start, what) in [(7, "\"b2\" would overlap"), (5, "\"b\" would overlap")] {
            let mut full = s.clone();
            let clips = &mut full.timeline.as_mut().unwrap().clips;
            let at = clips.iter().position(|c| c.id == "c").unwrap();
            clips.insert(at, Clip { id: "x".into(), start: Time::new(2 * start + 1, 2).unwrap(), duration: Time::new(1, 4).unwrap(), keyframes: vec![], ..clips[at].clone() });
            let before = full.clone();
            let e = apply(&mut full, &cut, 2, 0, None).unwrap_err();
            assert!(e.message.contains(what), "{e}");
            assert!(full == before, "{what}: {full:?}");
        }
        // With room it goes, and joined again it is the same state.
        let before = s.clone();
        let (_, back) = apply(&mut s, &cut, 2, 0, None).unwrap();
        let tl = s.timeline.as_ref().unwrap();
        assert_eq!(tl.transitions.iter().map(|t| (t.from.as_str(), t.to.as_str())).collect::<Vec<_>>(), [("a", "b"), ("b2", "c")]);
        apply(&mut s, &back, 3, 0, None).unwrap();
        assert!(s == before);
    }
}
