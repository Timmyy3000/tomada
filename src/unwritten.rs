//! Characters no font has: a refused edit names all of them at once, those of its later operations too, so that one
//! more font or one other word settles it.

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;
use serde_json::Value;
use unicode_segmentation::UnicodeSegmentation;

use crate::contract::{Code, Error, Layer, Op, Result, State};
use crate::store::{font_asked, FontMeant};

/// Most characters that are named, and most later operations.
const MOST: usize = 20;
const LATER: usize = 8;

/// Said with every such refusal: by it one is known.
pub(crate) const NEVER: &str = "nothing is drawn as a missing-glyph box";

/// The characters, each once and in their order, with their numbers.
pub(crate) fn named(chars: &[char]) -> String {
    let mut all = chars.to_vec();
    all.sort_unstable();
    all.dedup();
    let more = all.len().saturating_sub(MOST);
    let list: Vec<String> = all.iter().take(MOST).map(|c| format!("{c:?} (U+{:04X})", *c as u32)).collect();
    list.join(", ") + &if more > 0 { format!(" and {more} more") } else { String::new() }
}

pub(crate) fn refused(what: &str, fix: &str, chars: &[char]) -> Error {
    Error::new(Code::InvalidOp, format!("{what} glyph for {}. {fix}; {NEVER}", named(chars)))
}

/// What a font lacks of a text, for whoever asks several.
fn asks(font: &[u8]) -> crate::shape::Lacks<'_> {
    Box::new(move |text| crate::text::missing_glyphs(font, text))
}

/// What later operations of a refused edit lack, as far as they say it themselves: one whose font or style another
/// operation changes on the way is passed by. Each is only looked at, and held to nothing else.
struct Later<'a> {
    conn: &'a Connection,
    state: &'a State,
    /// Fonts by what they were asked for, each read once.
    fonts: HashMap<String, Option<Vec<u8>>>,
    /// Letters of cues, with their marks, that were looked for, and what the caption fonts lack of them.
    cues: HashMap<String, Vec<char>>,
    /// Layers whose fonts were changed on the way, and whether those of the captions were.
    changed: HashSet<&'a str>,
    restyled: bool,
}

impl<'a> Later<'a> {
    fn has(&mut self, font: &str) -> Option<()> {
        let conn = self.conn;
        let read = || match font_asked(conn, font).ok()? {
            FontMeant::Kept { hash, .. } => crate::store::asset_bytes(conn, &hash).ok(),
            FontMeant::Bundled { bytes, .. } => Some(bytes.to_vec()),
        };
        self.fonts.entry(font.to_string()).or_insert_with(read).as_ref().map(|_| ())
    }

    fn of(&mut self, font: &str, fallback: &[String], text: &str) -> Option<Vec<char>> {
        // What is refused for its length is not read.
        if fallback.len() > crate::shape::MAX_FALLBACK || text.chars().count() > crate::shape::MAX_CHARS {
            return None;
        }
        let chain: Vec<&str> = std::iter::once(font).chain(fallback.iter().map(String::as_str)).collect();
        chain.iter().try_for_each(|f| self.has(f))?;
        let fonts: Vec<&[u8]> = chain.iter().filter_map(|f| self.fonts[*f].as_deref()).collect();
        crate::shape::absent(&fonts, text).ok()
    }

    fn cue(&mut self, text: &str) -> Option<Vec<char>> {
        if self.restyled || text.chars().count() > crate::contract::MAX_CUE_TEXT {
            return None;
        }
        let style = self.state.timeline.as_ref().and_then(|t| t.captions.as_ref()).map(|c| c.style.clone()).unwrap_or_default();
        let bundled = crate::captions::bundled(style.weight);
        let mut all = Vec::new();
        for g in text.graphemes(true) {
            if !self.cues.contains_key(g) {
                // The font of the captions is read only when those that come with the engine don't do.
                let mut lacks = crate::shape::lacking(g, bundled.iter().copied().map(asks)).ok()?;
                if let Some(font) = style.font.as_ref().filter(|_| !lacks.is_empty()) {
                    self.has(font)?;
                    let own = self.fonts[font].as_deref()?;
                    lacks = crate::shape::lacking(g, bundled.iter().copied().chain([own]).map(asks)).ok()?;
                }
                self.cues.insert(g.to_string(), lacks);
            }
            all.extend(&self.cues[g]);
        }
        Some(all)
    }

    fn lacks(&mut self, op: &'a Op) -> Option<Vec<char>> {
        let state = self.state;
        let text = |id: &str| state.layers.iter().find_map(|l| if let Layer::Text(t) = l { Some(t).filter(|t| t.id == id) } else { None });
        match op {
            Op::AddText { font, fallback, text, .. } => self.of(font, fallback, text),
            Op::UpdateText { id, text: Some(words), font: None, fallback: None, .. } | Op::EditText { id, text: words, .. } if !self.changed.contains(id.as_str()) => {
                let t = text(id)?;
                self.of(&t.font, &t.fallback, words)
            }
            Op::AddCue { text, .. } => self.cue(text),
            Op::UpdateCue { id, text: Some(text), .. } => {
                let there = state.timeline.as_ref()?.captions.as_ref()?.cues.iter().find(|c| c.id == *id)?;
                if there.style.is_some() { None } else { self.cue(text) }
            }
            Op::SetScene { layer, scene, .. } => {
                let old = state.layers.iter().find_map(|l| if let Layer::Scene(s) = l { Some(&s.scene.parts).filter(|_| s.id == *layer) } else { None });
                let mut all = Vec::new();
                for (name, part) in scene.get("parts")?.as_object()? {
                    let (Some(word), Some(font)) = (part.get("word").and_then(Value::as_str), part.get("font").and_then(Value::as_str)) else { continue };
                    if !old.and_then(|p| p.get(name)).is_some_and(|o| o.word.as_deref() == Some(word)) {
                        all.extend(self.of(font, &[], word).unwrap_or_default());
                    }
                }
                Some(all)
            }
            _ => None,
        }
    }

    /// `op` is done, as far as fonts go.
    fn past(&mut self, op: &'a Op) {
        match op {
            Op::UpdateText { id, font, fallback, .. } if font.is_some() || fallback.is_some() => _ = self.changed.insert(id),
            // One of that name is another than there was.
            Op::AddText { id: Some(id), .. } => _ = self.changed.insert(id),
            Op::SetCaptions { .. } | Op::SetCaptionStyle { .. } => self.restyled = true,
            _ => {}
        }
    }
}

/// Adds to such a refusal what the operations after it lack. `ops`: from the refused one on, each with the number it is
/// known by.
pub(crate) fn with_later<'a>(mut e: Error, conn: &'a Connection, state: &'a State, ops: impl Iterator<Item = (usize, &'a Op)>) -> Error {
    if !e.message.contains(NEVER) {
        return e;
    }
    let mut later = Later { conn, state, fonts: HashMap::new(), cues: HashMap::new(), changed: HashSet::new(), restyled: false };
    let mut said: Vec<String> = Vec::new();
    for (k, (i, op)) in ops.enumerate() {
        if k > 0 {
            if let Some(chars) = later.lacks(op).filter(|c| !c.is_empty()) {
                if said.len() == LATER {
                    said.push("and more".into());
                    break;
                }
                said.push(format!("ops[{i}]: {}", named(&chars)));
            }
        }
        later.past(op);
    }
    if !said.is_empty() {
        e.message += &format!(". Further on in this edit there is no glyph either for {}", said.join("; "));
    }
    e
}

/// Words of a 3D scene that are new or have a new font, and what their font lacks, by `lacks`. One that is there stays
/// as it was, whatever it lacks.
pub(crate) fn words(old: &crate::solid::Space, new: &crate::solid::Space, lacks: impl Fn(&str, &str) -> Result<Vec<char>>) -> Result<()> {
    let mut all: Vec<char> = Vec::new();
    let mut of = Vec::new();
    for (name, p) in &new.parts {
        let (Some(word), Some(font)) = (&p.word, &p.font) else { continue };
        if old.parts.get(name).is_some_and(|o| (&o.word, &o.font) == (&p.word, &p.font)) {
            continue;
        }
        // What shows nothing needs no glyph, but for a space, which has a width.
        let shown: String = word.chars().filter(|c| c.is_whitespace() || !crate::shape::draws_nothing(*c)).collect();
        let missing = lacks(font, &shown)?;
        if !missing.is_empty() {
            all.extend(missing);
            of.push(format!("{name:?}"));
        }
    }
    if all.is_empty() {
        return Ok(());
    }
    let more = of.len().saturating_sub(LATER);
    of.truncate(LATER);
    let more = if more > 0 { format!(" and {more} more") } else { String::new() };
    Err(Error::new(Code::InvalidOp, format!("the font of the word in part {}{more} has no glyph for {}. Use a font that covers them; {NEVER}", of.join(", "), named(&all))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_that_is_there_stays_whatever_it_lacks() {
        let space = |parts: Value| crate::solid::patched(&Default::default(), &serde_json::json!({ "parts": parts })).unwrap();
        let word = |w: &str, font: &str| serde_json::json!({ "word": w, "font": font });
        let ascii = |_: &str, text: &str| Ok(text.chars().filter(|c| !c.is_ascii()).collect());
        let old = space(serde_json::json!({ "a": word("日", "f") }));
        words(&old, &space(serde_json::json!({ "a": { "word": "日", "font": "f", "color": "#ff0000" }, "b": word("OK", "f") })), ascii).unwrap();
        words(&old, &space(serde_json::json!({ "a": { "shape": "box" } })), ascii).unwrap();
        for new in [serde_json::json!({ "a": word("日", "g") }), serde_json::json!({ "a": word("日 ", "f") }), serde_json::json!({ "c": word("日", "f") })] {
            assert!(words(&old, &space(new), ascii).unwrap_err().message.contains("U+65E5"));
        }
        // A space of its own width counts, and what shows nothing does not.
        assert!(words(&old, &space(serde_json::json!({ "b": word("A\u{a0}B", "f") })), ascii).is_err());
        words(&old, &space(serde_json::json!({ "b": word("A\u{200d}B", "f") })), ascii).unwrap();
        let many: serde_json::Map<String, Value> = (0..10).map(|i| (format!("p{i}"), word("日", "f"))).collect();
        assert!(words(&old, &space(Value::Object(many)), ascii).unwrap_err().message.contains("\"p7\" and 2 more has"));
    }
}
