//! From an SVG file to [`Doc`].
//!
//! Drawn: `<path>`, the basic shapes, `<g>`, `<a>`, `<use>` and `<symbol>`,
//! filled and stroked with a colour or a gradient, faded, and cut by
//! `clip-path`. Properties come from attributes, from `<style>` by class, id
//! or element name, and from `style`, each over the one before. What is only a
//! definition is read where something refers to it, wherever it stands.
//!
//! Files come from strangers. Nothing is loaded, and what refers to itself is
//! refused. Every value that is read, every style that is matched and every step
//! to another element is counted as [`Work`], whatever leads there.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use roxmltree::{Node, NodeId, ParsingOptions};

use super::css::{declarations, put, read, Set, Sheet};
use super::gradient::{Gradient, Kind, Spread, MAX_STOPS};
use super::work::Work;
use super::*;
use crate::text::Cmd;

/// Levels of elements, those that `<use>` brings in counted too.
const MAX_DEPTH: usize = 32;
/// Most bytes of path data once everything used twice is there twice.
const MAX_DATA: usize = 4 * MAX_SVG_BYTES;
/// Most groups faded inside each other: each takes a picture of its own.
const MAX_FOLDS: usize = 4;
/// Most shapes of one clip path, and most clip paths that cut one path.
const MAX_CLIPS: usize = 100;
const MAX_CUTS: usize = 64;
/// Most entities a file gives a name.
const MAX_ENTITIES: usize = 100;
const SVG: &str = "http://www.w3.org/2000/svg";
const XLINK: &str = "http://www.w3.org/1999/xlink";

/// Properties that would change the picture and are not drawn.
/// `(name, the one value that is harmless)`.
const REFUSED: &[(&str, &str)] = &[
    ("filter", "none"),
    ("marker", "none"),
    ("marker-start", "none"),
    ("marker-mid", "none"),
    ("marker-end", "none"),
    ("mix-blend-mode", "normal"),
    ("vector-effect", "none"),
    ("paint-order", "normal"),
];

/// About the picture, and no part of it.
const WORDS: &[&str] = &["title", "desc", "metadata"];
/// Read only where something refers to them.
const DEFINITIONS: &[&str] = &["defs", "linearGradient", "radialGradient", "clipPath", "symbol", "style", "mask", "filter", "pattern", "marker"];

/// All that is ever read of one element, worked out once however often it is drawn.
struct Known<'a, 'd> {
    /// What it sets, by attributes, style rules and `style`, each over the one before.
    set: Set,
    id: Option<&'a str>,
    href: Option<&'a str>,
    d: Option<&'a str>,
    points: Option<&'a str>,
    path_length: Option<&'a str>,
    /// `x`, `y`, `width` and `height` as attributes: of a `<symbol>` no style sets them.
    frame: [Option<&'a str>; 4],
    view_box: bool,
    /// Words beside its elements.
    text: bool,
    children: Vec<Node<'a, 'd>>,
    work: Rc<Work>,
}

impl Known<'_, '_> {
    /// A value to be read, which is counted with all its length.
    fn get(&self, name: &str) -> Option<&str> {
        let found = self.set.iter().find(|(n, ..)| *n == name).map(|(_, v, _)| v.trim());
        self.work.spend(4 + found.map_or(0, str::len) as u64);
        found
    }
}

/// `color`, which only `currentColor` reads: what it says is asked no sooner.
#[derive(Clone)]
enum Current {
    Color([u8; 3]),
    Unread(Arc<str>),
}

/// Properties that pass from a group to what it contains.
#[derive(Clone)]
struct Inherited {
    transform: Affine,
    color: Current,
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
    dashes: Arc<Vec<f64>>,
    /// As it is written: nothing reads it where there are no dashes.
    dash_offset: Arc<str>,
    clips: Arc<Vec<ClipPath>>,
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
    /// Its mask shows in this part of the box round all it draws, which is not known yet: x, y, width and height.
    within: Option<[f64; 4]>,
}

/// A mask that is no clip path in other words.
const NO_MASK: &str = "is not supported: a mask is drawn when all in it is solid white, or solid in any colour with mask-type alpha, without strokes, gradients or opacity";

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

/// A rectangle to cut with: x, y, width and height. Without a size nothing is in it.
fn window([x, y, w, h]: [f64; 4]) -> Arc<ClipParts> {
    if !(w > 0.0 && h > 0.0) {
        return Arc::default();
    }
    Arc::new(vec![(vec![Cmd::Move(x, y), Cmd::Line(x + w, y), Cmd::Line(x + w, y + h), Cmd::Line(x, y + h), Cmd::Close], IDENTITY, false)])
}

struct Reader<'a, 'd> {
    doc: &'a roxmltree::Document<'d>,
    view: [f64; 4],
    ids: HashMap<&'a str, Node<'a, 'd>>,
    sheet: Sheet,
    known: HashMap<NodeId, Rc<Known<'a, 'd>>>,
    /// What passes down to an element from what it is in, in the file: by element and property.
    passed: HashMap<(NodeId, &'static str), Option<Arc<str>>>,
    paths: Vec<SvgPath>,
    parts: Vec<super::Node>,
    part: Option<usize>,
    unnamed: Vec<usize>,
    work: Rc<Work>,
    /// What the file calls its own elements.
    namespace: Option<&'a str>,
    /// Dashes by where they are written: many can have the same.
    dashes: HashMap<(*const u8, usize), Arc<Vec<f64>>>,
    /// Bytes of path data so far.
    data: usize,
    folds: u32,
    gradients: HashMap<NodeId, Arc<Gradient>>,
    stops: HashMap<NodeId, Arc<Vec<(f64, [f32; 4])>>>,
    clips: HashMap<NodeId, Arc<ClipParts>>,
}

pub fn parse(bytes: &[u8]) -> Result<Doc> {
    parsed(bytes).map(|(doc, _)| doc).map_err(|mut e| {
        // Words of the file may be in it, however long.
        if e.message.len() > 2000 {
            let (from, to): (String, String) = (e.message.chars().take(600).collect(), e.message.chars().rev().take(400).collect::<Vec<_>>().into_iter().rev().collect());
            e.message = format!("{from} … {to}");
        }
        e
    })
}

/// How much work of all there may be it is to read a file.
pub fn weight(bytes: &[u8]) -> Result<(u64, u64)> {
    parsed(bytes).map(|(_, work)| work.done())
}

fn parsed(bytes: &[u8]) -> Result<(Doc, Rc<Work>)> {
    if bytes.len() > MAX_SVG_BYTES {
        return Err(invalid(format!("the SVG is {} bytes; the limit is {MAX_SVG_BYTES}", bytes.len())));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| invalid("the SVG is not UTF-8 text"))?;
    let work = Rc::new(Work::reading());
    markup(text, &work)?;
    let doc = match roxmltree::Document::parse(text) {
        // What follows is about files with a DOCTYPE only.
        Err(roxmltree::Error::DtdDetected) => {
            entities(text)?;
            roxmltree::Document::parse_with_options(text, ParsingOptions { allow_dtd: true, ..Default::default() })
        }
        parsed => parsed,
    };
    let doc = doc.map_err(|e| invalid(format!("the SVG is not well-formed XML: {e}")))?;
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

    let mut reader = Reader { doc: &doc, view, ids: HashMap::new(), sheet: Sheet::default(), known: HashMap::new(), passed: HashMap::new(), paths: Vec::new(), parts: Vec::new(), part: None, unnamed: Vec::new(), work: work.clone(), namespace: root.tag_name().namespace(), dashes: HashMap::new(), data: 0, folds: 0, gradients: HashMap::new(), stops: HashMap::new(), clips: HashMap::new() };
    // What is written about the picture is not of it, whatever it holds.
    let mut after = 0;
    for node in root.descendants().filter(|n| n.is_element()) {
        if node.range().start < after || !reader.is_svg(node) && !WORDS.contains(&node.tag_name().name()) {
            continue;
        }
        if WORDS.contains(&node.tag_name().name()) {
            after = node.range().end;
            continue;
        }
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
    reader.sheet.sort();
    let top = Inherited {
        transform: IDENTITY,
        color: Current::Color([0, 0, 0]),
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
        dashes: Default::default(),
        dash_offset: "0".into(),
        clips: Default::default(),
    };
    reader.draw(root, &top, false, &mut Vec::new())?;
    let Reader { mut paths, unnamed, parts, .. } = reader;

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
    Ok((Doc { view, paths, parts }, work))
}

/// Count what the XML reader will have to do: it compares every attribute of an
/// element with every other one, looks names of namespaces up one by one, and
/// copies all that are known to every element that brings one of its own. This
/// itself goes over every byte once.
fn markup(text: &str, work: &Work) -> Result<()> {
    // How many namespaces each open element knows.
    let mut known: Vec<u64> = vec![1];
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        rest = &rest[at..];
        let skipped = [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")].iter().find(|(from, _)| rest.starts_with(from)).map(|(from, to)| rest[from.len()..].find(to).map_or(rest.len(), |i| from.len() + i));
        if let Some(to) = skipped {
            rest = &rest[to..];
            continue;
        }
        let bytes = rest.as_bytes();
        let (mut quote, mut count, mut brings, mut end) = (None, 0u64, 0u64, rest.len());
        // The last word, from and to: before a `=` it is an attribute's name, whatever blanks are between.
        let mut word = (0, 0);
        for (i, &b) in bytes.iter().enumerate().skip(1) {
            match (quote, b) {
                (Some(q), _) if q == b => quote = None,
                (Some(_), _) => {}
                (None, b'"' | b'\'') => quote = Some(b),
                (None, b'=') => {
                    count += 1;
                    let of = &bytes[word.0..word.1];
                    brings += (of == b"xmlns" || of.starts_with(b"xmlns:")) as u64;
                }
                (None, b'<' | b'>') => {
                    end = i;
                    break;
                }
                (None, _) if b.is_ascii_whitespace() => {}
                (None, _) if word.1 == i => word.1 = i + 1,
                (None, _) => word = (i, i + 1),
            }
        }
        match bytes.get(1) {
            Some(b'/') => {
                known.pop();
            }
            Some(b'!') | None => {}
            Some(_) => {
                let here = known.last().copied().unwrap_or(1);
                let now = here + brings;
                work.take(8 + count * count / 3 + (1 + count) * now / 4 + if brings > 0 { 4 * here * (1 + brings) } else { 0 })?;
                if bytes.get(end.wrapping_sub(1)) != Some(&b'/') {
                    known.push(now);
                }
            }
        }
        rest = &rest[end..];
    }
    Ok(())
}

/// Illustrator writes the names of its namespaces as entities, and those are
/// read. A short text can stand for an endless one with them, so none may stand
/// for another, and all they come to is counted first.
fn entities(text: &str) -> Result<()> {
    let refuse = || unsupported("an <!ENTITY> that is loaded, or stands for another, is not supported; save the SVG again without entities");
    let mut long = 0usize;
    for (i, one) in text.split("<!ENTITY").skip(1).enumerate() {
        if i == MAX_ENTITIES {
            return Err(invalid(format!("the SVG has more than {MAX_ENTITIES} entities")));
        }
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

/// What a length is a part of, in percent.
#[derive(Clone, Copy)]
enum Along {
    X,
    Y,
    Both,
}

impl<'a, 'd> Reader<'a, 'd> {
    /// An editor's own elements, in namespaces of their own, draw nothing. The
    /// file's own namespace is whatever it calls it, and `path` and `g` have
    /// always been drawn under any.
    fn is_svg(&self, node: Node) -> bool {
        let of = node.tag_name().namespace();
        of.is_none_or(|n| n == SVG) || ["path", "g"].contains(&node.tag_name().name()) || of == self.namespace
    }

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

    /// What an element sets and holds.
    fn know(&mut self, node: Node<'a, 'd>) -> Result<Rc<Known<'a, 'd>>> {
        if let Some(known) = self.known.get(&node.id()) {
            return Ok(known.clone());
        }
        let mut out = Known { set: Set::new(), id: None, href: None, d: None, points: None, path_length: None, frame: [None; 4], view_box: false, text: false, children: Vec::new(), work: self.work.clone() };
        self.work.take(32)?;
        let (mut class, mut style, mut linked) = (None, None, None);
        for a in node.attributes() {
            let value = a.value();
            // Copied, or looked at for its spaces.
            self.work.spend(4 + value.len() as u64);
            if a.namespace() == Some(XLINK) && a.name() == "href" {
                linked = Some(value);
            }
            if a.namespace().is_some() {
                continue;
            }
            match a.name() {
                "id" => out.id = Some(value),
                "class" => class = Some(value),
                "style" => style = Some(value),
                "href" => out.href = Some(value),
                "d" => out.d = Some(value),
                "points" => out.points = Some(value),
                "pathLength" => out.path_length = Some(value),
                "viewBox" => out.view_box = true,
                name => {
                    if let Some(i) = ["x", "y", "width", "height"].iter().position(|n| *n == name) {
                        out.frame[i] = Some(value);
                    }
                    if let Some(name) = read(name) {
                        put(&mut out.set, (name, value.into(), false));
                    }
                }
            }
        }
        out.href = out.href.or(linked);
        self.sheet.apply(node.tag_name().name(), out.id, class, &mut out.set, &self.work)?;
        if let Some(style) = style {
            declarations(style, &mut out.set).map_err(|e| self.at(node, e))?;
        }
        for child in node.children() {
            self.work.spend(4);
            if child.is_element() && self.is_svg(child) {
                out.children.push(child);
            }
            out.text |= child.is_text() && child.text().is_some_and(|t| !t.trim().is_empty());
        }
        self.work.going()?;
        let out = Rc::new(out);
        self.known.insert(node.id(), out.clone());
        Ok(out)
    }

    /// What an element has of a property that passes down, by itself or from what it is in, in the file.
    fn passed(&mut self, node: Node<'a, 'd>, name: &'static str) -> Result<Option<Arc<str>>> {
        let mut way = Vec::new();
        let mut value = None;
        for at in node.ancestors().filter(|n| n.is_element()) {
            if let Some(known) = self.passed.get(&(at.id(), name)) {
                value = known.clone();
                break;
            }
            self.work.take(8)?;
            way.push(at);
            let known = self.know(at)?;
            value = known.get(name).filter(|v| *v != "inherit").map(Arc::from);
            if value.is_some() {
                break;
            }
        }
        for at in way {
            self.passed.insert((at.id(), name), value.clone());
        }
        Ok(value)
    }

    /// What `#id` stands for.
    fn target(&self, node: Node, what: &str, reference: &str) -> Result<Node<'a, 'd>> {
        self.work.take(8 + reference.len() as u64)?;
        let Some(id) = reference.trim().strip_prefix('#') else {
            let shown: String = reference.chars().take(80).collect();
            return Err(unsupported(format!("{what}={shown:?} on <{}> at {} is not in this file; nothing is loaded from elsewhere", node.tag_name().name(), self.place(node))));
        };
        self.ids.get(id).copied().ok_or_else(|| unsupported(format!("{what} on <{}> at {} refers to #{:.80}, which is not in the file", node.tag_name().name(), self.place(node), id)))
    }

    /// `url(#id)`, and what comes after it.
    fn url<'v>(value: &'v str) -> Option<(&'v str, &'v str)> {
        let (inside, after) = value.trim().strip_prefix("url(")?.split_once(')')?;
        Some((inside.trim().trim_matches(['"', '\'']).trim(), after.trim()))
    }

    /// What `color` says, once something asks for it.
    fn current(color: &Current) -> Result<[u8; 3]> {
        match color {
            Current::Color(rgb) => Ok(*rgb),
            Current::Unread(value) => Ok(Self::color(value, &Current::Color([0, 0, 0])).map_err(|mut e| {
                e.message = format!("currentColor is the color {}", e.message);
                e
            })?.unwrap_or([0, 0, 0])),
        }
    }

    fn color(value: &str, current: &Current) -> Result<Option<[u8; 3]>> {
        let v = value.trim();
        match v.to_ascii_lowercase().as_str() {
            "currentcolor" => Self::current(current).map(Some),
            "transparent" => Ok(None),
            name => match NAMED.binary_search_by(|(n, _)| n.cmp(&name)) {
                Ok(i) => Ok(Some(NAMED[i].1.to_be_bytes()[1..].try_into().expect("three bytes"))),
                Err(_) => parse_fill(v).map_err(|_| {
                    let shown: String = v.chars().take(80).collect();
                    unsupported(format!("{shown:?} is not supported; use #rrggbb, #rgb, rgb(r, g, b), a colour's name, none or url(#id) of a gradient in the file"))
                }),
            },
        }
    }

    /// A `fill` or a `stroke`.
    fn ink(&mut self, node: Node<'a, 'd>, key: &str, value: &str, current: &Current) -> Result<Option<Ink>> {
        let mut plain = value;
        if let Some((reference, instead)) = Self::url(value) {
            let id = reference.strip_prefix('#');
            match id.and_then(|id| self.ids.get(id)).copied() {
                // What is not there gives way to the colour written behind it.
                None if id.is_some() && !instead.is_empty() => plain = instead,
                None => return Err(self.target(node, key, reference).err().unwrap_or_else(|| invalid("a reference is not valid"))),
                Some(there) if ["linearGradient", "radialGradient"].contains(&there.tag_name().name()) => {
                    let made = match self.gradients.get(&there.id()) {
                        Some(known) => known.clone(),
                        None => {
                            let made = Arc::new(self.gradient(there)?);
                            self.gradients.insert(there.id(), made.clone());
                            made
                        }
                    };
                    return Ok(Some(Ink::Gradient(made.clone())).filter(|_| !made.stops.is_empty()));
                }
                Some(there) => return Err(unsupported(format!("{key} with a <{}> (#{}) on <{}> at {} is not supported; colours and gradients are", there.tag_name().name(), id.unwrap_or_default(), node.tag_name().name(), self.place(node)))),
            }
        }
        let color = Self::color(plain, current).map_err(|mut e| {
            e.message = format!("{key} {}", e.message);
            self.at(node, e)
        });
        Ok(color?.map(Ink::Color))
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

    /// The stops an element has itself.
    fn stops(&mut self, node: Node<'a, 'd>) -> Result<Arc<Vec<(f64, [f32; 4])>>> {
        if let Some(known) = self.stops.get(&node.id()) {
            return Ok(known.clone());
        }
        let mut stops: Vec<(f64, [f32; 4])> = Vec::new();
        for stop in self.know(node)?.children.iter().copied() {
            match stop.tag_name().name() {
                "stop" => {}
                name if WORDS.contains(&name) => continue,
                other => return Err(self.refused(stop, other)),
            }
            if stops.len() == MAX_STOPS {
                return Err(unsupported(format!("the gradient at {} has more than {MAX_STOPS} stops", self.place(node))));
            }
            let known = self.know(stop)?;
            self.work.going()?;
            let number = |name: &str, or: f64| match known.get(name) {
                None => Ok(or),
                Some(value) => part(value).map(|v| v.clamp(0.0, 1.0)).ok_or_else(|| unsupported(format!("{name}={value:?} on <stop> at {} is not a number or a percentage", self.place(stop)))),
            };
            let (offset, opacity) = (number("offset", 0.0)?, number("stop-opacity", 1.0)?);
            let color = known.get("stop-color").unwrap_or("black");
            // Of where the stop stands, and not of what the gradient paints.
            let current = match self.passed(stop, "color")?.filter(|_| color.eq_ignore_ascii_case("currentcolor")) {
                Some(value) => Current::Unread(value),
                None => Current::Color([0, 0, 0]),
            };
            let color = Self::color(color, &current).map_err(|e| self.at(stop, e))?;
            let last = stops.last().map_or(0.0, |s| s.0);
            let [r, g, b] = color.unwrap_or_default().map(|c| c as f32 / 255.0);
            stops.push((offset.max(last), [r, g, b, if color.is_some() { opacity as f32 } else { 0.0 }]));
        }
        let stops = Arc::new(stops);
        self.stops.insert(node.id(), stops.clone());
        Ok(stops)
    }

    /// A gradient with what it takes from others.
    fn gradient(&mut self, node: Node<'a, 'd>) -> Result<Gradient> {
        let mut chain = vec![(node, self.know(node)?)];
        while let Some(reference) = chain[chain.len() - 1].1.href {
            self.work.take(8)?;
            let from = self.target(chain[chain.len() - 1].0, "href", reference)?;
            if !["linearGradient", "radialGradient"].contains(&from.tag_name().name()) {
                return Err(unsupported(format!("<{}> at {} takes from a <{}>, which is no gradient", node.tag_name().name(), self.place(node), from.tag_name().name())));
            }
            if chain.iter().any(|(n, _)| *n == from) || chain.len() == MAX_DEPTH {
                return Err(invalid(format!("the gradient at {} takes from itself", self.place(node))));
            }
            chain.push((from, self.know(from)?));
        }
        let mut stops = Arc::default();
        for (from, _) in &chain {
            stops = self.stops(*from)?;
            if !stops.is_empty() {
                break;
            }
        }
        self.work.going()?;
        let this = &*self;
        let radial = node.tag_name().name() == "radialGradient";
        // Only from one of its kind come the numbers of its kind.
        let get = |name: &str| chain.iter().find_map(|(_, k)| k.get(name));
        let like = |name: &str| chain.iter().filter(|(n, _)| n.tag_name().name() == node.tag_name().name()).find_map(|(_, k)| k.get(name));
        let of_box = match get("gradientUnits") {
            None | Some("objectBoundingBox") => true,
            Some("userSpaceOnUse") => false,
            Some(other) => return Err(unsupported(format!("gradientUnits={other:?} at {} is not objectBoundingBox or userSpaceOnUse", this.place(node)))),
        };
        let number = |name: &str, along: Along, or: Option<f64>, else_: &str| -> Result<f64> {
            let value = match (like(name), or) {
                (Some(v), _) => v,
                (None, Some(or)) => return Ok(or),
                (None, None) => else_,
            };
            match (of_box, part(value)) {
                (true, Some(v)) if v.abs() <= 1.0e6 => Ok(v),
                (true, _) => Err(unsupported(format!("{name}={value:?} on <{}> at {} is not a number or a percentage", node.tag_name().name(), this.place(node)))),
                (false, _) => this.length(node, name, value, along),
            }
        };
        use Along::{Both, X, Y};
        let kind = if radial {
            let (cx, cy, r) = (number("cx", X, None, "50%")?, number("cy", Y, None, "50%")?, number("r", Both, None, "50%")?);
            let (fx, fy, fr) = (number("fx", X, Some(cx), "")?, number("fy", Y, Some(cy), "")?, number("fr", Both, Some(0.0), "")?);
            if r < 0.0 || fr < 0.0 {
                return Err(invalid(format!("the radius of <radialGradient> at {} is below 0", this.place(node))));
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
        if still {
            stops = Arc::new(stops.last().copied().into_iter().collect());
        }
        let spread = match get("spreadMethod") {
            None | Some("pad") => Spread::Pad,
            Some("reflect") => Spread::Reflect,
            Some("repeat") => Spread::Repeat,
            Some(other) => return Err(unsupported(format!("spreadMethod={other:?} at {} is not pad, reflect or repeat", this.place(node)))),
        };
        let transform = get("gradientTransform");
        this.work.going()?;
        let transform = transform.map_or(Ok(IDENTITY), parse_transform).map_err(|e| this.at(node, e))?;
        Ok(Gradient { id: chain[0].1.id.unwrap_or_default().to_string(), kind, of_box, transform, spread, stops })
    }

    /// The path data of a shape. `None`: it has no size and is not drawn.
    fn shape(&self, node: Node, known: &Known) -> Result<Option<String>> {
        let get = |name: &str| known.get(name);
        self.work.take(known.d.or(known.points).map_or(0, |d| 4 * d.len() as u64))?;
        let length = |name: &str, along: Along| get(name).map_or(Ok(0.0), |v| self.length(node, name, v, along));
        use Along::{Both, X, Y};
        Ok(match node.tag_name().name() {
            "path" => {
                let d = known.d.ok_or_else(|| invalid(format!("<path> at {} has no d attribute", self.place(node))))?;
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
                let raw = known.points.unwrap_or_default();
                let mut sc = Scan::new(raw);
                let points: Vec<f64> = std::iter::from_fn(|| sc.number()).collect();
                if !sc.done() || points.len() % 2 == 1 {
                    let raw: String = raw.chars().take(80).collect();
                    return Err(invalid(format!("points={raw:?} on <{}> at {} is not a list of pairs of numbers", node.tag_name().name(), self.place(node))));
                }
                let list: Vec<String> = points.chunks(2).map(|p| format!("{} {}", p[0], p[1])).collect();
                (!list.is_empty()).then(|| format!("M{}{}", list.join("L"), if node.tag_name().name() == "polygon" { "Z" } else { "" }))
            }
        })
    }

    /// The shapes of a `<clipPath>`, in the units it is counted in, with their rules.
    fn clip_parts(&mut self, node: Node<'a, 'd>) -> Result<Arc<ClipParts>> {
        if let Some(known) = self.clips.get(&node.id()) {
            return Ok(known.clone());
        }
        let mut parts = ClipParts::new();
        for child in self.know(node)?.children.iter().copied() {
            self.work.take(16)?;
            if WORDS.contains(&child.tag_name().name()) {
                continue;
            }
            let Some((shape, known, transform)) = self.solid(child, "clipPath")? else { continue };
            // What a <use> draws is in it, not in where that stands.
            let rule = match known.get("clip-rule").filter(|v| shape != child && *v != "inherit") {
                Some(rule) => Some(Arc::from(rule)),
                None => self.passed(child, "clip-rule")?,
            };
            self.solid_part(node, shape, &known, transform, rule.as_deref() == Some("evenodd"), &mut parts)?;
        }
        let parts = Arc::new(parts);
        self.clips.insert(node.id(), parts.clone());
        Ok(parts)
    }

    /// The shape that a child of a `<clipPath>` or a `<mask>` is, or that its
    /// `<use>` refers to, and where it goes. `None`: it is not shown.
    #[allow(clippy::type_complexity)]
    fn solid(&mut self, child: Node<'a, 'd>, of: &str) -> Result<Option<(Node<'a, 'd>, Rc<Known<'a, 'd>>, Affine)>> {
        let own = |reader: &mut Self, node: Node<'a, 'd>| -> Result<(Rc<Known<'a, 'd>>, Affine)> {
            let known = reader.know(node)?;
            if let Some(key) = ["clip-path", "mask", "filter"].into_iter().find(|k| known.get(k).is_some_and(|v| v != "none")) {
                return Err(unsupported(format!("{key} on <{}> at {} is not supported inside a <{of}>", node.tag_name().name(), reader.place(node))));
            }
            let transform = known.get("transform").map_or(Ok(IDENTITY), parse_transform).map_err(|e| reader.at(node, e))?;
            Ok((known, transform))
        };
        let shown = |k: &Known| k.get("display") != Some("none") && k.get("visibility").is_none_or(|v| v == "visible" || v == "inherit");
        let (mut known, mut transform) = own(self, child)?;
        let (mut shape, mut visible) = (child, shown(&known));
        if child.tag_name().name() == "use" {
            let by = [1.0, 0.0, 0.0, 1.0, known.get("x").map_or(Ok(0.0), |v| self.length(child, "x", v, Along::X))?, known.get("y").map_or(Ok(0.0), |v| self.length(child, "y", v, Along::Y))?];
            shape = self.target(child, "href", known.href.unwrap_or("#"))?;
            let (inner, its) = own(self, shape)?;
            visible &= shown(&inner);
            (known, transform) = (inner, compose(transform, compose(by, its)));
        }
        let name = shape.tag_name().name();
        if !["path", "rect", "circle", "ellipse", "line", "polyline", "polygon"].contains(&name) {
            return Err(unsupported(format!("<{name}> at {} is not supported inside a <{of}>; paths and simple shapes are", self.place(child))));
        }
        Ok(visible.then_some((shape, known, transform)))
    }

    /// Add such a shape to those of `node`.
    fn solid_part(&mut self, node: Node, shape: Node<'a, 'd>, known: &Known<'a, 'd>, transform: Affine, even_odd: bool, parts: &mut ClipParts) -> Result<()> {
        self.data += known.d.or(known.points).map_or(0, str::len);
        if parts.len() == MAX_CLIPS || self.data > MAX_DATA {
            return Err(unsupported(format!("<{}> at {} has more than {MAX_CLIPS} shapes, or longer ones than are drawn", node.tag_name().name(), self.place(node))));
        }
        if let Some(d) = self.shape(shape, known)? {
            parts.push((parse_path(&d).map_err(|e| self.at(shape, e))?, transform, even_odd));
        }
        Ok(())
    }

    /// The shapes of a `<mask>` that shows all of what is in them and nothing
    /// else, which is how drawing programs write a clip path.
    fn mask_parts(&mut self, node: Node<'a, 'd>) -> Result<Arc<ClipParts>> {
        if let Some(known) = self.clips.get(&node.id()) {
            return Ok(known.clone());
        }
        let alpha = match self.know(node)?.get("mask-type") {
            None | Some("luminance") => false,
            Some("alpha") => true,
            Some(other) => return Err(unsupported(format!("mask-type={other:?} at {} is not luminance or alpha", self.place(node)))),
        };
        let mut parts = ClipParts::new();
        for child in self.know(node)?.children.iter().copied() {
            self.work.take(16)?;
            if WORDS.contains(&child.tag_name().name()) || DEFINITIONS.contains(&child.tag_name().name()) {
                continue;
            }
            let Some((shape, known, transform)) = self.solid(child, "mask")? else { continue };
            // As it is painted: by itself, or as what it is in has it.
            let mut painted = |name: &'static str| -> Result<Option<Arc<str>>> {
                match known.get(name).filter(|v| shape != child && *v != "inherit") {
                    Some(own) => Ok(Some(Arc::from(own))),
                    None => self.passed(child, name),
                }
            };
            let (fill, stroke, seen, rule, current) = (painted("fill")?, painted("stroke")?, painted("fill-opacity")?, painted("fill-rule")?, painted("color")?);
            let whole = |v: Option<&str>| v.is_none_or(|v| v == "inherit" || part(v).is_some_and(|v| v >= 1.0));
            let opaque = whole(seen.as_deref()) && whole(known.get("opacity")) && whole(self.know(child)?.get("opacity"));
            let current = current.map_or(Current::Color([0, 0, 0]), Current::Unread);
            // Of a gradient no colour can be read.
            let color = Self::color(fill.as_deref().unwrap_or("black"), &current).ok();
            let solid = match color {
                Some(Some(rgb)) => opaque && (alpha || rgb == [255; 3]),
                Some(None) => true,
                None => false,
            };
            if !solid || stroke.is_some_and(|s| &*s != "none") {
                return Err(unsupported(format!("<mask> at {} {NO_MASK}", self.place(node))));
            }
            if color.flatten().is_some() {
                self.solid_part(node, shape, &known, transform, rule.as_deref() == Some("evenodd"), &mut parts)?;
            }
        }
        let parts = Arc::new(parts);
        self.clips.insert(node.id(), parts.clone());
        Ok(parts)
    }

    /// Add what `mask` says to `clips`, as [`Reader::clip`] does. Gives the part
    /// of its box that a group shows in, which is known once all in it is drawn.
    fn mask(&mut self, node: Node<'a, 'd>, value: &str, to: Affine, single: bool, clips: &mut Arc<Vec<ClipPath>>) -> Result<Option<[f64; 4]>> {
        if value == "none" || value == "inherit" {
            return Ok(None);
        }
        let there = match Self::url(value) {
            Some((reference, "")) => self.target(node, "mask", reference)?,
            _ => return Err(unsupported(format!("mask={value:?} on <{}> at {} is not supported; url(#id) of a <mask> in the file is", node.tag_name().name(), self.place(node)))),
        };
        if there.tag_name().name() != "mask" {
            return Err(unsupported(format!("mask on <{}> at {} refers to a <{}>, not a <mask>", node.tag_name().name(), self.place(node), there.tag_name().name())));
        }
        let known = self.know(there)?;
        self.work.take(16 + clips.len() as u64)?;
        if let Some(key) = ["clip-path", "mask"].into_iter().find(|k| known.get(k).is_some_and(|v| v != "none")) {
            return Err(unsupported(format!("{key} on <mask> at {} is not supported", self.place(there))));
        }
        let of_box = |name: &str, or: bool| match known.get(name) {
            None => Ok(or),
            Some("userSpaceOnUse") => Ok(false),
            Some("objectBoundingBox") => Ok(true),
            Some(other) => Err(unsupported(format!("{name}={other:?} at {} is not objectBoundingBox or userSpaceOnUse", self.place(there)))),
        };
        let (held, counted) = (of_box("maskUnits", true)?, of_box("maskContentUnits", false)?);
        if counted && !single {
            return Err(unsupported(format!("maskContentUnits=\"objectBoundingBox\" at {} is not supported for a <{}>", self.place(there), node.tag_name().name())));
        }
        let parts = self.mask_parts(there)?;
        self.cut(node, ClipPath { parts, to, of_box: counted }, clips)?;
        // It shows in a part of the canvas only: without a word a tenth more than the box to every side.
        let mut area = [0.0; 4];
        for (i, (name, or, along)) in [("x", "-10%", Along::X), ("y", "-10%", Along::Y), ("width", "120%", Along::X), ("height", "120%", Along::Y)].into_iter().enumerate() {
            let value = known.frame[i].unwrap_or(or);
            self.work.take(value.len() as u64)?;
            area[i] = if held { part(value).filter(|v| v.abs() <= 1.0e6).ok_or_else(|| unsupported(format!("{name}={value:?} on <mask> at {} is not a number or a percentage", self.place(there))))? } else { self.length(there, name, value, along)? };
        }
        if held && !single {
            return Ok(Some(area));
        }
        self.cut(node, ClipPath { parts: window(area), to, of_box: held }, clips)?;
        Ok(None)
    }

    /// Cut all from `from` on to a part of the box round it, in the units of a group that `to` puts on the viewBox.
    fn hold(&mut self, node: Node, from: usize, [x, y, w, h]: [f64; 4], to: Affine) -> Result<()> {
        let covers = x <= 0.0 && y <= 0.0 && x + w >= 1.0 && y + h >= 1.0;
        // The box is round the fills: only a stroke gets out of it.
        if covers && self.paths[from..].iter().all(|p| p.stroke.is_none()) {
            return Ok(());
        }
        let Some(back) = crate::shutter::inverse(to) else { return Ok(()) };
        let mut all: Option<Rect> = None;
        for p in &self.paths[from..] {
            self.work.take(4 * p.d.len() as u64)?;
            let b = bounds(&moved(&parse_path(&p.d)?, compose(back, p.transform)));
            if b.x1 >= b.x0 {
                all = Some(all.map_or(b, |a| Rect { x0: a.x0.min(b.x0), y0: a.y0.min(b.y0), x1: a.x1.max(b.x1), y1: a.y1.max(b.y1) }));
            }
        }
        let Some(b) = all else { return Ok(()) };
        let (across, down) = (b.x1 - b.x0, b.y1 - b.y0);
        let parts = window([b.x0 + x * across, b.y0 + y * down, w * across, h * down]);
        for i in from..self.paths.len() {
            let mut clips = std::mem::take(&mut self.paths[i].clips);
            self.work.take(16 + clips.len() as u64)?;
            self.cut(node, ClipPath { parts: parts.clone(), to, of_box: false }, &mut clips)?;
            self.paths[i].clips = clips;
        }
        Ok(())
    }

    /// Add what `clip-path` says to `clips`. `to`: from the element's units to
    /// the viewBox's; `single`: the element is one shape, with a box of its own.
    fn clip(&mut self, node: Node<'a, 'd>, value: &str, to: Affine, single: bool, clips: &mut Arc<Vec<ClipPath>>) -> Result<()> {
        let mut next = Some((node, value.to_string()));
        let mut met: Vec<NodeId> = Vec::new();
        while let Some((from, value)) = next.take() {
            if value == "none" || value == "inherit" {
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
            let known = self.know(there)?;
            self.work.take(16 + clips.len() as u64)?;
            let of_box = match (known.get("clipPathUnits"), single) {
                (None | Some("userSpaceOnUse"), _) => false,
                (Some("objectBoundingBox"), true) => true,
                (units, _) => return Err(unsupported(format!("clipPathUnits={:?} at {} is not supported for a <{}>", units.unwrap_or_default(), self.place(there), node.tag_name().name()))),
            };
            let own = known.get("transform").map_or(Ok(IDENTITY), parse_transform).map_err(|e| self.at(there, e))?;
            let parts = self.clip_parts(there)?;
            self.cut(node, ClipPath { parts, to: compose(to, own), of_box }, clips)?;
            next = known.get("clip-path").map(|v| (there, v.to_string()));
        }
        Ok(())
    }

    fn cut(&mut self, node: Node, clip: ClipPath, clips: &mut Arc<Vec<ClipPath>>) -> Result<()> {
        // Inside the same twice is inside it once.
        if clips.iter().any(|c| Arc::ptr_eq(&c.parts, &clip.parts) && (c.to, c.of_box) == (clip.to, clip.of_box)) {
            return Ok(());
        }
        if clips.len() == MAX_CUTS {
            return Err(unsupported(format!("more than {MAX_CUTS} clip paths cut the same <{}> at {}", node.tag_name().name(), self.place(node))));
        }
        Arc::make_mut(clips).push(clip);
        Ok(())
    }

    /// What an element says, on top of what it is in. `None`: it is not shown.
    /// `extra` moves it once more, as the place of a `<use>`.
    fn own(&mut self, node: Node<'a, 'd>, known: &Known<'a, 'd>, parent: &Inherited, single: bool, extra: Affine) -> Result<Option<Own>> {
        let name = node.tag_name().name();
        if known.get("display") == Some("none") {
            return Ok(None);
        }
        let mut pass = parent.clone();
        let (mut transform, mut opacity) = (IDENTITY, 1.0f64);
        // Where it is costs a look at the whole file, and only an error says it.
        let doc = self.doc;
        let here = || {
            let p = doc.text_pos_at(node.range().start);
            format!("line {}, column {}", p.row, p.col)
        };
        let unit = |key: &str, value: &str| part(value).filter(|v| (0.0..=1.0).contains(v)).ok_or_else(|| unsupported(format!("{key}={value:?} at {} is not a number from 0 to 1", here())));
        if let Some(value) = known.get("color").filter(|v| !["inherit", "currentcolor", "currentColor"].contains(v)) {
            pass.color = Current::Unread(value.into());
        }
        for (key, value, _) in &known.set {
            let value = value.trim();
            self.work.take(4 + value.len() as u64)?;
            if value == "inherit" {
                continue;
            }
            if let Some((_, harmless)) = REFUSED.iter().find(|(name, _)| name == key) {
                if value != *harmless {
                    return Err(unsupported(format!("{key}={value:?} on <{name}> at {} is not supported; nothing is filtered or blended", here())));
                }
                continue;
            }
            match *key {
                "fill" => pass.fill = self.ink(node, key, value, &pass.color.clone())?,
                "fill-opacity" => pass.fill_opacity = unit(key, value)?,
                "stroke" => pass.stroke = self.ink(node, key, value, &pass.color.clone())?,
                "stroke-opacity" => pass.stroke_opacity = unit(key, value)?,
                "stroke-width" => {
                    pass.stroke_width = self.length(node, key, value, Along::Both)?;
                    if pass.stroke_width < 0.0 {
                        return Err(unsupported(format!("stroke-width={value:?} at {} is below 0", here())));
                    }
                }
                "stroke-miterlimit" => {
                    pass.miter_limit = match value.parse::<f64>() {
                        Ok(v) if v.is_finite() && (1.0..=1.0e6).contains(&v) => v,
                        _ => return Err(unsupported(format!("stroke-miterlimit={value:?} at {} is not a number of at least 1", here()))),
                    }
                }
                "stroke-linecap" => {
                    pass.cap = match value {
                        "butt" => Cap::Butt,
                        "round" => Cap::Round,
                        "square" => Cap::Square,
                        _ => return Err(unsupported(format!("stroke-linecap={value:?} at {} is not butt, round or square", here()))),
                    }
                }
                "stroke-linejoin" => {
                    pass.corner = match value {
                        "miter" => Corner::Miter,
                        "round" => Corner::Round,
                        "bevel" => Corner::Bevel,
                        _ => return Err(unsupported(format!("stroke-linejoin={value:?} at {} is not miter, round or bevel", here()))),
                    }
                }
                "stroke-dasharray" => {
                    // Kept with the words it is of, which last as long as the reader.
                    let written = (value.as_ptr(), value.len());
                    pass.dashes = match self.dashes.get(&written) {
                        Some(known) => known.clone(),
                        None => {
                            let made = Arc::new(parse_dashes(value).ok_or_else(|| unsupported(format!("stroke-dasharray={value:?} at {} is not none or a list of plain numbers of user units, none below 0", here())))?);
                            self.dashes.insert(written, made.clone());
                            made
                        }
                    }
                }
                "stroke-dashoffset" => pass.dash_offset = value.into(),
                "fill-rule" => {
                    pass.even_odd = match value {
                        "evenodd" => true,
                        "nonzero" => false,
                        _ => return Err(unsupported(format!("fill-rule={value:?} at {} is not nonzero or evenodd", here()))),
                    }
                }
                "visibility" => pass.visible = value == "visible",
                "opacity" => opacity = unit(key, value)?,
                "transform" => transform = parse_transform(value).map_err(|e| invalid(format!("{} (at {})", e.message, here())))?,
                _ => {} // ids, classes, sizes on the root, editor metadata: nothing that changes a fill
            }
        }
        pass.transform = compose(compose(parent.transform, transform), extra);
        if let Some(value) = known.get("clip-path") {
            self.clip(node, value, pass.transform, single, &mut pass.clips)?;
        }
        let within = match known.get("mask") {
            Some(value) => self.mask(node, value, pass.transform, single, &mut pass.clips)?,
            None => None,
        };
        Ok(Some(Own { pass, opacity, within }))
    }

    /// Everything an element draws, in paint order. `on`: the elements it is in as
    /// they are drawn, by the way through each `<use>`; `used`: the last is one.
    fn draw(&mut self, node: Node<'a, 'd>, parent: &Inherited, used: bool, on: &mut Vec<NodeId>) -> Result<()> {
        let name = node.tag_name().name();
        self.work.take(64)?;
        if on.len() > MAX_DEPTH {
            return Err(invalid(format!("elements are nested more than {MAX_DEPTH} deep at {}", self.place(node))));
        }
        match name {
            _ if WORDS.contains(&name) => return Ok(()),
            "svg" if on.is_empty() => {}
            "symbol" if used => {}
            _ if DEFINITIONS.contains(&name) => return Ok(()),
            "g" | "a" | "use" | "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" => {}
            other => return Err(self.refused(node, other)),
        }
        let known = self.know(node)?;
        if name == "symbol" && known.view_box {
            return Err(unsupported(format!("<symbol> with a viewBox at {} is not supported; put its contents in a <g>", self.place(node))));
        }
        if !["svg", "g", "a", "symbol", "use"].contains(&name) {
            return self.path(node, &known, parent);
        }
        let from = self.paths.len();
        let length = |to: &Self, name: &str, along, or: f64| known.get(name).filter(|v| *v != "auto").map_or(Ok(or), |v| to.length(node, name, v, along));
        let extra = if name == "use" { [1.0, 0.0, 0.0, 1.0, length(self, "x", Along::X, 0.0)?, length(self, "y", Along::Y, 0.0)?] } else { IDENTITY };
        let Some(own) = self.own(node, &known, parent, false, extra)? else { return Ok(()) };
        let round = self.enter(known.id, false);
        if name == "use" {
            let reference = known.href.ok_or_else(|| invalid(format!("<use> at {} has no href", self.place(node))))?;
            let there = self.target(node, "href", reference)?;
            if on.contains(&there.id()) {
                return Err(invalid(format!("<use> at {} draws itself", self.place(node))));
            }
            let mut pass = own.pass.clone();
            if there.tag_name().name() == "symbol" {
                // Shown where it says, in as much room as the <use> has for it, or it for itself, or all there is.
                let its = self.know(there)?;
                let own = |i: usize, along, or: f64| its.frame[i].filter(|v| v.trim() != "auto").map_or(Ok(or), |v| self.length(there, ["x", "y", "width", "height"][i], v, along));
                let (w, h) = (length(self, "width", Along::X, own(2, Along::X, self.view[2])?)?, length(self, "height", Along::Y, own(3, Along::Y, self.view[3])?)?);
                pass.transform = compose(pass.transform, [1.0, 0.0, 0.0, 1.0, own(0, Along::X, 0.0)?, own(1, Along::Y, 0.0)?]);
                if !(w > 0.0 && h > 0.0) {
                    self.part = round;
                    return Ok(());
                }
                if its.get("overflow") != Some("visible") {
                    self.cut(node, ClipPath { parts: window([0.0, 0.0, w, h]), to: pass.transform, of_box: false }, &mut pass.clips)?;
                }
            }
            on.push(node.id());
            self.draw(there, &pass, true, on)?;
            on.pop();
            // Named as it is used: what it draws again may have been drawn with its own name.
            let id = known.id.filter(|id| is_selector(id) && self.paths.len() == from + 1);
            self.work.take(8 * (self.paths.len() - from) as u64)?;
            for i in from..self.paths.len() {
                self.paths[i].id = id.unwrap_or_default().to_string();
            }
            self.unnamed.truncate(self.unnamed.partition_point(|i| *i < from));
            self.unnamed.extend((from..self.paths.len()).filter(|_| id.is_none()));
        } else {
            if known.text {
                return Err(unsupported(format!("<{name}> at {} contains text", self.place(node))));
            }
            on.push(node.id());
            for child in &known.children {
                self.draw(*child, &own.pass, false, on)?;
            }
            on.pop();
        }
        self.part = round;
        if let Some(area) = own.within {
            self.hold(node, from, area, own.pass.transform)?;
        }
        if own.opacity != 1.0 {
            self.fade(node, from, own.opacity)?;
        }
        Ok(())
    }

    /// What follows is in the part `id`, when that names one. The part before it is given back.
    fn enter(&mut self, id: Option<&str>, path: bool) -> Option<usize> {
        let round = self.part;
        if let Some(id) = id.filter(|id| is_selector(id)) {
            self.parts.push(super::Node { id: id.to_string(), inside: round, path });
            self.part = Some(self.parts.len() - 1);
        }
        round
    }

    /// Fade all paths from `from` on as one picture.
    fn fade(&mut self, node: Node, from: usize, opacity: f64) -> Result<()> {
        self.work.take(8 * (self.paths.len() - from) as u64)?;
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
    fn path(&mut self, node: Node<'a, 'd>, known: &Known<'a, 'd>, parent: &Inherited) -> Result<()> {
        let name = node.tag_name().name();
        if known.children.iter().any(|c| !WORDS.contains(&c.tag_name().name())) {
            return Err(unsupported(format!("<{name}> at {} has child elements (animation is not supported)", self.place(node))));
        }
        self.data += known.d.or(known.points).map_or(0, str::len);
        if self.data > MAX_DATA {
            return Err(invalid(format!("the SVG draws more than {MAX_DATA} bytes of path data, each <use> counted with what it draws")));
        }
        let d = self.shape(node, known)?;
        // What is wrong with one that is not shown is said all the same.
        if let Some(d) = &d {
            parse_path(d).map_err(|e| invalid(format!("<{name}> at {}: {}", self.place(node), e.message)))?;
        }
        let Some(Own { pass: own, opacity, .. }) = self.own(node, known, parent, true, IDENTITY)? else { return Ok(()) };
        let Some(d) = d.filter(|_| own.visible) else { return Ok(()) };
        if self.paths.len() == MAX_PATHS {
            return Err(invalid(format!("the SVG has more than {MAX_PATHS} paths")));
        }
        let id = known.id.filter(|id| is_selector(id)).map(str::to_string);
        if id.is_none() {
            self.unnamed.push(self.paths.len());
        }
        // Both were let pass before there were dashes, whatever they said.
        let (mut dash_offset, mut path_length) = (0.0, None);
        if own.stroke.is_some() && !own.dashes.is_empty() {
            dash_offset = user_units(&own.dash_offset).ok_or_else(|| unsupported(format!("stroke-dashoffset={:?} at {} is not a plain number of user units", own.dash_offset, self.place(node))))?;
            path_length = match known.path_length {
                Some(raw) => Some(raw.trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0).ok_or_else(|| unsupported(format!("pathLength={raw:?} at {} is not a number above 0", self.place(node))))?),
                None => None,
            };
        }
        let join = match own.corner {
            Corner::Miter => Join::Miter(own.miter_limit),
            Corner::Round => Join::Round,
            Corner::Bevel => Join::Bevel,
        };
        let stroke = own.stroke.map(|ink| Stroke { ink, width: own.stroke_width, opacity: own.stroke_opacity * opacity, cap: own.cap, join, dashes: own.dashes, dash_offset, path_length });
        let round = self.enter(id.as_deref(), true);
        let part = std::mem::replace(&mut self.part, round);
        self.paths.push(SvgPath { id: id.unwrap_or_default(), d, transform: own.transform, fill: own.fill, opacity: own.fill_opacity * opacity, even_odd: own.even_odd, stroke, clips: own.clips, folds: Vec::new(), part });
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
        // What is important holds over what is written closer, and only over what is not.
        let all = read(r##"<style>.a{fill:red !important;stroke:red} .b{fill:lime ! important}</style><rect class="a" style="fill:blue;stroke:blue !important;font-size:3px!important" width="1" height="1"/><rect class="a b" width="1" height="1"/>
            <g fill="blue"><rect fill="red" style="fill:inherit" width="1" height="1"/></g>"##).unwrap();
        assert_eq!((&all[0].fill, &all[0].stroke.as_ref().unwrap().ink), (&Some(Ink::Color([255, 0, 0])), &Ink::Color([0, 0, 255])));
        assert_eq!((&all[1].fill, &all[2].fill), (&Some(Ink::Color([0, 255, 0])), &Some(Ink::Color([0, 0, 255]))));
        assert!(NAMED.windows(2).all(|w| w[0].0 < w[1].0));
        for (inner, needle) in [("<style>g .a{fill:red}</style>", "selector"), ("<style>@import url(x.css);</style>", "@import"), ("<style>.a:hover{fill:red}</style>", "selector")] {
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
        assert_eq!(b.stops[..], [(0.2, [1.0, 0.0, 0.0, 1.0]), (0.2, [0.0, 0.0, 1.0, 0.5])]);
        // The middle of the viewBox across, and half its size down.
        let c = gradient(&all[1]);
        assert_eq!((c.kind, c.of_box), (Kind::Radial([((50.0, 25.0), 0.0), ((50.0, 25.0), 20.0)]), false));
        // currentColor in a stop is that of where the stop stands.
        let all = read(r##"<g color="lime"><linearGradient id="k"><stop stop-color="currentColor"/><stop offset="1" color="red" stop-color="currentcolor"/></linearGradient></g><g color="blue"><rect width="5" height="5" fill="url(#k)"/></g>"##).unwrap();
        assert_eq!(gradient(&all[0]).stops[..], [(0.0, [0.0, 1.0, 0.0, 1.0]), (1.0, [1.0, 0.0, 0.0, 1.0])]);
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
        // A symbol shows in as much room as its <use> has, or the whole picture.
        assert_eq!(all[3].clips[0].parts[0].0[2], Cmd::Line(100.0, 50.0));
        let all = read(r##"<symbol id="s"><circle r="1"/></symbol><symbol id="t" overflow="visible"><circle r="1"/></symbol><use href="#s" width="3" height="20%"/><use href="#t" width="3"/><use href="#s" width="0"/>"##).unwrap();
        assert_eq!((all.len(), &all[0].clips[0].parts[0].0[2], all[1].clips.len()), (2, &Cmd::Line(3.0, 10.0), 0));
        let own = &read(r##"<symbol id="s" x="4" y="5" width="30" height="20" style="width:9px"><circle r="1"/></symbol><use href="#s" x="1" height="7"/>"##).unwrap()[0];
        assert_eq!((own.transform, &own.clips[0].parts[0].0[2], own.clips[0].to), ([1.0, 0.0, 0.0, 1.0, 5.0, 5.0], &Cmd::Line(30.0, 7.0), own.transform));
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

    /// Blanks may stand on either side of a `=`, and a namespace is one all the same.
    #[test]
    fn namespaces_are_counted_however_they_are_written() {
        let done = |text: &str| {
            let work = Work::reading();
            markup(text, &work).unwrap();
            work.done().0
        };
        let plain = done(r##"<a xmlns:x="u" b="1"><c xmlns='v'/></a>"##);
        assert_eq!(done("<a  xmlns:x \t=\r\n \"u\"\n b = \"1\" ><c\nxmlns\n=\n'v'  /></a  >"), plain);
        assert_eq!(done(r##"<a xmlns:x="u"b="1"><c xmlns='v'/></a>"##), plain);
        // As long without them, but with no namespace in it: a value that looks like one, and a comment.
        assert!(done(r##"<a xxxxx:x="u" b="1"><c xxxxx=' xmlns=v'/><!-- <a xmlns="u"> --></a>"##) < plain);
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
            (r##"<mask id="m"><g><rect width="1" height="1" fill="white"/></g></mask><rect width="1" height="1" mask="url(#m)"/>"##.into(), Code::Unsupported, "<g> at line 1"),
            (r##"<mask id="m" mask="url(#m)"><rect width="1" height="1" fill="white"/></mask><rect width="1" height="1" mask="url(#m)"/>"##.into(), Code::Unsupported, "mask on <mask>"),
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
        assert!(read(&(bomb.replace("<rect width='1' height='1'/>", "") + "</defs><use href='#l8'/>")).unwrap_err().message.contains("too much work to read"));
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

    /// Drawing programs write a clip path as a mask of one white shape, or of one in any colour that masks by alpha.
    #[test]
    fn a_mask_of_solid_shapes_is_a_clip_path() {
        let of = |mask: &str| read(&format!(r##"<defs><path id="p" d="M0 0H9V9H0ZM3 3H6V6H3Z"/></defs><linearGradient id="g"><stop/></linearGradient>{mask}<rect width="20" height="10" mask="url(#m)"/>"##));
        for mask in [
            r##"<mask id="m" fill="white"><use href="#p"/></mask>"##,
            r##"<mask id="m"><path fill="#FFF" d="M0 0H9V9H0ZM3 3H6V6H3Z"/></mask>"##,
            r##"<g color="white"><mask id="m" fill="currentColor"><title>x</title><path fill="none" d="M0 0H1"/><use href="#p" opacity="1" stroke="none"/></mask></g>"##,
            r##"<mask id="m" style="mask-type:alpha" maskUnits="objectBoundingBox"><path fill="#D9D9D9" d="M0 0H9V9H0ZM3 3H6V6H3Z"/></mask>"##,
            r##"<mask id="m" mask-type="alpha"><use href="#p"/></mask>"##,
        ] {
            let clips = of(mask).unwrap().remove(0).clips;
            assert_eq!((clips.len(), clips[0].parts.len(), clips[0].parts[0].0.len(), clips[0].parts[0].2, clips[1].of_box), (2, 1, 10, false, true), "{mask}");
        }
        // The rule is that of the fill.
        assert!(of(r##"<g fill-rule="evenodd" clip-rule="nonzero"><mask id="m" fill="white"><use href="#p"/></mask></g>"##).unwrap()[0].clips[0].parts[0].2);
        for mask in [
            r##"<mask id="m"><use href="#p"/></mask>"##,
            r##"<mask id="m" fill="#eee"><use href="#p"/></mask>"##,
            r##"<mask id="m" fill="white"><use href="#p" opacity=".5"/></mask>"##,
            r##"<mask id="m" fill="white" fill-opacity=".5"><use href="#p"/></mask>"##,
            r##"<mask id="m" fill="white" stroke="white"><use href="#p"/></mask>"##,
            r##"<mask id="m" fill="url(#g)"><use href="#p"/></mask>"##,
            r##"<mask id="m" style="mask-type:alpha" fill="url(#g)"><use href="#p"/></mask>"##,
        ] {
            let e = of(mask).unwrap_err();
            assert!(e.code == Code::Unsupported && e.message.contains("solid white") && e.message.contains("line 1"), "{mask}: {e}");
        }
        assert!(of("<clipPath id=\"m\"/>").unwrap_err().message.contains("not a <mask>"));
        // What nothing refers to is not looked at.
        assert_eq!(read(r##"<mask id="m"><image/></mask><rect width="1" height="1"/>"##).unwrap().len(), 1);
    }

    /// What the engine took before it read any of this, it still takes, and as it was.
    #[test]
    fn what_was_not_read_before_is_no_reason_to_refuse() {
        for color in ["rgba(1, 2, 3, .5)", "hsl(120 50% 50%)", "var(--ink)", "context-fill"] {
            let all = read(&format!(r##"<g color="{color}" style="color:{color}"><path d="M0 0H1" fill="#fff"/></g>"##)).unwrap();
            assert_eq!(all[0].fill, Some(Ink::Color([255; 3])));
            assert!(read(&format!(r##"<g color="{color}"><path d="M0 0H1" fill="currentColor"/></g>"##)).unwrap_err().message.contains("currentColor is the color"));
        }
        for ns in ["https://www.w3.org/2000/svg", "urn:mine"] {
            let doc = parse(format!(r##"<svg xmlns="{ns}" xmlns:x="urn:x" viewBox="0 0 1 1"><g fill="#f00"><path d="M0 0H1"/><x:path d="M0 0H1"/><x:note>words</x:note></g></svg>"##).as_bytes()).unwrap();
            assert_eq!((doc.paths.len(), &doc.paths[0].fill), (2, &Some(Ink::Color([255, 0, 0]))), "{ns}");
        }
        assert_eq!(read(r##"<path d="M0 0H1" style="font-size:12px !important;fill:#f00"/>"##).unwrap()[0].fill, Some(Ink::Color([255, 0, 0])));
        assert_eq!(parse(br##"<svg viewBox="0 0 1 1"><!-- <!DOCTYPE x [<!ENTITY a SYSTEM "b">]> --><path d="M0 0H1"/></svg>"##).unwrap().paths.len(), 1);
        // Whatever is written about the picture.
        for word in ["title", "desc", "metadata"] {
            let svg = format!(r##"<{word}><style>@import url(x.css); g > a {{</style><script>x()</script><set/><x id="p"/></{word}><path id="p" d="M0 0H1"/>"##);
            assert_eq!(read(&svg).unwrap()[0].id, "p");
        }
        // As many elements as there is room for, as long as nothing is drawn twice.
        assert_eq!(read(&format!(r##"{}<path d="M0 0H1"/>"##, "<g/>".repeat(100_000))).unwrap().len(), 1);
    }

    #[test]
    fn a_clip_path_keeps_its_place() {
        let all = read(r##"<clipPath id="c" transform="translate(1 0)" clip-rule="evenodd"><rect width="4" height="4"/><use href="#q" x="2"/></clipPath><defs><circle id="q" r="3" clip-rule="nonzero"/></defs>
            <g transform="scale(2)" clip-path="url(#c)"><rect width="10" height="10" transform="translate(5 5)"/></g><clipPath id="b" clipPathUnits="objectBoundingBox"><rect width=".5" height="1"/></clipPath><rect x="4" y="2" width="8" height="6" clip-path="url(#b)"/>"##).unwrap();
        let clip = &all[0].clips[0];
        assert_eq!((clip.to, clip.of_box), ([2.0, 0.0, 0.0, 2.0, 2.0, 0.0], false));
        assert_eq!((clip.parts[0].1, clip.parts[0].2, clip.parts[1].1, clip.parts[1].2), (IDENTITY, true, [1.0, 0.0, 0.0, 1.0, 2.0, 0.0], false));
        assert!(all[1].clips[0].of_box);
        // The rule passes down to the shapes of a clip path from what that is in.
        let all = read(r##"<g style="clip-rule:evenodd"><clipPath id="c"><path d="M0 0H9V9H0ZM3 3H6V6H3Z"/></clipPath></g><g clip-rule="nonzero"><rect width="9" height="9" clip-path="url(#c)"/></g>"##).unwrap();
        assert!(all[0].clips[0].parts[0].2);
        assert!(read(r##"<clipPath id="b"><text>x</text></clipPath><rect width="4" height="4" clip-path="url(#b)"/>"##).unwrap_err().message.contains("inside a <clipPath>"));
    }
}
