//! `set_plot`: a formula made into a graph that draws itself. It is worked out
//! once, when it is asked for, and kept as ordinary layers of a group: axes,
//! labels, the curve, a point that runs along it with its value, the formula.
//! What it was asked with stands in the file of the curve, so that asking again
//! needs only what is to be otherwise.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::contract::{Animated, Code, Error, Graph, Layer, Op, Result, State, Time};

const FUNCTIONS: &str = "sin, cos, tan, asin, acos, atan, sinh, cosh, tanh, exp, ln, log, sqrt, abs";
/// Seconds in which the axes come, before the curve.
const LEAD: i64 = 1;
/// The largest number a graph shows, either way.
const MOST: f64 = 1.0e9;
/// Pieces `x` is cut into at first, and how often each is halved where the curve asks for it.
const PIECES: usize = 960;
const DEPTH: u32 = 14;
/// Points a curve may have, and places the formula may be worked out at.
const POINTS: usize = 30_000;
const WORK: usize = 400_000;
/// Keys of one property, one a frame while they are enough. A layer has three such.
const KEYS: i64 = 1_200;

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
    /// Whether it has the formula in words, the point on the curve and the point's value. At first all of them.
    /// The file says it apart from the rest: see [`WITHOUT`].
    #[serde(skip)]
    pub formula: Option<bool>,
    #[serde(skip)]
    pub point: Option<bool>,
    #[serde(skip)]
    pub value: Option<bool>,
}

impl Asked {
    /// What the graph is without, by the ends of the layers' ids.
    fn without(&self) -> Vec<&'static str> {
        [("formula", self.formula), ("point", self.point), ("value", self.value)].into_iter().filter(|(_, on)| *on == Some(false)).map(|(what, _)| what).collect()
    }
}

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

// ------------------------------------------------------------------ the formula

#[derive(Clone)]
enum Sum {
    /// A number as it was written.
    Number(f64, String),
    /// `π` or `e`.
    Named(f64, &'static str),
    X,
    Minus(Box<Sum>),
    Two(u8, Box<Sum>, Box<Sum>),
    Of(&'static str, fn(f64) -> f64, Box<Sum>),
}

impl Sum {
    fn at(&self, x: f64) -> f64 {
        match self {
            Sum::Number(v, _) | Sum::Named(v, _) => *v,
            Sum::X => x,
            Sum::Minus(a) => -a.at(x),
            Sum::Of(_, f, a) => f(a.at(x)),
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
            Sum::Number(..) | Sum::Named(..) => false,
            Sum::X => true,
            Sum::Minus(a) | Sum::Of(_, _, a) => a.of_x(),
            Sum::Two(_, a, b) => a.of_x() || b.of_x(),
        }
    }

    /// How tightly it holds together when it is written: a sum, a product, a sign, a power, one thing.
    fn holds(&self) -> u8 {
        match self {
            Sum::Two(b'+' | b'-', ..) => 0,
            Sum::Two(b'*' | b'/', ..) => 1,
            Sum::Minus(_) => 2,
            Sum::Two(..) => 3,
            _ => 4,
        }
    }

    /// Whether it ends in a bracket that is all of its last part, with nothing divided before it: (x + 1), 2(x + 1).
    fn bracketed(&self) -> bool {
        match self {
            Sum::Two(b'*', a, b) => b.holds() == 0 && (a.bracketed() || matches!(**a, Sum::Number(..) | Sum::Named(..) | Sum::X)),
            _ => self.holds() == 0,
        }
    }

    /// As a person writes it, on one line. What it says is what is worked out.
    fn written(&self) -> String {
        let within = |a: &Sum, least: u8| if a.holds() >= least { a.written() } else { format!("({})", a.written()) };
        match self {
            Sum::Number(_, text) => text.clone(),
            Sum::Named(_, name) => (*name).into(),
            Sum::X => "x".into(),
            Sum::Minus(a) => format!("−{}", within(a, 3)),
            Sum::Of("abs", _, a) => format!("|{}|", a.written()),
            Sum::Of("sqrt", _, a) if a.holds() == 4 && !matches!(**a, Sum::Of(..)) => format!("√{}", a.written()),
            Sum::Of("sqrt", _, a) => format!("√({})", a.written()),
            Sum::Of(name, _, a) => format!("{name}({})", a.written()),
            Sum::Two(op @ (b'+' | b'-'), a, b) => {
                let right = within(b, 1);
                let right = if right.starts_with('−') { format!("({right})") } else { right };
                format!("{} {} {right}", a.written(), if *op == b'+' { "+" } else { "−" })
            }
            Sum::Two(b'/', a, b) => format!("{}/{}", within(a, 1), within(b, 3)),
            Sum::Two(b'*', a, b) => {
                let (left, right) = (within(a, 1), within(b, 3));
                // Side by side only where nobody can read it as something else.
                let number = |s: &Sum| matches!(s, Sum::Number(..)) || matches!(s, Sum::Minus(n) if matches!(**n, Sum::Number(..)));
                let counts = number(a) || matches!(&**a, Sum::Two(b'*', n, last) if number(n) && matches!(**last, Sum::Named(..)));
                let first = right.chars().next().unwrap_or(' ');
                match () {
                    _ if a.bracketed() && b.holds() == 0 => format!("{left}{right}"),
                    _ if !counts || first.is_ascii_digit() => format!("{left} · {right}"),
                    // A function has a name of more than one letter.
                    _ if first.is_ascii_alphabetic() && right.chars().nth(1).is_some_and(|c| c.is_ascii_alphabetic()) => format!("{left} {right}"),
                    _ => format!("{left}{right}"),
                }
            }
            Sum::Two(_, a, b) => {
                // Of a root it is the root that is raised.
                let base = if matches!(&**a, Sum::Of("sqrt", ..)) { format!("({})", a.written()) } else { within(a, 4) };
                let (sign, power) = if let Sum::Minus(p) = &**b { ("⁻", &**p) } else { ("", &**b) };
                match power {
                    Sum::Number(_, text) if text.bytes().all(|c| c.is_ascii_digit()) => {
                        let raised = text.bytes().map(|c| ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'][(c - b'0') as usize]);
                        format!("{base}{sign}{}", raised.collect::<String>())
                    }
                    _ => format!("{base}^{}", within(b, 4)),
                }
            }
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
        let at = self.text.get(..self.at).map_or(self.at, |t| t.chars().count()) + 1;
        invalid(format!("the formula {:?} {why} at character {at}. It has x, numbers, pi, e, + - * / ^, brackets and {FUNCTIONS}", self.text))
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

    /// Digits, and `e` with a whole number behind it, as in 1e-3.
    fn number(&mut self) -> Result<Sum> {
        let rest = &self.text.as_bytes()[self.at..];
        let digits = |from: usize| rest[from..].iter().take_while(|c| c.is_ascii_digit()).count();
        let mut end = rest.iter().take_while(|c| c.is_ascii_digit() || **c == b'.').count();
        if matches!(rest.get(end), Some(b'e' | b'E')) {
            let sign = matches!(rest.get(end + 1), Some(b'+' | b'-')) as usize;
            let power = digits((end + 1 + sign).min(rest.len()));
            // 2e is twice e, and 2e+x is that and x.
            if power > 0 {
                end += 1 + sign + power;
            }
        }
        let text = &self.text[self.at..self.at + end];
        let v: f64 = text.parse().map_err(|_| self.wrong("has no number"))?;
        self.at += end;
        let shown = if text.contains(['e', 'E']) || text.starts_with('.') || text.ends_with('.') { format!("{v}") } else { text.to_string() };
        Ok(Sum::Number(v, shown))
    }

    fn one(&mut self) -> Result<Sum> {
        let Some(c) = self.next() else { return Err(self.wrong("ends too soon")) };
        if self.take(b'(') {
            let inner = self.sum()?;
            return if self.take(b')') { Ok(inner) } else { Err(self.wrong("lacks a closing bracket")) };
        }
        if c.is_ascii_digit() || c == b'.' {
            return self.number();
        }
        // Whatever stands here begins a character: only ASCII was passed.
        let rest = &self.text[self.at..];
        let end = rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len());
        let (name, f): (&'static str, fn(f64) -> f64) = match &rest[..end] {
            "x" => {
                self.at += 1;
                return Ok(Sum::X);
            }
            "pi" => {
                self.at += 2;
                return Ok(Sum::Named(std::f64::consts::PI, "π"));
            }
            "e" => {
                self.at += 1;
                return Ok(Sum::Named(std::f64::consts::E, "e"));
            }
            "sin" => ("sin", f64::sin),
            "cos" => ("cos", f64::cos),
            "tan" => ("tan", f64::tan),
            "asin" => ("asin", f64::asin),
            "acos" => ("acos", f64::acos),
            "atan" => ("atan", f64::atan),
            "sinh" => ("sinh", f64::sinh),
            "cosh" => ("cosh", f64::cosh),
            "tanh" => ("tanh", f64::tanh),
            "exp" => ("exp", f64::exp),
            "ln" => ("ln", f64::ln),
            "log" => ("log", f64::log10),
            "sqrt" => ("sqrt", f64::sqrt),
            "abs" => ("abs", f64::abs),
            _ => return Err(self.wrong("has something unknown")),
        };
        self.at += end;
        if self.next() != Some(b'(') {
            return Err(self.wrong("needs brackets round what a function is of"));
        }
        Ok(Sum::Of(name, f, Box::new(self.one()?)))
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
    if v.is_finite() && v.abs() <= MOST { Ok(v) } else { Err(invalid(format!("{a:?} is no number up to {MOST}"))) }
}

/// Two amounts, the smaller first and so far apart that numbers between them can be told apart.
fn span(what: &str, [a, b]: &[Amount; 2]) -> Result<(f64, f64)> {
    let (from, to) = (amount(a)?, amount(b)?);
    let least = 1.0e-6_f64.max(1.0e-9 * from.abs().max(to.abs()));
    if to - from >= least { Ok((from, to)) } else { Err(invalid(format!("{what} goes from the smaller to the larger, and they lie {least} apart at least: not from {from} to {to}"))) }
}

// ------------------------------------------------------------------ the axes

/// 1, 2 or 5 of some power of ten, so that no more than `most` fit.
fn step(length: f64, most: f64) -> f64 {
    let raw = length / most;
    let ten = 10f64.powf(raw.log10().floor());
    [1.0, 2.0, 5.0, 10.0].into_iter().map(|n| n * ten).find(|s| *s >= raw * 0.999_999).unwrap_or(10.0 * ten)
}

fn number(v: f64, step: f64) -> String {
    let decimals = (-(step * 1.000_001).log10().floor()).clamp(0.0, 9.0) as usize;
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
    let many = if pi { [1, 2, 4, 8, 16, 32].into_iter().find(|n| (to - from) / (*n as f64 * quarter) <= most) } else { None };
    // Fewer than two parts of pi say nothing: then plain numbers do.
    let many = many.filter(|n| (to - from) / (*n as f64 * quarter) >= 2.0);
    let step = many.map_or_else(|| step(to - from, most), |n| n as f64 * quarter);
    let first = (from / step - 1.0e-6).ceil() as i64;
    (first..first + 100)
        .take_while(|k| *k as f64 * step <= to + step * 1.0e-6)
        .map(|k| (k as f64 * step, many.map_or_else(|| number(k as f64 * step, step), |n| of_pi(k * n))))
        .collect()
}

/// As many ticks as their labels have room for beside each other.
fn fitting(from: f64, to: f64, pi: bool, width: f64, letter: f64) -> Vec<(f64, String)> {
    let mut most = 8.0;
    loop {
        let all = ticks(from, to, pi, most);
        let widest = all.iter().map(|t| t.1.chars().count()).max().unwrap_or(1) as f64 * letter + 1.5 * letter;
        let apart = all.windows(2).map(|w| (w[1].0 - w[0].0) / (to - from) * width).fold(f64::INFINITY, f64::min);
        if apart >= widest || most <= 1.0 {
            return all;
        }
        most -= 1.0;
    }
}

fn px(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

// ------------------------------------------------------------------ the curve

/// A place of the curve: `x`, where that is on the canvas, and how much of the curve is drawn by then.
#[derive(Clone, Copy, Debug)]
struct Dot {
    x: f64,
    at: (f64, f64),
    gone: f64,
}

/// Where the formula is at one `x`.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Is {
    Nowhere,
    Above,
    Below,
    At(f64),
}

struct Curve<'a> {
    f: &'a Sum,
    x: (f64, f64),
    y: (f64, f64),
    frame: Frame,
    /// How far from the curve a line may be, in pixels.
    near: f64,
    work: usize,
    /// Pieces of the curve, each without a gap.
    pieces: Vec<Vec<Dot>>,
    open: bool,
    points: usize,
}

impl Curve<'_> {
    fn is(&mut self, x: f64) -> Result<Is> {
        self.work += 1;
        if self.work > WORK || self.points > POINTS {
            return Err(invalid("the curve goes up and down too often to be drawn: show a stretch of x where it does so less than some hundred times"));
        }
        let v = self.f.at(x);
        let (low, high) = self.y;
        let slack = (high - low) * 1.0e-9;
        Ok(match v {
            v if !v.is_finite() => Is::Nowhere,
            v if v > high + slack => Is::Above,
            v if v < low - slack => Is::Below,
            v => Is::At(self.frame.y + self.frame.height - (v - low) / (high - low) * self.frame.height),
        })
    }

    fn across(&self, x: f64) -> f64 {
        self.frame.x + (x - self.x.0) / (self.x.1 - self.x.0) * self.frame.width
    }

    fn put(&mut self, x: f64, is: Is) {
        let Is::At(y) = is else {
            self.open = false;
            return;
        };
        let at = (px(self.across(x)), px(y));
        if !self.open {
            self.pieces.push(Vec::new());
        }
        self.open = true;
        let gone = self.pieces.iter().rev().find_map(|p| p.last()).map_or(0.0, |d| d.gone);
        let piece = self.pieces.last_mut().expect("just made");
        let gone = piece.last().map_or(gone, |d| gone + (at.0 - d.at.0).hypot(at.1 - d.at.1));
        piece.push(Dot { x, at, gone });
        self.points += 1;
    }

    /// What lies between two places, without the first and with the second. It is
    /// looked at more closely where the curve bends, begins, ends or tears.
    fn between(&mut self, a: (f64, Is), b: (f64, Is), depth: u32) -> Result<()> {
        // Not at the middle alone: a wave could be the same there each time.
        let (near, half) = (a.0 + 0.382 * (b.0 - a.0), a.0 + 0.5 * (b.0 - a.0));
        let (n, h) = (self.is(near)?, self.is(half)?);
        let plain = match (a.1, b.1, n, h) {
            (Is::At(p), Is::At(q), Is::At(n), Is::At(h)) => (n - (p + 0.382 * (q - p))).abs() < self.near && (h - (p + q) / 2.0).abs() < self.near,
            (Is::At(_), ..) | (_, Is::At(_), ..) | (_, _, Is::At(_), _) | (_, _, _, Is::At(_)) => false,
            (p, q, n, h) => p == q && q == n && n == h,
        };
        if !plain && depth < DEPTH {
            self.between(a, (half, h), depth + 1)?;
            return self.between((half, h), b, depth + 1);
        }
        // As close as it is looked at: what still jumps is torn there.
        if let (Is::At(p), Is::At(q)) = (a.1, b.1) {
            if !plain && (p - q).abs() > 6.0 * self.near {
                self.open = false;
            }
        }
        self.put(b.0, b.1);
        Ok(())
    }

    fn draw(&mut self) -> Result<()> {
        let (from, to) = self.x;
        let mut last = (from, self.is(from)?);
        self.put(last.0, last.1);
        for i in 1..=PIECES {
            let x = if i == PIECES { to } else { from + (to - from) * i as f64 / PIECES as f64 };
            let next = (x, self.is(x)?);
            self.between(last, next, 0)?;
            last = next;
        }
        self.pieces.retain(|p| p.len() > 1);
        Ok(())
    }

    /// The end of the curve when it is drawn as far as `x`, and how much that is. No place: there is none there.
    fn tip(&self, x: f64) -> (Option<(f64, f64)>, f64) {
        let mut gone = 0.0;
        let mut before: Option<Dot> = None;
        for p in &self.pieces {
            let (first, last) = (p[0], p[p.len() - 1]);
            if x < first.x {
                // One place without a value, as of sin(x)/x at 0, is no gap anybody sees.
                if let Some(b) = before.filter(|b| (first.at.0 - b.at.0).hypot(first.at.1 - b.at.1) < 1.0) {
                    return (Some(b.at), b.gone);
                }
                break;
            }
            if x <= last.x {
                let i = p.partition_point(|d| d.x <= x).clamp(1, p.len() - 1);
                let (a, b) = (p[i - 1], p[i]);
                let w = if b.x > a.x { ((x - a.x) / (b.x - a.x)).clamp(0.0, 1.0) } else { 1.0 };
                let mix = |a: f64, b: f64| a + (b - a) * w;
                return (Some((mix(a.at.0, b.at.0), mix(a.at.1, b.at.1))), mix(a.gone, b.gone));
            }
            gone = last.gone;
            before = Some(last);
        }
        (None, gone)
    }
}

/// The lowest and highest value a graph shows by itself.
fn reach(f: &Sum, from: f64, to: f64, text: &str) -> Result<(f64, f64)> {
    let at = |i: usize| from + (to - from) * i as f64 / PIECES as f64;
    let all: Vec<f64> = (0..=PIECES).map(|i| f.at(at(i))).collect();
    let (mut low, mut high) = all.iter().filter(|v| v.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| (l.min(*v), h.max(*v)));
    if low > high {
        return Err(invalid(format!("{text:?} has no value anywhere from {from} to {to}")));
    }
    let endless = || invalid(format!("{text:?} grows past all bounds from {from} to {to}: say with range what to show, such as [-5, 5]"));
    // Closer and closer to where it is highest and lowest: a pole goes on and on, a peak has a top.
    let step_x = (to - from) / PIECES as f64;
    for up in [true, false] {
        let of = |v: f64| if !v.is_finite() { f64::NEG_INFINITY } else if up { v } else { -v };
        let top = (0..=PIECES).fold(0, |m, i| if of(all[i]) > of(all[m]) { i } else { m });
        let (mut best, mut x, mut wide) = (of(all[top]), at(top), 4.0 * step_x);
        for round in 0.. {
            let (a, b) = ((x - wide).max(from), (x + wide).min(to));
            let found = (0..=401).map(|k| a + (b - a) * k as f64 / 401.0).map(|x| (of(f.at(x)), x)).fold((best, x), |m, n| if n.0 > m.0 { n } else { m });
            let grown = found.0 - best;
            (best, x) = found;
            if grown <= 0.01 * (high - low).abs().max(best.abs()) {
                break;
            }
            if round == 8 || best > MOST {
                return Err(endless());
            }
            wide /= 40.0;
        }
        if up { high = high.max(best) } else { low = low.min(-best) }
    }
    if low < -MOST || high > MOST {
        return Err(endless());
    }
    // One value alone lies in the middle.
    let least = 1.0e-6_f64.max(1.0e-9 * low.abs().max(high.abs()));
    if high - low < least {
        let by = 1.0_f64.max(0.1 * low.abs());
        (low, high) = (low - by, high + by);
    }
    let s = step(high - low, 4.0);
    Ok(((low / s + 1.0e-6).floor() * s, (high / s - 1.0e-6).ceil() * s))
}

// ------------------------------------------------------------------ the layers

/// The curve's file says what it was asked with here.
const OPEN: &str = "<desc>plot ";
const SHUT: &str = "</desc>";
/// And here what it is without, when it is without something. An engine from before 0.101.0 passes this by: it still knows
/// the graph, and asked for it again gives it all it can have.
const WITHOUT: &str = "<desc>plot-without ";
/// It says so at its beginning: within this many bytes.
const HEAD: usize = 16 * 1024;
/// Bytes of drawings that are read to find the graphs of a project, and letters of a formula that are told.
const READ: usize = 64 * 1024 * 1024;
const TOLD: usize = 120;

fn before(svg: &[u8]) -> Option<Asked> {
    let head = &svg[..svg.len().min(HEAD)];
    // Cut in the middle of a letter, it is good up to there.
    let text = std::str::from_utf8(head).or_else(|e| std::str::from_utf8(&head[..e.valid_up_to()])).ok()?;
    let from = text.find(OPEN)? + OPEN.len();
    let end = from + text[from..].find(SHUT)?;
    let mut asked: Asked = serde_json::from_str(&text[from..end].replace("&lt;", "<").replace("&amp;", "&")).ok()?;
    let rest = text[end + SHUT.len()..].strip_prefix(WITHOUT).and_then(|t| t.split_once(SHUT)).map_or("", |(words, _)| words);
    for what in rest.split(' ') {
        match what {
            "formula" => asked.formula = Some(false),
            "point" => asked.point = Some(false),
            "value" => asked.value = Some(false),
            _ => {}
        }
    }
    Some(asked)
}

/// A graph that is there: what its layers' ids begin with, the group it is in, and what it was asked with, as it lies now.
struct There {
    name: String,
    group: Option<String>,
    asked: Asked,
    /// Seconds from its axes to its curve.
    lead: Time,
}

/// Whether an id is one of those the graph called `name` gives, which is `without` some: a layer that is called so is
/// somebody's own.
pub(crate) fn own(id: &str, name: &str, without: &[&str]) -> bool {
    id.strip_prefix(name).and_then(|r| r.strip_prefix('-')).is_some_and(|what| {
        !without.contains(&what) && ["axes", "curve", "point", "value", "formula"].contains(&what) || what.strip_prefix(['x', 'y']).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    })
}

/// The graph in a group, whatever the group was called when it was made, or the
/// one of that name that is in no group any more. Moved or trimmed since, it is
/// where its curve and its axes are now.
fn there(state: &State, group: &str, read: impl Fn(&str) -> Result<Vec<u8>>) -> Result<Option<There>> {
    let called = group.rsplit('/').next().unwrap_or_default();
    let mut found: Vec<(&crate::contract::Vector, &str, Asked)> = Vec::new();
    for l in &state.layers {
        let Layer::Vector(v) = l else { continue };
        let Some(name) = v.id.strip_suffix("-curve").filter(|_| !v.svg.is_empty()) else { continue };
        let here = v.staging.group.as_deref() == Some(group) || v.staging.group.is_none() && name == called;
        if let Some(asked) = if here { before(&read(&v.svg)?) } else { None } {
            found.push((v, name, asked));
        }
    }
    if found.len() > 1 {
        let names: Vec<String> = found.iter().map(|(_, name, _)| format!("{name:?}")).collect();
        return Err(invalid(format!("the group {group:?} has the graphs {} in it: give each a group of its own with set_layer", names.join(" and "))));
    }
    let Some((v, name, mut asked)) = found.pop() else { return Ok(None) };
    let curve = v.staging.start;
    let axes = state.layers.iter().find(|l| l.id().strip_suffix("-axes") == Some(name)).and_then(Layer::staging).map(|s| s.start);
    // Trimmed at its start, the axes and the curve may come together.
    let start = axes.filter(|a| *a <= curve).unwrap_or(curve.minus(Time::int(LEAD))?.max(Time::ZERO));
    asked.start = Some(start);
    asked.duration = v.staging.duration.map(|d| curve.plus(d)?.minus(start)).transpose()?;
    if let Some(f) = &mut asked.frame {
        (f.x, f.y) = (f.x + v.x, f.y + v.y);
    }
    Ok(Some(There { name: name.to_string(), group: v.staging.group.clone(), asked, lead: curve.minus(start)? }))
}

/// The graphs of a state, in paint order: those of the film, then those of each of its scenes. A graph is a group with a curve in it whose file says
/// what it was asked with, as [`there`] finds it. `read` gives the beginning of an SVG of the
/// project and the size of all of it. A file may be a stranger's: one that cannot be read, or
/// says nothing that is a formula, is a drawing like any other.
pub(crate) fn graphs(state: &State, mut read: impl FnMut(&str, usize) -> Option<(Vec<u8>, usize)>) -> Vec<Graph> {
    let (mut known, mut left) = (HashMap::new(), READ);
    let mut out = graphs_of(None, &state.layers, &mut known, &mut left, &mut read);
    for s in &state.sequences {
        out.extend(graphs_of(Some(&s.id), &s.layers, &mut known, &mut left, &mut read));
    }
    out
}

/// What the files say that were looked at already: the formula, the frame and what was left out of a graph, or that it is none.
type Told<'a> = HashMap<&'a str, Option<(String, Option<Frame>, Vec<&'static str>)>>;

fn graphs_of<'a>(sequence: Option<&str>, layers: &'a [Layer], known: &mut Told<'a>, left: &mut usize, read: &mut impl FnMut(&str, usize) -> Option<(Vec<u8>, usize)>) -> Vec<Graph> {
    let mut found: Vec<(&crate::contract::Vector, &str, &str, String, Option<Frame>, Vec<&'static str>)> = Vec::new();
    for l in layers {
        let Layer::Vector(v) = l else { continue };
        let (Some(name), Some(group)) = (v.id.strip_suffix("-curve"), v.staging.group.as_deref()) else { continue };
        if v.svg.is_empty() {
            continue;
        }
        let y = known.entry(&v.svg).or_insert_with(|| {
            let (head, all) = read(&v.svg, HEAD).filter(|_| *left > 0)?;
            *left = left.saturating_sub(all);
            let asked = before(&head)?;
            let without = asked.without();
            Some((told(&asked.y?)?, asked.frame, without))
        });
        if let Some((y, frame, without)) = y {
            found.push((v, name, group, y.clone(), *frame, without.clone()));
        }
    }
    if found.is_empty() {
        return Vec::new();
    }
    let mut within: HashMap<&str, Vec<&Layer>> = HashMap::new();
    for l in layers {
        if let Some(group) = l.staging().and_then(|s| s.group.as_deref()) {
            within.entry(group).or_default().push(l);
        }
    }
    let of = |(curve, name, group, y, frame, without): (&crate::contract::Vector, &str, &str, String, Option<Frame>, Vec<&'static str>)| {
        let all = || within.get(group).into_iter().flatten().filter(|l| own(l.id(), name, &without));
        let axes = all().find_map(|l| if let Layer::Vector(v) = l { Some(v).filter(|v| v.id.ends_with("-axes")) } else { None });
        let frame = frame.and_then(|f| lies(f, curve, axes));
        let mut g = Graph { sequence: sequence.map(str::to_string), group: group.into(), y, frame, axes: None, curves: Vec::new(), points: Vec::new(), values: Vec::new(), formulas: Vec::new(), numbers: Vec::new() };
        for id in all().map(|l| l.id()) {
            match &id[name.len() + 1..] {
                "axes" => g.axes = Some(id.to_string()),
                "curve" => g.curves.push(id.to_string()),
                "point" => g.points.push(id.to_string()),
                "value" => g.values.push(id.to_string()),
                "formula" => g.formulas.push(id.to_string()),
                _ => g.numbers.push(id.to_string()),
            }
        }
        g
    };
    found.into_iter().map(of).collect()
}

/// Where the frame a graph was asked with is now that its layers were moved. `None`: its axes and
/// its curve do not lie together, or one of them has a size or a way of its own.
fn lies(f: Frame, curve: &crate::contract::Vector, axes: Option<&crate::contract::Vector>) -> Option<Frame> {
    let still = |v: &crate::contract::Vector| v.scale == 1.0 && !v.staging.keyframes.iter().any(|l| matches!(l.property, Animated::Position | Animated::Scale | Animated::Rotation));
    let together = axes.is_none_or(|a| still(a) && (a.x - curve.x).abs() < 1.0e-6 && (a.y - curve.y).abs() < 1.0e-6);
    let now = Frame { x: f.x + curve.x, y: f.y + curve.y, ..f };
    // What the file says may be a stranger's.
    let fine = [now.x, now.y].iter().all(|v| v.is_finite() && v.abs() <= 1.0e6) && [f.width, f.height].iter().all(|v| (20.0..=1.0e5).contains(v));
    (still(curve) && together && fine).then_some(now)
}

/// A formula as it is told: one that can be read, on one line and not too long.
fn told(y: &str) -> Option<String> {
    formula(y).ok()?;
    let y = y.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(if y.chars().count() > TOLD { format!("{}…", y.chars().take(TOLD - 1).collect::<String>()) } else { y })
}

/// A time a key may have: exact, or to the thousandth where that is too fine.
fn fine(t: Time) -> Result<Time> {
    if t.den() <= 1_000_000 { Ok(t) } else { Time::int((t.as_f64() * 1000.0).round() as i64).over(Time::int(1000)) }
}

/// The ops that make the graph in `group` as `asked`. `read` gives the bytes of an SVG of the
/// project, `embed` puts one into it. The ops with a font name it as a person does.
pub(crate) fn steps(state: &State, group: &str, asked: &Asked, index: Option<usize>, read: impl Fn(&str) -> Result<Vec<u8>>, embed: impl Fn(&str) -> Result<String>) -> Result<Vec<Op>> {
    let Some(timeline) = &state.timeline else {
        return Err(invalid("a graph that draws itself needs a timeline, and this project has none. Create the project with frame_rate"));
    };
    let (canvas_w, canvas_h) = (state.canvas.width as f64, state.canvas.height as f64);
    let default = Frame { x: 0.14 * canvas_w, y: 0.24 * canvas_h, width: 0.70 * canvas_w, height: 0.58 * canvas_h };
    let was = there(state, group, read)?;
    let name = match &was {
        Some(t) => t.name.clone(),
        None => group.rsplit('/').next().unwrap_or_default().to_string(),
    };
    if name.is_empty() || name.len() > 40 || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err(invalid(format!("the graph {group:?} needs a group whose name is 1 to 40 of a-z A-Z 0-9 - _: its layers are called after it")));
    }
    let named = |what: &str| format!("{name}-{what}");
    // Made in the time it has, unless another start is asked for.
    let lead = was.as_ref().filter(|_| asked.start.is_none()).map_or(Time::int(LEAD), |t| t.lead);
    let (known, was_in) = (was.is_some(), was.as_ref().and_then(|t| t.group.clone()));
    let old = was.map(|t| t.asked).unwrap_or_default();
    let off = old.without();
    let mut now = Asked {
        y: asked.y.clone().or(old.y),
        x: asked.x.clone().or(old.x),
        range: asked.range.clone().or(old.range),
        frame: asked.frame.or(old.frame),
        start: asked.start.or(old.start),
        draw: asked.draw.or(old.draw),
        duration: asked.duration.or(old.duration),
        color: asked.color.clone().or(old.color),
        ink: asked.ink.clone().or(old.ink),
        formula: asked.formula.or(old.formula),
        point: asked.point.or(old.point),
        value: asked.value.or(old.value),
    };
    let text = now.y.clone().ok_or_else(|| invalid(format!("there is no graph {group:?} yet: a new one needs y, a formula such as \"sin(x)\"")))?;
    let f = formula(&text)?;
    // How large letters and lines are: by the shorter side, as a person sees it.
    let unit = canvas_w.min(canvas_h) / 1080.0;
    let small = now.frame.is_none();
    let at = now.frame.unwrap_or(default);
    // Kept with the graph: another canvas has another middle.
    now.frame = Some(at);
    if ![at.x, at.y, at.width, at.height].iter().all(|v| v.is_finite() && v.abs() <= 1.0e5) || at.width < 20.0 || at.height < 20.0 {
        return Err(invalid(if small { "the canvas is too small for a graph" } else { "frame needs x, y, width and height in canvas pixels, 20 wide and high at least" }));
    }
    let of_pi = now.x.as_ref().is_none_or(|x| x.iter().any(|a| matches!(a, Amount::Formula(t) if t.contains("pi"))));
    let (from, to) = now.x.as_ref().map_or(Ok((0.0, 2.0 * std::f64::consts::PI)), |x| span("x", x))?;
    let (low, high) = now.range.as_ref().map_or_else(|| reach(&f, from, to, &text), |r| span("range", r))?;
    let to_x = |x: f64| at.x + (x - from) / (to - from) * at.width;
    let to_y = |y: f64| at.y + at.height - (y - low) / (high - low) * at.height;

    let color = |given: &Option<String>, or: &str| match given {
        Some(c) if crate::state::parse_color(c).is_none() => Err(invalid(format!("{c:?} is no colour: write #rrggbb"))),
        Some(c) => Ok(c.clone()),
        None => Ok(or.to_string()),
    };
    let (line, ink) = (color(&now.color, "#4cc9f0")?, color(&now.ink, "#ffffff")?);
    let start = now.start.unwrap_or(Time::ZERO);
    if let Some(d) = now.duration.filter(|d| *d <= lead) {
        return Err(invalid(format!("the axes take the first {lead} s, so a duration of {d} s leaves nothing for the curve")));
    }
    // Not longer than the graph is there, unless that was asked for.
    let room = now.duration.map(|d| d.minus(lead)).transpose()?;
    let draw = now.draw.unwrap_or_else(|| room.map_or(Time::int(5), |r| r.min(Time::int(5))));
    if !draw.is_positive() || draw > Time::int(3600) || start.is_negative() {
        return Err(invalid("draw is how many seconds the curve takes, more than 0 and at most 3600, and start is 0 or later"));
    }
    if asked.draw.is_some() || asked.duration.is_some() {
        if let Some(r) = room.filter(|r| *r < draw) {
            return Err(invalid(format!("the curve takes {draw} s, and after the axes the graph is there for {r} s: give a shorter draw or a longer duration")));
        }
    }

    // ---- the axes, each where the other is 0 when that shows
    let (axis_x, axis_y) = (to_y(0f64.clamp(low, high)), to_x(0f64.clamp(from, to)));
    let (tick, arrow, past) = (8.0 * unit, 13.0 * unit, 34.0 * unit);
    let (left, right, top, bottom) = (at.x, at.x + at.width, at.y, at.y + at.height);
    let ticks_x = fitting(from, to, of_pi, at.width, 18.0 * unit);
    let ticks_y = ticks(low, high, false, (at.height / (60.0 * unit)).floor().clamp(1.0, 5.0));
    let file = |inner: &str| format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {canvas_w} {canvas_h}\">{inner}</svg>\n");
    let grid: String = ticks_y.iter().filter(|t| (to_y(t.0) - axis_x).abs() > 1.0).map(|t| format!("M{} {}H{}", px(left), px(to_y(t.0)), px(right))).collect();
    let mut marks = String::new();
    ticks_x.iter().map(|t| px(to_x(t.0))).filter(|x| (x - axis_y).abs() > 1.0).for_each(|x| marks += &format!("M{x} {}V{}", px(axis_x - tick), px(axis_x + tick)));
    ticks_y.iter().map(|t| px(to_y(t.0))).filter(|y| (y - axis_x).abs() > 1.0).for_each(|y| marks += &format!("M{} {y}H{}", px(axis_y - tick), px(axis_y + tick)));
    let arrows = format!(
        "M{0} {1}L{2} {3}L{0} {4}M{5} {6}L{7} {8}L{9} {6}",
        px(right + past - arrow), px(axis_x - arrow), px(right + past), px(axis_x), px(axis_x + arrow), px(axis_y - arrow), px(top - past + arrow), px(axis_y), px(top - past), px(axis_y + arrow)
    );
    let stroke = |id: &str, d: &str, w: f64, more: &str| if d.is_empty() { String::new() } else { format!("<path id=\"{id}\" d=\"{d}\" fill=\"none\" stroke=\"{ink}\" stroke-width=\"{}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"{more}/>", px(w * unit).max(0.01)) };
    let axes = file(&format!(
        "{}{}{}{}{}",
        stroke("grid", &grid, 2.0, " stroke-opacity=\"0.18\""),
        stroke("x", &format!("M{} {}H{}", px(left), px(axis_x), px(right + past)), 4.0, ""),
        stroke("y", &format!("M{} {}V{}", px(axis_y), px(bottom), px(top - past)), 4.0, ""),
        stroke("marks", &marks, 4.0, ""),
        stroke("arrows", &arrows, 4.0, "")
    ));

    // ---- the curve
    let mut curve = Curve { f: &f, x: (from, to), y: (low, high), frame: at, near: 0.3 * unit.max(1.0), work: 0, pieces: Vec::new(), open: false, points: 0 };
    curve.draw()?;
    let length = curve.pieces.last().and_then(|p| p.last()).map_or(0.0, |d| d.gone);
    if length <= 0.0 {
        return Err(invalid(format!("nothing of {text:?} shows from {low} to {high}: give another range")));
    }
    let d: String = curve.pieces.iter().flat_map(|p| p.iter().enumerate().map(|(i, d)| format!("{}{} {}", if i == 0 { 'M' } else { 'L' }, d.at.0, d.at.1))).collect();
    let words = serde_json::to_string(&now).expect("it serialises").replace('&', "&amp;").replace('<', "&lt;");
    let without = now.without();
    let less = if without.is_empty() { String::new() } else { format!("{WITHOUT}{}{SHUT}", without.join(" ")) };
    let drawing = file(&format!("{OPEN}{words}{SHUT}{less}<path id=\"line\" d=\"{d}\" fill=\"none\" stroke=\"{line}\" stroke-width=\"{}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>", px(8.0 * unit).max(0.01)));

    // ---- the keys, one for each frame: the point goes evenly to the right, and the curve is drawn as far as it is
    let from_curve = start.plus(lead)?;
    let rate = timeline.frame_rate;
    let first = from_curve.times(rate)?.floor() + 1;
    let last = from_curve.plus(draw)?.times(rate)?.ceil();
    let every = ((last - first + KEYS - 1) / KEYS).max(1);
    let mut times = vec![Time::ZERO];
    for k in (first..last).step_by(every as usize) {
        let t = fine(Time::int(k).over(rate)?.minus(from_curve)?)?;
        if t > times[times.len() - 1] && t < draw {
            times.push(t);
        }
    }
    let end = fine(draw)?;
    times.retain(|t| *t < end);
    times.push(end);
    // As fine as the axis is, two decimals at least.
    let decimals = (2.0 - ((high - low) / 2.0).log10().floor()).clamp(2.0, crate::telling::MAX_DECIMALS as f64) as usize;
    let zero = 0.5 * 10f64.powi(-(decimals as i32));
    let (mut drawn, mut places, mut values, mut seen) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut there: Option<bool> = None;
    for (i, t) in times.iter().enumerate() {
        let x = if i + 1 == times.len() { to } else { from + (to - from) * (t.as_f64() / draw.as_f64()) };
        let (tip, gone) = curve.tip(x);
        drawn.push(json!({ "at": t, "value": (gone / length).clamp(0.0, 1.0) }));
        if let Some((px_, py)) = tip {
            // On the way through a gap it stays where it is until it is seen again.
            let ease = if there == Some(false) { "hold" } else { "linear" };
            places.push((*t, (px_, py), ease));
            let v = f.at(x);
            let v = if v.is_finite() { v.clamp(low, high) } else { low + (bottom - py) / at.height * (high - low) };
            values.push(json!({ "at": t, "value": if v.abs() < zero { 0.0 } else { v }, "ease": ease }));
        }
        if there != Some(tip.is_some()) {
            there = Some(tip.is_some());
            seen.push(json!({ "at": t, "value": tip.is_some() as i64, "ease": "hold" }));
        }
    }
    if places.is_empty() {
        // It shows between two frames only: then where it begins.
        let p = curve.pieces[0][0];
        places.push((Time::ZERO, p.at, "linear"));
        values.push(json!({ "at": 0, "value": f.at(p.x).clamp(low, high) }));
    }

    // ---- the ops
    let radius = 14.0 * unit;
    let dot = format!("M{r} 0A{r} {r} 0 1 1 -{r} 0A{r} {r} 0 1 1 {r} 0Z", r = px(radius).max(0.01));
    let label = |id: String, words: &str, size: f64, x: f64, y: f64, align: &str, color: &str, weight: u32| json!({ "op": "add_text", "id": id, "text": words, "font": format!("DM Sans {weight}"), "fallback": [format!("Noto Sans {weight}")], "size_px": px(size * unit).max(1.0), "x": px(x), "y": px(y), "align": align, "color": color, "group": group, "start": start, "duration": now.duration });
    let fade = |id: String| json!({ "op": "set_keyframes", "layer": id, "property": "opacity", "keys": [{ "at": "1/2", "value": 0 }, { "at": 1, "value": 1 }] });
    let keys = |dx: f64, dy: f64| places.iter().map(|(t, (x, y), ease)| json!({ "at": t, "value": { "x": px(x + dx), "y": px(y + dy) }, "ease": ease })).collect::<Vec<Value>>();
    // Each layer with what is set on it.
    let mut out: Vec<Vec<Value>> = Vec::new();
    out.push(vec![json!({ "op": "add_vector", "id": named("axes"), "svg": embed(&axes)?, "group": group, "start": start, "duration": now.duration, "motion": { "trim": { "base": 0, "tracks": [{ "amount": 1, "start": 0, "duration": "4/5", "ease": { "out": 3 } }] } } })]);
    let below = |y: f64| y + tick + 40.0 * unit;
    for (n, (v, words)) in ticks_x.iter().enumerate() {
        // Where the axes cross, the label steps aside.
        let crossing = (to_x(*v) - axis_y).abs() < 1.0;
        let (x, align) = if crossing { (axis_y - tick - 8.0 * unit, "right") } else { (to_x(*v), "center") };
        // The curve goes through there: under all of it is always free.
        let y = if axis_x < bottom - 1.0 && !crossing { bottom } else { axis_x };
        let id = named(&format!("x{n}"));
        out.push(vec![label(id.clone(), words, 32.0, x, below(y), align, &ink, 500), fade(id)]);
    }
    let nothing = (high - low) * 1.0e-9;
    for (n, (v, words)) in ticks_y.iter().enumerate() {
        // The 0 where they cross is there already.
        if v.abs() <= nothing && from <= 0.0 && to >= 0.0 {
            continue;
        }
        let x = if axis_y > left + 1.0 { left } else { axis_y };
        let id = named(&format!("y{n}"));
        out.push(vec![label(id.clone(), words, 32.0, x - tick - 12.0 * unit, to_y(*v) + 11.0 * unit, "right", &ink, 500), fade(id)]);
    }
    out.push(vec![
        json!({ "op": "add_vector", "id": named("curve"), "svg": embed(&drawing)?, "group": group, "start": from_curve, "duration": room }),
        json!({ "op": "set_keyframes", "layer": named("curve"), "part": "line", "property": "trim", "keys": drawn }),
    ]);
    let title = format!("y = {}", f.written());
    // One too long for a line of the canvas is written smaller, and one nobody could read is cut.
    let room_for = |size: f64| (1.7 * 0.9 * canvas_w / unit / size).floor() as usize;
    let most = room_for(16.0).clamp(12, 160);
    let title = if title.chars().count() > most { format!("{}…", title.chars().take(most - 1).collect::<String>()) } else { title };
    let size = 72.0_f64.min(1.7 * 0.9 * canvas_w / unit / title.chars().count() as f64).max(16.0);
    let middle = ((left + right) / 2.0).clamp(0.05 * canvas_w, 0.95 * canvas_w);
    out.push(vec![label(named("formula"), &title, size, middle, (top - past - 40.0 * unit).max(80.0 * unit), "center", &line, 700), fade(named("formula"))]);
    let hides = seen.len() > 1 || seen.first().is_some_and(|s| s["value"] == 0);
    let hidden = |what: &str| if hides { vec![json!({ "op": "set_keyframes", "layer": named(what), "property": "opacity", "keys": seen })] } else { Vec::new() };
    // A path's place is its top left corner.
    let mut point = vec![
        json!({ "op": "add_vector", "id": named("point"), "path": dot, "fill": "#ff5a36", "group": group, "start": from_curve, "duration": room }),
        json!({ "op": "set_keyframes", "layer": named("point"), "property": "position", "keys": keys(-radius, -radius) }),
    ];
    point.extend(hidden("point"));
    out.push(point);
    let mut value = label(named("value"), "y = {number}", 40.0, places[0].1.0, places[0].1.1, "left", &ink, 700);
    value["number"] = json!({ "decimals": decimals });
    (value["start"], value["duration"]) = (json!(from_curve), json!(room));
    let mut value = vec![
        value,
        json!({ "op": "set_keyframes", "layer": named("value"), "property": "position", "keys": keys(26.0 * unit, -22.0 * unit) }),
        json!({ "op": "set_keyframes", "layer": named("value"), "property": "number", "keys": values }),
    ];
    value.extend(hidden("value"));
    out.push(value);
    out.retain(|o| !without.iter().any(|what| o[0]["id"] == named(what).as_str()));

    // ---- in the place of what was there, layer by layer: what lies between them stays between them
    let new: Vec<String> = out.iter().map(|o| o[0]["id"].as_str().unwrap_or_default().to_string()).collect();
    let mine = |l: &Layer| known && own(l.id(), &name, &off);
    if let Some(taken) = state.layers.iter().find(|l| new.iter().any(|id| id == l.id()) && !mine(l)) {
        return Err(invalid(format!("there is a layer {:?} that is not of the graph {group:?}: give the graph another group", taken.id())));
    }
    let gone: Vec<&Layer> = state.layers.iter().filter(|l| mine(l)).collect();
    let mut order: Vec<&str> = state.layers.iter().map(|l| l.id()).filter(|id| new.iter().any(|n| n == id) || !gone.iter().any(|g| g.id() == *id)).collect();
    if let Some(index) = index {
        // All of it goes there, and lies together.
        order.retain(|id| !new.iter().any(|n| n == id));
        if index > order.len() {
            return Err(invalid(format!("index {index} is past the top of {} other layers", order.len())));
        }
    }
    let mut after = index.unwrap_or(state.layers.iter().position(mine).map_or(order.len(), |i| state.layers[..i].iter().filter(|l| order.contains(&l.id())).count()));
    // One that the graph was without until now comes right over the curve, as it lies in a new one.
    let back = |id: &str| off.iter().any(|what| id == named(what));
    let right_over = |order: &[&str], id: &str| {
        // The graph's own: somebody else's layer may be called like a part it is without.
        let at = |what: &str| order.iter().position(|o| *o == named(what) && new.iter().any(|n| n == o));
        let curve = at("curve")? + 1;
        let formula = at("formula").filter(|f| *f == curve).map_or(curve, |f| f + 1);
        let point = at("point").filter(|p| *p >= curve).map_or(formula, |p| p + 1);
        Some(if id == named("formula") { curve } else if id == named("value") { point } else { formula })
    };
    for id in &new {
        after = match order.iter().position(|o| o == id) {
            Some(i) => i + 1,
            None if index.is_none() && back(id) => {
                let i = right_over(&order, id).unwrap_or(after);
                order.insert(i, id);
                i + 1
            }
            None => {
                order.insert(after, id);
                after + 1
            }
        };
    }
    let mut ops: Vec<Op> = gone.iter().map(|l| Op::RemoveLayer { id: l.id().to_string() }).collect();
    for (index, id) in order.iter().enumerate() {
        let Some(n) = new.iter().position(|o| o == id) else { continue };
        let mut all = std::mem::take(&mut out[n]);
        all[0]["index"] = json!(index);
        // How it was shown is the person's: hidden, under a track, mixed with what is below, in
        // another group, hanging on a moment. A label there was none of goes by the axes.
        // One the graph was without looks as the curve does, and hangs on what began with it.
        let was = |what: &str| gone.iter().find(|l| l.id() == named(what)).and_then(|l| l.staging());
        let same = gone.iter().find(|l| l.id() == *id).and_then(|l| l.staging());
        let looks = same.or_else(|| was(if back(id) { "curve" } else { "axes" }));
        let hangs = same.or_else(|| if back(id) { was(if *id == named("formula") { "axes" } else { "curve" }) } else { None });
        if let Some(s) = hangs.or(looks) {
            let told = |s: &crate::staging::Staging| serde_json::to_value(s).map_err(|e| Error::new(Code::Corrupt, e.to_string()));
            let (look, v) = (looks.map(told).transpose()?.unwrap_or_default(), told(s)?);
            let hung = [("start_on", asked.start.is_none()), ("end_on", asked.duration.is_none())].into_iter().filter(|(_, left)| hangs.is_some() && *left).map(|(on, _)| on);
            let of = |v: &Value, k: &str| Some((k.to_string(), v.get(k)?.clone()));
            let mut kept: serde_json::Map<String, Value> = ["hidden", "below_track", "blend"].into_iter().filter_map(|k| of(&look, k)).chain(hung.filter_map(|k| of(&v, k))).collect();
            // An end that came to lie before the start is no end for a layer that is new.
            if let Some(tie) = s.end_on.as_ref().filter(|_| same.is_none()) {
                let from = serde_json::from_value(all[0]["start"].clone()).unwrap_or(s.start);
                if crate::moments::lasts(state, tie, from)?.is_none() {
                    kept.remove("end_on");
                }
            }
            if let Some(other) = s.group.as_ref().filter(|g| same.is_some() && Some(*g) != was_in.as_ref() && *g != group) {
                kept.insert("group".into(), json!(other));
            }
            // As long as this one is, where its end hangs on a moment that came before its start.
            // With another start it ends where it did.
            if let (true, Some(d)) = (kept.contains_key("end_on"), s.duration) {
                let from = asked.start.and_then(|_| serde_json::from_value::<Time>(all[0]["start"].clone()).ok()).unwrap_or(s.start);
                let stays = s.start.plus(d)?.minus(from)?;
                kept.insert("duration".into(), json!(if stays.is_positive() { stays } else { d }));
            }
            if !kept.is_empty() {
                let mut op = json!({ "op": "set_layer", "layer": id });
                op.as_object_mut().expect("an object").extend(kept);
                all.push(op);
            }
        }
        for o in all {
            ops.push(serde_json::from_value(o.clone()).map_err(|e| Error::new(Code::Corrupt, format!("a graph made an op that is none: {e}: {o}")))?);
        }
    }
    Ok(ops)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_are_read_as_people_write_them() {
        let at = |t: &str, x: f64| formula(t).unwrap_or_else(|e| panic!("{e}")).at(x);
        for (text, x, want) in [("2x", 3.0, 6.0), ("-x^2", 3.0, -9.0), ("2^-1", 0.0, 0.5), ("2^3^2", 0.0, 512.0), ("(x+1)(x-1)", 3.0, 8.0), ("1/2x", 4.0, 2.0), ("2 sin(x)^2", 1.0, 2.0 * 1f64.sin().powi(2)), ("sqrt(abs(x))", -16.0, 4.0), ("e^x", 0.0, 1.0), ("6/2-1", 0.0, 2.0), ("1e-3*x", 2.0, 0.002), ("2E3", 0.0, 2000.0), ("2e", 0.0, 2.0 * std::f64::consts::E), ("2e+x", 1.0, 2.0 * std::f64::consts::E + 1.0), ("2e^x", 0.0, 2.0)] {
            assert!((at(text, x) - want).abs() < 1.0e-12, "{text}: {}", at(text, x));
        }
        for wrong in ["", "sin x", "2+", "(x", "y", "x)", "1..2", "sin", "x$", "π", "2é", "x + 日本", "xe5x("] {
            assert!(formula(wrong).is_err(), "{wrong}");
        }
        assert!(formula(&"(".repeat(400)).is_err() && formula(&"2^".repeat(240)).is_err() && formula(&"-".repeat(400)).is_err());
    }

    #[test]
    fn a_formula_is_written_as_what_it_is() {
        for (text, want) in [
            ("sin(2*x)", "sin(2x)"),
            ("-x^2+3*x-1", "−x² + 3x − 1"),
            ("e^x", "e^x"),
            ("2^x", "2^x"),
            ("x^-1", "x⁻¹"),
            ("e^(-x^2)", "e^(−x²)"),
            ("2^3^2", "2^(3²)"),
            ("2*3*x", "2 · 3 · x"),
            ("1/(2x)*(x+1)", "1/(2x) · (x + 1)"),
            ("x/(x+1)*(x-1)", "x/(x + 1) · (x − 1)"),
            ("sqrt(x)^2", "(√x)²"),
            ("sqrt(x+1)*(x-1)", "√(x + 1) · (x − 1)"),
            ("-2x+3", "−2x + 3"),
            ("3--2x", "3 − (−2x)"),
            ("2(x+1)(x-1)", "2(x + 1)(x − 1)"),
            ("2sqrt(x)", "2√x"),
            ("x^2*3", "x² · 3"),
            ("2*-x", "2(−x)"),
            ("100*exp(-x/3)", "100 exp(−x/3)"),
            ("x*sin(x)", "x · sin(x)"),
            ("2 pi x", "2πx"),
            ("(x+1)*(x-1)", "(x + 1)(x − 1)"),
            ("1/(2x)", "1/(2x)"),
            ("1/2x", "1/2 · x"),
            ("sin(x)/x", "sin(x)/x"),
            ("x-(x-1)", "x − (x − 1)"),
            ("sqrt(x)+sqrt(x+1)", "√x + √(x + 1)"),
            ("abs(x)", "|x|"),
            ("(x^2)^3", "(x²)³"),
            ("1e-3*x", "0.001x"),
        ] {
            assert_eq!(formula(text).unwrap().written(), want, "{text}");
        }
    }

    #[test]
    fn axes_have_round_numbers() {
        let words = |a, b, pi, most| ticks(a, b, pi, most).into_iter().map(|t| t.1).collect::<Vec<_>>().join(" ");
        let pi = std::f64::consts::PI;
        assert_eq!(words(0.0, 2.0 * pi, true, 8.0), "0 π/4 π/2 3π/4 π 5π/4 3π/2 7π/4 2π");
        assert_eq!(words(-pi, pi, true, 5.0), "−π −π/2 0 π/2 π");
        assert_eq!(words(-1.0, 1.0, false, 5.0), "−1.0 −0.5 0.0 0.5 1.0");
        assert_eq!(words(0.0, 100.0, false, 5.0), "0 20 40 60 80 100");
        assert_eq!(words(0.0, pi / 6.0, true, 8.0), "0.0 0.1 0.2 0.3 0.4 0.5");
        assert_eq!(words(0.0, 0.0002, false, 5.0), "0.00000 0.00005 0.00010 0.00015 0.00020");
        // Where there is little room there are few.
        assert!(fitting(0.0, 2.0 * pi, true, 300.0, 18.0).len() <= 5);
        assert!(fitting(0.0, 80_000.0, false, 750.0, 18.0).len() <= 6);
    }

    const BOX: Frame = Frame { x: 0.0, y: 0.0, width: 1344.0, height: 626.0 };

    fn curve(text: &str, x: (f64, f64), y: (f64, f64)) -> Vec<Vec<Dot>> {
        let f = formula(text).unwrap();
        let mut c = Curve { f: &f, x, y, frame: BOX, near: 0.3, work: 0, pieces: Vec::new(), open: false, points: 0 };
        c.draw().unwrap_or_else(|e| panic!("{text}: {e}"));
        c.pieces
    }

    #[test]
    fn a_curve_tears_at_poles_and_jumps_and_nowhere_else() {
        let pi = std::f64::consts::PI;
        for (text, x, y, pieces) in [
            ("1/x", (-3.0, 4.0), (-1000.0, 1000.0), 2),
            ("1/x", (-4.0, 4.0), (-5.0, 5.0), 2),
            ("tan(x)", (0.0, 3.0), (-1000.0, 1000.0), 2),
            ("tan(x)", (-pi, pi), (-3.0, 3.0), 3),
            ("x+abs(x)/x", (-3.0, 4.0), (-4.0, 6.0), 2),
            ("sqrt(x)", (-4.0, 4.0), (0.0, 2.0), 1),
            ("tanh(20*x)", (-100.0, 100.0), (-1.0, 1.0), 1),
            ("exp(-x^2)", (-1000.0, 1000.0), (0.0, 1.0), 1),
            ("sin(100*x)", (0.0, 2.0 * pi), (-1.0, 1.0), 1),
            ("x^9", (0.0, 10.0), (0.0, 1.0e9), 1),
            ("abs(sin(5*x))", (0.0, 6.0), (0.0, 1.0), 1),
            ("exp(100*x)", (0.0, 10.0), (0.0, 5.0), 1),
        ] {
            let c = curve(text, x, y);
            assert_eq!(c.len(), pieces, "{text}");
            for p in &c {
                assert!(p.windows(2).all(|w| w[0].at.0 <= w[1].at.0 && w[0].gone <= w[1].gone), "{text} goes to the right");
            }
        }
        // It goes to the edge it leaves the frame at, and to where it begins.
        let top = curve("exp(50*x)", (0.0, 10.0), (0.0, 5.0));
        assert!(top[0].last().unwrap().at.1 < 3.0, "{:?}", top[0].last());
        let root = curve("sqrt(x)", (-4.0, 4.0), (0.0, 2.0));
        assert!((root[0][0].at.0 - 672.0).abs() < 0.1 && root[0][0].at.1 > 620.0, "{:?}", root[0][0]);
        // One place without a value is no gap for the point.
        let f = formula("sin(x)/x").unwrap();
        let mut c = Curve { f: &f, x: (-20.0, 20.0), y: (-1.0, 1.0), frame: BOX, near: 0.3, work: 0, pieces: Vec::new(), open: false, points: 0 };
        c.draw().unwrap();
        assert!(c.tip(0.0).0.is_some_and(|p| p.1 < 1.0));
        // What nobody could see is not drawn at any price.
        let f = formula("sin(1000000*x)").unwrap();
        let mut c = Curve { f: &f, x: (0.0, 6.0), y: (-1.0, 1.0), frame: BOX, near: 0.3, work: 0, pieces: Vec::new(), open: false, points: 0 };
        assert!(c.draw().unwrap_err().message.contains("too often"));
    }

    #[test]
    fn a_graph_shows_what_there_is_and_asks_about_what_has_no_end() {
        let of = |text: &str, a: f64, b: f64| reach(&formula(text).unwrap(), a, b, text);
        assert_eq!(of("sin(x)", 0.0, 6.3).unwrap(), (-1.0, 1.0));
        assert_eq!(of("exp(-x^2)", -1000.0, 1000.0).unwrap(), (0.0, 1.0));
        assert_eq!(of("exp(-(x-5)^2)", 0.0, 3000.0).unwrap(), (0.0, 1.0));
        assert_eq!(of("1/(1+100*(x-3.3)^2)", 0.0, 1000.0).unwrap(), (0.0, 1.0));
        let (low, high) = of("0.00001*sin(x)", 0.0, 6.3).unwrap();
        assert!((low + 1.0e-5).abs() < 1.0e-12 && (high - 1.0e-5).abs() < 1.0e-12, "{low} {high}");
        let (low, high) = of("5000000+sin(x)", 0.0, 6.3).unwrap();
        assert!(high - low < 5.0, "{low} {high}");
        let (low, high) = of("7", 0.0, 1.0).unwrap();
        assert!(low < 7.0 && high > 7.0);
        let (low, high) = of("10^8", 0.0, 1.0).unwrap();
        assert!(low < 1.0e8 && high > 1.0e8);
        for (text, a, b) in [("1/x", -4.0, 4.0), ("1/x", -3.0, 4.1), ("1/(x-0.333333)", 0.0, 1.0), ("tan(x)", 0.0, 3.0), ("10^17", 0.0, 1.0), ("exp(50)", 0.0, 1.0), ("x+10^17", 0.0, 1.0), ("exp(x^3)", 0.0, 6.0)] {
            assert!(of(text, a, b).unwrap_err().message.contains("say with range"), "{text}");
        }
        assert!(span("x", &[Amount::Number(1.0), Amount::Number(1.0)]).is_err() && span("range", &[Amount::Number(f64::NAN), Amount::Number(1.0)]).is_err());
    }
}
