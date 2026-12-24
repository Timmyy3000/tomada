//! What a drawing program writes in `<style>`: classes, ids and element names
//! with the properties they set, as Illustrator exports its colours. Anything
//! that needs more of a browser is refused by name.

use super::{invalid, unsupported};
use crate::contract::Result;

const MAX_RULES: usize = 2000;

/// `tag.class#id`, any part of which may be missing.
#[derive(Debug, PartialEq)]
struct Selector {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
}

#[derive(Debug, Default)]
pub(super) struct Sheet {
    rules: Vec<(Selector, Vec<(String, String)>)>,
}

/// `key: value; …`, as in a rule and in a `style` attribute.
pub(super) fn declarations(text: &str) -> Result<Vec<(String, String)>> {
    let of = |d: &str| {
        let (key, value) = d.split_once(':').ok_or_else(|| invalid(format!("style {text:?} is not valid")))?;
        let value = value.trim();
        if value.to_ascii_lowercase().ends_with("!important") {
            return Err(unsupported(format!("{:?} in a style is not supported: leave out !important", d.trim())));
        }
        Ok((key.trim().to_string(), value.to_string()))
    };
    text.split(';').filter(|d| !d.trim().is_empty()).map(of).collect()
}

impl Selector {
    fn parse(text: &str) -> Result<Selector> {
        let refuse = || unsupported(format!("the selector {text:?} in <style> is not supported; a class, an id or an element name is"));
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
            if !name(part) {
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
                let name = rest.split(|c: char| c.is_whitespace() || c == '{' || c == ';').next().unwrap_or(rest);
                return Err(unsupported(format!("{name} in <style> is not supported; nothing is loaded from elsewhere, and only classes, ids and element names are read")));
            }
            let parts = rest.split_once('{').and_then(|(selectors, more)| Some((selectors, more.split_once('}')?)));
            let Some((selectors, (body, after))) = parts else { return Err(invalid("the <style> is not valid")) };
            for one in selectors.split(',') {
                if self.rules.len() == MAX_RULES {
                    return Err(invalid(format!("the SVG has more than {MAX_RULES} style rules")));
                }
                self.rules.push((Selector::parse(one.trim())?, declarations(body)?));
            }
            rest = after.trim_start();
        }
        // The ones that count for more come later; those alike stay as written.
        self.rules.sort_by_key(|(s, _)| s.weight());
        Ok(())
    }

    /// What the rules set on an element, the last of which holds.
    pub fn of<'a>(&'a self, node: &'a roxmltree::Node) -> impl Iterator<Item = &'a (String, String)> {
        let has = move |class: &String| node.attribute("class").is_some_and(|all| all.split_whitespace().any(|c| c == class));
        let fits = move |s: &Selector| s.tag.as_deref().is_none_or(|t| t == node.tag_name().name()) && s.id.as_deref().is_none_or(|id| node.attribute("id") == Some(id)) && s.classes.iter().all(has);
        self.rules.iter().filter(move |(s, _)| fits(s)).flat_map(|(_, set)| set)
    }
}
