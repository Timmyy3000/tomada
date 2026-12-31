//! One line of shaped text.
//!
//! 1. The Unicode bidirectional algorithm orders the line into level runs.
//! 2. Each level run is cut where the script or the font changes. A font is
//!    chosen per grapheme: the first in the chain that has every character.
//! 3. HarfRust shapes each piece with the font's own OpenType rules: joining
//!    forms, ligatures, kerning and mark positioning.
//! 4. Glyphs are grouped into clusters, the units the font draws as a whole,
//!    and outlines are flattened in f64 device space exactly as for titles.
//!
//! Nothing is drawn as a missing-glyph box or silently left out: a character
//! no font can draw, or a glyph with no outline, is an error.

use std::ops::Range;
use std::str::FromStr;
use std::time::Instant;

use unicode_bidi::{BidiInfo, Level};
use unicode_script::{Script, UnicodeScript};
use unicode_segmentation::UnicodeSegmentation;

use crate::contract::{Align, Code, Direction, Error, Rect, Result, Text, LINE_HEIGHT};
use crate::letters::{refused, Letters};
use crate::text::{face, Cmd, Outline, Shape, Xf};

pub const MAX_CHARS: usize = 512;
pub const MAX_FALLBACK: usize = 8;
pub const MAX_RANGES: usize = 64;

pub struct Glyph {
    pub id: u32,
    pub name: String,
    /// Device-space outline at rest. Empty for a space.
    pub shape: Shape,
    /// The outline in font units, y up, for drawing the glyph somewhere else.
    pub outline: Vec<Cmd>,
    /// Pixels per font unit.
    pub scale: f64,
    /// Where the glyph's own origin sits on the canvas at rest.
    pub origin: (f64, f64),
    /// The glyph's origin in pixels from the pen position of its cluster:
    /// to the right, and up from the baseline.
    pub dx: f64,
    pub up: f64,
}

/// Characters `start .. end` drawn by `glyphs` as one unit.
pub struct Cluster {
    pub start: u32,
    pub end: u32,
    /// Index into the font chain.
    pub font: usize,
    pub rtl: bool,
    /// Advance box edges in canvas pixels, `x0 <= x1`.
    pub x0: f64,
    pub x1: f64,
    pub glyphs: Range<usize>,
    /// How far the pen moves across the cluster, before tracking.
    pub advance: f64,
}

pub struct Run {
    pub start: u32,
    pub end: u32,
    pub script: String,
    pub rtl: bool,
    pub font: usize,
}

/// One of the lines of a text.
#[derive(Clone, Debug)]
pub struct Row {
    /// Its clusters, by index.
    pub clusters: Range<usize>,
    pub baseline: f64,
    pub line_box: Rect,
}

/// A text laid out: one line, or as many as it has breaks for. The clusters of an upper line come
/// before those of a lower one, so what goes from letter to letter goes on from line to line.
pub struct Line {
    /// Visual order, left to right.
    pub glyphs: Vec<Glyph>,
    pub clusters: Vec<Cluster>,
    pub runs: Vec<Run>,
    /// Those that have something in them, from the top. A line left empty has none.
    pub rows: Vec<Row>,
    /// Of the first line.
    pub rtl_base: bool,
    /// Of the widest.
    pub width: f64,
    pub line_box: Rect,
    pub outline_bounds: Option<Rect>,
}

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

/// A character that no font needs to have, as it is taken out of what is drawn. Blanks and fillers are not.
pub(crate) fn hidden(c: char) -> bool {
    draws_nothing(c) && !c.is_whitespace() && !matches!(c as u32, 0x115F | 0x1160 | 0x2800 | 0x3164 | 0xFFA0)
}

/// A blank that is drawn from the font's plain space, as wide as it has to be, where the font has none of its own: the
/// narrow one before a French exclamation mark, or the wide one of Japanese.
fn like_a_space(c: char) -> bool {
    c.is_whitespace() && !matches!(c, ' ' | '\u{1680}' | '\u{2028}' | '\u{2029}') && !c.is_control()
}

/// Whether a font that `has` some characters draws all of a grapheme. A blank with a variation selector is not taken from
/// the plain space.
fn drawn(grapheme: impl Iterator<Item = char> + Clone, has: impl Fn(char) -> bool) -> bool {
    let varied = grapheme.clone().any(|c| matches!(c as u32, 0xFE00..=0xFE0F | 0xE0100..=0xE01EF));
    shown(grapheme).all(|c| has(c) || !varied && like_a_space(c) && has(' '))
}

/// What of it is to be drawn.
fn shown(grapheme: impl Iterator<Item = char>) -> impl Iterator<Item = char> {
    grapheme.filter(|c| *c != '\n' && !hidden(*c))
}

/// Says of a text what a font lacks of it.
pub(crate) type Lacks<'a> = Box<dyn Fn(&str) -> Result<Vec<char>> + 'a>;

/// What of a text no font can draw, by the rule that [`set_row`] takes its fonts by: each grapheme, a letter with its marks,
/// comes from one font. Of one that none draws, the characters none has, or all of it when each has some. A font is asked
/// only while something is left.
pub(crate) fn lacking<'a>(text: &str, fonts: impl Iterator<Item = Lacks<'a>>) -> Result<Vec<char>> {
    Ok(undrawn(text, fonts)?.1)
}

/// The same, after the graphemes that no font draws.
pub(crate) fn undrawn<'a, 't>(text: &'t str, fonts: impl Iterator<Item = Lacks<'a>>) -> Result<(Vec<&'t str>, Vec<char>)> {
    use std::collections::{BTreeSet, HashSet};
    // Each once: a film's captions have millions of a few hundred.
    let mut left: BTreeSet<&str> = text.graphemes(true).filter(|g| shown(g.chars()).next().is_some()).collect();
    let mut some_has: HashSet<char> = HashSet::new();
    for font in fonts {
        if left.is_empty() {
            break;
        }
        let asked: BTreeSet<char> = left.iter().flat_map(|g| shown(g.chars())).chain([' ']).collect();
        let lacks: HashSet<char> = font(&asked.iter().collect::<String>())?.into_iter().collect();
        some_has.extend(asked.iter().filter(|c| !lacks.contains(c) || like_a_space(**c) && !lacks.contains(&' ')));
        left.retain(|g| !drawn(g.chars(), |c| !lacks.contains(&c)));
    }
    let of = |g: &str| {
        let none_has: Vec<char> = shown(g.chars()).filter(|c| !some_has.contains(c)).collect();
        if none_has.is_empty() { shown(g.chars()).collect() } else { none_has }
    };
    let chars = left.iter().flat_map(|g| of(g)).collect();
    Ok((left.into_iter().collect(), chars))
}

/// Characters that are meant to draw nothing: joiners, direction marks,
/// variation selectors and blank fillers.
pub(crate) fn draws_nothing(c: char) -> bool {
    c.is_whitespace()
        || matches!(c as u32,
            0x00AD | 0x034F | 0x061C | 0x115F | 0x1160 | 0x17B4 | 0x17B5 | 0x180B..=0x180F | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F
            | 0x2800 | 0x3164 | 0xFE00..=0xFE0F | 0xFEFF | 0xFFA0 | 0xE0000..=0xE0FFF)
}

/// True for a character an unshaped title would draw wrongly: a combining
/// mark, or a letter of a script that joins, reorders or runs right to left.
pub fn needs_shaping(c: char) -> bool {
    use unicode_bidi::{bidi_class, BidiClass};
    if matches!(bidi_class(c), BidiClass::R | BidiClass::AL | BidiClass::AN | BidiClass::NSM) {
        return true;
    }
    !matches!(
        c.script(),
        Script::Common | Script::Latin | Script::Greek | Script::Cyrillic | Script::Armenian | Script::Georgian | Script::Han | Script::Hiragana | Script::Katakana | Script::Unknown
    )
}

/// Character offsets of every grapheme boundary, from 0 to the length.
pub fn boundaries(text: &str) -> Vec<u32> {
    let mut out = vec![0u32];
    let mut at = 0u32;
    for g in text.graphemes(true) {
        at += g.chars().count() as u32;
        out.push(at);
    }
    out
}

/// What no font of the chain can write.
pub(crate) fn absent(fonts: &[&[u8]], text: &str) -> Result<Vec<char>> {
    let faces = fonts.iter().map(|f| face(f)).collect::<Result<Vec<_>>>()?;
    Ok(lacked(&faces, text))
}

fn lacked(faces: &[ttf_parser::Face], text: &str) -> Vec<char> {
    let last = text.matches('\n').count();
    // As lines are set: what is left before a break is not drawn.
    let lines: Vec<&str> = text.split('\n').enumerate().map(|(i, line)| if i < last { line.trim_end_matches(' ') } else { line }).collect();
    let fonts = faces.iter().map(|f| Box::new(move |text: &str| Ok(text.chars().filter(|c| f.glyph_index(*c).is_none()).collect())) as Lacks);
    lacking(&lines.join("\n"), fonts).unwrap_or_default()
}

/// Characters `start .. end` of `text`.
pub fn slice(text: &str, start: u32, end: u32) -> String {
    text.chars().skip(start as usize).take(end.saturating_sub(start) as usize).collect()
}

/// What a text may contain, whatever the fonts.
pub fn check_string(text: &str) -> Result<()> {
    let n = text.chars().count();
    if n == 0 || n > MAX_CHARS {
        return Err(invalid(format!("text must have 1 to {MAX_CHARS} characters, and this has {n}")));
    }
    if let Some(c) = text.chars().find(|c| *c != '\n' && (c.is_control() || matches!(*c as u32, 0x2028 | 0x2029))) {
        return Err(invalid(format!("text has the control character U+{:04X}; a new line is \\n alone, U+000A", c as u32)));
    }
    if text.contains('\n') && text.chars().all(|c| matches!(c, '\n' | ' ')) {
        return Err(invalid("text has only line breaks and nothing to show"));
    }
    Ok(())
}

struct Piece {
    start: usize,
    end: usize,
    rtl: bool,
    script: Script,
    font: usize,
}

struct Placed {
    id: u32,
    font: usize,
    /// Pen position of the glyph origin, before alignment, and its offset up.
    x: f64,
    up: f64,
    /// The same origin measured from where its cluster's pen started.
    dx: f64,
}

/// True when the clusters of this layer are spaced apart, at rest or while
/// it moves. Optional ligatures are then off, so every character can be spaced.
pub fn spaced(t: &Text) -> bool {
    t.tracking_px != 0.0 || t.motion.as_ref().and_then(|m| m.tracking.as_ref()).is_some_and(|c| c.base != 0.0 || !c.tracks.is_empty())
}

/// A font made ready to shape with. Copies share its bytes, which can be many
/// megabytes.
#[derive(Clone)]
pub struct Font {
    bytes: std::sync::Arc<Vec<u8>>,
    shaper: harfrust::Font,
}

impl Font {
    pub fn new(bytes: std::sync::Arc<Vec<u8>>) -> Result<Font> {
        let shaper = harfrust::Font::new(bytes.to_vec(), 0).ok_or_else(|| Error::new(Code::InvalidRequest, "the font cannot be read for shaping"))?;
        Ok(Font { bytes, shaper })
    }

    /// How many bytes it is.
    pub fn size(&self) -> usize {
        self.bytes.len()
    }
}

/// Most glyphs one line is shaped into. A font's rules can put many in the place of one.
const MAX_GLYPHS: usize = 64 * MAX_CHARS;

/// Marks that a font does not place itself are put over the ink of their
/// letters, which is measured for each. An ordinary font takes microseconds;
/// one that takes this long all together never ends, and the line is refused.
pub(crate) struct Measuring {
    pub(crate) spent: std::cell::Cell<std::time::Duration>,
}

const MEASURES: std::time::Duration = std::time::Duration::from_secs(2);

impl harfrust::FontFuncs for Measuring {
    fn glyph_extents(&self, font: &harfrust::ShaperFont, glyph: harfrust::GlyphId) -> Option<harfrust::GlyphExtents> {
        if self.spent.get() > MEASURES {
            return None;
        }
        let began = std::time::Instant::now();
        let extents = font.default_glyph_extents(glyph);
        self.spent.set(self.spent.get() + began.elapsed());
        extents
    }
}

/// Shape `t` with the fonts of its chain, `fonts[0]` being `t.font`.
pub fn layout(fonts: &[&[u8]], t: &Text) -> Result<Line> {
    let fonts = fonts.iter().map(|b| Font::new(std::sync::Arc::new(b.to_vec()))).collect::<Result<Vec<_>>>()?;
    layout_with(&fonts, t)
}

/// [`layout`] with fonts made ready before.
pub fn layout_with(fonts: &[Font], t: &Text) -> Result<Line> {
    layout_in(fonts, t, &mut Letters::new())
}

/// [`layout_with`], one of several lines that share what a font may take.
pub(crate) fn layout_in(fonts: &[Font], t: &Text, left: &mut Letters) -> Result<Line> {
    set(fonts, t, left, true)
}

/// How wide a line is. No letter is drawn for it.
pub(crate) fn width(fonts: &[Font], t: &Text, left: &mut Letters) -> Result<f64> {
    Ok(set(fonts, t, left, false)?.width)
}

fn set(fonts: &[Font], t: &Text, letters: &mut Letters, draws: bool) -> Result<Line> {
    if !t.text.contains('\n') {
        return set_row(fonts, t, letters, draws);
    }
    check_string(&t.text)?;
    let step = t.line_height.unwrap_or(LINE_HEIGHT) * t.size_px;
    let mut all: Option<Line> = None;
    let mut start = 0u32;
    let last = t.text.matches('\n').count();
    for (i, text) in t.text.split('\n').enumerate() {
        let from = start;
        start += text.chars().count() as u32 + 1;
        // A space left before a break shows nothing, and would put the line off its middle.
        let text = if i < last { text.trim_end_matches(' ') } else { text };
        if text.is_empty() {
            continue;
        }
        let mut row = set_row(fonts, &Text { text: text.to_string(), y: t.y + i as f64 * step, ..t.clone() }, letters, draws).map_err(|e| {
            // Said of all lines, not of the first that has one.
            let faces = fonts.iter().map(|f| face(&f.bytes)).collect::<Result<Vec<_>>>().ok().filter(|_| e.message.contains(crate::unwritten::NEVER));
            faces.map_or(e, |faces| unwritten(&faces, &t.text))
        })?;
        let (clusters, glyphs) = all.as_ref().map_or((0, 0), |a| (a.clusters.len(), a.glyphs.len()));
        if glyphs + row.glyphs.len() > MAX_GLYPHS {
            return Err(Error::new(Code::InvalidRequest, "this font takes far too many steps to set these lines, more than any ordinary font: use another one"));
        }
        for c in &mut row.clusters {
            (c.start, c.end, c.glyphs) = (c.start + from, c.end + from, c.glyphs.start + glyphs..c.glyphs.end + glyphs);
        }
        for r in &mut row.runs {
            (r.start, r.end) = (r.start + from, r.end + from);
        }
        for r in &mut row.rows {
            r.clusters = r.clusters.start + clusters..r.clusters.end + clusters;
        }
        let Some(all) = &mut all else {
            all = Some(row);
            continue;
        };
        all.glyphs.extend(row.glyphs);
        all.clusters.extend(row.clusters);
        all.runs.extend(row.runs);
        all.rows.extend(row.rows);
        all.width = all.width.max(row.width);
        all.line_box = both(all.line_box, row.line_box);
        all.outline_bounds = match (all.outline_bounds, row.outline_bounds) {
            (Some(a), Some(b)) => Some(both(a, b)),
            (a, b) => a.or(b),
        };
    }
    Ok(all.expect("a line that is not empty, checked above"))
}

fn both(a: Rect, b: Rect) -> Rect {
    Rect { x0: a.x0.min(b.x0), y0: a.y0.min(b.y0), x1: a.x1.max(b.x1), y1: a.y1.max(b.y1) }
}

fn unwritten(faces: &[ttf_parser::Face], text: &str) -> Error {
    crate::unwritten::refused(if faces.len() > 1 { "no font in the chain has a" } else { "the font has no" }, "Import a font that covers them and add it as a fallback", &lacked(faces, text))
}

/// One line, without a break in it.
fn set_row(fonts: &[Font], t: &Text, letters: &mut Letters, draws: bool) -> Result<Line> {
    if letters.spent() {
        return Err(refused());
    }
    let mut since = Instant::now();
    check_string(&t.text)?;
    let faces = fonts.iter().map(|f| face(&f.bytes)).collect::<Result<Vec<_>>>()?;
    let shapers: Vec<&harfrust::Font> = fonts.iter().map(|f| &f.shaper).collect();
    let chars: Vec<(usize, char)> = t.text.char_indices().collect();
    let n = chars.len();
    let byte = |ci: usize| chars.get(ci).map_or(t.text.len(), |c| c.0);

    // A real script for every character: marks and punctuation take the script before them.
    let mut scripts: Vec<Script> = chars.iter().map(|c| c.1.script()).collect();
    let real = |s: Script| !matches!(s, Script::Common | Script::Inherited | Script::Unknown);
    let first = scripts.iter().copied().find(|s| real(*s)).unwrap_or(Script::Latin);
    let mut current = first;
    for s in scripts.iter_mut() {
        if real(*s) {
            current = *s;
        } else {
            *s = current;
        }
    }

    // A font for every grapheme: the first in the chain that has all of it.
    let bounds = boundaries(&t.text);
    let mut font_of = vec![0usize; n];
    let mut previous = 0usize;
    for w in bounds.windows(2) {
        let (g0, g1) = (w[0] as usize, w[1] as usize);
        let needed: Vec<char> = chars[g0..g1].iter().map(|c| c.1).filter(|c| !draws_nothing(*c) || *c == ' ').collect();
        // A blank goes with what is before it.
        let first = if needed.is_empty() { Some(previous) } else { faces.iter().position(|f| needed.iter().all(|c| f.glyph_index(*c).is_some())) };
        // Another one only where that can't draw it: what could be drawn at any time looks as it did.
        let draws = |f: &ttf_parser::Face| drawn(chars[g0..g1].iter().map(|c| c.1), |c| f.glyph_index(c).is_some());
        let chosen = first.filter(|f| draws(&faces[*f])).or_else(|| faces.iter().position(draws));
        match chosen {
            Some(f) => {
                font_of[g0..g1].fill(f);
                previous = f;
            }
            None => return Err(unwritten(&faces, &t.text)),
        }
    }

    // Level runs in visual order, each cut where the script or the font changes.
    let level = match t.direction {
        Direction::Auto => None,
        Direction::Ltr => Some(Level::ltr()),
        Direction::Rtl => Some(Level::rtl()),
    };
    let bidi = BidiInfo::new(&t.text, level);
    let [para] = bidi.paragraphs.as_slice() else {
        return Err(invalid("text must be a single paragraph"));
    };
    let (levels, level_runs) = bidi.visual_runs(para, para.range.clone());
    let char_at = |b: usize| chars.partition_point(|c| c.0 < b);
    let mut pieces: Vec<Piece> = Vec::new();
    for run in level_runs {
        let rtl = levels[run.start].is_rtl();
        let (c0, c1) = (char_at(run.start), char_at(run.end));
        let mut cut: Vec<Piece> = Vec::new();
        let mut start = c0;
        for ci in c0 + 1..=c1 {
            // Only at a grapheme boundary, so a mark never leaves its base.
            let boundary = ci == c1 || (bounds.binary_search(&(ci as u32)).is_ok() && (scripts[ci] != scripts[start] || font_of[ci] != font_of[start]));
            if boundary {
                cut.push(Piece { start, end: ci, rtl, script: scripts[start], font: font_of[start] });
                start = ci;
            }
        }
        if rtl {
            cut.reverse();
        }
        pieces.extend(cut);
    }

    // Shape. Tracking turns optional ligatures off so every character can be spaced.
    let off = |tag: &[u8; 4]| harfrust::Feature::new(harfrust::Tag::new(tag), 0, ..);
    let mut features: Vec<harfrust::Feature> = if spaced(t) { vec![off(b"liga"), off(b"clig")] } else { Vec::new() };
    // A number that counts stands still when its digits are equally wide: the font's own such digits
    // where it has them, and in any case each in the middle of as much room as the widest takes.
    if t.number.is_some() {
        features.push(harfrust::Feature::new(harfrust::Tag::new(b"tnum"), 1, ..));
    }
    let digit = |ci: u32| t.number.is_some() && chars[ci as usize].1.is_ascii_digit();
    let mut widest: Vec<Option<f64>> = vec![None; shapers.len()];
    let mut placed: Vec<Placed> = Vec::new();
    let mut clusters: Vec<Cluster> = Vec::new();
    let mut runs: Vec<Run> = Vec::new();
    let mut pen = 0.0f64;
    let measuring = Measuring { spent: Default::default() };
    for piece in &pieces {
        let font = &shapers[piece.font];
        let scale = t.size_px / font.units_per_em() as f64;
        let mut buffer = harfrust::Buffer::new();
        for (ci, c) in chars[piece.start..piece.end].iter().enumerate() {
            buffer.push(c.1 as u32, (piece.start + ci) as u32);
        }
        buffer.set_pre_context(&t.text[..byte(piece.start)]);
        buffer.set_post_context(&t.text[byte(piece.end)..]);
        buffer.set_direction(if piece.rtl { harfrust::Direction::RightToLeft } else { harfrust::Direction::LeftToRight });
        buffer.set_script(harfrust::Script::from_str(piece.script.short_name()).ok());
        let shaper = harfrust::ShaperFont::new(font).with_font_funcs(Some(&measuring));
        let shaped = harfrust::shape(&shaper, &mut buffer, harfrust::ShapeOptions::new().features(&features));
        letters.set(&mut since)?;
        shaped.map_err(|e| Error::new(Code::Render, format!("shaping failed: {e:?}")))?;
        let (infos, positions) = (buffer.glyph_infos(), buffer.glyph_positions());
        if measuring.spent.get() > MEASURES || placed.len() + infos.len() > MAX_GLYPHS {
            return Err(Error::new(Code::InvalidRequest, "this font takes far too many steps to set this line, more than any ordinary font: use another one"));
        }
        // A cluster's characters run from its own value to the next larger one.
        let mut starts: Vec<u32> = infos.iter().map(|i| i.cluster).collect();
        starts.sort_unstable();
        starts.dedup();
        let room = match widest[piece.font] {
            _ if t.number.is_none() => 0.0,
            Some(room) => room,
            None => {
                let mut most = 0i32;
                for c in '0'..='9' {
                    let mut one = harfrust::Buffer::new();
                    one.push(c as u32, 0);
                    one.set_direction(harfrust::Direction::LeftToRight);
                    harfrust::shape(&shaper, &mut one, harfrust::ShapeOptions::new().features(&features)).map_err(|e| Error::new(Code::Render, format!("shaping failed: {e:?}")))?;
                    most = most.max(one.glyph_positions().iter().map(|p| p.x_advance).sum());
                }
                *widest[piece.font].insert(most as f64 * scale)
            }
        };
        let mut i = 0;
        while i < infos.len() {
            let value = infos[i].cluster;
            let first_glyph = placed.len();
            let x0 = pen;
            while i < infos.len() && infos[i].cluster == value {
                if infos[i].glyph_id == 0 || infos[i].glyph_id > u16::MAX as u32 {
                    return Err(invalid(format!("the font has no glyph for part of {:?}, and no box is drawn instead", slice(&t.text, value, value + 1))));
                }
                placed.push(Placed { id: infos[i].glyph_id, font: piece.font, x: pen + positions[i].x_offset as f64 * scale, up: positions[i].y_offset as f64 * scale, dx: pen + positions[i].x_offset as f64 * scale - x0 });
                pen += positions[i].x_advance as f64 * scale;
                i += 1;
            }
            if digit(value) {
                // Its own width, whatever pair kerning made of it.
                let own: f64 = placed[first_glyph..].iter().map(|p| faces[p.font].glyph_hor_advance(ttf_parser::GlyphId(p.id as u16)).unwrap_or(0) as f64 * scale).sum();
                let shift = (room - own) / 2.0;
                placed[first_glyph..].iter_mut().for_each(|p| (p.x, p.dx) = (p.x + shift, p.dx + shift));
                pen = x0 + room;
            }
            let next = starts.iter().copied().find(|s| *s > value).unwrap_or(piece.end as u32);
            clusters.push(Cluster { start: value, end: next, font: piece.font, rtl: piece.rtl, x0: x0.min(pen), x1: x0.max(pen), glyphs: first_glyph..placed.len(), advance: pen - x0 });
            pen += t.tracking_px;
        }
        runs.push(Run { start: piece.start as u32, end: piece.end as u32, script: piece.script.short_name().to_string(), rtl: piece.rtl, font: piece.font });
    }
    // Tracking sits between clusters, not after the last one.
    let width = pen - if clusters.is_empty() { 0.0 } else { t.tracking_px };
    let left = match t.align {
        Align::Left => t.x,
        Align::Center => t.x - width / 2.0,
        Align::Right => t.x - width,
    };

    let mut glyphs: Vec<Glyph> = Vec::new();
    let mut union: Option<Rect> = None;
    for p in placed.iter().filter(|_| draws) {
        let f = &faces[p.font];
        let scale = t.size_px / f.units_per_em() as f64;
        let mut outline = Outline(Vec::new());
        letters.draw(f, ttf_parser::GlyphId(p.id as u16), &mut outline)?;
        let mut shape = Shape::new();
        letters.split(shape.add_outline(&outline.0, Xf { sx: scale, sy: -scale, tx: left + p.x, ty: t.y - p.up }))?;
        if !shape.is_empty() {
            let b = shape.bounds;
            union = Some(union.map_or(b, |u: Rect| Rect { x0: u.x0.min(b.x0), y0: u.y0.min(b.y0), x1: u.x1.max(b.x1), y1: u.y1.max(b.y1) }));
        }
        let shaper = harfrust::ShaperFont::new(shapers[p.font]);
        let name = shaper.glyph_name(harfrust::GlyphId::new(p.id)).map(|n| n.to_string()).unwrap_or_else(|| format!("gid{}", p.id));
        // Finding its name goes through the font too.
        letters.set(&mut since)?;
        glyphs.push(Glyph { id: p.id, name, shape, outline: outline.0, scale, origin: (left + p.x, t.y - p.up), dx: p.dx, up: p.up });
    }
    for c in clusters.iter_mut() {
        c.x0 += left;
        c.x1 += left;
        // A cluster that should show something must have an outline to show.
        let wants_ink = chars[c.start as usize..c.end as usize].iter().any(|ch| !draws_nothing(ch.1));
        if draws && wants_ink && glyphs[c.glyphs.clone()].iter().all(|g| g.shape.is_empty()) {
            return Err(Error::new(Code::Unsupported, format!("the font draws {:?} with no outline; colour and bitmap glyphs are not supported", slice(&t.text, c.start, c.end))));
        }
    }
    let primary = &faces[0];
    let s0 = t.size_px / primary.units_per_em() as f64;
    let line_box = Rect { x0: left, y0: t.y - primary.ascender() as f64 * s0, x1: left + width, y1: t.y - primary.descender() as f64 * s0 };
    let rows = vec![Row { clusters: 0..clusters.len(), baseline: t.y, line_box }];
    Ok(Line { glyphs, clusters, runs, rows, rtl_base: para.level.is_rtl(), width, line_box, outline_bounds: union })
}

/// Where characters `start .. end` sit on the line.
pub struct Span {
    /// Advance boxes, left to right, merged where they touch.
    pub rects: Vec<Rect>,
    /// False when the span covers only part of some cluster.
    pub whole_clusters: bool,
    /// Indexes of every cluster the span touches.
    pub clusters: Vec<usize>,
    pub outline_bounds: Option<Rect>,
}

pub fn span(line: &Line, text: &str, start: u32, end: u32) -> Span {
    let bounds = boundaries(text);
    let mut out = Span { rects: Vec::new(), whole_clusters: true, clusters: Vec::new(), outline_bounds: None };
    for (index, c) in line.clusters.iter().enumerate() {
        if c.start >= end || c.end <= start {
            continue;
        }
        let row = line.rows.iter().find(|r| r.clusters.contains(&index)).map_or(line.line_box, |r| r.line_box);
        // Neighbours on screen join into one box, across any tracking between them.
        let joins = out.clusters.last().is_some_and(|last| last + 1 == index) && !line.rows.iter().any(|r| r.clusters.start == index);
        out.clusters.push(index);
        let (mut x0, mut x1) = (c.x0, c.x1);
        if start > c.start || end < c.end {
            // Part of a ligature: share its advance evenly between its graphemes.
            out.whole_clusters = false;
            let inside = |a: u32, b: u32| bounds.iter().filter(|g| **g >= a && **g < b).count() as f64;
            let total = inside(c.start, c.end).max(1.0);
            let (from, to) = (inside(c.start, start.max(c.start)) / total, inside(c.start, end.min(c.end)) / total);
            let w = c.x1 - c.x0;
            (x0, x1) = if c.rtl { (c.x1 - w * to, c.x1 - w * from) } else { (c.x0 + w * from, c.x0 + w * to) };
        }
        match out.rects.last_mut() {
            Some(last) if joins && x0 >= last.x0 => last.x1 = x1.max(last.x1),
            _ => out.rects.push(Rect { x0, y0: row.y0, x1, y1: row.y1 }),
        }
        for g in &line.glyphs[c.glyphs.clone()] {
            if !g.shape.is_empty() {
                let b = g.shape.bounds;
                out.outline_bounds = Some(out.outline_bounds.map_or(b, |u: Rect| Rect { x0: u.x0.min(b.x0), y0: u.y0.min(b.y0), x1: u.x1.max(b.x1), y1: u.y1.max(b.y1) }));
            }
        }
    }
    out
}
