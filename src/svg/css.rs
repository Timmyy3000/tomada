//! What a drawing program writes in `<style>`: classes, ids and element names
//! with the properties they set, as Illustrator exports its colours. Anything
//! that needs more of a browser is refused by name.
//!
//! A rule is kept once however many selectors it has, and of it only what is
//! read of a drawing. What matching comes to is counted.

use std::collections::HashMap;
use std::sync::Arc;

use super::{invalid, unsupported};
use crate::contract::Result;

/// Most selectors in all rules, and most declarations.
const MAX_RULES: usize = 2000;
const MAX_DECLARATIONS: usize = 20_000;
/// Most declarations tried and applied for one drawing.
const MOST: u64 = 5_000_000;

/// What an element, or a rule, sets: each property that is read once, by name.
/// The flag is `!important`.
pub(super) type Set = Vec<(&'static str, Arc<str>, bool)>;

/// Every property and attribute that is read of a drawing, but path data and references.
const READ: &[&str] = &[
    "clip-path", "clip-rule", "clipPathUnits", "color", "cx", "cy", "display", "fill", "fill-opacity", "fill-rule", "filter", "fr", "fx", "fy", "gradientTransform", "gradientUnits",
    "height", "marker", "marker-end", "marker-mid", "marker-start", "mask", "mix-blend-mode", "offset", "opacity", "overflow", "paint-order", "r", "rx", "ry", "spreadMethod", "stop-color",
    "stop-opacity", "stroke", "stroke-dasharray", "stroke-dashoffset", "stroke-linecap", "stroke-linejoin", "stroke-miterlimit", "stroke-opacity", "stroke-width", "transform", "vector-effect",
    "visibility", "width", "x", "x1", "x2", "y", "y1", "y2",
];

/// The name of one as it is kept, if it is read.
pub(super) fn read(name: &str) -> Option<&'static str> {
    READ.binary_search(&name).ok().map(|i| READ[i])
}

/// Set a property over what was set before; only `!important` goes over `!important`.
pub(super) fn put(set: &mut Set, (name, value, important): (&'static str, Arc<str>, bool)) {
    match set.iter_mut().find(|(n, ..)| *n == name) {
        Some(was) if important || !was.2 => (was.1, was.2) = (value, important),
        Some(_) => {}
        None => set.push((name, value, important)),
    }
}

/// `key: value; …`, as in a rule and in a `style` attribute, over what `set` has. Gives how many there are.
pub(super) fn declarations(text: &str, set: &mut Set) -> Result<usize> {
    let mut count = 0;
    for d in text.split(';').filter(|d| !d.trim().is_empty()) {
        count += 1;
        let Some((key, value)) = d.split_once(':') else {
            let shown: String = text.chars().take(80).collect();
            return Err(invalid(format!("style {shown:?} is not valid")));
        };
        let Some(name) = read(key.trim()) else { continue };
        let value = value.trim();
        let plain = value.rsplit_once('!').filter(|(_, last)| last.trim().eq_ignore_ascii_case("important")).map(|(plain, _)| plain.trim_end());
        put(set, (name, plain.unwrap_or(value).into(), plain.is_some()));
    }
    Ok(count)
}

/// `tag.class#id`, any part of which may be missing.
#[derive(Debug, PartialEq)]
struct Selector {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
}

#[derive(Debug, Default)]
pub(super) struct Sheet {
    /// Those that count for more later.
    rules: Vec<(Selector, Arc<Set>)>,
    declared: usize,
    /// The rules that can fit, by an id, a class, an element's name or, "", for all.
    by: HashMap<String, Vec<usize>>,
    done: u64,
}

impl Selector {
    fn parse(text: &str) -> Result<Selector> {
        let refuse = || {
            let shown: String = text.chars().take(80).collect();
            unsupported(format!("the selector {shown:?} in <style> is not supported; a class, an id or an element name is"))
        };
        let name = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_');
        let first = text.find(['.', '#']).unwrap_or(text.len());
        let mut out = Selector { tag: Some(text[..first].to_string()).filter(|t| !t.is_empty() && t != "*"), id: None, classes: Vec::new() };
        if text.is_empty() || out.tag.as_deref().is_some_and(|t| !name(t)) {
            return Err(refuse());
        }
        let mut rest = &text[first..];
        while !rest.is_empty() {
            let end = rest[1..].find(['.', '#']).map_or(rest.len(), |i| i + 1);
            let part = &rest[1..end];
            if !name(part) || out.classes.len() == 8 {
                return Err(refuse());
            }
            match rest.starts_with('.') {
                true => out.classes.push(part.to_string()),
                false => out.id = Some(part.to_string()),
            }
            rest = &rest[end..];
        }
        Ok(out)
    }

    fn weight(&self) -> (bool, usize, bool) {
        (self.id.is_some(), self.classes.len(), self.tag.is_some())
    }

    /// What an element must at least have: `#id`, `.class`, a name, or nothing.
    fn key(&self) -> String {
        match (&self.id, self.classes.first(), &self.tag) {
            (Some(id), ..) => format!("#{id}"),
            (_, Some(class), _) => format!(".{class}"),
            (.., Some(tag)) => tag.clone(),
            _ => String::new(),
        }
    }
}

impl Sheet {
    pub fn add(&mut self, text: &str) -> Result<()> {
        let mut plain = String::with_capacity(text.len());
        let mut rest = text;
        while let Some((before, after)) = rest.split_once("/*") {
            plain.push_str(before);
            rest = after.split_once("*/").map_or("", |(_, after)| after);
        }
        plain.push_str(rest);
        let mut rest = plain.trim();
        while !rest.is_empty() {
            if rest.starts_with('@') {
                let name: String = rest.chars().take_while(|c| !c.is_whitespace() && !matches!(c, '{' | ';')).take(40).collect();
                return Err(unsupported(format!("{name} in <style> is not supported; nothing is loaded from elsewhere, and only classes, ids and element names are read")));
            }
            let parts = rest.split_once('{').and_then(|(selectors, more)| Some((selectors, more.split_once('}')?)));
            let Some((selectors, (body, after))) = parts else { return Err(invalid("the <style> is not valid")) };
            let mut set = Set::new();
            self.declared += declarations(body, &mut set)?;
            if self.declared > MAX_DECLARATIONS {
                return Err(invalid(format!("the SVG has more than {MAX_DECLARATIONS} declarations in its style rules")));
            }
            let set = Arc::new(set);
            for one in selectors.split(',') {
                if self.rules.len() == MAX_RULES {
                    return Err(invalid(format!("the SVG has more than {MAX_RULES} selectors in its style rules")));
                }
                self.rules.push((Selector::parse(one.trim())?, set.clone()));
            }
            rest = after.trim_start();
        }
        Ok(())
    }

    /// Once all is added.
    pub fn sort(&mut self) {
        // Those alike stay as written.
        self.rules.sort_by_key(|(s, _)| s.weight());
        for (i, (selector, _)) in self.rules.iter().enumerate() {
            self.by.entry(selector.key()).or_default().push(i);
        }
    }

    /// Set what the rules say of an element over what `set` has.
    pub fn apply(&mut self, tag: &str, id: Option<&str>, class: Option<&str>, set: &mut Set) -> Result<()> {
        if self.rules.is_empty() {
            return Ok(());
        }
        let mut classes: Vec<&str> = class.into_iter().flat_map(str::split_whitespace).collect();
        classes.sort_unstable();
        classes.dedup();
        let keys = classes.iter().map(|c| format!(".{c}")).chain(id.map(|id| format!("#{id}"))).chain([tag.to_string(), String::new()]);
        let mut fit: Vec<usize> = keys.filter_map(|k| self.by.get(&k)).flatten().copied().collect();
        fit.sort_unstable();
        for i in fit {
            let (s, body) = &self.rules[i];
            self.done += 1;
            if s.tag.as_deref().is_none_or(|t| t == tag) && s.id.as_deref().is_none_or(|i| id == Some(i)) && s.classes.iter().all(|c| classes.binary_search(&c.as_str()).is_ok()) {
                self.done += body.len() as u64;
                body.iter().for_each(|one| put(set, one.clone()));
            }
            if self.done > MOST {
                return Err(invalid("the style rules of the SVG fit too many of its elements to be worked out"));
            }
        }
        Ok(())
    }
}
