//! The caption track: its rules, the bundled font, how a cue is laid out on
//! the canvas, and sidecar files.

use std::collections::{hash_map::Entry, HashMap};

use unicode_segmentation::UnicodeSegmentation;

use crate::contract::{Align, AssetKind, CaptionBackground, CaptionPosition, CaptionStyle, Captions, Canvas, Code, Cue, CueStyle, Direction, Error, Result, Text, TextKind, Time, CAPTION_OUTLINE, CAPTION_SIZE, MAX_CUES, MAX_CUE_TEXT, MAX_CUE_TIME, State};
use crate::letters::Letters;
use crate::state::{parse_color, AssetCheck};
use crate::text::{Cmd, Shape, Xf};

const DM_SANS_400: &[u8] = include_bytes!("../assets/fonts/DMSans-400.ttf");
const DM_SANS_500: &[u8] = include_bytes!("../assets/fonts/DMSans-500.ttf");
const DM_SANS_600: &[u8] = include_bytes!("../assets/fonts/DMSans-600.ttf");
const DM_SANS_700: &[u8] = include_bytes!("../assets/fonts/DMSans-700.ttf");
const NOTO_SANS_400: &[u8] = include_bytes!("../assets/fonts/NotoSans-400.ttf");
const NOTO_SANS_500: &[u8] = include_bytes!("../assets/fonts/NotoSans-500.ttf");
const NOTO_SANS_600: &[u8] = include_bytes!("../assets/fonts/NotoSans-600.ttf");
const NOTO_SANS_700: &[u8] = include_bytes!("../assets/fonts/NotoSans-700.ttf");

/// The bundled fonts at a weight the rules allow, in fallback order: DM
/// Sans, then Noto Sans for the Greek, Cyrillic and Vietnamese it lacks.
pub fn bundled(weight: u16) -> [&'static [u8]; 2] {
    match weight {
        400 => [DM_SANS_400, NOTO_SANS_400],
        500 => [DM_SANS_500, NOTO_SANS_500],
        700 => [DM_SANS_700, NOTO_SANS_700],
        _ => [DM_SANS_600, NOTO_SANS_600],
    }
}

/// The name of a font or of its file without what may be written either way.
pub(crate) fn plain_name(name: &str) -> String {
    let plain: String = name.chars().filter(|c| !matches!(c, ' ' | '-' | '_')).flat_map(char::to_lowercase).collect();
    plain.strip_suffix(".ttf").or_else(|| plain.strip_suffix(".otf")).unwrap_or(&plain).to_string()
}

/// The family and the weight in the name of a font or of its file, however it
/// is written: "DM Sans Bold", "dm-sans 700" and "DMSans-700.ttf" are one.
pub(crate) fn font_name(name: &str) -> (String, Option<u16>) {
    let plain = plain_name(name);
    // Those that end in another come before it.
    const WORDS: [(&str, u16); 14] = [
        ("extralight", 200),
        ("ultralight", 200),
        ("semibold", 600),
        ("demibold", 600),
        ("extrabold", 800),
        ("ultrabold", 800),
        ("thin", 100),
        ("light", 300),
        ("regular", 400),
        ("normal", 400),
        ("medium", 500),
        ("bold", 700),
        ("black", 900),
        ("heavy", 900),
    ];
    let numbers = (1..=9).map(|n| (format!("{n}00"), n * 100));
    let words = WORDS.iter().map(|(word, weight)| (word.to_string(), *weight));
    let found = words.chain(numbers).find_map(|(word, weight)| Some((plain.strip_suffix(word.as_str()).filter(|f| !f.is_empty())?.to_string(), weight)));
    found.map_or_else(|| (plain.clone(), None), |(family, weight)| (family, Some(weight)))
}

/// What to say of the bundled fonts where a font was not found.
pub const BUNDLED: &str = "Bundled fonts need no file: add_text, and asset_import with kind font, take \"DM Sans\" or \"Noto Sans\" by name, with a weight of 400, 500, 600 or 700, such as \"DM Sans 700\"";

/// A bundled font by the name `asset_import` takes: "DM Sans" or "Noto Sans", with a weight (400, 500, 600 or 700)
/// or without, which is 600. Capitals, spaces and hyphens do not matter, and a weight may be a word: "dm sans",
/// "DMSans-700" and "DM Sans Bold" are names too.
/// Its file name and bytes.
pub fn bundled_named(name: &str) -> Option<(String, &'static [u8])> {
    // With an ending it is a file, and that one is read.
    let (family, weight) = font_name(name);
    let noto = match family.as_str() {
        _ if name.contains('.') => return None,
        "dmsans" => false,
        "notosans" => true,
        _ => return None,
    };
    let weight = weight.unwrap_or(600);
    if !(400..=700).contains(&weight) {
        return None;
    }
    let [dm, other] = bundled(weight);
    Some(if noto { (format!("NotoSans-{weight}.ttf"), other) } else { (format!("DMSans-{weight}.ttf"), dm) })
}

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

/// A cue's style: its own fields over the track's.
pub fn style_of(track: &CaptionStyle, cue: &Cue) -> CaptionStyle {
    cue.style.as_ref().map_or_else(|| track.clone(), |own| track.under(own))
}

/// How the spoken word shows, when it does.
pub fn look(style: &CaptionStyle) -> Option<crate::contract::CaptionLook> {
    style.look.filter(|l| *l != crate::contract::CaptionLook::None)
}

/// The imported fonts a cue is drawn with, in fallback order: its own font,
/// then the track's. The bundled fonts follow them.
pub fn fonts_of(track: &CaptionStyle, cue: &Cue) -> Vec<String> {
    let own = cue.style.as_ref().and_then(|s| s.font.clone());
    let mut fonts: Vec<String> = own.into_iter().collect();
    if let Some(f) = track.font.as_ref().filter(|f| !fonts.contains(f)) {
        fonts.push(f.clone());
    }
    fonts
}

fn valid_weight(w: u16) -> Result<()> {
    if ![400, 500, 600, 700].contains(&w) {
        return Err(invalid(format!("a caption weight is 400, 500, 600 or 700; {w} is not")));
    }
    Ok(())
}

fn valid_size(s: f64) -> Result<()> {
    if !s.is_finite() || s < CAPTION_SIZE.0 || s > CAPTION_SIZE.1 {
        return Err(invalid(format!("a caption size is {} to {} pixels; {s} is not", CAPTION_SIZE.0, CAPTION_SIZE.1)));
    }
    Ok(())
}

fn valid_looks(color: &Option<String>, outline_color: &Option<String>, outline_width: Option<f64>, highlight: &Option<String>, position: Option<CaptionPosition>) -> Result<()> {
    if let Some(CaptionPosition::At(p)) = position.filter(|p| matches!(p, CaptionPosition::At(p) if ![p.x, p.y].iter().all(|v| v.is_finite() && v.abs() <= 1.0e6))) {
        return Err(invalid(format!("a caption's position is bottom, middle, top or its middle in canvas pixels; {}, {} is not on any canvas", p.x, p.y)));
    }
    for (field, given) in [("color", color), ("outline_color", outline_color), ("highlight", highlight)] {
        if let Some(c) = given.as_ref().filter(|c| parse_color(c).is_none()) {
            return Err(invalid(format!("a caption's {field} is #rrggbb, such as #ffd400; {c:?} is not")));
        }
    }
    let (least, most) = CAPTION_OUTLINE;
    if let Some(w) = outline_width.filter(|w| !(least..=most).contains(w)) {
        return Err(invalid(format!("a caption's outline_width is {least} to {most} pixels, 0 for none; {w} is not")));
    }
    Ok(())
}

fn valid_cue_style(s: &CueStyle) -> Result<()> {
    s.weight.map(valid_weight).transpose()?;
    s.size.map(valid_size).transpose()?;
    valid_looks(&s.color, &s.outline_color, s.outline_width, &s.highlight, s.position)?;
    if *s == CueStyle::default() {
        return Err(invalid("a cue's own style with no fields is no style; leave it out"));
    }
    Ok(())
}

/// The caption track as one operation may leave it: cues in time order, each
/// with text, and styles in range. Sorts the cues by time. Whether cues
/// overlap is asked of a whole edit, by [`apart`].
/// Only the cues `bounded` picks are held to [`MAX_CUE_TIME`]: those a live
/// edit gives times or text to. A replayed revision and a cue an edit does
/// not touch keep the times an earlier engine stored.
pub fn valid(c: &mut Captions, valid_id: impl Fn(&str) -> bool, bounded: impl Fn(&Cue) -> bool) -> Result<()> {
    if c.cues.len() > MAX_CUES {
        return Err(invalid(format!("a caption track holds at most {MAX_CUES} cues")));
    }
    valid_weight(c.style.weight)?;
    valid_size(c.style.size)?;
    valid_looks(&c.style.color, &c.style.outline_color, c.style.outline_width, &c.style.highlight, Some(c.style.position))?;
    c.cues.sort_by(|a, b| (a.start, &a.id).cmp(&(b.start, &b.id)));
    for (i, cue) in c.cues.iter().enumerate() {
        if !valid_id(&cue.id) {
            return Err(invalid(format!("cue id {:?} must be 1 to 64 characters of a-z, A-Z, 0-9, '-' or '_'", cue.id)));
        }
        if c.cues[..i].iter().any(|o| o.id == cue.id) {
            return Err(invalid(format!("two cues have the id {:?}", cue.id)));
        }
        crate::spoken::valid(cue)?;
        // Text is something to see: White_Space alone is none.
        if cue.text.chars().all(char::is_whitespace) {
            return Err(invalid(format!("cue {:?} has no text", cue.id)));
        }
        if cue.text.chars().count() > MAX_CUE_TEXT {
            return Err(invalid(format!("cue {:?} has more than {MAX_CUE_TEXT} characters", cue.id)));
        }
        // Lines are kept as they are, and a subtitle file ends a cue at a blank line.
        if let Some(ch) = cue.text.chars().find(|ch| ch.is_control() && *ch != '\n') {
            return Err(invalid(format!("cue {:?} has the control character U+{:04X}; only \\n, a line break, is kept", cue.id, ch as u32)));
        }
        if cue.text.split('\n').any(|line| line.chars().all(char::is_whitespace)) {
            return Err(invalid(format!("cue {:?} has a blank line, or starts or ends with a line break", cue.id)));
        }
        if cue.start.is_negative() {
            return Err(invalid(format!("cue {:?} starts at {} s, before the timeline", cue.id, cue.start)));
        }
        for t in [cue.start, cue.end].into_iter().filter(|_| bounded(cue)) {
            if t.num() > MAX_CUE_TIME.saturating_mul(t.den()) || t.den() > MAX_CUE_TIME {
                return Err(invalid(format!("cue {:?}: a cue time is at most {MAX_CUE_TIME} s, as a fraction whose denominator is at most {MAX_CUE_TIME}; {t} s is not", cue.id)));
            }
        }
        if cue.end <= cue.start {
            return Err(invalid(format!("cue {:?} ends at {} s, not after its start at {} s", cue.id, cue.end, cue.start)));
        }
        crate::groups::check_path(cue.group.as_deref())?;
        if let Some(s) = &cue.style {
            valid_cue_style(s)?;
        }
    }
    Ok(())
}

/// Refuse an edit that leaves two cues over each other. Between two
/// operations of a batch they may be: one is made longer, then the next is
/// moved out of its way. History is not asked again: a step replays through
/// the same places it went through.
pub fn apart(state: &State) -> Result<()> {
    let cues = state.timeline.iter().filter_map(|t| t.captions.as_ref()).flat_map(|c| c.cues.windows(2));
    for (a, b) in cues.map(|pair| (&pair[0], &pair[1])) {
        if b.start < a.end {
            return Err(invalid(format!(
                "cues cannot overlap: cue {:?} runs from {} s to {} s and cue {:?} from {} s to {} s once every operation is done. Move or shorten one of them in the same edit",
                a.id, a.start, a.end, b.id, b.start, b.end
            )));
        }
    }
    Ok(())
}

/// Refuse cues whose text has a character that none of their fonts has:
/// the cue's font, the track's, then the bundled fonts. `which` picks the
/// cues to check.
pub fn check_glyphs(c: &Captions, which: impl Fn(&Cue) -> bool, check: &dyn AssetCheck) -> Result<()> {
    // One call per font chain, over all the text that uses it.
    let mut chains: Vec<(Vec<String>, u16, String)> = Vec::new();
    // Every font a style names is an imported font, whatever cues it reaches.
    let named = c.style.font.iter().chain(c.cues.iter().filter(|q| which(q)).filter_map(|q| q.style.as_ref()?.font.as_ref()));
    for font in named {
        if check.kind(font)? != Some(AssetKind::Font) {
            return Err(invalid(format!("caption font {font:?} is not a font imported into this project")));
        }
    }
    for cue in c.cues.iter().filter(|q| which(q)) {
        if cue.text.chars().all(|c| c.is_whitespace() || crate::shape::hidden(c)) {
            return Err(invalid(format!("cue {:?} has no text that shows", cue.id)));
        }
        // Whatever the font has for them, no line is drawn with one.
        if let Some(c) = cue.text.chars().find(|c| matches!(c, '\u{2028}' | '\u{2029}')) {
            return Err(invalid(format!("cue {:?} has the line break {c:?} (U+{:04X}); a new line is \\n alone, U+000A", cue.id, c as u32)));
        }
        if cue.text.split([' ', '\n']).flat_map(|w| w.graphemes(true)).any(|g| g.chars().count() > crate::shape::MAX_CHARS) {
            return Err(invalid(format!("cue {:?} has a letter with more than {} marks", cue.id, crate::shape::MAX_CHARS - 1)));
        }
        let imported = fonts_of(&c.style, cue);
        let weight = style_of(&c.style, cue).weight;
        match chains.iter_mut().find(|(f, w, _)| *f == imported && *w == weight) {
            Some((_, _, text)) => {
                // Apart, so that a mark at the beginning isn't one on the letter before.
                text.push('\n');
                text.push_str(&cue.text);
            }
            None => chains.push((imported, weight, cue.text.clone())),
        }
    }
    let mut all: Vec<char> = Vec::new();
    // The letters that can't be drawn, by the fonts they were looked for in.
    let mut undrawn: Vec<(&[String], u16, std::collections::HashSet<&str>)> = Vec::new();
    for (fonts, weight, text) in &chains {
        let bundled = bundled(*weight).map(|font| Box::new(move |text: &str| crate::text::missing_glyphs(font, text)) as crate::shape::Lacks);
        let imported = fonts.iter().map(|font| Box::new(move |text: &str| check.missing_glyphs(font, text)) as crate::shape::Lacks);
        let (letters, chars) = crate::shape::undrawn(text, bundled.into_iter().chain(imported))?;
        all.extend(chars);
        undrawn.push((fonts, *weight, letters.into_iter().collect()));
    }
    if all.is_empty() {
        return Ok(());
    }
    let lacks = |q: &Cue| {
        let (fonts, weight) = (fonts_of(&c.style, q), style_of(&c.style, q).weight);
        undrawn.iter().any(|(f, w, letters)| *f == fonts && *w == weight && q.text.graphemes(true).any(|g| letters.contains(g)))
    };
    let of: Vec<String> = c.cues.iter().filter(|q| which(q) && lacks(q)).take(4).map(|q| format!("{:?}", q.id)).collect();
    let of = of[..of.len().min(3)].join(", ") + if of.len() > 3 { " and more" } else { "" };
    let scripts: std::collections::BTreeSet<&str> = all.iter().map(|c| unicode_script::UnicodeScript::script(c).full_name()).collect();
    Err(invalid(format!(
        "no caption font has a glyph for {} (script: {}), in cue {of}. The bundled fonts cover Latin, Greek and Cyrillic, so import a font that covers them, a letter together with its marks, and set it as the caption font; {}",
        crate::unwritten::named(&all),
        scripts.iter().take(5).copied().chain((scripts.len() > 5).then_some("and more")).collect::<Vec<_>>().join(", "),
        crate::unwritten::NEVER
    )))
}

/// One cue laid out on the canvas: its lines, the outline behind them, a
/// shadow or a box.
pub struct Laid {
    pub lines: Vec<crate::shape::Line>,
    /// `#rrggbb`, read. White unless the style says otherwise.
    pub color: [u8; 3],
    /// One shape a glyph, behind all the letters. Empty without an outline.
    pub outline: Vec<Shape>,
    pub outline_color: [u8; 3],
    /// Of the letters. That of an outline is the outline, moved down by `drop`.
    pub shadow: Vec<Shape>,
    pub drop: f64,
    pub backing: Option<Shape>,
    pub size: f64,
    /// Its words apart, when the style shows which is spoken.
    pub spoken: Option<crate::spoken::Words>,
}

pub(crate) fn text_at(text: &str, size: f64, x: f64, y: f64) -> Text {
    Text {
        kind: TextKind::Text,
        id: "caption".into(),
        text: text.to_string(),
        font: String::new(),
        fallback: Vec::new(),
        size_px: size,
        x,
        y,
        align: Align::Center,
        direction: Direction::Auto,
        color: "#ffffff".into(),
        opacity: 1.0,
        tracking_px: 0.0,
        line_height: None,
        ranges: Vec::new(),
        motion: None,
        number: None,
        word_times: Vec::new(),
        staging: Default::default(),
    }
}

/// A line of a cue, and whether it goes on with the word that the line before it ended in.
pub(crate) struct Row {
    pub text: String,
    pub goes_on: bool,
}

/// Lines of a cue's text: its own breaks, then words wrapped to `width`. A word longer than a line can be drawn is broken.
fn wrap(fonts: &[crate::shape::Font], text: &str, size: f64, width: f64, letters: &mut Letters) -> Result<Vec<Row>> {
    let long = |text: &str| text.chars().count() > crate::shape::MAX_CHARS;
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut line = Row { text: String::new(), goes_on: false };
        for word in para.split(' ').filter(|w| !w.is_empty()) {
            let tried = if line.text.is_empty() { word.to_string() } else { format!("{} {word}", line.text) };
            let over = !line.text.is_empty() && (long(&tried) || crate::shape::width(fonts, &text_at(&tried, size, 0.0, 0.0), letters)? > width);
            if !over {
                line.text = tried;
            } else {
                out.push(std::mem::replace(&mut line, Row { text: word.to_string(), goes_on: false }));
            }
            if long(&line.text) {
                let mut parts = broken(fonts, word, size, width, letters)?.into_iter();
                line.text = parts.next().unwrap_or_default();
                for text in parts {
                    let goes_on = !line.text.ends_with(char::is_whitespace) && !text.starts_with(char::is_whitespace);
                    out.push(std::mem::replace(&mut line, Row { text, goes_on }));
                }
            }
        }
        if !line.text.is_empty() {
            out.push(line);
        }
    }
    Ok(out)
}

/// A word in parts that each fit on a line: broken where its script allows it, and else between any two letters.
fn broken(fonts: &[crate::shape::Font], word: &str, size: f64, width: f64, letters: &mut Letters) -> Result<Vec<String>> {
    let all: Vec<&str> = word.graphemes(true).collect();
    let mut out = Vec::new();
    let mut from = 0;
    while from < all.len() {
        let mut chars = 0;
        let most = all[from..].iter().take_while(|g| { chars += g.chars().count(); chars <= crate::shape::MAX_CHARS }).count().max(1);
        // The most that fit: one always does.
        let (mut fits, mut over) = (1, most + 1);
        while over - fits > 1 {
            let n = (fits + over) / 2;
            let is = crate::shape::width(fonts, &text_at(&all[from..from + n].concat(), size, 0.0, 0.0), letters)? <= width;
            if is { fits = n } else { over = n }
        }
        let end = from + fits;
        let end = if end == all.len() { end } else { (from + 1..=end).rev().find(|i| may_break(all[i - 1], all[*i])).unwrap_or(end) };
        out.push(all[from..end].concat());
        from = end;
    }
    Ok(out)
}

/// Whether a line may end between two letters that have no space between them: after a hyphen or a blank of another kind,
/// and in the scripts that are written without spaces, where no opening mark ends a line, and no closing one or small
/// letter begins it.
fn may_break(before: &str, after: &str) -> bool {
    use unicode_script::{Script, UnicodeScript};
    let (Some(a), Some(b)) = (before.chars().next(), after.chars().next()) else { return false };
    let free = |c: char| matches!(c.script(), Script::Han | Script::Hiragana | Script::Katakana | Script::Hangul | Script::Bopomofo | Script::Yi) || matches!(c as u32, 0x3000..=0x30FF | 0xFF00..=0xFFEF);
    // None of these ends a line, and none of the others begins one. A straight quote may be either.
    const OPENS: &str = "([{（［｛「『【〔〈《〖〘｟｢“‘\"'$£¥￥\u{a0}\u{202f}\u{2007}\u{2060}";
    const CLOSES: &str = ")]}）］｝」』】〕〉》〗〙｠｣”’\"'、。，．,.｡､・･：；:;！？!?‼⁇⁈⁉…‥—-/ー〜～々〻ゝゞヽヾ゛゜ｰﾞﾟぁぃぅぇぉっゃゅょゎゕゖァィゥェォッャュョヮヵヶｧｨｩｪｫｬｭｮｯ％%\u{2060}";
    if CLOSES.contains(b) || matches!(b, '\u{31f0}'..='\u{31ff}') || b.is_whitespace() || OPENS.contains(a) {
        return false;
    }
    a.is_whitespace() || matches!(a, '-' | '/' | '\u{200b}' | '\u{2010}' | '\u{2012}'..='\u{2014}') || free(a) || free(b)
}

/// A rectangle with each corner a quarter circle of radius `r` (no more
/// than half its shorter side), drawn as one cubic Bézier per corner with
/// handles of `r` × 4(√2 − 1)/3.
pub(crate) fn rounded_rect(x0: f64, y0: f64, x1: f64, y1: f64, r: f64) -> Vec<Cmd> {
    let r = r.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
    let k = r * 4.0 * (std::f64::consts::SQRT_2 - 1.0) / 3.0;
    vec![
        Cmd::Move(x0 + r, y0),
        Cmd::Line(x1 - r, y0),
        Cmd::Cubic(x1 - r + k, y0, x1, y0 + r - k, x1, y0 + r),
        Cmd::Line(x1, y1 - r),
        Cmd::Cubic(x1, y1 - r + k, x1 - r + k, y1, x1 - r, y1),
        Cmd::Line(x0 + r, y1),
        Cmd::Cubic(x0 + r - k, y1, x0, y1 - r + k, x0, y1 - r),
        Cmd::Line(x0, y0 + r),
        Cmd::Cubic(x0, y0 + r - k, x0 + r - k, y0, x0 + r, y0),
        Cmd::Close,
    ]
}

impl Laid {
    /// How soft the shadow is: the standard deviation of its blur.
    pub fn softness(&self) -> f64 {
        softness(self.size)
    }

    /// The shadow of the outline, when that is what casts it. Made for each frame, for it is as large as the outline.
    pub fn outline_shadow(&self) -> Vec<Shape> {
        if self.backing.is_some() {
            return Vec::new();
        }
        self.outline.iter().map(|s| crate::outline::moved(s, 0.0, self.drop)).collect()
    }

    /// Bytes it takes, near enough: its edges and the letters' own curves.
    pub fn bytes(&self) -> usize {
        let of = |s: &Shape| std::mem::size_of_val(&s.segs[..]) + std::mem::size_of::<Shape>();
        let glyphs = self.lines.iter().flat_map(|l| &l.glyphs);
        let letters: usize = glyphs.map(|g| of(&g.shape) + std::mem::size_of_val(&g.outline[..]) + std::mem::size_of_val(g)).sum();
        letters + self.spoken.as_ref().map_or(0, |w| w.bytes()) + self.outline.iter().chain(&self.shadow).chain(&self.backing).map(of).sum::<usize>()
    }
}

fn softness(size: f64) -> f64 {
    0.06 * size
}

/// The outline of every glyph of which it or its shadow shows on the canvas.
/// `round` is how far that shadow goes past the outline. A glyph's is worked
/// out once, however often it comes.
fn outlines(lines: &[crate::shape::Line], reach: f64, round: f64, canvas: Canvas, letters: &mut Letters) -> Result<Vec<Shape>> {
    let mut made: HashMap<(usize, u32), Shape> = HashMap::new();
    let mut out = Vec::new();
    for line in lines {
        for cluster in &line.clusters {
            for g in line.glyphs[cluster.glyphs.clone()].iter().filter(|g| !g.shape.is_empty()) {
                let b = g.shape.bounds;
                let far = reach + round;
                if b.x1 + far <= 0.0 || b.x0 - far >= canvas.width as f64 || b.y1 + far <= 0.0 || b.y0 - far >= canvas.height as f64 {
                    continue;
                }
                out.push(around(&mut made, cluster.font, g, reach, letters)?);
            }
        }
    }
    Ok(out)
}

/// The outline of a glyph where it stands. `made` has those worked out before.
fn around(made: &mut HashMap<(usize, u32), Shape>, font: usize, g: &crate::shape::Glyph, reach: f64, letters: &mut Letters) -> Result<Shape> {
    let shape = match made.entry((font, g.id)) {
        Entry::Occupied(kept) => kept.into_mut(),
        Entry::Vacant(place) => place.insert(crate::outline::grown(&crate::svg::moved(&g.outline, [g.scale, 0.0, 0.0, -g.scale, 0.0, 0.0]), reach, letters)?),
    };
    letters.split(shape.segs.len())?;
    Ok(crate::outline::moved(shape, g.origin.0, g.origin.1))
}

/// Lay a cue out: lines centred, wrapped to 90% of the canvas, the block
/// 8% of the canvas height from the bottom or top, or centred.
pub fn lay(fonts: &[&[u8]], cue: &Cue, style: &CaptionStyle, canvas: Canvas) -> Result<Laid> {
    let (w, h) = (canvas.width as f64, canvas.height as f64);
    let size = style.size;
    let fonts = fonts.iter().map(|b| crate::shape::Font::new(std::sync::Arc::new(b.to_vec()))).collect::<Result<Vec<_>>>()?;
    // All of its lines share what a font may take.
    let mut letters = Letters::new();
    let texts = wrap(&fonts, &cue.text, size, 0.9 * w, &mut letters)?;
    let step = 1.25 * size;
    let block = step * texts.len() as f64;
    // How far the box or the outline goes past the text.
    let round = style.outline_width.unwrap_or(0.0) + if style.background == CaptionBackground::Box { 0.25 * size } else { 0.0 };
    // The box of the spoken word goes out to its sides.
    let round = if look(style) == Some(crate::contract::CaptionLook::Box) { round.max(0.12 * size) } else { round };
    let top = match style.position {
        CaptionPosition::Bottom => h - 0.08 * h - block,
        CaptionPosition::Top => 0.08 * h,
        CaptionPosition::Middle => (h - block) / 2.0,
        // On the picture, 5% from its edges, as far as it fits.
        CaptionPosition::At(_) if block + 2.0 * round >= 0.9 * h => (h - block) / 2.0,
        CaptionPosition::At(p) => (p.y - block / 2.0).clamp(0.05 * h + round, 0.95 * h - block - round),
    };
    let middle = match style.position {
        CaptionPosition::At(p) => {
            let widest = texts.iter().map(|t| crate::shape::width(&fonts, &text_at(&t.text, size, 0.0, 0.0), &mut letters)).collect::<Result<Vec<_>>>()?.into_iter().fold(0.0, f64::max);
            let least = 0.05 * w + widest / 2.0 + round;
            if least >= w / 2.0 { w / 2.0 } else { p.x.clamp(least, w - least) }
        }
        _ => w / 2.0,
    };
    // The baseline sits under the ascent within each line's step.
    let baseline = |i: usize| top + step * i as f64 + 0.125 * size + 0.8 * size;
    let at = |dx: f64, dy: f64, letters: &mut Letters| -> Result<Vec<crate::shape::Line>> { texts.iter().enumerate().map(|(i, t)| crate::shape::layout_in(&fonts, &text_at(&t.text, size, middle + dx, baseline(i) + dy), letters)).collect() };
    let lines = at(0.0, 0.0, &mut letters)?;
    let reach = style.outline_width.unwrap_or(0.0);
    let drop = 0.04 * size;
    let outline = if reach > 0.0 { outlines(&lines, reach, drop + 3.0 * softness(size) + 1.0, canvas, &mut letters)? } else { Vec::new() };
    let (shadow, backing) = match style.background {
        CaptionBackground::None if reach > 0.0 => (Vec::new(), None),
        CaptionBackground::None => (at(0.0, drop, &mut letters)?.into_iter().flat_map(|l| l.glyphs).map(|g| g.shape).collect(), None),
        CaptionBackground::Box => {
            // One rectangle around the widest line and the whole block, padded by
            // 0.25 × size and the outline on every side, with corners rounded to 0.2 × size.
            let widest = lines.iter().map(|l| l.width).fold(0.0, f64::max);
            let pad = 0.25 * size + reach;
            let (x0, x1, y0, y1) = (middle - widest / 2.0 - pad, middle + widest / 2.0 + pad, top - pad, top + block + pad);
            let mut shape = Shape::new();
            shape.add_outline(&rounded_rect(x0, y0, x1, y1, 0.2 * size), Xf { sx: 1.0, sy: 1.0, tx: 0.0, ty: 0.0 });
            (Vec::new(), Some(shape))
        }
    };
    // Every style kept has been read once before.
    let read = |c: &Option<String>, other: [u8; 3]| c.as_deref().and_then(parse_color).unwrap_or(other);
    let mut laid = Laid { lines, color: read(&style.color, [255; 3]), outline, outline_color: read(&style.outline_color, [0; 3]), shadow, drop, backing, size, spoken: None };
    if let Some(look) = look(style) {
        // A letter's is worked out once, however often it comes.
        let mut made = HashMap::new();
        let outline = |font: usize, g: &crate::shape::Glyph| (reach > 0.0).then(|| around(&mut made, font, g, reach, &mut letters)).transpose();
        laid.spoken = Some(crate::spoken::Words::of(look, style.highlight.as_deref().and_then(parse_color), &texts, &laid, outline)?);
    }
    Ok(laid)
}

/// `h:mm:ss,mmm` (SRT) or `hh:mm:ss.mmm` (WebVTT) of a millisecond count.
fn stamp(ms: i64, vtt: bool) -> String {
    let (h, m, s, f) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000);
    if vtt {
        format!("{h:02}:{m:02}:{s:02}.{f:03}")
    } else {
        format!("{h:02}:{m:02}:{s:02},{f:03}")
    }
}

/// Every cue's times in whole milliseconds: starts down, ends up, and an end
/// that would pass the next start brought back to it, unless the two do overlap,
/// as one of the film and one of a scene can.
fn millis(cues: &[Cue]) -> Result<Vec<(i64, i64)>> {
    let thousand = Time::int(1000);
    let mut out: Vec<(i64, i64)> = cues.iter().map(|c| Ok((c.start.times(thousand)?.floor(), c.end.times(thousand)?.ceil()))).collect::<Result<_>>()?;
    for i in 1..out.len() {
        if out[i - 1].1 > out[i].0 && cues[i - 1].end <= cues[i].start {
            out[i - 1].1 = out[i].0;
        }
    }
    Ok(out)
}

/// The cues as an SRT or a WebVTT file.
pub fn sidecar(c: &Captions, vtt: bool) -> Result<String> {
    let mut out = String::new();
    if vtt {
        out.push_str("WEBVTT\n\n");
    }
    for (i, (cue, (a, b))) in c.cues.iter().zip(millis(&c.cues)?).enumerate() {
        // Cue text has no blank line, so it never ends a cue early. WebVTT
        // reads & and < as markup and --> as a timing line: they are escaped.
        if vtt {
            let text = cue.text.replace('&', "&amp;").replace('<', "&lt;").replace("-->", "--&gt;");
            out.push_str(&format!("{} --> {}\n{text}\n\n", stamp(a, true), stamp(b, true)));
        } else {
            out.push_str(&format!("{}\n{} --> {}\n{}\n\n", i + 1, stamp(a, false), stamp(b, false), cue.text));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_ends_where_its_script_allows_it() {
        for (a, b) in [("漢", "字"), ("か", "な"), ("字", "a"), ("。", "字"), ("」", "と"), ("한", "국"), ("-", "a"), ("\u{3000}", "a"), ("—", "字"), ("ｱ", "ｲ")] {
            assert!(may_break(a, b), "{a} {b}");
        }
        for (a, b) in [("a", "b"), ("e\u{301}", "t"), ("字", "。"), ("「", "字"), ("き", "ょ"), ("ラ", "ー"), ("字", "」"), ("\u{202f}", "!"), ("ب", "ا"), ("(", "字"), ("ｶ", "ｯ"), ("ﾗ", "ｰ"), ("｢", "ｱ"), ("—", "—"), ("\"", "字"), ("字", "\""), ("字", "/"), ("￥", "1"), ("\u{a0}", "字")] {
            assert!(!may_break(a, b), "{a} {b}");
        }
    }

    /// Longer than a line can be drawn, it is broken to the width: at its hyphens, and never inside a letter.
    #[test]
    fn a_word_longer_than_a_line_is_broken() {
        let fonts = bundled(600).map(|b| crate::shape::Font::new(std::sync::Arc::new(b.to_vec())).unwrap());
        let lines = |text: &str, width: f64| -> Vec<(String, bool)> { wrap(&fonts, text, 40.0, width, &mut Letters::new()).unwrap().into_iter().map(|r| (r.text, r.goes_on)).collect() };
        let marked = "e\u{301}".repeat(400);
        let all = lines(&marked, 500.0);
        assert!(all.len() > 5 && all.iter().all(|(t, _)| t.starts_with('e') && t.ends_with('\u{301}')) && all.iter().map(|(t, _)| t.as_str()).collect::<String>() == marked);
        assert!(!all[0].1 && all[1..].iter().all(|(_, on)| *on));
        let hyphens = "abc-".repeat(200);
        assert!(lines(&hyphens, 500.0).iter().all(|(t, _)| t.ends_with('-')));
        // Up to there it is as it always was: on one line, however wide.
        assert_eq!(lines(&"é".repeat(512), 500.0).len(), 1);
        assert_eq!(lines(&format!("a {} b", "é".repeat(512)), 500.0).len(), 3);
        // Short words are only on a line of their own when there is no more room, or no more letters to a line.
        let many = "ab ".repeat(300);
        let all = lines(many.trim_end(), 1.0e9);
        assert!(all.len() == 2 && all.iter().all(|(t, on)| t.chars().count() <= 512 && !on));
        // One letter wider than the line has one of its own.
        assert_eq!(lines(&"W".repeat(600), 1.0).len(), 600);
    }
}
