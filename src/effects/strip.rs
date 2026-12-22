//! The pictures of `effect_test`: one to try an effect on, and the sheet its
//! results are laid out on.

use super::file::{File, Input, Param};
use super::types::{EffectCell, EffectParams, ParamValue, Rgb};
use crate::contract::{Align, Title};
use crate::image::Rgba;
use crate::render::Raw;

/// Longest side of a small picture on the sheet.
const CELL: u32 = 384;
const GAP: u32 = 16;
const LABEL: u32 = 26;
const HEADING: u32 = 34;
const TOP: u32 = 76;
pub const PAPER: [u8; 3] = [23, 24, 27];
/// Most pictures in one row.
const COLUMNS: usize = 5;

/// A picture with what effects are hard on: a smooth sky, a light that is
/// nearly white, deep shadow, skin, strong colours, fine lines and one hard
/// edge. The same for every size, up to its pixels.
pub fn test_picture(width: u32, height: u32) -> Rgba {
    let mut data = Vec::with_capacity(width as usize * height as usize * 4);
    let mix = |a: [f64; 3], b: [f64; 3], t: f64| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0));
    for y in 0..height {
        for x in 0..width {
            let (u, v) = ((x as f64 + 0.5) / width as f64, (y as f64 + 0.5) / height as f64);
            let wide = width as f64 / height as f64;
            let mut c = mix([38.0, 66.0, 128.0], [236.0, 170.0, 122.0], v / 0.62);
            let sun = ((u - 0.72) * wide).hypot(v - 0.3);
            c = mix([255.0, 250.0, 235.0], c, (sun - 0.07) / 0.05);
            // Hills, in shadow.
            if v > 0.56 + 0.05 * (u * 9.0).sin() + 0.02 * (u * 23.0).sin() {
                c = mix([30.0, 38.0, 44.0], [6.0, 8.0, 12.0], (v - 0.56) / 0.4);
            }
            // A figure: skin over a red coat.
            let head = ((u - 0.3) * wide).hypot((v - 0.43) * 0.85);
            if head < 0.13 {
                c = mix([236.0, 190.0, 160.0], [150.0, 96.0, 74.0], ((u - 0.27) * wide + 0.06) / 0.2);
            } else if v > 0.56 && ((u - 0.3) * wide).abs() < 0.12 + (v - 0.56) * 0.35 {
                c = mix([190.0, 40.0, 44.0], [96.0, 16.0, 26.0], (v - 0.56) / 0.4);
            }
            if v > 0.84 && u > 0.5 {
                let bars = [
                    [235.0, 235.0, 235.0],
                    [230.0, 220.0, 20.0],
                    [20.0, 220.0, 225.0],
                    [20.0, 215.0, 30.0],
                    [225.0, 20.0, 215.0],
                    [225.0, 25.0, 20.0],
                    [20.0, 30.0, 220.0],
                    [10.0, 10.0, 10.0],
                ];
                c = bars[(((u - 0.5) * 16.0) as usize).min(7)];
            } else if v > 0.7 && u > 0.78 {
                // Lines from two pixels wide up.
                let period = 4 * (1 + ((u - 0.78) * 18.0) as u32);
                c = if x % period < period / 2 { [240.0; 3] } else { [16.0; 3] };
            }
            data.extend(c.map(|v| v.round().clamp(0.0, 255.0) as u8));
            data.push(255);
        }
    }
    Rgba { width, height, data }
}

/// One thing to draw: a set of values at one time.
pub struct Shot {
    pub row: String,
    pub label: String,
    pub params: EffectParams,
    /// Which of the pictures it draws on.
    pub picture: usize,
    pub time: f64,
}

fn shown(value: &ParamValue) -> String {
    let short = |v: f64| {
        let text = format!("{v:.3}");
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    match value {
        ParamValue::Toggle(on) => if *on { "on" } else { "off" }.into(),
        ParamValue::Number(v) => short(*v),
        ParamValue::Color(c) => c.to_string(),
        ParamValue::Choice(c) => c.clone(),
        ParamValue::Point { x, y } => format!("{}, {}", short(*x), short(*y)),
    }
}

/// The values a parameter is tried at: its ends and its default, or each
/// choice it has.
fn tried(p: &Param) -> Vec<(&'static str, ParamValue)> {
    match p {
        Param::Number { min, max, default, .. } => vec![
            ("low", ParamValue::Number(*min)),
            ("default", ParamValue::Number(*default)),
            ("high", ParamValue::Number(*max)),
        ],
        Param::Color { default, .. } => vec![
            ("black", ParamValue::Color(Rgb([0.0; 3]))),
            ("default", ParamValue::Color(*default)),
            ("white", ParamValue::Color(Rgb([255.0; 3]))),
        ],
        Param::Point { min, max, .. } => vec![
            ("low", ParamValue::Point { x: *min, y: *min }),
            ("default", p.default()),
            ("high", ParamValue::Point { x: *max, y: *max }),
        ],
        Param::Toggle { .. } => vec![("", ParamValue::Toggle(false)), ("", ParamValue::Toggle(true))],
        Param::Choice { choices, .. } => choices.iter().take(COLUMNS).map(|c| ("", ParamValue::Choice(c.clone()))).collect(),
    }
}

/// Everything to draw for an effect: its defaults, across time, and each
/// parameter from low to high. `moments` are the times of the pictures, and
/// the middle one is what does not go across time.
pub fn shots(file: &File, moments: &[f64]) -> Vec<Shot> {
    let defaults: EffectParams = file.manifest.params.iter().map(|p| (p.name().to_string(), p.default())).collect();
    let middle = moments.len() / 2;
    let mut out = vec![Shot {
        row: "defaults".into(),
        label: "after".into(),
        params: defaults.clone(),
        picture: middle,
        time: moments[middle],
    }];
    if moments.len() > 1 {
        out.extend(moments.iter().enumerate().map(|(i, t)| Shot {
            row: "time".into(),
            label: format!("{t:.2} s"),
            params: defaults.clone(),
            picture: i,
            time: *t,
        }));
    }
    for p in &file.manifest.params {
        for (at, value) in tried(p) {
            let label = format!("{at} {}", shown(&value)).trim().to_string();
            out.push(Shot {
                row: p.name().into(),
                label,
                params: EffectParams::from_iter(defaults.clone().into_iter().chain([(p.name().to_string(), value)])),
                picture: middle,
                time: moments[middle],
            });
        }
    }
    out
}

/// A result measured, and made small.
pub struct Seen {
    pub cell: EffectCell,
    pub small: Rgba,
    /// How much of what was see-through before no longer is, 0 to 1.
    pub filled: f64,
    /// A hash of every bit of the result.
    pub bits: [u8; 32],
}

pub fn bits(raw: &Raw) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(bytemuck::cast_slice(&raw.pixels)).into()
}

pub fn look_at(shot: &Shot, before: &Rgba, raw: &Raw) -> Seen {
    let (mut invalid, mut clipped, mut change) = (0u64, 0u64, 0.0f64);
    let mut drawn = Vec::with_capacity(before.data.len());
    let (mut empty, mut filled, mut endless) = (0u64, 0u64, 0u64);
    let (mut low, mut high) = ([1.0f32; 4], [0.0f32; 4]);
    for (px, was) in raw.pixels.iter().zip(before.data.chunks_exact(4)) {
        let spent = px[3] == super::check::SPENT;
        let px = if spent { &[1.0, 0.0, 1.0, 1.0] } else { px };
        endless += spent as u64;
        if px.iter().any(|v| !v.is_finite()) {
            invalid += 1;
        } else if px.iter().any(|v| !(-0.001..=1.001).contains(v)) {
            clipped += 1;
        }
        // What drawing makes of it: no number is 0, and the rest is cut off.
        let px = px.map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 });
        empty += (was[3] == 0) as u64;
        filled += (was[3] == 0 && px[3] > 0.95) as u64;
        for (i, v) in px.iter().enumerate() {
            low[i] = low[i].min(*v);
            high[i] = high[i].max(*v);
        }
        for i in 0..3 {
            change += ((px[i] * px[3] * 255.0) as f64 - was[i] as f64 * was[3] as f64 / 255.0).abs();
        }
        drawn.push(px);
    }
    let blank = high[3] < 0.004 || (0..3).all(|i| high[i] - low[i] < 0.004);
    let small = fitted(before.width, before.height, CELL, |x, y| drawn[y as usize * before.width as usize + x as usize]);
    let mean_change = (change / (raw.pixels.len().max(1) * 3) as f64 * 100.0).round() / 100.0;
    Seen {
        cell: EffectCell {
            row: shot.row.clone(),
            label: shot.label.clone(),
            mean_change,
            blank,
            invalid_pixels: invalid,
            endless_pixels: endless,
            clipped_pixels: clipped,
        },
        small,
        filled: filled as f64 / empty.max(1) as f64,
        bits: bits(raw),
    }
}

/// An opaque picture made to fit `side`.
pub fn reduced(picture: &Rgba, side: u32) -> Rgba {
    fitted(picture.width, picture.height, side, |x, y| {
        let i = (y as usize * picture.width as usize + x as usize) * 4;
        [0, 1, 2, 3].map(|c| picture.data[i + c] as f32 / 255.0)
    })
}

/// A picture made to fit `side`, each pixel the mean of those it covers, on
/// squares of grey where it is see-through.
fn fitted(width: u32, height: u32, side: u32, at: impl Fn(u32, u32) -> [f32; 4]) -> Rgba {
    let by = (side as f64 / width.max(height) as f64).min(1.0);
    let (w, h) = (((width as f64 * by).round() as u32).max(1), ((height as f64 * by).round() as u32).max(1));
    let mut data = Vec::with_capacity(w as usize * h as usize * 4);
    for y in 0..h {
        for x in 0..w {
            let span = |i: u32, small: u32, large: u32| {
                let from = (i as u64 * large as u64 / small as u64) as u32;
                from..(((i as u64 + 1) * large as u64 / small as u64) as u32).max(from + 1)
            };
            let square = if (x / 12 + y / 12) % 2 == 0 { 0.36f32 } else { 0.5 };
            let (mut sum, mut n) = ([0f32; 3], 0f32);
            for sy in span(y, h, height) {
                for sx in span(x, w, width) {
                    let px = at(sx, sy);
                    for i in 0..3 {
                        sum[i] += px[i] * px[3] + square * (1.0 - px[3]);
                    }
                    n += 1.0;
                }
            }
            data.extend(sum.map(|v| (v / n * 255.0).round().clamp(0.0, 255.0) as u8));
            data.push(255);
        }
    }
    Rgba { width: w, height: h, data }
}

/// The sheet without its words, and the words.
pub struct Sheet {
    pub paper: Rgba,
    pub words: Vec<Title>,
}

pub fn sheet(file: &File, before: &Rgba, seen: &[Seen]) -> Sheet {
    let m = &file.manifest;
    let before = reduced(before, CELL);
    let (cw, ch) = (before.width.max(200), before.height);
    // Rows in the order they were drawn, the picture before first of all.
    let mut rows: Vec<(String, Vec<(String, &Rgba)>)> = vec![("Before and after, at the defaults".into(), vec![("before".into(), &before)])];
    let mut held = "defaults".to_string();
    for s in seen {
        if s.cell.row != held {
            held = s.cell.row.clone();
            rows.push((heading(file, &held), Vec::new()));
        }
        let bad = if s.cell.invalid_pixels > 0 {
            " (invalid pixels)"
        } else if s.cell.blank {
            " (blank)"
        } else {
            ""
        };
        rows.last_mut().unwrap().1.push((format!("{}{bad}", s.cell.label), &s.small));
    }
    let columns = rows.iter().map(|r| r.1.len()).max().unwrap_or(1).max(3) as u32;
    let width = GAP + columns * (cw + GAP);
    let height = TOP + rows.len() as u32 * (HEADING + ch + LABEL + GAP);
    let mut paper = Rgba {
        width,
        height,
        data: [PAPER[0], PAPER[1], PAPER[2], 255].repeat(width as usize * height as usize),
    };
    let word = |text: String, size: f64, x: u32, y: u32, color: &str| Title {
        id: String::new(),
        text,
        font: String::new(),
        size_px: size,
        x: x as f64,
        y: y as f64,
        align: Align::Left,
        color: color.into(),
        opacity: 1.0,
        tracking_px: 0.0,
    };
    let fits = |text: String, size: f64| {
        let most = ((width - 2 * GAP) as f64 / (size * 0.52)) as usize;
        if text.chars().count() > most {
            text.chars().take(most.saturating_sub(3)).collect::<String>() + "..."
        } else {
            text
        }
    };
    let mut words = vec![
        word(format!("{} {}", m.name, m.version), 24.0, GAP, 34, "#f2f2f2"),
        word(fits(m.description.replace('\n', " "), 15.0), 15.0, GAP, 60, "#a9adb5"),
    ];
    for (r, (title, cells)) in rows.iter().enumerate() {
        let top = TOP + r as u32 * (HEADING + ch + LABEL + GAP);
        words.push(word(fits(title.clone(), 17.0), 17.0, GAP, top + 24, "#f2f2f2"));
        for (c, (label, picture)) in cells.iter().enumerate() {
            let left = GAP + c as u32 * (cw + GAP);
            for y in 0..picture.height {
                let from = (y * picture.width * 4) as usize;
                let to = (((top + HEADING + y) * width + left) * 4) as usize;
                let n = picture.width as usize * 4;
                paper.data[to..to + n].copy_from_slice(&picture.data[from..from + n]);
            }
            words.push(word(label.clone(), 15.0, left, top + HEADING + ch + 19, "#c9ccd2"));
        }
    }
    Sheet { paper, words }
}

fn heading(file: &File, row: &str) -> String {
    match file.manifest.param(row) {
        Some(Param::Number { label, unit, .. } | Param::Point { label, unit, .. }) => format!("{label}: {row}, {unit}"),
        Some(Param::Color { label, .. } | Param::Toggle { label, .. } | Param::Choice { label, .. }) => format!("{label}: {row}"),
        None => "Across time".into(),
    }
}

/// What a reader of the numbers should look at first.
pub fn warnings(file: &File, seen: &[Seen], order_independent: bool, ms: f64, software: bool) -> Vec<String> {
    let mut out = Vec::new();
    let named = |bad: &dyn Fn(&EffectCell) -> bool| -> Vec<String> {
        seen.iter()
            .filter(|s| bad(&s.cell))
            .map(|s| format!("{} {:?}", s.cell.row, s.cell.label))
            .collect()
    };
    let invalid = named(&|c| c.invalid_pixels > 0);
    if !invalid.is_empty() {
        out.push(format!(
            "pixels that are not numbers, drawn as 0, at {}: look for a division by 0, or pow or sqrt of a negative number",
            invalid.join(", ")
        ));
    }
    let endless = named(&|c| c.endless_pixels > 0);
    if !endless.is_empty() {
        out.push(format!("loops that did not end and were stopped, drawn magenta, at {}", endless.join(", ")));
    }
    let blank = named(&|c| c.blank);
    if !blank.is_empty() {
        out.push(format!("a blank picture at {}", blank.join(", ")));
    }
    if !order_independent {
        out.push("the same frame drawn twice differed: this effect cannot be relied on to render the same film twice".into());
    }
    if seen.first().is_some_and(|s| s.cell.mean_change == 0.0) {
        out.push("the defaults do not change the picture".into());
    }
    if seen.first().is_some_and(|s| s.filled > 0.5) {
        out.push("it paints where the layer is empty, and would cover the whole frame: return the alpha of sample(uv) there".into());
    }
    let same = |row: &str| {
        let mut of = seen.iter().filter(|s| s.cell.row == row).map(|s| s.bits);
        of.next().is_some_and(|first| of.all(|b| b == first))
    };
    for p in &file.manifest.params {
        if same(p.name()) {
            out.push(format!("{} changes nothing with the other params at their defaults", p.name()));
        }
    }
    if file.manifest.takes(Input::Time) && same("time") {
        out.push("inputs lists time, but the picture is the same at every time".into());
    }
    if !software && ms > 10.0 {
        out.push(format!("one 1080p frame takes {ms:.1} ms; Tomada's own effects stay under 10 ms a pass"));
    }
    out
}
