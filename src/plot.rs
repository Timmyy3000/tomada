//! `set_plot`: a formula made into a graph that draws itself. It is worked out
//! once, when it is asked for, and kept as ordinary layers of a group: axes,
//! labels, the curve, a point that runs along it with its value, the formula.
//! What it was asked with stands in the file of the curve, so that asking again
//! needs only what is to be otherwise.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::contract::{Code, Error, Layer, Op, Result, State, Time};

const FUNCTIONS: &str = "sin, cos, tan, asin, acos, atan, sinh, cosh, tanh, exp, ln, log, sqrt, abs";
/// Points of the curve, and of those the ones that have keys: every third.
const POINTS: usize = 480;
const EVERY: usize = 3;
/// Seconds in which the axes come, before the curve.
const LEAD: i64 = 1;

/// A number, or a formula without `x`: `"2*pi"`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Amount {
    Number(f64),
    Formula(String),
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// All that is said of a graph. What is left out is as it was, or as it is at first.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Asked {
    /// The formula in `x`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<String>,
    /// From where to where `x` goes. At first 0 to 2 pi.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<[Amount; 2]>,
    /// The lowest and the highest value shown. At first what the curve needs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<[Amount; 2]>,
    /// Where the axes lie, in canvas pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<Frame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Time>,
    /// Seconds the curve takes to be drawn, a second after `start`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draw: Option<Time>,
    /// How long all of it stays. At first to the end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<Time>,
    /// Of the curve, and of the axes and the words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink: Option<String>,
}

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

// ------------------------------------------------------------------ the formula

enum Sum {
    Number(f64),
    X,
    Minus(Box<Sum>),
    Two(u8, Box<Sum>, Box<Sum>),
    Of(fn(f64) -> f64, Box<Sum>),
}

impl Sum {
    fn at(&self, x: f64) -> f64 {
        match self {
            Sum::Number(v) => *v,
            Sum::X => x,
            Sum::Minus(a) => -a.at(x),
            Sum::Of(f, a) => f(a.at(x)),
            Sum::Two(op, a, b) => {
                let (a, b) = (a.at(x), b.at(x));
                match op {
                    b'+' => a + b,
                    b'-' => a - b,
                    b'*' => a * b,
                    b'/' => a / b,
                    _ => a.powf(b),
                }
            }
        }
    }

    fn of_x(&self) -> bool {
        match self {
            Sum::Number(_) => false,
            Sum::X => true,
            Sum::Minus(a) | Sum::Of(_, a) => a.of_x(),
            Sum::Two(_, a, b) => a.of_x() || b.of_x(),
        }
    }
}

struct Read<'a> {
    text: &'a str,
    at: usize,
    deep: usize,
}

impl Read<'_> {
    fn next(&mut self) -> Option<u8> {
        while self.text.as_bytes().get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
        self.text.as_bytes().get(self.at).copied()
    }

    fn take(&mut self, c: u8) -> bool {
        let there = self.next() == Some(c);
        self.at += there as usize;
        there
    }

    fn wrong(&self, why: &str) -> Error {
        invalid(format!("the formula {:?} {why} at character {}. It has x, numbers, pi, e, + - * / ^, brackets and {FUNCTIONS}", self.text, self.at + 1))
    }

    fn sum(&mut self) -> Result<Sum> {
        self.deep += 1;
        if self.deep > 100 {
            return Err(self.wrong("has too many brackets in each other"));
        }
        let mut left = self.product()?;
        while let Some(op @ (b'+' | b'-')) = self.next() {
            self.at += 1;
            left = Sum::Two(op, Box::new(left), Box::new(self.product()?));
        }
        self.deep -= 1;
        Ok(left)
    }

    fn product(&mut self) -> Result<Sum> {
        let mut left = self.signed()?;
        loop {
            let op = match self.next() {
                Some(op @ (b'*' | b'/')) => {
                    self.at += 1;
                    op
                }
                // 2x, 2 sin(x), (x+1)(x-1)
                Some(c) if c == b'(' || c.is_ascii_alphanumeric() => b'*',
                _ => return Ok(left),
            };
            left = Sum::Two(op, Box::new(left), Box::new(self.signed()?));
        }
    }

    fn signed(&mut self) -> Result<Sum> {
        let mut minus = false;
        while let Some(c @ (b'-' | b'+')) = self.next() {
            self.at += 1;
            minus ^= c == b'-';
        }
        let base = self.power()?;
        Ok(if minus { Sum::Minus(Box::new(base)) } else { base })
    }

    fn power(&mut self) -> Result<Sum> {
        let base = self.one()?;
        if !self.take(b'^') {
            return Ok(base);
        }
        self.deep += 1;
        if self.deep > 100 {
            return Err(self.wrong("has too many powers of powers"));
        }
        let to = self.signed()?;
        self.deep -= 1;
        Ok(Sum::Two(b'^', Box::new(base), Box::new(to)))
    }

    fn one(&mut self) -> Result<Sum> {
        let Some(c) = self.next() else { return Err(self.wrong("ends too soon")) };
        if self.take(b'(') {
            let inner = self.sum()?;
            return if self.take(b')') { Ok(inner) } else { Err(self.wrong("lacks a closing bracket")) };
        }
        let rest = &self.text[self.at..];
        if c.is_ascii_digit() || c == b'.' {
            let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(rest.len());
            let number = rest[..end].parse().map_err(|_| self.wrong("has no number"))?;
            self.at += end;
            return Ok(Sum::Number(number));
        }
        let end = rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len());
        let f: fn(f64) -> f64 = match &rest[..end] {
            "x" => {
                self.at += 1;
                return Ok(Sum::X);
            }
            "pi" => {
                self.at += 2;
                return Ok(Sum::Number(std::f64::consts::PI));
            }
            "e" => {
                self.at += 1;
                return Ok(Sum::Number(std::f64::consts::E));
            }
            "sin" => f64::sin,
            "cos" => f64::cos,
            "tan" => f64::tan,
            "asin" => f64::asin,
            "acos" => f64::acos,
            "atan" => f64::atan,
            "sinh" => f64::sinh,
            "cosh" => f64::cosh,
            "tanh" => f64::tanh,
            "exp" => f64::exp,
            "ln" => f64::ln,
            "log" => f64::log10,
            "sqrt" => f64::sqrt,
            "abs" => f64::abs,
            _ => return Err(self.wrong("has something unknown")),
        };
        self.at += end;
        if self.next() != Some(b'(') {
            return Err(self.wrong("needs brackets round what a function is of"));
        }
        Ok(Sum::Of(f, Box::new(self.one()?)))
    }
}

fn formula(text: &str) -> Result<Sum> {
    if text.len() > 500 {
        return Err(invalid("a formula has at most 500 characters"));
    }
    let mut r = Read { text, at: 0, deep: 0 };
    let sum = r.sum()?;
    match r.next() {
        None => Ok(sum),
        Some(_) => Err(r.wrong("goes on with something unknown")),
    }
}

fn amount(a: &Amount) -> Result<f64> {
    let v = match a {
        Amount::Number(v) => *v,
        Amount::Formula(text) => {
            let sum = formula(text)?;
            if sum.of_x() {
                return Err(invalid(format!("{text:?} is a number, so it has no x in it")));
            }
            sum.at(0.0)
        }
    };
    if v.is_finite() && v.abs() <= 1.0e9 { Ok(v) } else { Err(invalid(format!("{a:?} is no number up to 1000000000"))) }
}

/// A formula as a person writes it, on one line.
fn written(text: &str) -> String {
    let mut out = String::new();
    let mut raised = false;
    for c in text.chars().filter(|c| !c.is_whitespace() && *c != '*') {
        if raised {
            if let Some(d) = c.to_digit(10) {
                out.push(['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'][d as usize]);
                continue;
            }
            raised = false;
        }
        match c {
            '^' => raised = true,
            '+' => out.push_str(" + "),
            '-' if out.is_empty() || out.ends_with('(') => out.push('−'),
            '-' => out.push_str(" − "),
            c => out.push(c),
        }
    }
    out.replace("sqrt", "√").replace("pi", "π")
}

// ------------------------------------------------------------------ the axes

/// 1, 2 or 5 of some power of ten, so that no more than `most` fit.
fn step(length: f64, most: f64) -> f64 {
    let raw = length / most;
    let ten = 10f64.powf(raw.log10().floor());
    [1.0, 2.0, 5.0, 10.0].into_iter().map(|n| n * ten).find(|s| *s >= raw * 0.999_999).unwrap_or(10.0 * ten)
}

fn number(v: f64, step: f64) -> String {
    let decimals = (-step.log10().floor()).clamp(0.0, 6.0) as usize;
    let v = if v.abs() < step * 1.0e-6 { 0.0 } else { v };
    format!("{v:.decimals$}").replace('-', "−")
}

/// `n` quarters of pi.
fn of_pi(n: i64) -> String {
    let (mut over, mut under) = (n, 4);
    while under > 1 && over % 2 == 0 {
        (over, under) = (over / 2, under / 2);
    }
    let sign = if over < 0 { "−" } else { "" };
    let many = if over.abs() == 1 { String::new() } else { over.abs().to_string() };
    match (over, under) {
        (0, _) => "0".into(),
        (_, 1) => format!("{sign}{many}π"),
        _ => format!("{sign}{many}π/{under}"),
    }
}

fn ticks(from: f64, to: f64, pi: bool, most: f64) -> Vec<(f64, String)> {
    let quarter = std::f64::consts::FRAC_PI_4;
    let (step, quarters) = if pi {
        let n = [1, 2, 4, 8, 16, 32].into_iter().find(|n| (to - from) / (*n as f64 * quarter) <= most);
        match n {
            Some(n) => (n as f64 * quarter, n),
            None => return ticks(from, to, false, most),
        }
    } else {
        (step(to - from, most), 0)
    };
    let first = (from / step - 1.0e-6).ceil() as i64;
    (first..first + 100)
        .take_while(|k| *k as f64 * step <= to + step * 1.0e-6)
        .map(|k| (k as f64 * step, if quarters > 0 { of_pi(k * quarters) } else { number(k as f64 * step, step) }))
        .collect()
}

fn px(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

// ------------------------------------------------------------------ the layers

/// The curve's file says what it was asked with here.
const OPEN: &str = "<desc>plot ";
const SHUT: &str = "</desc>";

fn before(svg: &[u8]) -> Option<Asked> {
    let text = std::str::from_utf8(svg).ok()?;
    let from = text.find(OPEN)? + OPEN.len();
    let words = &text[from..from + text[from..].find(SHUT)?];
    serde_json::from_str(&words.replace("&lt;", "<").replace("&amp;", "&")).ok()
}

/// The ops that make the graph `group` as `asked`. `read` gives the bytes of an SVG of the
/// project, `embed` puts one into it. The ops with a font name it as a person does.
pub(crate) fn steps(state: &State, group: &str, asked: &Asked, read: impl Fn(&str) -> Result<Vec<u8>>, embed: impl Fn(&str) -> Result<String>) -> Result<Vec<Op>> {
    if state.timeline.is_none() {
        return Err(invalid("a graph that draws itself needs a timeline, and this project has none. Create the project with frame_rate"));
    }
    if group.is_empty() || group.len() > 40 || !group.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err(invalid(format!("the graph {group:?} needs a group of 1 to 40 of a-z A-Z 0-9 - _: its layers are called after it")));
    }
    let named = |what: &str| format!("{group}-{what}");
    // Which layers are of the graph: those it makes, still in its group.
    let own = |l: &Layer| {
        let mine = l.id().strip_prefix(group).and_then(|r| r.strip_prefix('-')).is_some_and(|what| {
            ["axes", "curve", "point", "value", "formula"].contains(&what) || what.strip_prefix(['x', 'y']).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        });
        mine && l.staging().is_some_and(|s| s.group.as_deref() == Some(group))
    };
    let was = state.layers.iter().filter(|l| own(l)).find_map(|l| match l {
        Layer::Vector(v) if v.id == named("curve") => Some(v),
        _ => None,
    });
    let old = was.map(|v| read(&v.svg)).transpose()?.and_then(|b| before(&b)).unwrap_or_default();
    let now = Asked {
        y: asked.y.clone().or(old.y),
        x: asked.x.clone().or(old.x),
        range: asked.range.clone().or(old.range),
        frame: asked.frame.or(old.frame),
        start: asked.start.or(old.start),
        draw: asked.draw.or(old.draw),
        duration: asked.duration.or(old.duration),
        color: asked.color.clone().or(old.color),
        ink: asked.ink.clone().or(old.ink),
    };
    let text = now.y.clone().ok_or_else(|| invalid(format!("there is no graph {group:?} yet: a new one needs y, a formula such as \"sin(x)\"")))?;
    let f = formula(&text)?;
    let (canvas_w, canvas_h) = (state.canvas.width as f64, state.canvas.height as f64);
    // How large letters and lines are: by the shorter side, as a person sees it.
    let unit = canvas_w.min(canvas_h) / 1080.0;
    let at = now.frame.unwrap_or(Frame { x: 0.14 * canvas_w, y: 0.24 * canvas_h, width: 0.70 * canvas_w, height: 0.58 * canvas_h });
    if ![at.x, at.y, at.width, at.height].iter().all(|v| v.is_finite() && v.abs() <= 1.0e5) || at.width < 20.0 || at.height < 20.0 {
        return Err(invalid("frame needs x, y, width and height in canvas pixels, 20 wide and high at least"));
    }
    let of_pi = now.x.as_ref().is_none_or(|x| x.iter().any(|a| matches!(a, Amount::Formula(t) if t.contains("pi"))));
    let [from, to] = match &now.x {
        Some([a, b]) => [amount(a)?, amount(b)?],
        None => [0.0, 2.0 * std::f64::consts::PI],
    };
    if to - from < 1.0e-6 {
        return Err(invalid(format!("x goes from the smaller to the larger, not from {from} to {to}")));
    }
    let points: Vec<(f64, f64)> = (0..=POINTS).map(|i| from + (to - from) * i as f64 / POINTS as f64).map(|x| (x, f.at(x))).collect();
    let (low, high) = match &now.range {
        Some([a, b]) => (amount(a)?, amount(b)?),
        None => {
            let (low, high) = points.iter().filter(|p| p.1.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), p| (l.min(p.1), h.max(p.1)));
            if low > high {
                return Err(invalid(format!("{text:?} has no value anywhere from {from} to {to}")));
            }
            if high - low > 1.0e9 {
                return Err(invalid(format!("{text:?} grows past all bounds from {from} to {to}: say with range what to show, such as [-5, 5]")));
            }
            let (low, high) = if high - low < 1.0e-9 { (low - 1.0, high + 1.0) } else { (low, high) };
            let s = step(high - low, 4.0);
            ((low / s + 1.0e-9).floor() * s, (high / s - 1.0e-9).ceil() * s)
        }
    };
    if high - low < 1.0e-9 {
        return Err(invalid(format!("range goes from the lower to the higher, not from {low} to {high}")));
    }
    let to_x = |x: f64| at.x + (x - from) / (to - from) * at.width;
    let to_y = |y: f64| at.y + at.height - (y - low) / (high - low) * at.height;

    let color = |given: &Option<String>, or: &str| match given {
        Some(c) if crate::state::parse_color(c).is_none() => Err(invalid(format!("{c:?} is no colour: write #rrggbb"))),
        Some(c) => Ok(c.clone()),
        None => Ok(or.to_string()),
    };
    let (line, ink) = (color(&now.color, "#4cc9f0")?, color(&now.ink, "#ffffff")?);
    let start = now.start.unwrap_or(Time::ZERO);
    let draw = now.draw.unwrap_or(Time::int(5));
    if !draw.is_positive() || draw > Time::int(3600) || start.is_negative() {
        return Err(invalid("draw is how many seconds the curve takes, more than 0, and start is 0 or later"));
    }
    let lead = Time::int(LEAD);
    if let Some(d) = now.duration.filter(|d| *d <= lead) {
        return Err(invalid(format!("the axes take the first second, so a duration of {d} s leaves nothing for the curve")));
    }

    // ---- the axes, each where the other is 0 when that shows
    let (axis_x, axis_y) = (to_y(0f64.clamp(low, high)), to_x(0f64.clamp(from, to)));
    let (tick, arrow, past) = (8.0 * unit, 13.0 * unit, 34.0 * unit);
    let (left, right, top, bottom) = (at.x, at.x + at.width, at.y, at.y + at.height);
    let (ticks_x, ticks_y) = (ticks(from, to, of_pi, 8.0), ticks(low, high, false, 5.0));
    let file = |inner: &str| format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {canvas_w} {canvas_h}\">{inner}</svg>\n");
    let grid: String = ticks_y.iter().filter(|t| (to_y(t.0) - axis_x).abs() > 1.0).map(|t| format!("M{} {}H{}", px(left), px(to_y(t.0)), px(right))).collect();
    let mut marks = String::new();
    ticks_x.iter().map(|t| px(to_x(t.0))).filter(|x| (x - axis_y).abs() > 1.0).for_each(|x| marks += &format!("M{x} {}V{}", px(axis_x - tick), px(axis_x + tick)));
    ticks_y.iter().map(|t| px(to_y(t.0))).filter(|y| (y - axis_x).abs() > 1.0).for_each(|y| marks += &format!("M{} {y}H{}", px(axis_y - tick), px(axis_y + tick)));
    let arrows = format!(
        "M{0} {1}L{2} {3}L{0} {4}M{5} {6}L{7} {8}L{9} {6}",
        px(right + past - arrow), px(axis_x - arrow), px(right + past), px(axis_x), px(axis_x + arrow), px(axis_y - arrow), px(top - past + arrow), px(axis_y), px(top - past), px(axis_y + arrow)
    );
    let stroke = |id: &str, d: &str, w: f64, more: &str| if d.is_empty() { String::new() } else { format!("<path id=\"{id}\" d=\"{d}\" fill=\"none\" stroke=\"{ink}\" stroke-width=\"{}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"{more}/>", px(w * unit)) };
    let axes = file(&format!(
        "{}{}{}{}{}",
        stroke("grid", &grid, 2.0, " stroke-opacity=\"0.18\""),
        stroke("x", &format!("M{} {}H{}", px(left), px(axis_x), px(right + past)), 4.0, ""),
        stroke("y", &format!("M{} {}V{}", px(axis_y), px(bottom), px(top - past)), 4.0, ""),
        stroke("marks", &marks, 4.0, ""),
        stroke("arrows", &arrows, 4.0, "")
    ));

    // ---- the curve, in pieces where it leaves the frame or has no value
    let shows = |p: &(f64, f64)| p.1.is_finite() && p.1 >= low - (high - low) * 1.0e-6 && p.1 <= high + (high - low) * 1.0e-6;
    let on: Vec<Option<(f64, f64)>> = points.iter().map(|p| shows(p).then(|| (px(to_x(p.0)), px(to_y(p.1))))).collect();
    let (mut d, mut along, mut length) = (String::new(), vec![0.0; on.len()], 0.0);
    for i in 0..on.len() {
        // From one side of a pole to the other is no line: it would cross most of the frame at once.
        let joined = i > 0 && on[i].zip(on[i - 1]).is_some_and(|(p, q)| (p.1 - q.1).abs() < 0.5 * at.height);
        if let (Some(p), Some(q), true) = (on[i], on[i.saturating_sub(1)], joined) {
            length += (p.0 - q.0).hypot(p.1 - q.1);
            d += &format!("L{} {}", p.0, p.1);
        } else if let Some(p) = on[i] {
            d += &format!("M{} {}", p.0, p.1);
        }
        along[i] = length;
    }
    if length <= 0.0 {
        return Err(invalid(format!("nothing of {text:?} shows from {low} to {high}: give another range")));
    }
    let words = serde_json::to_string(&now).expect("it serialises").replace('&', "&amp;").replace('<', "&lt;");
    let curve = file(&format!("{OPEN}{words}{SHUT}<path id=\"line\" d=\"{d}\" fill=\"none\" stroke=\"{line}\" stroke-width=\"{}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>", px(8.0 * unit)));

    // ---- the keys: the point goes evenly to the right, and the curve is drawn as far as it is
    let when = |i: usize| draw.times(Time::int(i as i64))?.over(Time::int(POINTS as i64));
    let (mut drawn, mut places, mut values, mut seen) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut there: Option<bool> = None;
    for i in (0..=POINTS).filter(|i| i % EVERY == 0 || on[*i].is_some() != on[i - 1].is_some()) {
        let t = when(i)?;
        drawn.push(json!({ "at": t, "value": along[i] / length }));
        if let Some((x, y)) = on[i] {
            places.push(json!({ "at": t, "value": { "x": x, "y": y } }));
            let v = points[i].1;
            values.push(json!({ "at": t, "value": if v.abs() < 0.005 { 0.0 } else { (v * 1.0e4).round() / 1.0e4 } }));
        }
        if there != Some(on[i].is_some()) {
            there = Some(on[i].is_some());
            seen.push(json!({ "at": t, "value": on[i].is_some() as i64, "ease": "hold" }));
        }
    }

    // ---- the ops
    let from_curve = start.plus(lead)?;
    let rest = now.duration.map(|d| d.minus(lead)).transpose()?;
    let radius = 14.0 * unit;
    let dot = format!("M{r} 0A{r} {r} 0 1 1 -{r} 0A{r} {r} 0 1 1 {r} 0Z", r = px(radius));
    let label = |id: String, words: &str, size: f64, x: f64, y: f64, align: &str, color: &str, weight: u32| json!({ "op": "add_text", "id": id, "text": words, "font": format!("DM Sans {weight}"), "fallback": [format!("Noto Sans {weight}")], "size_px": px(size * unit), "x": px(x), "y": px(y), "align": align, "color": color, "group": group, "start": start, "duration": now.duration });
    let fade = |id: String| json!({ "op": "set_keyframes", "layer": id, "property": "opacity", "keys": [{ "at": "1/2", "value": 0 }, { "at": 1, "value": 1 }] });
    let mut out: Vec<Value> = Vec::new();
    out.push(json!({ "op": "add_vector", "id": named("axes"), "svg": embed(&axes)?, "group": group, "start": start, "duration": now.duration, "motion": { "trim": { "base": 0, "tracks": [{ "amount": 1, "start": 0, "duration": "4/5", "ease": { "out": 3 } }] } } }));
    let below = |y: f64| y + tick + 40.0 * unit;
    for (n, (v, words)) in ticks_x.iter().enumerate() {
        // Where the axes cross, the label steps aside.
        let crossing = (to_x(*v) - axis_y).abs() < 1.0;
        let (x, align) = if crossing { (axis_y - tick - 8.0 * unit, "right") } else { (to_x(*v), "center") };
        // The curve goes through there: under all of it is always free.
        let y = if axis_x < bottom - 1.0 && !crossing { bottom } else { axis_x };
        out.push(label(named(&format!("x{n}")), words, 32.0, x, below(y), align, &ink, 500));
        out.push(fade(named(&format!("x{n}"))));
    }
    for (n, (v, words)) in ticks_y.iter().enumerate().filter(|(_, t)| t.0.abs() > (high - low) * 1.0e-9 || (axis_x - bottom).abs() > 1.0) {
        if v.abs() <= (high - low) * 1.0e-9 && from <= 0.0 && to >= 0.0 {
            continue;
        }
        let x = if axis_y > left + 1.0 { left } else { axis_y };
        out.push(label(named(&format!("y{n}")), words, 32.0, x - tick - 12.0 * unit, to_y(*v) + 11.0 * unit, "right", &ink, 500));
        out.push(fade(named(&format!("y{n}"))));
    }
    out.push(json!({ "op": "add_vector", "id": named("curve"), "svg": embed(&curve)?, "group": group, "start": from_curve, "duration": rest }));
    out.push(json!({ "op": "set_keyframes", "layer": named("curve"), "part": "line", "property": "trim", "keys": drawn }));
    let formula = format!("y = {}", written(&text));
    out.push(label(named("formula"), &formula, 72.0, canvas_w.min(right) / 2.0 + left / 2.0, (top - past - 40.0 * unit).max(80.0 * unit), "center", &line, 700));
    out.push(fade(named("formula")));
    out.push(json!({ "op": "add_vector", "id": named("point"), "path": dot, "fill": "#ff5a36", "group": group, "start": from_curve, "duration": rest }));
    // A path's place is its top left corner.
    let corner: Vec<Value> = places.iter().map(|k| json!({ "at": k["at"], "value": { "x": px(k["value"]["x"].as_f64().unwrap_or(0.0) - radius), "y": px(k["value"]["y"].as_f64().unwrap_or(0.0) - radius) } })).collect();
    out.push(json!({ "op": "set_keyframes", "layer": named("point"), "property": "position", "keys": corner }));
    let mut value = label(named("value"), "y = {number}", 40.0, places[0]["value"]["x"].as_f64().unwrap_or(0.0), places[0]["value"]["y"].as_f64().unwrap_or(0.0), "left", &ink, 700);
    value["number"] = json!({ "decimals": 2 });
    (value["start"], value["duration"]) = (json!(from_curve), json!(rest));
    out.push(value);
    let beside: Vec<Value> = places.iter().map(|k| json!({ "at": k["at"], "value": { "x": px(k["value"]["x"].as_f64().unwrap_or(0.0) + 26.0 * unit), "y": px(k["value"]["y"].as_f64().unwrap_or(0.0) - 22.0 * unit) } })).collect();
    out.push(json!({ "op": "set_keyframes", "layer": named("value"), "property": "position", "keys": beside }));
    out.push(json!({ "op": "set_keyframes", "layer": named("value"), "property": "number", "keys": values }));
    if seen.len() > 1 || on[0].is_none() {
        for what in ["point", "value"] {
            out.push(json!({ "op": "set_keyframes", "layer": named(what), "property": "opacity", "keys": seen }));
        }
    }

    // In the place of what was there.
    let gone: Vec<String> = state.layers.iter().filter(|l| own(l)).map(|l| l.id().to_string()).collect();
    if let Some(taken) = out.iter().filter(|o| o["op"] != "set_keyframes").find_map(|o| state.layers.iter().find(|l| o["id"] == l.id() && !own(l))) {
        return Err(invalid(format!("there is a layer {:?} that is not of the graph {group:?}: give the graph another group", taken.id())));
    }
    let mut index = state.layers.iter().position(own).unwrap_or(state.layers.len());
    let mut ops: Vec<Op> = gone.into_iter().map(|id| Op::RemoveLayer { id }).collect();
    for mut o in out {
        if o["op"] != "set_keyframes" {
            o["index"] = json!(index);
            index += 1;
        }
        ops.push(serde_json::from_value(o.clone()).map_err(|e| Error::new(Code::Corrupt, format!("a graph made an op that is none: {e}: {o}")))?);
    }
    Ok(ops)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_are_read_as_people_write_them() {
        let at = |t: &str, x: f64| formula(t).unwrap_or_else(|e| panic!("{e}")).at(x);
        for (text, x, want) in [("2x", 3.0, 6.0), ("-x^2", 3.0, -9.0), ("2^-1", 0.0, 0.5), ("2^3^2", 0.0, 512.0), ("(x+1)(x-1)", 3.0, 8.0), ("1/2x", 4.0, 2.0), ("2 sin(x)^2", 1.0, 2.0 * 1f64.sin().powi(2)), ("sqrt(abs(x))", -16.0, 4.0), ("e^x", 0.0, 1.0), ("6/2-1", 0.0, 2.0)] {
            assert!((at(text, x) - want).abs() < 1.0e-12, "{text}: {}", at(text, x));
        }
        for wrong in ["", "sin x", "2+", "(x", "y", "x)", "1..2", "sin", "x$", "π"] {
            assert!(formula(wrong).is_err(), "{wrong}");
        }
        assert!(formula(&"(".repeat(400)).is_err() && formula(&"2^".repeat(240)).is_err() && formula(&"-".repeat(400)).is_err());
        assert_eq!((written("sin(2*x)"), written("-x^2+3*x-1"), written("sqrt(x)/pi")), ("sin(2x)".into(), "−x² + 3x − 1".into(), "√(x)/π".into()));
    }

    #[test]
    fn axes_have_round_numbers() {
        let words = |a, b, pi, most| ticks(a, b, pi, most).into_iter().map(|t| t.1).collect::<Vec<_>>().join(" ");
        let pi = std::f64::consts::PI;
        assert_eq!(words(0.0, 2.0 * pi, true, 8.0), "0 π/4 π/2 3π/4 π 5π/4 3π/2 7π/4 2π");
        assert_eq!(words(-pi, pi, true, 5.0), "−π −π/2 0 π/2 π");
        assert_eq!(words(-1.0, 1.0, false, 5.0), "−1.0 −0.5 0.0 0.5 1.0");
        assert_eq!(words(0.0, 100.0, false, 5.0), "0 20 40 60 80 100");
    }
}
