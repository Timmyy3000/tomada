//! From an SVG file to [`Doc`].
//!
//! Drawn: `<path>`, the basic shapes, `<g>`, `<a>`, `<use>` and `<symbol>`,
//! filled and stroked with a colour or a gradient, faded, and cut by
//! `clip-path`. Properties come from attributes, from `<style>` by class, id
//! or element name, and from `style`, each over the one before. What is only a
//! definition is read where something refers to it, wherever it stands.
//!
//! Files come from strangers. Nothing is loaded, what refers to itself is
//! refused, and everything that `<use>` can multiply is counted.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use roxmltree::{Node, NodeId, ParsingOptions};

use super::css::{declarations, Sheet};
use super::gradient::{Gradient, Kind, Spread, MAX_STOPS};
use super::*;
use crate::text::Cmd;

/// Levels of elements, those that `<use>` brings in counted too.
const MAX_DEPTH: usize = 32;
/// Most elements drawn or read, each time it is.
const MAX_ELEMENTS: usize = 20_000;
/// Most bytes of path data once everything used twice is there twice.
const MAX_DATA: usize = 4 * MAX_SVG_BYTES;
/// Most groups faded inside each other: each takes a picture of its own.
const MAX_FOLDS: usize = 4;
/// Most shapes of one clip path.
const MAX_CLIPS: usize = 100;
const SVG: &str = "http://www.w3.org/2000/svg";
const XLINK: &str = "http://www.w3.org/1999/xlink";

/// Properties that would change the picture and are not drawn.
/// `(name, the one value that is harmless)`.
const REFUSED: &[(&str, &str)] = &[
    ("mask", "none"),
    ("filter", "none"),
    ("marker", "none"),
    ("marker-start", "none"),
    ("marker-mid", "none"),
    ("marker-end", "none"),
    ("mix-blend-mode", "normal"),
    ("vector-effect", "none"),
    ("paint-order", "normal"),
];

/// Read only where something refers to them.
const DEFINITIONS: &[&str] = &["defs", "linearGradient", "radialGradient", "clipPath", "symbol", "style", "mask", "filter", "pattern", "marker"];

type Props = Vec<(String, String)>;

/// Properties that pass from a group to what it contains.
#[derive(Clone)]
struct Inherited {
    transform: Affine,
    color: [u8; 3],
    fill: Option<Ink>,
    fill_opacity: f64,
    even_odd: bool,
    visible: bool,
    stroke: Option<Ink>,
    stroke_width: f64,
    stroke_opacity: f64,
    cap: Cap,
    corner: Corner,
    miter_limit: f64,
    dashes: Vec<f64>,
    /// As it is written: nothing reads it where there are no dashes.
    dash_offset: String,
    clips: Vec<ClipPath>,
}

#[derive(Clone, Copy)]
enum Corner {
    Miter,
    Round,
    Bevel,
}

/// What an element says of itself alone.
struct Own {
    pass: Inherited,
    opacity: f64,
}

/// A number, or one of px.
fn user_units(value: &str) -> Option<f64> {
    let v = value.trim();
    v.strip_suffix("px").unwrap_or(v).trim_end().parse::<f64>().ok().filter(|v| v.is_finite() && v.abs() <= 1.0e6)
}

/// `stroke-dasharray`, an odd list twice over; none where nothing is off.
fn parse_dashes(value: &str) -> Option<Vec<f64>> {
    if value == "none" {
        return Some(Vec::new());
    }
    let mut dashes = value.split(',').flat_map(|part| if part.trim().is_empty() { vec![""] } else { part.split_whitespace().collect() }).map(|v| user_units(v).filter(|v| *v >= 0.0)).collect::<Option<Vec<f64>>>()?;
    if dashes.len() % 2 == 1 {
        dashes.extend(dashes.clone());
    }
    if dashes.iter().sum::<f64>() == 0.0 {
        dashes.clear();
    }
    Some(dashes)
}

/// A number from 0 to 1, or a part of 100.
fn part(value: &str) -> Option<f64> {
    let v = value.trim();
    let number = match v.strip_suffix('%') {
        Some(p) => p.trim_end().parse::<f64>().ok()? / 100.0,
        None => v.parse::<f64>().ok()?,
    };
    number.is_finite().then_some(number)
}

fn parse_transform(value: &str) -> Result<Affine> {
    let bad = || invalid(format!("transform {value:?} is not valid"));
    let mut m = IDENTITY;
    let mut rest = value.trim();
    while !rest.is_empty() {
        let open = rest.find('(').ok_or_else(bad)?;
        let close = rest.find(')').ok_or_else(bad)?;
        if close < open {
            return Err(bad());
        }
        let name = rest[..open].trim();
        let mut sc = Scan::new(&rest[open + 1..close]);
        let mut args = Vec::new();
        while !sc.done() {
            args.push(sc.number().ok_or_else(bad)?);
        }
        let t = match (name, args.as_slice()) {
            ("matrix", [a, b, c, d, e, f]) => [*a, *b, *c, *d, *e, *f],
            ("translate", [x]) => [1.0, 0.0, 0.0, 1.0, *x, 0.0],
            ("translate", [x, y]) => [1.0, 0.0, 0.0, 1.0, *x, *y],
            ("scale", [s]) => [*s, 0.0, 0.0, *s, 0.0, 0.0],
            ("scale", [x, y]) => [*x, 0.0, 0.0, *y, 0.0, 0.0],
            ("rotate", [a]) | ("rotate", [a, _, _]) => {
                let (s, c) = a.to_radians().sin_cos();
                let r = [c, s, -s, c, 0.0, 0.0];
                match args.as_slice() {
                    [_, cx, cy] => compose([1.0, 0.0, 0.0, 1.0, *cx, *cy], compose(r, [1.0, 0.0, 0.0, 1.0, -cx, -cy])),
                    _ => r,
                }
            }
            ("skewX", [a]) => [1.0, 0.0, a.to_radians().tan(), 1.0, 0.0, 0.0],
            ("skewY", [a]) => [1.0, a.to_radians().tan(), 0.0, 1.0, 0.0, 0.0],
            _ => return Err(bad()),
        };
        m = compose(m, t);
        rest = rest[close + 1..].trim_start_matches(|c: char| c.is_whitespace() || c == ',');
    }
    if m.iter().any(|v| !v.is_finite()) {
        return Err(bad());
    }
    Ok(m)
}

fn is_selector(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
}

/// The box round a unit square of a [`Gradient`] or a clip counted in the path's own.
fn box_of(bounds: Rect) -> Affine {
    [bounds.x1 - bounds.x0, 0.0, 0.0, bounds.y1 - bounds.y0, bounds.x0, bounds.y0]
}

struct Reader<'a, 'd> {
    doc: &'a roxmltree::Document<'d>,
    view: [f64; 4],
    ids: HashMap<&'a str, Node<'a, 'd>>,
    sheet: Sheet,
    paths: Vec<SvgPath>,
    unnamed: Vec<usize>,
    /// Elements and bytes of path data so far.
    seen: usize,
    data: usize,
    folds: u32,
    gradients: RefCell<HashMap<NodeId, Arc<Gradient>>>,
    /// Each with what `clipPathUnits` says and its own clip path.
    clips: HashMap<NodeId, Arc<Vec<(Arc<Vec<Cmd>>, Affine, bool)>>>,
}

pub fn parse(bytes: &[u8]) -> Result<Doc> {
    if bytes.len() > MAX_SVG_BYTES {
        return Err(invalid(format!("the SVG is {} bytes; the limit is {MAX_SVG_BYTES}", bytes.len())));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| invalid("the SVG is not UTF-8 text"))?;
    entities(text)?;
    let options = ParsingOptions { allow_dtd: true, nodes_limit: 200_000, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(text, options).map_err(|e| invalid(format!("the SVG is not well-formed XML: {e}")))?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return Err(invalid(format!("the root element is <{}>, not <svg>", root.tag_name().name())));
    }
    let view = view_of(root)?;
    if let Some(par) = root.attribute("preserveAspectRatio") {
        if par.trim() != "xMidYMid meet" && par.trim() != "xMidYMid" {
            return Err(unsupported(format!("preserveAspectRatio={par:?} is not supported; the layer's scale is always uniform")));
        }
    }

    let mut reader = Reader { doc: &doc, view, ids: HashMap::new(), sheet: Sheet::default(), paths: Vec::new(), unnamed: Vec::new(), seen: 0, data: 0, folds: 0, gradients: Default::default(), clips: HashMap::new() };
    for node in root.descendants().filter(|n| n.is_element() && is_svg(*n)) {
        if let Some(id) = node.attribute("id") {
            reader.ids.entry(id).or_insert(node);
        }
        match node.tag_name().name() {
            "style" => reader.sheet.add(&node.children().filter_map(|c| c.text()).collect::<String>()).map_err(|e| reader.at(node, e))?,
            // These do something wherever they stand.
            name @ ("script" | "animate" | "animateTransform" | "animateMotion" | "set") if node.parent().is_none_or(|p| p.tag_name().name() != "path") => return Err(reader.refused(node, name)),
            _ => {}
        }
    }
    let top = Inherited {
        transform: IDENTITY,
        color: [0, 0, 0],
        fill: Some(Ink::Color([0, 0, 0])),
        fill_opacity: 1.0,
        even_odd: false,
        visible: true,
        stroke: None,
        stroke_width: 1.0,
        stroke_opacity: 1.0,
        cap: Cap::Butt,
        corner: Corner::Miter,
        miter_limit: 4.0,
        dashes: Vec::new(),
        dash_offset: "0".into(),
        clips: Vec::new(),
    };
    reader.draw(root, &top, 0, &mut Vec::new())?;
    let Reader { mut paths, unnamed, .. } = reader;

    let mut taken: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for p in paths.iter().filter(|p| !p.id.is_empty()) {
        if !taken.insert(p.id.clone()) {
            return Err(invalid(format!("two paths share the id {:?}; path ids must be unique to be selectable", p.id)));
        }
    }
    for index in unnamed {
        // Sketch gives this kind of name itself.
        let name = format!("path-{}", index + 1);
        let free = std::iter::once(name.clone()).chain((1..).map(|n| format!("{name}.{n}"))).find(|n| !taken.contains(n)).expect("one is free");
        taken.insert(free.clone());
        paths[index].id = free;
    }
    if paths.is_empty() {
        return Err(invalid("the SVG has no <path> or shape to draw"));
    }
    Ok(Doc { view, paths })
}

/// Illustrator writes the names of its namespaces as entities, and those are
/// read. A short text can stand for an endless one with them, so none may stand
/// for another, and all they come to is counted first.
fn entities(text: &str) -> Result<()> {
    let refuse = || unsupported("an <!ENTITY> that is loaded, or stands for another, is not supported; save the SVG again without entities");
    let mut long = 0usize;
    for one in text.split("<!ENTITY").skip(1) {
        let one = one.trim_start();
        let (name, rest) = one.split_once(char::is_whitespace).ok_or_else(refuse)?;
        let rest = rest.trim_start();
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\'')).ok_or_else(refuse)?;
        let (value, _) = rest[1..].split_once(quote).ok_or_else(refuse)?;
        if value.contains(['&', '%', '<']) || name.is_empty() || name.contains(['&', ';', '%']) {
            return Err(refuse());
        }
        long = long.saturating_add(value.len().saturating_mul(text.matches(&format!("&{name};")).count()));
        if long > MAX_SVG_BYTES {
            return Err(invalid(format!("the entities of the SVG come to more than {MAX_SVG_BYTES} bytes")));
        }
    }
    Ok(())
}

fn view_of(root: Node) -> Result<[f64; 4]> {
    if let Some(vb) = root.attribute("viewBox") {
        let mut sc = Scan::new(vb);
        let v: Vec<f64> = std::iter::from_fn(|| sc.number()).collect();
        return match (v.as_slice(), sc.done()) {
            ([x, y, w, h], true) if *w > 0.0 && *h > 0.0 => Ok([*x, *y, *w, *h]),
            _ => Err(invalid(format!("viewBox {vb:?} is not four numbers with a positive width and height"))),
        };
    }
    let length = |name: &str| -> Result<f64> {
        let raw = root.attribute(name).ok_or_else(|| unsupported(format!("the <svg> has no viewBox and no {name}; add viewBox=\"0 0 W H\"")))?;
        let number = raw.trim().strip_suffix("px").unwrap_or(raw.trim());
        match number.parse::<f64>() {
            Ok(v) if v.is_finite() && v > 0.0 => Ok(v),
            _ => Err(unsupported(format!("{name}={raw:?} needs a viewBox: only plain numbers and px are read as a size"))),
        }
    };
    Ok([0.0, 0.0, length("width")?, length("height")?])
}

/// An editor's own elements, in namespaces of their own, draw nothing.
fn is_svg(node: Node) -> bool {
    node.tag_name().namespace().is_none_or(|n| n == SVG)
}

fn elements<'a, 'd>(node: Node<'a, 'd>) -> impl DoubleEndedIterator<Item = Node<'a, 'd>> {
    node.children().filter(|c| c.is_element() && is_svg(*c))
}

/// What a length is a part of, in percent.
#[derive(Clone, Copy)]
enum Along {
    X,
    Y,
    Both,
}

impl<'a, 'd> Reader<'a, 'd> {
    fn place(&self, node: Node) -> String {
        let p = self.doc.text_pos_at(node.range().start);
        format!("line {}, column {}", p.row, p.col)
    }

    /// An error that says where, unless it does already.
    fn at(&self, node: Node, mut e: Error) -> Error {
        if !e.message.contains(" at line ") {
            e.message = format!("{} (<{}> at {})", e.message, node.tag_name().name(), self.place(node));
        }
        e
    }

    fn refused(&self, node: Node, name: &str) -> Error {
        let hint = match name {
            "text" | "tspan" | "textPath" => "; turn it into outlines, or use a text layer",
            "image" | "feImage" => ": pictures inside an SVG are not drawn. Import the picture itself with media_import",
            "foreignObject" | "switch" => ": what is in it is for another program",
            "script" => ": nothing in an SVG is run",
            "animate" | "animateTransform" | "animateMotion" | "set" => ": animate the layer with set_motion or set_keyframes",
            "svg" => " inside another; put its contents in a <g>",
            _ => ". Paths, rect, circle, ellipse, line, polyline, polygon, g, use, clipPath and linear and radial gradients are drawn",
        };
        unsupported(format!("<{name}> at {} is not supported{hint}", self.place(node)))
    }

    /// Everything set on an element, what counts for more later.
    fn props(&self, node: Node<'a, 'd>) -> Result<Props> {
        let mut out: Props = node.attributes().filter(|a| a.namespace().is_none()).map(|a| (a.name().to_string(), a.value().to_string())).collect();
        out.extend(self.sheet.of(&node).cloned());
        if let Some(style) = node.attribute("style") {
            out.extend(declarations(style).map_err(|e| self.at(node, e))?);
        }
        Ok(out)
    }

    fn count(&mut self, node: Node, depth: usize) -> Result<()> {
        self.seen += 1;
        if depth > MAX_DEPTH {
            return Err(invalid(format!("elements are nested more than {MAX_DEPTH} deep at {}", self.place(node))));
        }
        if self.seen > MAX_ELEMENTS {
            return Err(invalid(format!("the SVG draws more than {MAX_ELEMENTS} elements, each <use> counted with what it draws")));
        }
        Ok(())
    }

    /// What `#id` stands for.
    fn target(&self, node: Node, what: &str, reference: &str) -> Result<Node<'a, 'd>> {
        let here = self.place(node);
        let Some(id) = reference.trim().strip_prefix('#') else {
            return Err(unsupported(format!("{what}={reference:?} on <{}> at {here} is not in this file; nothing is loaded from elsewhere", node.tag_name().name())));
        };
        self.ids.get(id).copied().ok_or_else(|| unsupported(format!("{what} on <{}> at {here} refers to #{id}, which is not in the file", node.tag_name().name())))
    }

    fn href(&self, node: Node<'a, 'd>) -> Option<&'a str> {
        node.attribute("href").or_else(|| node.attribute((XLINK, "href")))
    }

    /// `url(#id)`, and what comes after it.
    fn url<'v>(value: &'v str) -> Option<(&'v str, &'v str)> {
        let (inside, after) = value.trim().strip_prefix("url(")?.split_once(')')?;
        Some((inside.trim().trim_matches(['"', '\'']).trim(), after.trim()))
    }

    fn color(value: &str, current: [u8; 3]) -> Result<Option<[u8; 3]>> {
        let v = value.trim();
        match v.to_ascii_lowercase().as_str() {
            "currentcolor" => Ok(Some(current)),
            "transparent" => Ok(None),
            name => match NAMED.binary_search_by(|(n, _)| n.cmp(&name)) {
                Ok(i) => Ok(Some(NAMED[i].1.to_be_bytes()[1..].try_into().expect("three bytes"))),
                Err(_) => parse_fill(v).map_err(|_| unsupported(format!("{v:?} is not supported; use #rrggbb, #rgb, rgb(r, g, b), a colour's name, none or url(#id) of a gradient in the file"))),
            },
        }
    }

    /// A `fill` or a `stroke`.
    fn ink(&self, node: Node<'a, 'd>, key: &str, value: &str, current: [u8; 3]) -> Result<Option<Ink>> {
        let Some((reference, instead)) = Self::url(value) else {
            return Ok(Self::color(value, current).map_err(|mut e| { e.message = format!("{key} {}", e.message); self.at(node, e) })?.map(Ink::Color));
        };
        let there = match self.target(node, key, reference) {
            Ok(there) => there,
            // What is not there gives way to what is written behind it.
            Err(_) if reference.starts_with('#') && !instead.is_empty() => return self.ink(node, key, instead, current),
            Err(e) => return Err(e),
        };
        match there.tag_name().name() {
            "linearGradient" | "radialGradient" => {
                if let Some(known) = self.gradients.borrow().get(&there.id()) {
                    return Ok(Some(Ink::Gradient(known.clone())).filter(|_| !known.stops.is_empty()));
                }
                let made = Arc::new(self.gradient(there)?);
                self.gradients.borrow_mut().insert(there.id(), made.clone());
                Ok(Some(Ink::Gradient(made.clone())).filter(|_| !made.stops.is_empty()))
            }
            name => Err(unsupported(format!("{key} with a <{name}> (#{}) on <{}> at {} is not supported; colours and gradients are", &reference[1..], node.tag_name().name(), self.place(node)))),
        }
    }

    /// A length in user units: a number, px, another unit of print, or a part of the viewBox.
    fn length(&self, node: Node, name: &str, value: &str, along: Along) -> Result<f64> {
        let v = value.trim();
        let whole = match along {
            Along::X => self.view[2],
            Along::Y => self.view[3],
            Along::Both => ((self.view[2] * self.view[2] + self.view[3] * self.view[3]) / 2.0).sqrt(),
        };
        let units = [("px", 1.0), ("%", whole / 100.0), ("pt", 4.0 / 3.0), ("pc", 16.0), ("mm", 96.0 / 25.4), ("cm", 96.0 / 2.54), ("in", 96.0)];
        let (number, unit) = units.iter().find_map(|(u, by)| Some((v.strip_suffix(u)?, *by))).unwrap_or((v, 1.0));
        match number.trim_end().parse::<f64>() {
            Ok(n) if n.is_finite() && (n * unit).abs() <= 1.0e6 => Ok(n * unit),
            _ => Err(unsupported(format!("{name}={value:?} on <{}> at {} is not a number of user units up to a million", node.tag_name().name(), self.place(node)))),
        }
    }

    /// A gradient with what it takes from others.
    fn gradient(&self, node: Node<'a, 'd>) -> Result<Gradient> {
        let mut chain = vec![node];
        while let Some(reference) = self.href(chain[chain.len() - 1]) {
            let from = self.target(chain[chain.len() - 1], "href", reference)?;
            if !["linearGradient", "radialGradient"].contains(&from.tag_name().name()) {
                return Err(unsupported(format!("<{}> at {} takes from a <{}>, which is no gradient", node.tag_name().name(), self.place(node), from.tag_name().name())));
            }
            if chain.contains(&from) || chain.len() == MAX_DEPTH {
                return Err(invalid(format!("the gradient at {} takes from itself", self.place(node))));
            }
            chain.push(from);
        }
        let radial = node.tag_name().name() == "radialGradient";
        // Only from one of its kind come the numbers of its kind.
        let get = |name: &str| chain.iter().find_map(|n| n.attribute(name));
        let like = |name: &str| chain.iter().filter(|n| n.tag_name() == node.tag_name()).find_map(|n| n.attribute(name));
        let of_box = match get("gradientUnits").map(str::trim) {
            None | Some("objectBoundingBox") => true,
            Some("userSpaceOnUse") => false,
            Some(other) => return Err(unsupported(format!("gradientUnits={other:?} at {} is not objectBoundingBox or userSpaceOnUse", self.place(node)))),
        };
        let number = |name: &str, along: Along, or: Option<f64>, else_: &str| -> Result<f64> {
            let value = match (like(name), or) {
                (Some(v), _) => v,
                (None, Some(or)) => return Ok(or),
                (None, None) => else_,
            };
            match (of_box, part(value)) {
                (true, Some(v)) if v.abs() <= 1.0e6 => Ok(v),
                (true, _) => Err(unsupported(format!("{name}={value:?} on <{}> at {} is not a number or a percentage", node.tag_name().name(), self.place(node)))),
                (false, _) => self.length(node, name, value, along),
            }
        };
        let mut stops = Vec::new();
        for stop in chain.iter().find_map(|n| elements(*n).any(|c| c.has_tag_name((c.tag_name().namespace().unwrap_or(""), "stop")) || c.tag_name().name() == "stop").then(|| elements(*n))).into_iter().flatten() {
            if stop.tag_name().name() != "stop" {
                return Err(self.refused(stop, stop.tag_name().name()));
            }
            if stops.len() == MAX_STOPS {
                return Err(unsupported(format!("the gradient at {} has more than {MAX_STOPS} stops", self.place(node))));
            }
            let (mut offset, mut color, mut opacity, mut current) = (0.0f64, Some([0, 0, 0]), 1.0, [0, 0, 0]);
            let props = self.props(stop)?;
            for (_, value) in props.iter().filter(|(k, _)| k == "color") {
                current = Self::color(value, current).map_err(|e| self.at(stop, e))?.unwrap_or(current);
            }
            for (key, value) in &props {
                let bad = || unsupported(format!("{key}={value:?} on <stop> at {} is not a number or a percentage", self.place(stop)));
                match key.as_str() {
                    "offset" => offset = part(value).ok_or_else(bad)?.clamp(0.0, 1.0),
                    "stop-color" => color = Self::color(value, current).map_err(|e| self.at(stop, e))?,
                    "stop-opacity" => opacity = part(value).ok_or_else(bad)?.clamp(0.0, 1.0),
                    _ => {}
                }
            }
            let last = stops.last().map_or(0.0, |s: &(f64, [f32; 4])| s.0);
            let [r, g, b] = color.unwrap_or_default().map(|c| c as f32 / 255.0);
            stops.push((offset.max(last), [r, g, b, if color.is_some() { opacity as f32 } else { 0.0 }]));
        }
        use Along::{Both, X, Y};
        let kind = if radial {
            let (cx, cy, r) = (number("cx", X, None, "50%")?, number("cy", Y, None, "50%")?, number("r", Both, None, "50%")?);
            let (fx, fy, fr) = (number("fx", X, Some(cx), "")?, number("fy", Y, Some(cy), "")?, number("fr", Both, Some(0.0), "")?);
            if r < 0.0 || fr < 0.0 {
                return Err(invalid(format!("the radius of <radialGradient> at {} is below 0", self.place(node))));
            }
            Kind::Radial([((fx, fy), fr), ((cx, cy), r)])
        } else {
            Kind::Linear([(number("x1", X, None, "0%")?, number("y1", Y, None, "0%")?), (number("x2", X, None, "100%")?, number("y2", Y, None, "0%")?)])
        };
        // One that goes nowhere is its last colour.
        let still = match kind {
            Kind::Linear([a, b]) => a == b,
            Kind::Radial([_, (_, r)]) => r == 0.0,
        };
        let kind = if still { Kind::Linear([(0.0, 0.0), (1.0, 0.0)]) } else { kind };
        if still && stops.len() > 1 {
            stops.drain(..stops.len() - 1);
        }
        let spread = match get("spreadMethod").map(str::trim) {
            None | Some("pad") => Spread::Pad,
            Some("reflect") => Spread::Reflect,
            Some("repeat") => Spread::Repeat,
            Some(other) => return Err(unsupported(format!("spreadMethod={other:?} at {} is not pad, reflect or repeat", self.place(node)))),
        };
        let transform = get("gradientTransform").map_or(Ok(IDENTITY), parse_transform).map_err(|e| self.at(node, e))?;
        let id = node.attribute("id").unwrap_or_default().to_string();
        Ok(Gradient { id, kind, of_box, transform, spread, stops })
    }

    /// The path data of a shape. `None`: it has no size and is not drawn.
    fn shape(&self, node: Node, props: &Props) -> Result<Option<String>> {
        let get = |name: &str| props.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
        let length = |name: &str, along: Along| get(name).map_or(Ok(0.0), |v| self.length(node, name, v, along));
        use Along::{Both, X, Y};
        Ok(match node.tag_name().name() {
            "path" => {
                let d = node.attribute("d").ok_or_else(|| invalid(format!("<path> at {} has no d attribute", self.place(node))))?;
                Some(d.to_string())
            }
            "rect" => {
                let (x, y, w, h) = (length("x", X)?, length("y", Y)?, length("width", X)?, length("height", Y)?);
                let radius = |name, along| get(name).filter(|v| v.trim() != "auto").map(|v| self.length(node, name, v, along)).transpose();
                let (rx, ry) = (radius("rx", X)?, radius("ry", Y)?);
                let rx = rx.or(ry).unwrap_or(0.0);
                let ry = ry.unwrap_or(rx);
                let (rx, ry) = (rx.max(0.0).min(w / 2.0), ry.max(0.0).min(h / 2.0));
                if w <= 0.0 || h <= 0.0 {
                    None
                } else if rx == 0.0 || ry == 0.0 {
                    Some(format!("M{x} {y}H{}V{}H{x}Z", x + w, y + h))
                } else {
                    let arc = |x: f64, y: f64| format!("A{rx} {ry} 0 0 1 {x} {y}");
                    let (r, b) = (x + w, y + h);
                    Some(format!("M{} {y}H{}{}V{}{}H{}{}V{}{}Z", x + rx, r - rx, arc(r, y + ry), b - ry, arc(r - rx, b), x + rx, arc(x, b - ry), y + ry, arc(x + rx, y)))
                }
            }
            name @ ("circle" | "ellipse") => {
                let (cx, cy) = (length("cx", X)?, length("cy", Y)?);
                let (rx, ry) = if name == "circle" {
                    let r = length("r", Both)?;
                    (r, r)
                } else {
                    let radius = |name, along| get(name).filter(|v| v.trim() != "auto").map(|v| self.length(node, name, v, along)).transpose();
                    let (rx, ry) = (radius("rx", X)?, radius("ry", Y)?);
                    (rx.or(ry).unwrap_or(0.0), ry.or(rx).unwrap_or(0.0))
                };
                (rx > 0.0 && ry > 0.0).then(|| format!("M{} {cy}A{rx} {ry} 0 0 1 {cx} {}A{rx} {ry} 0 0 1 {} {cy}A{rx} {ry} 0 0 1 {cx} {}A{rx} {ry} 0 0 1 {} {cy}Z", cx + rx, cy + ry, cx - rx, cy - ry, cx + rx))
            }
            "line" => Some(format!("M{} {}L{} {}", length("x1", X)?, length("y1", Y)?, length("x2", X)?, length("y2", Y)?)),
            _ => {
                let raw = node.attribute("points").unwrap_or_default();
                let mut sc = Scan::new(raw);
                let points: Vec<f64> = std::iter::from_fn(|| sc.number()).collect();
                if !sc.done() || points.len() % 2 == 1 {
                    return Err(invalid(format!("points={raw:?} on <{}> at {} is not a list of pairs of numbers", node.tag_name().name(), self.place(node))));
                }
                let list: Vec<String> = points.chunks(2).map(|p| format!("{} {}", p[0], p[1])).collect();
                (!list.is_empty()).then(|| format!("M{}{}", list.join("L"), if node.tag_name().name() == "polygon" { "Z" } else { "" }))
            }
        })
    }

    /// The shapes of a `<clipPath>`, in the units it is counted in, with their rules.
    fn clip_parts(&mut self, node: Node<'a, 'd>) -> Result<Arc<Vec<(Arc<Vec<Cmd>>, Affine, bool)>>> {
        if let Some(known) = self.clips.get(&node.id()) {
            return Ok(known.clone());
        }
        let own = |reader: &Self, node: Node<'a, 'd>| -> Result<(Affine, Option<bool>, bool)> {
            let (mut transform, mut rule, mut shown) = (IDENTITY, None, true);
            for (key, value) in reader.props(node)? {
                match (key.as_str(), value.trim()) {
                    ("transform", t) => transform = parse_transform(t).map_err(|e| reader.at(node, e))?,
                    ("clip-rule", v) => rule = Some(v == "evenodd").filter(|_| v != "inherit"),
                    ("display", v) => shown = v != "none",
                    ("visibility", v) => shown &= v == "visible",
                    ("clip-path" | "mask" | "filter", v) if v != "none" && node.tag_name().name() != "clipPath" => return Err(unsupported(format!("{key} on <{}> at {} is not supported inside a <clipPath>", node.tag_name().name(), reader.place(node)))),
                    _ => {}
                }
            }
            Ok((transform, rule, shown))
        };
        let (outer, base, _) = own(self, node)?;
        let mut parts = Vec::new();
        for child in elements(node) {
            self.count(child, 0)?;
            let (mut transform, mut rule, shown) = own(self, child)?;
            let mut shape = child;
            match child.tag_name().name() {
                "title" | "desc" | "metadata" => continue,
                "use" => {
                    let reference = self.href(child).unwrap_or("#");
                    shape = self.target(child, "href", reference)?;
                    let along = |name, a| child.attribute(name).map_or(Ok(0.0), |v| self.length(child, name, v, a));
                    let (inner, its, _) = own(self, shape)?;
                    transform = compose(transform, compose([1.0, 0.0, 0.0, 1.0, along("x", Along::X)?, along("y", Along::Y)?], inner));
                    rule = its.or(rule);
                }
                _ => {}
            }
            let name = shape.tag_name().name();
            if !["path", "rect", "circle", "ellipse", "line", "polyline", "polygon"].contains(&name) {
                return Err(unsupported(format!("<{name}> at {} is not supported inside a <clipPath>; paths and simple shapes are", self.place(child))));
            }
            let Some(d) = self.shape(shape, &self.props(shape)?)?.filter(|_| shown) else { continue };
            self.data += d.len();
            if parts.len() == MAX_CLIPS || self.data > MAX_DATA {
                return Err(unsupported(format!("<clipPath> at {} has more than {MAX_CLIPS} shapes, or longer ones than are drawn", self.place(node))));
            }
            let cmds = parse_path(&d).map_err(|e| self.at(shape, e))?;
            parts.push((Arc::new(cmds), compose(outer, transform), rule.or(base).unwrap_or(false)));
        }
        let parts = Arc::new(parts);
        self.clips.insert(node.id(), parts.clone());
        Ok(parts)
    }

    /// Add what `clip-path` says to `clips`. `to`: from the element's units to
    /// the viewBox's; `bounds`: the box round it, when it is a single shape.
    fn clip(&mut self, node: Node<'a, 'd>, value: &str, to: Affine, bounds: Option<Rect>, clips: &mut Vec<ClipPath>) -> Result<()> {
        let mut next = Some((node, value.to_string()));
        let mut met: Vec<NodeId> = Vec::new();
        while let Some((from, value)) = next.take() {
            if value == "none" {
                break;
            }
            let there = match Self::url(&value) {
                Some((reference, "")) => self.target(from, "clip-path", reference)?,
                _ => return Err(unsupported(format!("clip-path={value:?} on <{}> at {} is not supported; url(#id) of a <clipPath> in the file is", from.tag_name().name(), self.place(from)))),
            };
            if there.tag_name().name() != "clipPath" {
                return Err(unsupported(format!("clip-path on <{}> at {} refers to a <{}>, not a <clipPath>", from.tag_name().name(), self.place(from), there.tag_name().name())));
            }
            if met.contains(&there.id()) || met.len() == MAX_DEPTH {
                return Err(invalid(format!("the <clipPath> at {} is clipped by itself", self.place(there))));
            }
            met.push(there.id());
            let to = match (there.attribute("clipPathUnits").map(str::trim), bounds) {
                (None | Some("userSpaceOnUse"), _) => to,
                (Some("objectBoundingBox"), Some(b)) => compose(to, box_of(b)),
                (units, _) => return Err(unsupported(format!("clipPathUnits={:?} at {} is not supported for a <{}>", units.unwrap_or_default(), self.place(there), node.tag_name().name()))),
            };
            let parts = self.clip_parts(there)?;
            clips.push(ClipPath { parts: parts.iter().map(|(cmds, m, even_odd)| (cmds.clone(), compose(to, *m), *even_odd)).collect() });
            next = self.props(there)?.into_iter().rev().find(|(k, _)| k == "clip-path").map(|(_, v)| (there, v.trim().to_string()));
        }
        Ok(())
    }

    /// What an element says, on top of what it is in. `None`: it is not shown.
    /// `extra` moves its contents once more, as the place of a `<use>`; its clip path stays.
    fn own(&mut self, node: Node<'a, 'd>, props: &Props, parent: &Inherited, bounds: Option<Rect>, extra: Affine) -> Result<Option<Own>> {
        let (name, here) = (node.tag_name().name(), self.place(node));
        if props.iter().rev().find(|(k, _)| k == "display").is_some_and(|(_, v)| v.trim() == "none") {
            return Ok(None);
        }
        let mut pass = parent.clone();
        let (mut transform, mut opacity, mut clip) = (IDENTITY, 1.0f64, String::from("none"));
        let unit = |key: &str, value: &str| part(value).filter(|v| (0.0..=1.0).contains(v)).ok_or_else(|| unsupported(format!("{key}={value:?} at {here} is not a number from 0 to 1")));
        for (_, value) in props.iter().filter(|(k, v)| k == "color" && v.trim() != "inherit") {
            pass.color = Self::color(value, parent.color).map_err(|e| self.at(node, e))?.unwrap_or(parent.color);
        }
        for (key, value) in props {
            let value = value.trim();
            if value == "inherit" {
                continue;
            }
            if let Some((_, harmless)) = REFUSED.iter().find(|(name, _)| name == key) {
                if value != *harmless {
                    return Err(unsupported(format!("{key}={value:?} on <{name}> at {here} is not supported; nothing is masked, filtered or blended")));
                }
                continue;
            }
            match key.as_str() {
                "fill" => pass.fill = self.ink(node, key, value, pass.color)?,
                "fill-opacity" => pass.fill_opacity = unit(key, value)?,
                "stroke" => pass.stroke = self.ink(node, key, value, pass.color)?,
                "stroke-opacity" => pass.stroke_opacity = unit(key, value)?,
                "stroke-width" => {
                    pass.stroke_width = self.length(node, key, value, Along::Both)?;
                    if pass.stroke_width < 0.0 {
                        return Err(unsupported(format!("stroke-width={value:?} at {here} is below 0")));
                    }
                }
                "stroke-miterlimit" => {
                    pass.miter_limit = match value.parse::<f64>() {
                        Ok(v) if v.is_finite() && (1.0..=1.0e6).contains(&v) => v,
                        _ => return Err(unsupported(format!("stroke-miterlimit={value:?} at {here} is not a number of at least 1"))),
                    }
                }
                "stroke-linecap" => {
                    pass.cap = match value {
                        "butt" => Cap::Butt,
                        "round" => Cap::Round,
                        "square" => Cap::Square,
                        _ => return Err(unsupported(format!("stroke-linecap={value:?} at {here} is not butt, round or square"))),
                    }
                }
                "stroke-linejoin" => {
                    pass.corner = match value {
                        "miter" => Corner::Miter,
                        "round" => Corner::Round,
                        "bevel" => Corner::Bevel,
                        _ => return Err(unsupported(format!("stroke-linejoin={value:?} at {here} is not miter, round or bevel"))),
                    }
                }
                "stroke-dasharray" => pass.dashes = parse_dashes(value).ok_or_else(|| unsupported(format!("stroke-dasharray={value:?} at {here} is not none or a list of plain numbers of user units, none below 0")))?,
                "stroke-dashoffset" => pass.dash_offset = value.to_string(),
                "fill-rule" => {
                    pass.even_odd = match value {
                        "evenodd" => true,
                        "nonzero" => false,
                        _ => return Err(unsupported(format!("fill-rule={value:?} at {here} is not nonzero or evenodd"))),
                    }
                }
                "visibility" => pass.visible = value == "visible",
                "opacity" => opacity = unit(key, value)?,
                "clip-path" => clip = value.to_string(),
                "transform" => transform = parse_transform(value).map_err(|e| invalid(format!("{} (at {here})", e.message)))?,
                _ => {} // ids, classes, sizes on the root, editor metadata: nothing that changes a fill
            }
        }
        let to = compose(parent.transform, transform);
        self.clip(node, &clip, to, bounds, &mut pass.clips)?;
        pass.transform = compose(to, extra);
        Ok(Some(Own { pass, opacity }))
    }

    /// Everything an element draws, in paint order. `using`: the elements that
    /// `<use>` is on its way through.
    fn draw(&mut self, node: Node<'a, 'd>, parent: &Inherited, depth: usize, using: &mut Vec<NodeId>) -> Result<()> {
        self.count(node, depth)?;
        let name = node.tag_name().name();
        let used = using.last() == Some(&node.id());
        match name {
            "title" | "desc" | "metadata" => return Ok(()),
            "svg" if depth == 0 => {}
            "symbol" if used => {
                if node.has_attribute("viewBox") {
                    return Err(unsupported(format!("<symbol> with a viewBox at {} is not supported; put its contents in a <g>", self.place(node))));
                }
            }
            _ if DEFINITIONS.contains(&name) => return Ok(()),
            "g" | "a" | "use" | "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" => {}
            other => return Err(self.refused(node, other)),
        }
        let props = self.props(node)?;
        let from = self.paths.len();
        if !["svg", "g", "a", "symbol", "use"].contains(&name) {
            return self.path(node, &props, parent);
        }
        let (mut extra, mut next) = (IDENTITY, None);
        if name == "use" {
            let reference = self.href(node).ok_or_else(|| invalid(format!("<use> at {} has no href", self.place(node))))?;
            let there = self.target(node, "href", reference)?;
            if using.contains(&there.id()) || node.ancestors().any(|a| a == there) {
                return Err(invalid(format!("<use> at {} draws itself", self.place(node))));
            }
            let along = |name, a| node.attribute(name).map_or(Ok(0.0), |v| self.length(node, name, v, a));
            extra = [1.0, 0.0, 0.0, 1.0, along("x", Along::X)?, along("y", Along::Y)?];
            next = Some(there);
        }
        let Some(own) = self.own(node, &props, parent, None, extra)? else { return Ok(()) };
        match next {
            Some(there) => {
                using.push(there.id());
                self.draw(there, &own.pass, depth + 1, using)?;
                using.pop();
                // Named as it is used: what it draws again may have been drawn with its own name.
                let id = node.attribute("id").filter(|id| is_selector(id) && self.paths.len() == from + 1);
                for i in from..self.paths.len() {
                    self.paths[i].id = id.unwrap_or_default().to_string();
                }
                self.unnamed.retain(|i| *i < from);
                self.unnamed.extend((from..self.paths.len()).filter(|_| id.is_none()));
            }
            None => {
                if node.children().any(|c| c.is_text() && c.text().is_some_and(|t| !t.trim().is_empty())) {
                    return Err(unsupported(format!("<{name}> at {} contains text", self.place(node))));
                }
                for child in elements(node) {
                    self.draw(child, &own.pass, depth + 1, using)?;
                }
            }
        }
        if own.opacity != 1.0 {
            self.fade(node, from, own.opacity)?;
        }
        Ok(())
    }

    /// Fade all paths from `from` on as one picture.
    fn fade(&mut self, node: Node, from: usize, opacity: f64) -> Result<()> {
        // One thing is one picture already.
        let things = self.paths[from..].iter().map(|p| p.fill.is_some() as usize + p.stroke.is_some() as usize).sum::<usize>();
        if things <= 1 {
            for p in &mut self.paths[from..] {
                p.opacity *= opacity;
                p.stroke.iter_mut().for_each(|s| s.opacity *= opacity);
            }
            return Ok(());
        }
        self.folds += 1;
        for i in from..self.paths.len() {
            self.paths[i].folds.insert(0, (self.folds, opacity as f32));
            if self.paths[i].folds.len() > MAX_FOLDS {
                return Err(unsupported(format!("opacity on <{}> at {} is not supported: more than {MAX_FOLDS} groups with an opacity are inside each other", node.tag_name().name(), self.place(node))));
            }
        }
        Ok(())
    }

    /// One path or shape.
    fn path(&mut self, node: Node<'a, 'd>, props: &Props, parent: &Inherited) -> Result<()> {
        let (name, here) = (node.tag_name().name(), self.place(node));
        if elements(node).any(|c| !["title", "desc", "metadata"].contains(&c.tag_name().name())) {
            return Err(unsupported(format!("<{name}> at {here} has child elements (animation is not supported)")));
        }
        let d = self.shape(node, props)?;
        let cmds = d.as_deref().map(|d| parse_path(d).map_err(|e| invalid(format!("<{name}> at {here}: {}", e.message)))).transpose()?;
        // What is wrong with one that has no size is said all the same.
        let Some(Own { pass: own, opacity }) = self.own(node, props, parent, Some(cmds.as_deref().map_or(Rect { x0: 0.0, y0: 0.0, x1: 0.0, y1: 0.0 }, bounds)), IDENTITY)? else { return Ok(()) };
        let Some(d) = d.filter(|_| own.visible) else { return Ok(()) };
        self.data += d.len();
        if self.paths.len() == MAX_PATHS {
            return Err(invalid(format!("the SVG has more than {MAX_PATHS} paths")));
        }
        if self.data > MAX_DATA {
            return Err(invalid(format!("the SVG draws more than {MAX_DATA} bytes of path data, each <use> counted with what it draws")));
        }
        let id = node.attribute("id").filter(|id| is_selector(id)).map(str::to_string);
        if id.is_none() {
            self.unnamed.push(self.paths.len());
        }
        // Both were let pass before there were dashes, whatever they said.
        let (mut dash_offset, mut path_length) = (0.0, None);
        if own.stroke.is_some() && !own.dashes.is_empty() {
            dash_offset = user_units(&own.dash_offset).ok_or_else(|| unsupported(format!("stroke-dashoffset={:?} at {here} is not a plain number of user units", own.dash_offset)))?;
            path_length = match node.attribute("pathLength") {
                Some(raw) => Some(raw.trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0).ok_or_else(|| unsupported(format!("pathLength={raw:?} at {here} is not a number above 0")))?),
                None => None,
            };
        }
        let join = match own.corner {
            Corner::Miter => Join::Miter(own.miter_limit),
            Corner::Round => Join::Round,
            Corner::Bevel => Join::Bevel,
        };
        let stroke = own.stroke.map(|ink| Stroke { ink, width: own.stroke_width, opacity: own.stroke_opacity * opacity, cap: own.cap, join, dashes: own.dashes, dash_offset, path_length });
        self.paths.push(SvgPath { id: id.unwrap_or_default(), d, transform: own.transform, fill: own.fill, opacity: own.fill_opacity * opacity, even_odd: own.even_odd, stroke, clips: own.clips, folds: Vec::new() });
        Ok(())
    }
}

/// CSS colours by name.
const NAMED: &[(&str, u32)] = &[
    ("aliceblue", 0xf0f8ff), ("antiquewhite", 0xfaebd7), ("aqua", 0x00ffff), ("aquamarine", 0x7fffd4), ("azure", 0xf0ffff), ("beige", 0xf5f5dc),
    ("bisque", 0xffe4c4), ("black", 0x000000), ("blanchedalmond", 0xffebcd), ("blue", 0x0000ff), ("blueviolet", 0x8a2be2), ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887), ("cadetblue", 0x5f9ea0), ("chartreuse", 0x7fff00), ("chocolate", 0xd2691e), ("coral", 0xff7f50),
    ("cornflowerblue", 0x6495ed), ("cornsilk", 0xfff8dc), ("crimson", 0xdc143c), ("cyan", 0x00ffff), ("darkblue", 0x00008b), ("darkcyan", 0x008b8b),
    ("darkgoldenrod", 0xb8860b), ("darkgray", 0xa9a9a9), ("darkgreen", 0x006400), ("darkgrey", 0xa9a9a9), ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b), ("darkolivegreen", 0x556b2f), ("darkorange", 0xff8c00), ("darkorchid", 0x9932cc), ("darkred", 0x8b0000),
    ("darksalmon", 0xe9967a), ("darkseagreen", 0x8fbc8f), ("darkslateblue", 0x483d8b), ("darkslategray", 0x2f4f4f), ("darkslategrey", 0x2f4f4f),
    ("darkturquoise", 0x00ced1), ("darkviolet", 0x9400d3), ("deeppink", 0xff1493), ("deepskyblue", 0x00bfff), ("dimgray", 0x696969),
    ("dimgrey", 0x696969), ("dodgerblue", 0x1e90ff), ("firebrick", 0xb22222), ("floralwhite", 0xfffaf0), ("forestgreen", 0x228b22),
    ("fuchsia", 0xff00ff), ("gainsboro", 0xdcdcdc), ("ghostwhite", 0xf8f8ff), ("gold", 0xffd700), ("goldenrod", 0xdaa520), ("gray", 0x808080),
    ("green", 0x008000), ("greenyellow", 0xadff2f), ("grey", 0x808080), ("honeydew", 0xf0fff0), ("hotpink", 0xff69b4), ("indianred", 0xcd5c5c),
    ("indigo", 0x4b0082), ("ivory", 0xfffff0), ("khaki", 0xf0e68c), ("lavender", 0xe6e6fa), ("lavenderblush", 0xfff0f5), ("lawngreen", 0x7cfc00),
    ("lemonchiffon", 0xfffacd), ("lightblue", 0xadd8e6), ("lightcoral", 0xf08080), ("lightcyan", 0xe0ffff), ("lightgoldenrodyellow", 0xfafad2),
    ("lightgray", 0xd3d3d3), ("lightgreen", 0x90ee90), ("lightgrey", 0xd3d3d3), ("lightpink", 0xffb6c1), ("lightsalmon", 0xffa07a),
    ("lightseagreen", 0x20b2aa), ("lightskyblue", 0x87cefa), ("lightslategray", 0x778899), ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de), ("lightyellow", 0xffffe0), ("lime", 0x00ff00), ("limegreen", 0x32cd32), ("linen", 0xfaf0e6), ("magenta", 0xff00ff),
    ("maroon", 0x800000), ("mediumaquamarine", 0x66cdaa), ("mediumblue", 0x0000cd), ("mediumorchid", 0xba55d3), ("mediumpurple", 0x9370db),
    ("mediumseagreen", 0x3cb371), ("mediumslateblue", 0x7b68ee), ("mediumspringgreen", 0x00fa9a), ("mediumturquoise", 0x48d1cc),
    ("mediumvioletred", 0xc71585), ("midnightblue", 0x191970), ("mintcream", 0xf5fffa), ("mistyrose", 0xffe4e1), ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead), ("navy", 0x000080), ("oldlace", 0xfdf5e6), ("olive", 0x808000), ("olivedrab", 0x6b8e23), ("orange", 0xffa500),
    ("orangered", 0xff4500), ("orchid", 0xda70d6), ("palegoldenrod", 0xeee8aa), ("palegreen", 0x98fb98), ("paleturquoise", 0xafeeee),
    ("palevioletred", 0xdb7093), ("papayawhip", 0xffefd5), ("peachpuff", 0xffdab9), ("peru", 0xcd853f), ("pink", 0xffc0cb), ("plum", 0xdda0dd),
    ("powderblue", 0xb0e0e6), ("purple", 0x800080), ("rebeccapurple", 0x663399), ("red", 0xff0000), ("rosybrown", 0xbc8f8f), ("royalblue", 0x4169e1),
    ("saddlebrown", 0x8b4513), ("salmon", 0xfa8072), ("sandybrown", 0xf4a460), ("seagreen", 0x2e8b57), ("seashell", 0xfff5ee), ("sienna", 0xa0522d),
    ("silver", 0xc0c0c0), ("skyblue", 0x87ceeb), ("slateblue", 0x6a5acd), ("slategray", 0x708090), ("slategrey", 0x708090), ("snow", 0xfffafa),
    ("springgreen", 0x00ff7f), ("steelblue", 0x4682b4), ("tan", 0xd2b48c), ("teal", 0x008080), ("thistle", 0xd8bfd8), ("tomato", 0xff6347),
    ("turquoise", 0x40e0d0), ("violet", 0xee82ee), ("wheat", 0xf5deb3), ("white", 0xffffff), ("whitesmoke", 0xf5f5f5), ("yellow", 0xffff00),
    ("yellowgreen", 0x9acd32),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn read(inner: &str) -> Result<Vec<SvgPath>> {
        parse(format!(r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 100 50">{inner}</svg>"##).as_bytes()).map(|d| d.paths)
    }

    fn gradient(p: &SvgPath) -> &Gradient {
        let Some(Ink::Gradient(g)) = &p.fill else { panic!("{:?}", p.fill) };
        g
    }

    #[test]
    fn shapes_are_paths() {
        let all = read(r##"<rect id="r" x="1" y="2" width="10" height="20"/><rect width="10%" height="50%" rx="9"/><circle cx="5" cy="6" r="4"/><ellipse rx="3" ry="2"/>
            <line x2="7" y2="8" stroke="red"/><polyline points="0,0 1 1,2,0"/><polygon points="0 0 1 1 2 0"/><rect width="0" height="4"/><circle r="0"/><rect width="4" height="4" display="none"/><g visibility="hidden"><rect width="4" height="4"/><path d="M0 0H1" visibility="visible"/></g>"##).unwrap();
        let of = |i: usize| (all[i].id.as_str(), all[i].d.as_str());
        assert_eq!(of(0), ("r", "M1 2H11V22H1Z"));
        // Ten wide and 25 high; a radius is no more than half of either side.
        assert_eq!(of(1), ("path-2", "M5 0H5A5 9 0 0 1 10 9V16A5 9 0 0 1 5 25H5A5 9 0 0 1 0 16V9A5 9 0 0 1 5 0Z"));
        assert_eq!(of(2).1, "M9 6A4 4 0 0 1 5 10A4 4 0 0 1 1 6A4 4 0 0 1 5 2A4 4 0 0 1 9 6Z");
        assert_eq!((of(4).1, of(5).1, of(6).1), ("M0 0L7 8", "M0 0L1 1L2 0", "M0 0L1 1L2 0Z"));
        assert_eq!(of(7), ("path-8", "M0 0H1"));
        assert_eq!((all.len(), &all[4].stroke.as_ref().unwrap().ink), (8, &Ink::Color([255, 0, 0])));
    }

    #[test]
    fn properties_come_from_classes_names_and_styles() {
        let all = read(r##"<style>/* made by hand */ .a, .b { fill: #010203; } rect.a{fill:navy} #x{fill:lime} .c{stroke:currentColor;stroke-width:2}</style>
            <rect class="b" fill="red" width="1" height="1"/><rect class="a" width="1" height="1"/><rect id="x" class="a" width="1" height="1"/><rect id="y" class="a" style="fill:#0a0b0c" width="1" height="1"/>
            <g color="teal"><path class="c" d="M0 0H1"/></g>"##).unwrap();
        let fills: Vec<_> = all.iter().map(|p| p.fill.clone().unwrap()).collect();
        assert_eq!(fills[..4], [[1, 2, 3], [0, 0, 128], [0, 255, 0], [10, 11, 12]].map(Ink::Color));
        let s = all[4].stroke.as_ref().unwrap();
        assert_eq!((&s.ink, s.width), (&Ink::Color([0, 128, 128]), 2.0));
        assert!(NAMED.windows(2).all(|w| w[0].0 < w[1].0));
        for (inner, needle) in [("<style>g .a{fill:red}</style>", "selector"), ("<style>@import url(x.css);</style>", "@import"), ("<style>.a:hover{fill:red}</style>", "selector"), (r##"<style>.a{fill:red !important}</style>"##, "!important")] {
            let e = read(&format!(r##"{inner}<rect width="1" height="1"/>"##)).unwrap_err();
            assert!(e.code == Code::Unsupported && e.message.contains(needle) && e.message.contains("line 1"), "{e}");
        }
    }

    #[test]
    fn a_gradient_takes_from_another_wherever_it_stands() {
        let all = read(r##"<path d="M0 0H10V10Z" fill="url(#b)"/><rect width="5" height="5" fill="url('#c')"/><defs>
            <linearGradient id="b" xlink:href="#a" x2="50%" gradientTransform="rotate(90)"/><radialGradient id="c" href="#a" r="20" gradientUnits="userSpaceOnUse" cx="50%"/></defs>
            <linearGradient id="a" x1=".25" spreadMethod="reflect"><stop offset="20%" stop-color="red"/><stop offset=".1" style="stop-color:#00f;stop-opacity:.5"/></linearGradient>"##).unwrap();
        let b = gradient(&all[0]);
        assert_eq!((b.kind, b.of_box, b.spread, b.id.as_str()), (Kind::Linear([(0.25, 0.0), (0.5, 0.0)]), true, Spread::Reflect, "b"));
        assert_eq!(b.stops, [(0.2, [1.0, 0.0, 0.0, 1.0]), (0.2, [0.0, 0.0, 1.0, 0.5])]);
        // The middle of the viewBox across, and half its size down.
        let c = gradient(&all[1]);
        assert_eq!((c.kind, c.of_box), (Kind::Radial([((50.0, 25.0), 0.0), ((50.0, 25.0), 20.0)]), false));
        // No stops paint nothing, one is a colour, and so is one that goes nowhere.
        let all = read(r##"<linearGradient id="n"/><linearGradient id="z" x2="0"><stop stop-color="red"/><stop offset="1" stop-color="blue"/></linearGradient><path d="M0 0H1" fill="url(#n)"/><path d="M0 0H1" fill="url(#z)"/><path d="M0 0H1" fill="url(#gone) green"/>"##).unwrap();
        assert_eq!((&all[0].fill, gradient(&all[1]).stops.len(), &all[2].fill), (&None, 1, &Some(Ink::Color([0, 128, 0]))));
    }

    #[test]
    fn what_is_used_is_drawn_again_under_a_name_of_its_own() {
        let all = read(r##"<defs><g id="two"><rect id="p" width="1" height="1"/><rect width="2" height="2"/></g><symbol id="s"><circle r="1"/></symbol></defs>
            <rect id="path-1" width="3" height="3"/><use href="#two" x="10" fill="red"/><use id="dot" xlink:href="#s" transform="scale(2)" y="3"/><use href="#path-1"/>"##).unwrap();
        assert_eq!(all.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["path-1", "path-2", "path-3", "dot", "path-5"]);
        assert_eq!((all[1].transform, &all[1].fill), ([1.0, 0.0, 0.0, 1.0, 10.0, 0.0], &Some(Ink::Color([255, 0, 0]))));
        assert_eq!(all[3].transform, [2.0, 0.0, 0.0, 2.0, 0.0, 6.0]);
    }

    #[test]
    fn only_what_overlaps_is_faded_as_one_picture() {
        let all = read(r##"<g opacity=".5"><g opacity="50%"><rect width="1" height="1"/></g><g opacity=".2"><rect width="1" height="1"/><rect width="1" height="1" stroke="red"/></g></g>"##).unwrap();
        assert_eq!(all[0].opacity, 0.5);
        assert_eq!((all[0].folds.len(), all[1].folds.len(), all[1].folds[0], all[1].folds[1].1), (1, 2, all[0].folds[0], 0.2));
        assert_eq!(all[1].folds, all[2].folds);
        let deep = format!("{}<rect width='1' height='1' stroke='red'/>{}", "<g opacity='.5'>".repeat(5), "</g>".repeat(5));
        assert!(read(&deep).unwrap_err().message.contains("inside each other"));
    }

    #[test]
    fn files_of_strangers_end() {
        let rect = r##"<rect width="1" height="1"/>"##;
        for (inner, code, needle) in [
            (r##"<g id="a"><use href="#a"/></g>"##.to_string(), Code::InvalidRequest, "draws itself"),
            (r##"<defs><g id="a"><use href="#b"/></g><g id="b"><use href="#a"/></g></defs><use href="#a"/>"##.into(), Code::InvalidRequest, "draws itself"),
            (format!("{}{rect}{}", "<g>".repeat(33), "</g>".repeat(33)), Code::InvalidRequest, "nested"),
            (r##"<linearGradient id="a" href="#b"/><linearGradient id="b" href="#a"/><rect width="1" height="1" fill="url(#a)"/>"##.into(), Code::InvalidRequest, "takes from itself"),
            (r##"<clipPath id="a" clip-path="url(#a)"><rect width="1" height="1"/></clipPath><rect width="1" height="1" clip-path="url(#a)"/>"##.into(), Code::InvalidRequest, "clipped by itself"),
            (r##"<use href="other.svg#a"/>"##.into(), Code::Unsupported, "loaded from elsewhere"),
            (r##"<rect width="1" height="1" fill="url(https://example.com/a.svg#g)"/>"##.into(), Code::Unsupported, "loaded from elsewhere"),
            (format!("<script>x()</script>{rect}"), Code::Unsupported, "nothing in an SVG is run"),
            (format!("<text>hi</text>{rect}"), Code::Unsupported, "turn it into outlines"),
            (format!("<image href='a.png'/>{rect}"), Code::Unsupported, "media_import"),
            (r##"<pattern id="p"/><rect width="1" height="1" fill="url(#p)"/>"##.into(), Code::Unsupported, "<pattern>"),
            (r##"<rect width="1" height="1" mask="url(#m)"/>"##.into(), Code::Unsupported, "mask"),
            (r##"<g style="mix-blend-mode:multiply"><rect width="1" height="1"/></g>"##.into(), Code::Unsupported, "blended"),
            (r##"<rect width="2e6" height="1"/>"##.into(), Code::Unsupported, "up to a million"),
            (r##"<rect width="nan" height="1"/>"##.into(), Code::Unsupported, "width"),
            (r##"<polygon points="1 2 3"/>"##.into(), Code::InvalidRequest, "pairs"),
        ] {
            let e = read(&inner).unwrap_err();
            assert!(e.code == code && e.message.contains(needle) && e.message.contains("line 1"), "{inner}: {e}");
        }
        // Ten times ten times ten and on: counted, not drawn.
        let mut bomb = String::from("<defs><g id='l0'><rect width='1' height='1'/></g>");
        for n in 1..9 {
            bomb += &format!("<g id='l{n}'>{}</g>", format!("<use href='#l{}'/>", n - 1).repeat(10));
        }
        assert!(read(&(bomb.clone() + "</defs><use href='#l8'/>")).unwrap_err().message.contains("more than 1000 paths"));
        assert!(read(&(bomb.replace("<rect width='1' height='1'/>", "") + "</defs><use href='#l8'/>")).unwrap_err().message.contains("more than 20000 elements"));
        let long = format!("<defs><path id='p' d='M0 0{}'/></defs>{}", "H1".repeat(20_000), "<use href='#p'/>".repeat(200));
        assert!(read(&long).unwrap_err().message.contains("bytes of path data"));
        // Entities as Illustrator writes them, and as nobody should.
        let with = |entities: &str, inner: &str| parse(format!(r##"<?xml version="1.0"?><!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd" [{entities}]><svg xmlns="&s;" viewBox="0 0 1 1">{inner}</svg>"##).as_bytes());
        let ns = r##"<!ENTITY s "http://www.w3.org/2000/svg">"##;
        assert_eq!(with(ns, rect).unwrap().paths.len(), 1);
        assert!(with(&format!(r##"{ns}<!ENTITY a "&s;&s;">"##), rect).unwrap_err().message.contains("stands for another"));
        assert!(with(&format!(r##"{ns}<!ENTITY a SYSTEM "file:///etc/passwd">"##), rect).unwrap_err().message.contains("loaded"));
        assert!(with(&format!(r##"{ns}<!ENTITY a "{}">"##, "x".repeat(10_000)), &format!("<desc>{}</desc>{rect}", "&a;".repeat(200))).unwrap_err().message.contains("come to more than"));
    }

    #[test]
    fn a_clip_path_keeps_its_place() {
        let all = read(r##"<clipPath id="c" transform="translate(1 0)" clip-rule="evenodd"><rect width="4" height="4"/><use href="#q" x="2"/></clipPath><defs><circle id="q" r="3" clip-rule="nonzero"/></defs>
            <g transform="scale(2)" clip-path="url(#c)"><rect width="10" height="10" transform="translate(5 5)"/></g><clipPath id="b" clipPathUnits="objectBoundingBox"><rect width=".5" height="1"/></clipPath><rect x="4" y="2" width="8" height="6" clip-path="url(#b)"/>"##).unwrap();
        let parts = &all[0].clips[0].parts;
        assert_eq!((parts[0].1, parts[0].2, parts[1].1, parts[1].2), ([2.0, 0.0, 0.0, 2.0, 2.0, 0.0], true, [2.0, 0.0, 0.0, 2.0, 6.0, 0.0], false));
        assert_eq!(all[1].clips[0].parts[0].1, [8.0, 0.0, 0.0, 6.0, 4.0, 2.0]);
        assert!(read(r##"<clipPath id="b"><text>x</text></clipPath><rect width="4" height="4" clip-path="url(#b)"/>"##).unwrap_err().message.contains("inside a <clipPath>"));
    }
}
