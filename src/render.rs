//! Headless wgpu compositor.
//!
//! 1. Background: the still, stretched to the canvas with hand-written
//!    bilinear weights (identity when sizes match).
//!    Plates: pictures drawn over it in order, each a canvas-sized picture
//!    scaled, turned and moved, mixed in by its opacity.
//! 2. Coverage: every flattened outline segment is one instanced quad that
//!    adds the exact signed area of each pixel to its right into an R16Float
//!    atlas. Summed over a closed outline that is analytic area coverage.
//!    Each glyph gets its own atlas tile and all geometry is made relative to
//!    the tile corner in f64 before the f32 cast, so a glyph rasterises the
//!    same wherever it sits on the canvas or in the atlas.
//! 3. Composite: one quad per tile, straight-alpha source-over. Coverage is
//!    the winding sum clamped to one, or folded to parity for even-odd fills.
//! 4. Blur: a group with a blur is composited alone into a float layer wider
//!    than the canvas, blurred across and down with a Gaussian whose weights
//!    are worked out here, and laid over the picture.
//! 5. Scopes: a run of plates and groups that is one picture is drawn onto a
//!    clear float canvas of its own, and that is laid down once, with the
//!    effects and the opacity of the whole.
//!
//! All colour maths is on sRGB-encoded 8-bit values; targets are never *Srgb.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::contract::{Adapter, Blend, Code, Error, Result};
use crate::effects::look::Step;
use crate::image::Rgba;
use crate::{yuv, yuv_pass};
use crate::mask_pass::{self, Onto};
use crate::sheet::Sheet;
use crate::shutter::{self, Move};
use crate::svg::{Affine, Brush, Folds};
use crate::text::Shape;

mod deep;
mod effects;
mod lying;
mod smaller;
mod window;
use window::Area;
pub use effects::{apart, files, Ended, Frame, Looks, Raw, Side};
pub use smaller::Smaller;

const SEG_FLOATS: usize = 10;
const TILE_FLOATS: usize = 12;
/// Pixels in a row of the texture that holds gradients: as in shaders.wgsl.
const INK_ROW: u32 = 1024;
const TILE_ATTRS: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];
/// A shape with more edges than this has their heights put on steps. See [`Renderer::render`].
const MANY_EDGES: usize = 1000;

/// Shapes painted with one straight-alpha colour. Each shape is filled on
/// its own: glyphs and non-zero paths by winding, `even_odd` paths by parity.
#[derive(Default)]
pub struct Paint<'a> {
    pub shapes: Vec<&'a Shape>,
    pub color: [f32; 4],
    pub even_odd: bool,
    /// A gradient in place of the colour, of which only the opacity counts then.
    pub brush: Option<Brush>,
    /// It is in groups of a drawing that are faded as one picture: see [`Folds`].
    pub folds: Folds,
}

/// Paints that belong together, in paint order: one layer as it is in a frame.
pub struct Group<'a> {
    pub paints: Vec<Paint<'a>>,
    /// A Gaussian blur of the whole group: its standard deviation in pixels.
    /// Zero or less draws the group as it is.
    pub blur: f64,
    /// How many of the plates lie below the group. Groups come in this order.
    pub over: usize,
    /// Effects drawn on the group once it is composited alone and blurred.
    pub looks: Option<Looks>,
    /// Its keys move it while the shutter is open: for each moment the map from
    /// the canvas back to where it lies as painted. It is drawn as the mean of
    /// them, at most [`crate::shutter::MOST`]. Empty: as it is painted.
    pub smear: Vec<Affine>,
    /// As painted it is a flat picture that lies in a 3D scene, and is laid down as this has it.
    pub sheet: Option<Sheet>,
    /// A 3D scene in place of the paints: see [`crate::solid`].
    pub solid: Option<Arc<crate::solid::draw::Frame>>,
}

/// A picture as it is given to the card.
#[derive(Clone, Copy)]
pub enum Image<'a> {
    Rgba(&'a Rgba),
    /// A frame of a video as its decoder has it. The card makes the same RGB8 of it.
    Planes(&'a yuv::Planes),
}

/// An [`Image`] that is owned, and shared where it is large.
#[derive(Clone)]
pub enum Pixels {
    Rgba(Arc<Rgba>),
    Planes(yuv::Planes),
}

impl Pixels {
    pub fn image(&self) -> Image<'_> {
        match self {
            Pixels::Rgba(rgba) => Image::Rgba(rgba),
            Pixels::Planes(planes) => Image::Planes(planes),
        }
    }
}

impl Image<'_> {
    pub fn owned(&self) -> Pixels {
        match *self {
            Image::Rgba(rgba) => Pixels::Rgba(Arc::new(rgba.clone())),
            Image::Planes(planes) => Pixels::Planes(planes.clone()),
        }
    }

    pub fn width(&self) -> u32 {
        match self {
            Image::Rgba(i) => i.width,
            Image::Planes(p) => p.shape.width,
        }
    }

    pub fn height(&self) -> u32 {
        match self {
            Image::Rgba(i) => i.height,
            Image::Planes(p) => p.shape.height,
        }
    }
}

impl<'a> From<&'a Rgba> for Image<'a> {
    fn from(image: &'a Rgba) -> Image<'a> {
        Image::Rgba(image)
    }
}

/// A picture drawn over the background, below the groups that say so. Stretched to
/// `width` x `height` canvas pixels, it is scaled by `scale` and turned
/// `rotation` degrees clockwise about its centre, which lands `x`, `y`
/// pixels from the centre of the canvas, and is mixed over what is there by
/// `opacity`. Only the canvas edge cuts it off.
///
/// With a `blur`, the picture is first drawn at its framed size, rounded to
/// whole pixels, and blurred there by a Gaussian of that standard deviation
/// with its edge pixels repeated past the edge, before it is placed.
///
/// With `steps`, those are drawn on it in order at that same size instead,
/// and it is placed with the alpha they leave.
#[derive(Clone, Copy)]
pub struct Plate<'a> {
    pub image: Image<'a>,
    pub width: f64,
    pub height: f64,
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub rotation: f64,
    pub opacity: f64,
    pub blur: f64,
    /// How much smaller than its framed size it is held while effects are drawn on it: 1, or less
    /// on a canvas that is smaller than the film's. They count in the film's pixels all the same.
    pub held: f64,
    /// Which part of the picture shows, on its framed size.
    pub mask: Option<&'a crate::mask::Image>,
    pub steps: &'a [Step],
    /// The picture has an alpha of its own, and its colours are multiplied by it.
    pub clear: bool,
    /// It is drawn together with the next one, each as strongly as it says,
    /// rather than one over the other: what both leave clear shows what is below.
    pub mixed: bool,
    /// Drawn small, it is halved first until that takes less than a half more,
    /// so that no pixel of it is passed over: for a picture that holds still.
    pub halved: bool,
    /// The transition it is in, and which picture of it this one is.
    pub join: Option<(&'a Step, Side)>,
    /// Where it lies at each moment the shutter is open, in place of `x`, `y`,
    /// `scale` and `rotation`, at most [`crate::shutter::MOST`]. Empty: only there.
    pub moves: &'a [Move],
}

/// The part of a plate a texture holds, in the plate's own pixels: its size,
/// and where in it the middle of the plate is.
#[derive(Clone, Copy, Debug)]
struct Lies {
    size: (f64, f64),
    middle: (f64, f64),
}

impl Lies {
    fn of(plate: &Plate) -> Lies {
        Lies { size: (plate.width, plate.height), middle: (plate.width / 2.0, plate.height / 2.0) }
    }
}

impl Plate<'_> {
    /// What its mask hides shows softly.
    fn softens(&self) -> bool {
        self.mask.is_some_and(|m| m.edge.background.is_some())
    }

    /// Where it can be seen, in canvas pixels, if that is known.
    fn extent(&self, w: u32, h: u32) -> Option<Area> {
        // An effect may draw past its edge, a transition anywhere.
        if !self.steps.is_empty() || self.join.is_some() || self.mixed {
            return None;
        }
        let far = 2 * window::MOST;
        let (across, down) = (w + 2 * far as u32, h + 2 * far as u32);
        let none = Area::new(0, 0, 0, 0);
        Some(self.reach(Lies::of(self), across, down).map_or(none, |[x, y, w, h]| Area::new(x as i64 - far, y as i64 - far, x as i64 + w as i64 - far, y as i64 + h as i64 - far)))
    }

    /// The pixels of a `w` x `h` canvas that `part` of it can reach, as x, y,
    /// width and height: the box round it as it lies there, and a pixel more
    /// for its soft edge. `None`: it lies off the canvas.
    fn reach(&self, part: Lies, w: u32, h: u32) -> Option<[u32; 4]> {
        if self.moves.is_empty() {
            return self.reach_there(part, w, h);
        }
        // From the first pixel any of its places reaches to the last.
        let each = self.moves.iter().filter_map(|m| Plate { x: m.x, y: m.y, scale: m.scale, rotation: m.rotation, ..*self }.reach_there(part, w, h));
        each.reduce(|a, b| {
            let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
            [x, y, (a[0] + a[2]).max(b[0] + b[2]) - x, (a[1] + a[3]).max(b[1] + b[3]) - y]
        })
    }

    fn reach_there(&self, part: Lies, w: u32, h: u32) -> Option<[u32; 4]> {
        let (cos, sin) = turn(self.rotation);
        let (hw, hh) = (part.size.0 / 2.0 * self.scale, part.size.1 / 2.0 * self.scale);
        // From the middle of the plate to the middle of the part.
        let (mx, my) = (hw - part.middle.0 * self.scale, hh - part.middle.1 * self.scale);
        let side = |middle: f64, half: f64, most: u32| {
            let within = |v: f64| v.clamp(0.0, most as f64) as u32;
            (within((middle - half - 1.0).floor()), within((middle + half + 1.0).ceil()))
        };
        let (x0, x1) = side(w as f64 / 2.0 + self.x + cos * mx - sin * my, cos.abs() * hw + sin.abs() * hh, w);
        let (y0, y1) = side(h as f64 / 2.0 + self.y + sin * mx + cos * my, sin.abs() * hw + cos.abs() * hh, h);
        (x1 > x0 && y1 > y0).then(|| [x0, y0, x1 - x0, y1 - y0])
    }
}

/// Every effect step of a frame.
pub fn steps_of<'a>(plates: &'a [Plate], groups: &'a [Group], scopes: &'a [Scope]) -> impl Iterator<Item = &'a Step> {
    let joins = plates.iter().filter_map(|p| p.join).map(|(step, _)| step);
    scopes.iter().flat_map(|s| &s.steps).chain(plates.iter().flat_map(|p| p.steps).chain(joins).chain(groups.iter().filter_map(|g| g.looks.as_ref()).flat_map(|l| &l.steps)))
}

/// Cosine and sine of an angle in degrees, exact at every quarter turn.
pub(crate) fn turn(degrees: f64) -> (f64, f64) {
    let d = degrees.rem_euclid(360.0);
    match d {
        _ if d == 0.0 => (1.0, 0.0),
        _ if d == 90.0 => (0.0, 1.0),
        _ if d == 180.0 => (-1.0, 0.0),
        _ if d == 270.0 => (0.0, -1.0),
        _ => (d.to_radians().cos(), d.to_radians().sin()),
    }
}

/// Largest side of a framed picture held for a blur: wgpu's default limit.
const MAX_FRAMED: u32 = 8192;

/// Largest blur the compositor takes, as a standard deviation in pixels.
pub const MAX_BLUR: f64 = 64.0;
/// Weights in the blur shader's uniform: taps 0 ..= 192, rounded up to whole vectors.
const BLUR_WEIGHTS: usize = 196;

/// Taps on each side of the centre: the Gaussian is cut off at three
/// standard deviations. Zero for no blur.
pub fn blur_radius(sigma: f64) -> u32 {
    // Less than this moves nothing, and its square would be nothing to divide by.
    if sigma > 1.0e-6 {
        ((3.0 * sigma.min(MAX_BLUR)).ceil() as u32).max(1)
    } else {
        0
    }
}

/// `e^-x` for `x >= 0` from `+ * /` alone, so the weights are the same bits
/// on every machine: halve the argument until it is small, sum the series,
/// square back.
pub(crate) fn exp_neg(x: f64) -> f64 {
    let (mut y, mut halvings) = (x, 0);
    while y > 0.5 {
        y *= 0.5;
        halvings += 1;
    }
    let (mut term, mut sum) = (1.0, 1.0);
    for n in 1..=16 {
        term *= -y / n as f64;
        sum += term;
    }
    for _ in 0..halvings {
        sum *= sum;
    }
    sum
}

/// The weights of taps `0 ..= radius` of a Gaussian cut off at `radius` and
/// scaled so that the whole kernel sums to one.
pub fn gaussian(sigma: f64, radius: u32) -> [f32; BLUR_WEIGHTS] {
    let sigma = sigma.min(MAX_BLUR);
    let raw: Vec<f64> = (0..=radius as usize).map(|i| exp_neg((i * i) as f64 / (2.0 * sigma * sigma))).collect();
    let total = raw[0] + 2.0 * raw[1..].iter().sum::<f64>();
    let mut out = [0f32; BLUR_WEIGHTS];
    for (o, v) in out.iter_mut().zip(&raw) {
        *o = (v / total) as f32;
    }
    out
}

type LayerKey = [u8; 32];

/// Bytes of finished layers held for the next frame: seven that fill a 1080p
/// canvas, or one at 4K. Past it a layer that stands still is drawn again.
const KEEP_BYTES: u64 = 128 << 20;

/// A layer drawn alone, as it is laid on the canvas.
struct Finished {
    key: LayerKey,
    plan: window::Plan,
    texture: (TextureKey, wgpu::Texture),
}

/// One thing in the order in which a frame is drawn.
enum Drawn {
    Plate(usize),
    Stage(usize),
}

/// A run of groups drawn to one target.
struct Stage<'a> {
    paints: Vec<&'a Paint<'a>>,
    sigma: f64,
    /// Zero: straight to the picture.
    radius: u32,
    /// How many plates are drawn before it.
    over: usize,
    looks: Option<&'a Looks>,
    smear: &'a [Affine],
    sheet: Option<&'a Sheet>,
    solid: Option<&'a crate::solid::draw::Frame>,
    work: Vec<Work>,
}

/// The pixels the corners of `area` reach through `maps`, and one round them.
fn through(maps: impl Iterator<Item = Affine>, area: Area) -> Option<Area> {
    let corners = [(area.x0, area.y0), (area.x1, area.y0), (area.x1, area.y1), (area.x0, area.y1)].map(|(x, y)| (x as f64, y as f64));
    maps.flat_map(|m| corners.map(|(x, y)| crate::svg::point(m, x, y)))
        .map(|(x, y)| {
            let whole = |v: f64| v.clamp(-1.0e6, 1.0e6).floor() as i64;
            Area::new(whole(x), whole(y), whole(x) + 1, whole(y) + 1)
        })
        .reduce(Area::round)
        .map(|a| a.grown(1))
}

/// `area` with room round it for what `smear` brings in from there, as much on
/// one side as on the other, as a plate is placed from the middle. `ink`: where there is anything.
fn roomy(area: Area, smear: &[Affine], ink: Option<Area>) -> Area {
    let there = smear.iter().filter(|m| m[..4].iter().any(|v| *v != 0.0)).copied();
    let Some(needed) = through(there, area).map(|a| ink.map_or(a, |ink| a.both(ink.grown(1)))).filter(|a| !a.is_empty()) else { return area };
    let room = |before: i64, after: i64, side: i64| {
        let most = window::MOST.min((MAX_FRAMED as i64 - side) / 2).max(0);
        ((before.max(after).max(0) + 63) / 64 * 64).min(most)
    };
    let x = room(area.x0 - needed.x0, needed.x1 - area.x1, area.x1 - area.x0);
    let y = room(area.y0 - needed.y0, needed.y1 - area.y1, area.y1 - area.y0);
    Area::new(area.x0 - x, area.y0 - y, area.x1 + x, area.y1 + y)
}

/// What the shaders take of moments: a count, whether there is an alpha, and
/// so many pairs of rows, with room for the most there are.
fn moments(head: &[f32], rows: impl Iterator<Item = [f64; 8]>) -> Vec<f32> {
    let mut out = head.to_vec();
    out.extend(rows.take(shutter::MOST).flatten().map(|v| v as f32));
    out.resize(head.len() + shutter::MOST * 8, 0.0);
    out
}

/// The whole pixels round a shape.
fn box_of(s: &&Shape) -> Area {
    let whole = |v: f64| v.clamp(-1.0e6, 1.0e6) as i64;
    Area::new(whole(s.bounds.x0.floor()), whole(s.bounds.y0.floor()), whole(s.bounds.x1.ceil()), whole(s.bounds.y1.ceil()))
}

impl Group<'_> {
    /// Where it can be seen, in canvas pixels, if that is known.
    fn extent(&self) -> Option<Area> {
        let alone = self.looks.is_some() || !self.smear.is_empty() || self.sheet.is_some() || self.solid.is_some();
        let shapes = self.paints.iter().flat_map(|p| &p.shapes).filter(|s| !s.is_empty()).map(box_of);
        (!alone).then(|| shapes.reduce(Area::round).map_or(Area::new(0, 0, 0, 0), |a| a.grown(blur_radius(self.blur) as i64)))
    }
}

impl Stage<'_> {
    /// Whether it is composited alone and then laid over the picture.
    fn alone(&self) -> bool {
        self.radius > 0 || self.looks.is_some() || !self.smear.is_empty() || self.sheet.is_some() || self.solid.is_some()
    }

    /// The box round everything it paints, in canvas pixels.
    fn ink(&self) -> Option<Area> {
        let shapes = self.paints.iter().filter(|p| p.color[3] > 0.0).flat_map(|p| &p.shapes).filter(|s| !s.is_empty());
        shapes.map(box_of).reduce(Area::round)
    }

    /// Everything that decides what the finished layer is, but its opacity,
    /// which comes when it is laid down.
    fn key(&self) -> LayerKey {
        let mut h = Sha256::new();
        for paint in &self.paints {
            h.update(bytemuck::cast_slice(&paint.color));
            h.update([paint.even_odd as u8]);
            // As long as before for what has neither.
            if let Some(brush) = &paint.brush {
                let bits = brush.bits();
                h.update((bits.len() as u64).to_le_bytes());
                h.update(bits);
            }
            for (group, fade) in &paint.folds {
                h.update([0xfe]);
                h.update(group.to_le_bytes());
                h.update(fade.to_le_bytes());
            }
            for shape in &paint.shapes {
                h.update((shape.segs.len() as u64).to_le_bytes());
                h.update(bytemuck::cast_slice(&shape.segs));
            }
            h.update([0xff]);
        }
        h.update(self.sigma.to_le_bytes());
        if let Some(solid) = self.solid {
            h.update([0xfd]);
            h.update((solid.key.len() as u64).to_le_bytes());
            h.update(&solid.key);
        }
        if let Some(looks) = self.looks {
            h.update(looks.place.identity());
            for step in &looks.steps {
                let step = step.identity();
                h.update((step.len() as u64).to_le_bytes());
                h.update(step);
            }
        }
        h.finalize().into()
    }
}

/// What went wrong on the graphics card.
#[derive(Clone, Debug, PartialEq)]
enum Fault {
    Memory,
    Lost,
    /// Anything else, in wgpu's words.
    Refused(String),
}

impl Fault {
    /// wgpu files most failed allocations and lost devices under validation
    /// errors, so its words decide, not its type.
    fn of(words: &str) -> Fault {
        let words_lower = words.to_lowercase();
        let says = |any: &[&str]| any.iter().any(|w| words_lower.contains(w));
        if says(&["not enough memory", "out of memory"]) {
            Fault::Memory
        } else if says(&["device is lost", "device lost", "device with 'tomada' label is invalid"]) {
            Fault::Lost
        } else {
            Fault::Refused(words.trim().to_string())
        }
    }

    fn error(self) -> Error {
        match self {
            Fault::Memory => {
                crate::solid::draw::memory_was_short();
                Error::new(Code::GpuMemory, "There isn't enough graphics memory. Close other apps that use the graphics card, then try again.")
            }
            Fault::Lost => Error::new(Code::GpuLost, "The graphics card stopped responding. Try again; if it keeps happening, restart the computer or update the graphics driver."),
            Fault::Refused(words) => err(format!("the graphics card could not draw this: {words}")),
        }
    }
}

/// The first fault since the last frame, set by wgpu's callbacks. Without a
/// handler of our own wgpu ends the process on any error.
#[derive(Clone, Default)]
struct Faults(Arc<Mutex<Option<Fault>>>);

impl Faults {
    fn note(&self, fault: Fault, words: &str) {
        let mut held = self.0.lock().unwrap_or_else(|e| e.into_inner());
        // The first cause stands, except that one we have a name for beats one we have not.
        if held.is_none() || (matches!(*held, Some(Fault::Refused(_))) && !matches!(fault, Fault::Refused(_))) {
            eprintln!("[tomada] graphics error: {}", words.trim());
            *held = Some(fault);
        }
    }

    fn any(&self) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    fn take(&self) -> Option<Fault> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    /// Run `work`, and fail if the card reported anything while it ran. wgpu
    /// still panics where it has no way to report, such as waiting for a
    /// device that is gone; that too becomes an error.
    fn watch<T>(&self, work: impl FnOnce() -> Result<T>) -> Result<T> {
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
        match (self.take(), done) {
            (Some(fault), _) => Err(fault.error()),
            (None, Ok(done)) => done,
            (None, Err(panic)) => {
                let words = panic.downcast_ref::<String>().cloned().or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                Err(Fault::of(&words).error())
            }
        }
    }
}

/// A fault for a test to put into the next frame.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GpuFault {
    /// Report a failed allocation in the words wgpu uses for one.
    Memory,
    /// Destroy the device, as a driver reset does.
    Lost,
    /// Ask for a texture larger than the card allows.
    Refused,
    /// Report a lost card once the frame is given to it, before it is fetched.
    LostLate,
    /// Wait for it as long as for a card that is not believed any more.
    Late,
    /// The same for every frame from then on.
    NeverDone,
}

/// The textures and buffers of the last frame, for the next to draw into.
/// Made anew for every frame they would empty and refill the allocator's
/// blocks each time: over 100 MB asked of the driver and given back per
/// frame, which one that frees late runs out of part-way through an export.
/// Every one is cleared or written whole before it is read, so what an
/// earlier frame left in it never shows.
#[derive(Default)]
struct Pool {
    textures: Vec<(TextureKey, wgpu::Texture)>,
    buffers: Vec<(BufferKey, wgpu::Buffer)>,
}

type TextureKey = (u32, u32, wgpu::TextureFormat, wgpu::TextureUsages);
type BufferKey = (u64, wgpu::BufferUsages);

/// The first spare that is just what is asked for, or a new one. Spares of
/// `sort`, the same use in another size, go before a new one is made: the
/// sizes have changed, and the card need not hold the old and the new.
fn reuse<K: PartialEq, T>(spare: &mut Vec<(K, T)>, key: &K, sort: impl Fn(&K) -> bool, make: impl FnOnce() -> T) -> T {
    match spare.iter().position(|(k, _)| k == key) {
        Some(i) => spare.swap_remove(i).1,
        None => {
            spare.retain(|(k, _)| !sort(k));
            make()
        }
    }
}

/// What the renderer has asked of the card, for the log line of a failure.
#[derive(Clone, Default)]
struct Asked {
    /// Frames begun since the renderer started, the one being drawn among them.
    frames: Cell<u64>,
    /// Textures and buffers made since then.
    made: Cell<u64>,
    /// Layers drawn alone since then.
    layers: Cell<u64>,
    /// What the frame being drawn holds, and the most any frame held.
    textures: Cell<u32>,
    buffers: Cell<u32>,
    bytes: Cell<u64>,
    peak: Cell<u64>,
    /// The last thing asked for.
    last: RefCell<String>,
}

impl Asked {
    fn start(&self) {
        self.frames.set(self.frames.get() + 1);
        (self.textures.set(0), self.buffers.set(0), self.bytes.set(0));
    }

    fn take(&self, count: &Cell<u32>, what: impl FnOnce() -> String, bytes: u64) {
        count.set(count.get() + 1);
        self.bytes.set(self.bytes.get() + bytes);
        self.peak.set(self.peak.get().max(self.bytes.get()));
        *self.last.borrow_mut() = what();
    }

    fn line(&self, adapter: &Adapter, width: u32, height: u32) -> String {
        let mb = |bytes: u64| bytes as f64 / 1e6;
        format!(
            "[tomada] graphics failure on {} ({}): frame {} of this renderer at {width}x{height} held {} textures and {} buffers, {:.1} MB, and asked last for {}; the most a frame held was {:.1} MB; {} textures and buffers made in all",
            adapter.name,
            adapter.backend,
            self.frames.get(),
            self.textures.get(),
            self.buffers.get(),
            mb(self.bytes.get()),
            self.last.borrow(),
            mb(self.peak.get()),
            self.made.get()
        )
    }
}

/// Put a test's fault into the frame being drawn, once its textures are made.
fn inject(fault: Option<GpuFault>, device: &wgpu::Device, faults: &Faults) {
    match fault {
        None | Some(GpuFault::LostLate | GpuFault::Late | GpuFault::NeverDone) => {}
        Some(GpuFault::Memory) => {
            let words = "Validation Error\n\nCaused by:\n  In Device::create_texture, label = 'out'\n    Not enough memory left.\n";
            faults.note(Fault::of(words), words);
        }
        Some(GpuFault::Lost) => device.destroy(),
        Some(GpuFault::Refused) => {
            let side = device.limits().max_texture_dimension_2d + 1;
            let _ = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("too large"),
                size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
        }
    }
}

/// A frame given to the card whose pixels have not been fetched.
pub struct Flight {
    width: u32,
    height: u32,
    /// Bytes from one row of the readback to the next.
    row: u32,
    /// Handed over as RGBA, for a live preview; otherwise as RGB.
    rgba: bool,
    readback: wgpu::Buffer,
    submitted: wgpu::SubmissionIndex,
    mapped: std::sync::mpsc::Receiver<std::result::Result<(), wgpu::BufferAsyncError>>,
    /// What it draws with, for a later frame once it has landed.
    used: Pool,
    /// What it asked for: a later frame may be drawing when this one fails.
    asked: Asked,
    marks: Option<Marks>,
    /// Its effect files, when they say which of them ran out of turns.
    files: Vec<Arc<crate::effects::File>>,
}

/// A plate drawn alone into an empty float texture, as it lies on the canvas.
struct Solo {
    plate: wgpu::RenderPipeline,
    /// One that effect files have drawn on.
    alpha: wgpu::RenderPipeline,
}

/// A run of plates and groups drawn as one picture: next to each other in the
/// order in which they are drawn. One scope holds another whole or not at all;
/// the outer one comes first.
#[derive(Clone, Debug)]
pub struct Scope {
    pub plates: std::ops::Range<usize>,
    pub groups: std::ops::Range<usize>,
    /// What is done to the picture. It is as large as the canvas, and its edge goes on past that.
    pub steps: Vec<Step>,
    /// Its opacity, which comes last.
    pub fade: f32,
    /// It is drawn as the mean of so many moments, before its steps: for each
    /// the map from the canvas back to where it lies as drawn, as in [`Group::smear`].
    /// What is round the canvas is drawn too, as far as it can come in. Empty: as it is.
    pub smear: Vec<Affine>,
    /// Its picture lies in a 3D scene, and is laid down as this has it. What is in it is drawn where it is on that picture.
    pub sheet: Option<Sheet>,
    /// Where the canvas is on the flat picture round this one, if it is on one: what its steps see as theirs.
    pub on: Affine,
}

impl Scope {
    /// Whether all of another one is in it.
    fn holds(&self, o: &Scope) -> bool {
        let within = |a: &std::ops::Range<usize>, b: &std::ops::Range<usize>| a.is_empty() || (b.start <= a.start && a.end <= b.end);
        within(&o.plates, &self.plates) && within(&o.groups, &self.groups)
    }
}

pub struct Renderer {
    /// The pipelines that draw onto a scope's canvas, once a frame has a scope.
    deep: Option<deep::Pipes>,
    /// What draws 3D scenes, once a frame has one.
    solid: Option<crate::solid::draw::Gpu>,
    readied: bool,
    asked: Asked,
    /// The layers the last frame drew alone, for the next that has one as it
    /// was. See [`Renderer::forget`].
    finished: Vec<Finished>,
    /// The layers drawn alone in the last frame, kept or not.
    seen: Vec<LayerKey>,
    /// The most bytes kept in `finished`.
    keep_bytes: u64,
    /// One for each frame that was in flight at once.
    pools: Vec<Pool>,
    /// Hand frames over this large, as RGBA: for a live preview or a draft.
    pub(crate) view: Option<(u32, u32)>,
    /// Each of its pixels is the mean of all it covers, so that thin lines stay whole: for a draft.
    pub(crate) shrinking: bool,
    shrink: Option<wgpu::RenderPipeline>,
    /// The canvas is a smaller one than the film's.
    pub(crate) smaller: Option<Smaller>,
    faults: Faults,
    injected: Option<GpuFault>,
    /// The next wait is to be as one that took too long: a test's fault.
    late: Cell<bool>,
    /// Frames given to the card and not fetched since.
    flying: u32,
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter: Adapter,
    tex_layout: wgpu::BindGroupLayout,
    /// Where effect files note a budget they spent, on a card that can.
    told: Option<effects::Told>,
    /// Hashes of the effect files that ran out of turns in the last frame.
    spent: Vec<String>,
    /// What each effect file takes, for the thread that waits.
    clock: Arc<effects::Clock>,
    uniform_layout: wgpu::BindGroupLayout,
    bg_pipe: wgpu::RenderPipeline,
    plate_pipe: wgpu::RenderPipeline,
    acc_pipe: wgpu::RenderPipeline,
    /// What the pixels of the coverage pass hold.
    coverage: wgpu::TextureFormat,
    comp_pipe: wgpu::RenderPipeline,
    /// The composite, into a float layer with premultiplied alpha.
    layer_pipe: wgpu::RenderPipeline,
    blur_pipe: wgpu::RenderPipeline,
    blur_one_pipe: wgpu::RenderPipeline,
    paste_pipe: wgpu::RenderPipeline,
    /// A layer that effects have drawn on.
    fade_pipe: wgpu::RenderPipeline,
    masks: mask_pass::Pipes,
    /// For frames given as their decoder has them: made when one is first drawn.
    yuv_pipe: std::cell::OnceCell<yuv_pass::Pipe>,
    /// The card itself, to try its colours out on.
    card: wgpu::Adapter,
    /// A plate that effect files have drawn on.
    alpha_pipe: wgpu::RenderPipeline,
    /// A picture with alpha at its framed size, onto nothing.
    pub(crate) framing_pipe: wgpu::RenderPipeline,
    /// Plates added up in a layer: opaque ones, and those with alpha.
    add_pipe: wgpu::RenderPipeline,
    add_alpha_pipe: wgpu::RenderPipeline,
    solo: Solo,
    shader: wgpu::ShaderModule,
    /// For gradients: as `tex_layout`, with one more texture.
    ink_layout: wgpu::BindGroupLayout,
    /// Tiles with gradients, on the picture and on a float layer: made when one is first drawn.
    shade_pipes: [std::cell::OnceCell<wgpu::RenderPipeline>; 2],
    /// For pictures and layers that move while the shutter is open: made when one is first drawn.
    moving_pipes: [std::cell::OnceCell<wgpu::RenderPipeline>; 4],
    /// On the picture, and on the canvas of a group.
    smear_pipes: [std::cell::OnceCell<wgpu::RenderPipeline>; 2],
    /// For layers with a blend: by the blend, whether onto a group's canvas, and how it is laid down.
    blend_pipes: RefCell<HashMap<(Blend, bool, &'static str), wgpu::RenderPipeline>>,
    /// For what lies in a 3D scene: made when something first does.
    lying: lying::Pipes,
    /// Effect files compiled so far, by hash.
    compiled: effects::Compiled,
}

fn err(msg: impl Into<String>) -> Error {
    Error::new(Code::Render, msg)
}

/// A wait for a card that took so long may have been given up by wgpu, which does not say so. See [`Renderer::finish`].
pub(crate) const BELIEVED: Duration = Duration::from_secs(55);

/// How such an error begins. The computer may only have been asleep, so the frame is drawn once more.
pub const NOT_DONE: &str = "the graphics card was not done with a frame after a minute";

/// Time since some moment, without what the computer slept. On Windows [`Instant`] counts sleep,
/// on Linux and a Mac it does not.
#[cfg(windows)]
pub(crate) fn awake() -> Duration {
    let mut ticks = 0u64;
    // SAFETY: it writes one number, to a place that is there. It cannot fail with one.
    unsafe { windows_sys::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime(&mut ticks) };
    // Each is 100 ns.
    Duration::from_micros(ticks / 10)
}

#[cfg(not(windows))]
pub(crate) fn awake() -> Duration {
    static BEGAN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    BEGAN.get_or_init(Instant::now).elapsed()
}

/// To be called before the engine ends as it should: what is under way on the card then is no crash of it.
pub fn leaving() {
    yuv_pass::leaving();
}

fn whole(texture: &wgpu::Texture) -> wgpu::TexelCopyTextureInfo<'_> {
    wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All }
}

/// With `TOMADA_TIMING`, the card's own clock read between the passes of one
/// frame: how long each kind of pass took there, apart from any waiting.
struct Marks {
    times: wgpu::QuerySet,
    names: RefCell<Vec<&'static str>>,
    read: wgpu::Buffer,
}

impl Marks {
    const MOST: u32 = 1024;
    const NEEDS: wgpu::Features = wgpu::Features::TIMESTAMP_QUERY.union(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);

    fn new(device: &wgpu::Device) -> Option<Marks> {
        (crate::timing::on() && device.features().contains(Marks::NEEDS)).then(|| Marks {
            times: device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("marks"), ty: wgpu::QueryType::Timestamp, count: Marks::MOST }),
            names: RefCell::default(),
            read: device.create_buffer(&wgpu::BufferDescriptor { label: Some("marks"), size: Marks::MOST as u64 * 8, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false }),
        })
    }

    /// What was drawn since the last mark was `name`.
    fn at(&self, enc: &mut wgpu::CommandEncoder, name: &'static str) {
        let mut names = self.names.borrow_mut();
        if names.len() < Marks::MOST as usize {
            enc.write_timestamp(&self.times, names.len() as u32);
            names.push(name);
        }
    }

    fn collect(&self, enc: &mut wgpu::CommandEncoder, device: &wgpu::Device) {
        let count = self.names.borrow().len() as u32;
        let held = device.create_buffer(&wgpu::BufferDescriptor { label: Some("marks"), size: self.read.size(), usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        enc.resolve_query_set(&self.times, 0..count, &held, 0);
        enc.copy_buffer_to_buffer(&held, 0, &self.read, 0, count as u64 * 8);
    }

    /// `submitted`: the frame they are of, which is there already. The next one is being drawn, and
    /// waiting for that as well would make the measured render another than the one meant.
    fn report(&self, device: &wgpu::Device, submitted: wgpu::SubmissionIndex, period: f32) {
        self.read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::Maintain::WaitForSubmissionIndex(submitted));
        let bytes = self.read.slice(..).get_mapped_range();
        let ticks: Vec<u64> = bytes.chunks_exact(8).map(|b| u64::from_le_bytes(b.try_into().expect("eight bytes"))).collect();
        let names = self.names.borrow();
        let mut frame: Vec<(&'static str, f64)> = Vec::new();
        for (i, name) in names.iter().enumerate().skip(1) {
            let seconds = ticks[i].saturating_sub(ticks[i - 1]) as f64 * period as f64 * 1e-9;
            match frame.iter_mut().find(|f| f.0 == *name) {
                Some(f) => f.1 += seconds,
                None => frame.push((name, seconds)),
            }
        }
        frame.into_iter().for_each(|(name, seconds)| crate::timing::put(name, seconds));
    }
}

/// One coverage pass, and one composite pass of what it holds.
struct Batch {
    segs: std::ops::Range<u32>,
    /// Those next to each other that are painted alike, and whether with gradients.
    tiles: Vec<(std::ops::Range<u32>, bool)>,
}

/// What a stage does, in its order.
enum Work {
    Ink(Batch),
    /// What follows goes on an empty canvas, inside so many others.
    Open(usize),
    /// That one is all there: down with it, so opaque, where it holds anything.
    Close(usize, f32, Option<[u32; 4]>),
}

/// What coverage is added up in, and what the device needs for it. Apple's chips round each sum of half floats another way
/// than the others do: what the many edges of a row add and take away doesn't quite come back to nothing, and leaves a
/// trace beside the shapes. Whole floats do, and Metal can blend them.
fn coverage_format(adapter: &wgpu::Adapter) -> (wgpu::TextureFormat, wgpu::Features) {
    use wgpu::TextureFormat::{R16Float, R32Float};
    let needs = wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES;
    let blends = || adapter.get_texture_format_features(R32Float).flags.contains(wgpu::TextureFormatFeatureFlags::BLENDABLE);
    if adapter.get_info().backend == wgpu::Backend::Metal && adapter.features().contains(needs) && blends() {
        return (R32Float, needs);
    }
    (R16Float, wgpu::Features::empty())
}

impl Renderer {
    /// Picks the best adapter: discrete, integrated, virtual, other, then CPU.
    /// `TOMADA_ADAPTER=<name substring>` forces one.
    pub fn new() -> Result<Renderer> {
        let faults = Faults::default();
        faults.watch(|| Renderer::start(faults.clone()))
    }

    fn start(faults: Faults) -> Result<Renderer> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor { backends: wgpu::Backends::PRIMARY, ..Default::default() });
        let want = std::env::var("TOMADA_ADAPTER").ok().map(|s| s.to_lowercase());
        let mut adapters: Vec<wgpu::Adapter> = instance.enumerate_adapters(wgpu::Backends::PRIMARY);
        if let Some(w) = &want {
            adapters.retain(|a| a.get_info().name.to_lowercase().contains(w.as_str()));
        }
        adapters.sort_by_key(|a| match a.get_info().device_type {
            wgpu::DeviceType::DiscreteGpu => 0,
            wgpu::DeviceType::IntegratedGpu => 1,
            wgpu::DeviceType::VirtualGpu => 2,
            wgpu::DeviceType::Other => 3,
            wgpu::DeviceType::Cpu => 4,
        });
        let adapter = adapters.into_iter().next().ok_or_else(|| err("no usable graphics adapter (Vulkan, DX12 or Metal)"))?;
        let info = adapter.get_info();
        let marks = if crate::timing::on() { adapter.features() & Marks::NEEDS } else { wgpu::Features::empty() };
        let (coverage, blends) = coverage_format(&adapter);
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("tomada"),
                required_features: marks | blends,
                required_limits: wgpu::Limits::default(),
                memory_hints: wgpu::MemoryHints::Performance,
            },
            None,
        ))
        .map_err(|e| match Fault::of(&e.to_string()) {
            Fault::Refused(words) => err(format!("request_device: {words}")),
            fault => fault.error(),
        })?;
        let reported = faults.clone();
        device.on_uncaptured_error(Box::new(move |e| {
            let words = e.to_string();
            reported.note(if matches!(e, wgpu::Error::OutOfMemory { .. }) { Fault::Memory } else { Fault::of(&words) }, &words);
        }));
        let reported = faults.clone();
        device.set_device_lost_callback(move |reason, words| {
            reported.note(Fault::Lost, &format!("device lost: {reason:?} {words}"));
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shaders"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders.wgsl").into()),
        });
        let both = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let uniform_entry = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: both,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let tex_entry = wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let tex_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("uniform+texture"), entries: &[uniform_entry, tex_entry] });
        let ink_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("uniform+two textures"), entries: &[uniform_entry, tex_entry, wgpu::BindGroupLayoutEntry { binding: 2, ..tex_entry }] });
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("uniform"), entries: &[uniform_entry] });

        let seg_attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x2];
        let tile_attrs = TILE_ATTRS;
        let pipeline = |label: &str, layout: &wgpu::BindGroupLayout, vs: &str, fs: &str, buffers: &[wgpu::VertexBufferLayout], topology, format, blend| {
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(label), bind_group_layouts: &[layout], push_constant_ranges: &[] });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module: &shader, entry_point: Some(vs), compilation_options: Default::default(), buffers },
                primitive: wgpu::PrimitiveState { topology, ..Default::default() },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview: None,
                cache: None,
            })
        };
        let add = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let over = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
        };
        use wgpu::TextureFormat as F;
        let (list, strip) = (wgpu::PrimitiveTopology::TriangleList, wgpu::PrimitiveTopology::TriangleStrip);
        let instanced = |stride: usize, attributes| wgpu::VertexBufferLayout { array_stride: stride as u64 * 4, step_mode: wgpu::VertexStepMode::Instance, attributes };
        let bg_pipe = pipeline("background", &tex_layout, "vs_full", "fs_bg", &[], list, F::Rgba8Unorm, None);
        let plate_pipe = pipeline("plate", &tex_layout, "vs_full", "fs_plate", &[], list, F::Rgba8Unorm, Some(over));
        let acc_pipe = pipeline("coverage", &uniform_layout, "vs_acc", "fs_acc", &[instanced(SEG_FLOATS, &seg_attrs)], strip, coverage, Some(wgpu::BlendState { color: add, alpha: add }));
        let comp_pipe = pipeline("composite", &tex_layout, "vs_comp", "fs_comp", &[instanced(TILE_FLOATS, &tile_attrs)], strip, F::Rgba8Unorm, Some(over));
        // Straight-alpha paint over a premultiplied layer leaves it premultiplied.
        let inverse = wgpu::BlendFactor::OneMinusSrcAlpha;
        let build_up = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: inverse, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: inverse, operation: wgpu::BlendOperation::Add },
        };
        let premultiplied_over = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: inverse, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
        };
        let layer_pipe = pipeline("layer", &tex_layout, "vs_comp", "fs_comp", &[instanced(TILE_FLOATS, &tile_attrs)], strip, F::Rgba16Float, Some(build_up));
        let blur_pipe = pipeline("blur", &tex_layout, "vs_full", "fs_blur", &[], list, F::Rgba16Float, None);
        let blur_one_pipe = pipeline("blur", &tex_layout, "vs_full", "fs_blur", &[], list, F::R16Float, None);
        let paste_pipe = pipeline("paste", &tex_layout, "vs_full", "fs_paste", &[], list, F::Rgba8Unorm, Some(premultiplied_over));
        let fade_pipe = pipeline("paste faded", &tex_layout, "vs_full", "fs_paste_faded", &[], list, F::Rgba8Unorm, Some(premultiplied_over));
        let alpha_pipe = pipeline("plate with alpha", &tex_layout, "vs_full", "fs_plate_alpha", &[], list, F::Rgba8Unorm, Some(premultiplied_over));

        let framing_pipe = pipeline("framing with alpha", &tex_layout, "vs_full", "fs_plate_alpha", &[], list, F::Rgba8Unorm, None);
        let add_up = wgpu::BlendState { color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add }, alpha: add };
        let add_pipe = pipeline("plate added", &tex_layout, "vs_full", "fs_plate", &[], list, F::Rgba16Float, Some(add_up));
        let add_alpha_pipe = pipeline("plate with alpha added", &tex_layout, "vs_full", "fs_plate_alpha", &[], list, F::Rgba16Float, Some(wgpu::BlendState { color: add, alpha: add }));
        // Straight alpha into an empty texture that holds it premultiplied.
        let premultiply = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::Zero, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::Zero, operation: wgpu::BlendOperation::Add },
        };
        let solo = Solo {
            plate: pipeline("plate alone", &tex_layout, "vs_full", "fs_plate", &[], list, F::Rgba16Float, Some(premultiply)),
            alpha: pipeline("plate with alpha alone", &tex_layout, "vs_full", "fs_plate_alpha", &[], list, F::Rgba16Float, None),
        };
        let masks = mask_pass::Pipes::new(&device, over, premultiplied_over, premultiply);
        let told = effects::Told::new(&adapter, &device);
        let card = adapter;
        let adapter = Adapter {
            name: info.name.clone(),
            backend: format!("{:?}", info.backend),
            device_type: format!("{:?}", info.device_type),
            driver: format!("{} {}", info.driver, info.driver_info).trim().to_string(),
            software: info.device_type == wgpu::DeviceType::Cpu,
        };
        eprintln!("[tomada] adapter: {} | {} | {}", adapter.name, adapter.backend, adapter.device_type);
        Ok(Renderer { yuv_pipe: Default::default(), card, deep: None, solid: None, readied: false, asked: Asked::default(), pools: Vec::new(), view: None, shrinking: false, shrink: None, smaller: None, finished: Vec::new(), seen: Vec::new(), keep_bytes: KEEP_BYTES, faults, injected: None, late: Cell::new(false), flying: 0, device, queue, adapter, tex_layout, told, spent: Vec::new(), clock: Default::default(), uniform_layout, bg_pipe, plate_pipe, acc_pipe, coverage, comp_pipe, layer_pipe, blur_pipe, blur_one_pipe, paste_pipe, fade_pipe, alpha_pipe, framing_pipe, add_pipe, add_alpha_pipe, solo, shader, ink_layout, shade_pipes: Default::default(), moving_pipes: Default::default(), smear_pipes: Default::default(), blend_pipes: Default::default(), lying: Default::default(), compiled: Default::default(), masks })
    }

    /// For tiles painted with gradients, onto the picture or a `float` layer.
    fn shade_pipe(&self, float: bool) -> &wgpu::RenderPipeline {
        self.shade_pipes[float as usize].get_or_init(|| {
            use wgpu::BlendFactor::{One, OneMinusSrcAlpha, SrcAlpha, Zero};
            let part = |src_factor, dst_factor| wgpu::BlendComponent { src_factor, dst_factor, operation: wgpu::BlendOperation::Add };
            // The same two as for colours.
            let (format, alpha) = if float { (wgpu::TextureFormat::Rgba16Float, part(One, OneMinusSrcAlpha)) } else { (wgpu::TextureFormat::Rgba8Unorm, part(Zero, One)) };
            let blend = Some(wgpu::BlendState { color: part(SrcAlpha, OneMinusSrcAlpha), alpha });
            let whole = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("gradients"), bind_group_layouts: &[&self.ink_layout], push_constant_ranges: &[] });
            let tiles = wgpu::VertexBufferLayout { array_stride: TILE_FLOATS as u64 * 4, step_mode: wgpu::VertexStepMode::Instance, attributes: &TILE_ATTRS };
            self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("gradients"),
                layout: Some(&whole),
                vertex: wgpu::VertexState { module: &self.shader, entry_point: Some("vs_comp"), compilation_options: Default::default(), buffers: &[tiles] },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState { module: &self.shader, entry_point: Some("fs_shade"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })] }),
                multiview: None,
                cache: None,
            })
        })
    }

    pub fn adapter(&self) -> &Adapter {
        &self.adapter
    }

    /// Begin to try out whether the card makes the colours of videos as FFmpeg does, and with
    /// `timed` whether it is quick at it. See [`yuv_pass::trial`].
    pub(crate) fn try_colours(&self, timed: bool, marks: Option<&[std::path::PathBuf]>) -> yuv_pass::Trial {
        yuv_pass::trial(&self.card, timed, marks)
    }

    /// Draw one frame. Returns packed RGB8, `width * height * 3` bytes.
    /// Without a background the canvas starts black. Plates go over it in
    /// order, and each group after as many of them as it says, in order; a group with a blur is composited alone, blurred and then laid
    /// over what is already there.
    ///
    /// Whatever the card reports while the frame is drawn is the call's
    /// error, and no pixels are returned. The renderer is then best dropped:
    /// that gives back all its memory, and a lost device never recovers.
    pub fn render(&mut self, width: u32, height: u32, background: Option<&Rgba>, plates: &[Plate], groups: &[Group]) -> Result<Vec<u8>> {
        self.render_in(width, height, background, plates, groups, &[])
    }

    /// [`Renderer::render`] with runs of them drawn as one picture.
    pub fn render_in(&mut self, width: u32, height: u32, background: Option<&Rgba>, plates: &[Plate], groups: &[Group], scopes: &[Scope]) -> Result<Vec<u8>> {
        self.render_of(width, height, background.map(Image::Rgba), plates, groups, scopes)
    }

    fn render_of(&mut self, width: u32, height: u32, background: Option<Image>, plates: &[Plate], groups: &[Group], scopes: &[Scope]) -> Result<Vec<u8>> {
        let flight = self.launch(width, height, background, plates, groups, scopes)?;
        self.land(flight)
    }

    fn area_pipe(&self) -> wgpu::RenderPipeline {
        let layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("shrink"), bind_group_layouts: &[&self.tex_layout], push_constant_ranges: &[] });
        self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("shrink"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &self.shader, entry_point: Some("vs_full"), compilation_options: Default::default(), buffers: &[] },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState { module: &self.shader, entry_point: Some("fs_area"), compilation_options: Default::default(), targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())] }),
            multiview: None,
            cache: None,
        })
    }

    /// Where the whole canvas lies, for an effect that is drawn on all of it.
    fn canvas(&self, width: u32, height: u32) -> crate::effects::look::Place {
        self.smaller.map_or_else(|| crate::effects::look::Place::whole(width, height), |s| s.place())
    }

    /// Give a frame to the card and return while it is drawn; [`Renderer::land`]
    /// waits for its pixels. The next frame can be launched before this one lands.
    pub fn launch(&mut self, width: u32, height: u32, background: Option<Image>, plates: &[Plate], groups: &[Group], scopes: &[Scope]) -> Result<Flight> {
        let faults = self.faults.clone();
        let late = self.injected == Some(GpuFault::LostLate);
        self.asked.start();
        let out = faults.watch(|| {
            self.compile(effects::files(steps_of(plates, groups, scopes)))?;
            if self.deep.is_none() && (!scopes.is_empty() || groups.iter().any(|g| g.solid.is_some()) || groups.iter().flat_map(|g| &g.paints).any(|p| !p.folds.is_empty())) {
                self.deep = Some(deep::Pipes::new(&self.device, &self.tex_layout, &self.masks));
            }
            if self.shrinking && self.shrink.is_none() {
                self.shrink = Some(self.area_pipe());
            }
            self.draw(width, height, background, plates, groups, scopes)
        });
        if out.is_err() {
            let before = if self.flying > 0 { "; or the frame before it failed, which was still being drawn" } else { "" };
            eprintln!("{}{before}", self.asked.line(&self.adapter, width, height));
            return out;
        }
        self.flying += 1;
        if late {
            faults.note(Fault::Lost, "a test's fault");
        }
        out
    }

    /// Wait until the card has done all it was given. An error when that failed, or cannot be known.
    pub(super) fn finish(&self) -> Result<()> {
        self.wait(wgpu::Maintain::Wait, || self.device.poll(wgpu::Maintain::Poll).is_queue_empty().then_some(()))
    }

    /// Wait for the card with `once`, or on a processor that draws in its place until `done` gives something.
    ///
    /// wgpu waits a minute at the most, and then says that all is done, also when it is not: what is read
    /// back then is whatever lay there, without a word of error. A processor can need longer for a large
    /// frame. It is asked whether it is done instead, as often as it takes. A card is over long before that;
    /// one that was not is not believed.
    fn wait<T>(&self, once: wgpu::Maintain, done: impl Fn() -> Option<T>) -> Result<T> {
        let began = Instant::now();
        loop {
            if !self.adapter.software {
                let _ = self.device.poll(once.clone());
            }
            // Time asleep counts here, for a driver's own wait may count it too.
            if self.late.take() || !self.adapter.software && began.elapsed() >= BELIEVED {
                return Err(err(format!("{NOT_DONE}. Nothing of it was kept; try again, with fewer or smaller things in the frame")));
            }
            let there = done();
            self.sound()?;
            if let Some(there) = there {
                return Ok(there);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Wait until the card has drawn all it was given, and fail if that failed.
    /// What is given to it next then answers for its own faults and time only.
    pub fn settle(&mut self) -> Result<()> {
        let faults = self.faults.clone();
        let out = faults.watch(|| {
            self.finish()
        });
        self.flying = 0;
        if out.is_err() {
            eprintln!("[tomada] graphics failure on {} ({}): frame {} of this renderer or one before it, still being drawn", self.adapter.name, self.adapter.backend, self.asked.frames.get());
        }
        out
    }

    /// The pixels of a launched frame, as [`Renderer::render`] gives them.
    pub fn land(&mut self, flight: Flight) -> Result<Vec<u8>> {
        let faults = self.faults.clone();
        let (width, height, asked) = (flight.width, flight.height, flight.asked.clone());
        let out = faults.watch(|| self.read(flight));
        self.flying = self.flying.saturating_sub(1);
        if out.is_err() {
            eprintln!("{}", asked.line(&self.adapter, width, height));
        }
        out
    }

    /// Seconds that a look at each 3D scene took that was drawn to find that out, since this was last asked.
    pub(crate) fn tasted(&mut self) -> Vec<f64> {
        self.solid.as_mut().map(|s| std::mem::take(&mut s.tasted)).unwrap_or_default()
    }

    /// Give back the textures and buffers kept for the next frame.
    pub fn release(&mut self) {
        self.finished.clear();
        self.seen.clear();
        self.pools.clear();
        if let Some(solid) = &mut self.solid {
            solid.release();
        }
        self.readied = false;
    }

    /// How much of the card's memory 3D scenes may keep that are not on screen: a sixth of what a card of its own has, up to
    /// 1 GB. Pictures take more there, as places for them are powers of two large: a quarter of the card mostly, and a third at
    /// the worst. Where it shares the computer's, or doesn't say, only as much as for what was on screen last.
    pub fn scenes_kept(&self) -> u64 {
        let own = self.card.get_info().device_type == wgpu::DeviceType::DiscreteGpu;
        (if own { self.memory() / 6 } else { 0 }).clamp(crate::solid::draw::KEEP, 1 << 30)
    }

    /// Bytes of memory that the card has for itself, or 0 where that is not known.
    fn memory(&self) -> u64 {
        #[cfg(any(windows, target_os = "linux"))]
        // SAFETY: only asked, and nothing of it is kept.
        let vulkan = unsafe {
            self.card.as_hal::<wgpu::hal::api::Vulkan, _, _>(|card| card.map(|card| {
                let told = card.shared_instance().raw_instance().get_physical_device_memory_properties(card.raw_physical_device());
                // The first bit: it is the card's own.
                told.memory_heaps[..told.memory_heap_count as usize].iter().filter(|h| h.flags.as_raw() & 1 != 0).map(|h| h.size).max().unwrap_or(0)
            }))
        };
        #[cfg(not(any(windows, target_os = "linux")))]
        let vulkan = None;
        #[cfg(windows)]
        // SAFETY: as above.
        let direct = || unsafe { self.card.as_hal::<wgpu::hal::api::Dx12, _, _>(|card| card.and_then(|card| card.raw_adapter().GetDesc1().ok()).map(|d| d.DedicatedVideoMemory as u64)) };
        #[cfg(not(windows))]
        let direct = || None;
        vulkan.or_else(direct).unwrap_or(0)
    }

    /// A 3D scene that is on screen soon stays on the card. Whether all of it is there.
    pub fn touch(&mut self, shapes: &[Arc<crate::solid::Shape>]) -> bool {
        self.solid.as_mut().is_some_and(|s| s.touch(shapes))
    }

    /// Bytes of the shapes and pictures of 3D scenes on the card. For tests.
    pub fn scenes_held(&self) -> u64 {
        self.solid.as_ref().map_or(0, |s| s.bytes())
    }

    /// Get the 3D scenes of a film ready on the card: see [`crate::solid::draw::Gpu::prepare`]. After an error this renderer is
    /// to be let go, also where the card had no room: work it was given then may be half done.
    pub fn prepare(&mut self, scenes: &[Vec<Arc<crate::solid::Shape>>], stop: &dyn Fn() -> bool) -> Result<()> {
        if scenes.is_empty() && self.solid.is_none() {
            return Ok(());
        }
        let (faults, later) = (self.faults.clone(), self.scenes_kept());
        let injected = self.injected.take();
        self.readied = !scenes.is_empty();
        faults.watch(|| {
            let mut drawer = self.solid.take().unwrap_or_else(|| crate::solid::draw::Gpu::new(&self.device, &self.queue));
            inject(injected, &self.device, &faults);
            drawer.prepare(&self.device, &self.queue, scenes, later, &|| stop() || faults.any());
            if crate::timing::on() {
                // With the last frames of videos, which are not among all.
                let later = if crate::solid::draw::is_short() { crate::solid::draw::KEEP } else { later };
                let mb = |n: u64| n >> 20;
                eprintln!("[tomada] 3D scenes on the card: {} MB of {} MB for all {} of the film, at most {} MB; the card has {} MB", mb(drawer.bytes()), mb(crate::solid::draw::Gpu::all(scenes)), scenes.len(), mb(later), mb(self.memory()));
            }
            self.solid = Some(drawer);
            Ok(())
        })
    }

    /// Whether scenes were made ready that nobody has asked for.
    pub fn readied(&self) -> bool {
        self.readied
    }

    /// Bytes of the textures held for the next frame: those it draws into, and
    /// the layers that are kept. For tests.
    pub(crate) fn held(&self) -> u64 {
        let textures = self.pools.iter().flat_map(|p| &p.textures).chain(self.finished.iter().map(|f| &f.texture));
        textures.map(|((w, h, format, _), _)| *w as u64 * *h as u64 * format.block_copy_size(None).unwrap_or(4) as u64).sum()
    }

    /// Draw every layer of the next frame anew, whatever the last one left. A
    /// clean render starts so, and depends on nothing drawn before it.
    pub fn forget(&mut self) {
        self.seen.clear();
        let kept = self.finished.drain(..).map(|f| f.texture);
        if self.pools.is_empty() {
            self.pools.push(Pool::default());
        }
        self.pools.last_mut().expect("put there").textures.extend(kept);
    }

    /// The effect files, by hash, with a loop that ran out of turns in the
    /// last frame; those pixels are magenta. The checks let none through.
    pub fn spent(&self) -> &[String] {
        &self.spent
    }

    /// Put a fault into the next frame.
    pub fn fail_next(&mut self, fault: GpuFault) {
        self.injected = Some(fault);
    }

    /// Stop here if the card has already reported a fault; [`Faults::watch`]
    /// puts the fault itself in place of this error.
    fn sound(&self) -> Result<()> {
        if self.faults.any() {
            return Err(err("the graphics card reported a fault"));
        }
        Ok(())
    }

    fn draw(&mut self, width: u32, height: u32, background: Option<Image>, plates: &[Plate], groups: &[Group], scopes: &[Scope]) -> Result<Flight> {
        self.spent.clear();
        effects::held_up("others");
        // Which effect files are drawn, in the places where each can say that it ran out of turns.
        let files = effects::apart_from_each_other(effects::files(steps_of(plates, groups, scopes)));
        let told = self.told.as_ref().filter(|_| !files.is_empty());
        let (w, h) = (width, height);
        let clock = crate::timing::start();
        let injected = self.injected.take();
        if matches!(injected, Some(GpuFault::Late | GpuFault::NeverDone)) {
            self.late.set(true);
        }
        let mut drawer = self.solid.take();
        let (device, queue) = (&self.device, &self.queue);
        use wgpu::TextureFormat as F;
        use wgpu::TextureUsages as U;
        // What this frame takes leaves `spare` for `used`, so nothing serves
        // twice in one frame; what it does not take is let go at the end.
        let spare = RefCell::new(self.pools.pop().unwrap_or_default());
        let used = RefCell::new(Pool::default());
        let asked = &self.asked;
        let tex = |label: &str, w: u32, h: u32, format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
            let key = (w, h, format, usage);
            let bytes = w as u64 * h as u64 * format.block_copy_size(None).unwrap_or(4) as u64;
            asked.take(&asked.textures, || format!("texture '{label}' {w}x{h} {format:?}, {:.1} MB", bytes as f64 / 1e6), bytes);
            let texture = reuse(&mut spare.borrow_mut().textures, &key, |k| (k.2, k.3) == (format, usage), || {
                asked.made.set(asked.made.get() + 1);
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
            });
            used.borrow_mut().textures.push((key, texture.clone()));
            texture
        };
        // Passes of effects and of layers are drawn in the order they are made
        // here, so one can draw into what an earlier one is done with. All of
        // these are in `used` as well.
        let idle: RefCell<Vec<(TextureKey, wgpu::Texture)>> = RefCell::default();
        let scratch = |label: &str, w: u32, h: u32, format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
            let at = idle.borrow().iter().position(|(k, _)| *k == (w, h, format, usage));
            match at {
                Some(at) => idle.borrow_mut().swap_remove(at).1,
                None => tex(label, w, h, format, usage),
            }
        };
        let done = |texture: wgpu::Texture| idle.borrow_mut().push(((texture.width(), texture.height(), texture.format(), texture.usage()), texture));
        let kept_buffer = |label: &str, size: u64, usage| {
            let key = (size, usage);
            asked.take(&asked.buffers, || format!("buffer '{label}', {:.1} MB", size as f64 / 1e6), size);
            let buffer = reuse(&mut spare.borrow_mut().buffers, &key, |k| k.1 == usage, || {
                asked.made.set(asked.made.get() + 1);
                device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
            });
            used.borrow_mut().buffers.push((key, buffer.clone()));
            buffer
        };
        let buffer = |label: &str, bytes: &[u8], usage: wgpu::BufferUsages| {
            let size = bytes.len().max(64).next_multiple_of(4) as u64;
            // Outlines change in number from frame to frame; round up so their buffers still fit.
            let size = if usage.contains(wgpu::BufferUsages::VERTEX) { size.next_power_of_two().min(device.limits().max_buffer_size).max(size) } else { size };
            let b = kept_buffer(label, size, usage | wgpu::BufferUsages::COPY_DST);
            queue.write_buffer(&b, 0, bytes);
            b
        };
        let layout = |bytes_per_row: u32, rows: u32| wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bytes_per_row), rows_per_image: Some(rows) };

        // Consecutive groups without a blur are one stage and go straight to
        // the picture, exactly as a frame without any blur is drawn. Each
        // blurred group is a stage of its own.
        let mut stages: Vec<Stage> = Vec::new();
        // The first group of each. No stage lies over the edge of a scope.
        let mut firsts: Vec<usize> = Vec::new();
        let canvas = Area::new(0, 0, w as i64, h as i64);
        // What of the canvas and round it the picture of each scope is drawn on: more than the one it is in where it moves.
        let mut areas: Vec<Area> = Vec::new();
        // And where one that moves then shows, if that is known.
        let mut shows: Vec<Option<Area>> = Vec::new();
        for (i, scope) in scopes.iter().enumerate() {
            let outer = (0..i).rev().find(|o| scopes[*o].holds(scope)).map_or(canvas, |o| areas[o]);
            // What lies in a scene is somewhere else on its own picture.
            let elsewhere = scopes.iter().enumerate().any(|(o, s)| o != i && s.sheet.is_some() && scope.holds(s));
            if let Some(sheet) = &scope.sheet {
                let ink = groups.iter().enumerate().filter(|(i, _)| scope.groups.contains(i)).filter_map(|(_, g)| if elsewhere { Some(lying::area(sheet.rest)) } else { g.reach(sheet) }).reduce(Area::round);
                let area = ink.and_then(|ink| lying::needed(sheet, ink, outer)).unwrap_or(Area::new(0, 0, 64, 64));
                areas.push(area);
                shows.push(Some(sheet.shows(lying::rect(area), lying::rect(outer)).map_or(Area::new(0, 0, 0, 0), |r| lying::area(r).grown(1))));
            } else if scope.smear.is_empty() {
                areas.push(outer);
                shows.push(None);
            } else {
                let inside = plates.iter().enumerate().filter(|(i, _)| scope.plates.contains(i)).map(|(_, p)| p.extent(w, h));
                let ink = inside.chain(groups.iter().enumerate().filter(|(i, _)| scope.groups.contains(i)).map(|(_, g)| g.extent()));
                let ink = ink.reduce(|a, b| Some(a?.round(b?))).flatten().filter(|_| !elsewhere);
                areas.push(roomy(outer, &scope.smear, ink));
                shows.push(ink.and_then(|ink| through(scope.smear.iter().filter_map(|m| shutter::inverse(*m)), ink)));
            }
        }
        // Of something in a scope: that of the innermost it is in.
        let area_of = |within: &dyn Fn(&Scope) -> bool| scopes.iter().rposition(within).map_or(canvas, |s| areas[s]);
        let size = |a: Area| ((a.x1 - a.x0) as u32, (a.y1 - a.y0) as u32);
        let plate_sizes: Vec<(u32, u32)> = (0..plates.len()).map(|i| size(area_of(&|s| s.plates.contains(&i)))).collect();
        let edge = |i: usize| scopes.iter().any(|s| !s.groups.is_empty() && (s.groups.start == i || s.groups.end == i));
        // The groups inside a drawing are known only there.
        let folded = |paints: &[Paint]| paints.iter().any(|p| !p.folds.is_empty());
        for (i, group) in groups.iter().enumerate() {
            let radius = blur_radius(group.blur);
            match stages.last_mut() {
                Some(last) if radius == 0 && group.looks.is_none() && group.smear.is_empty() && group.sheet.is_none() && group.solid.is_none() && !last.alone() && last.over == group.over && !edge(i) && !folded(&group.paints) && !last.paints.iter().any(|p| !p.folds.is_empty()) => last.paints.extend(group.paints.iter()),
                _ => {
                    firsts.push(i);
                    stages.push(Stage { paints: group.paints.iter().collect(), sigma: group.blur, radius, over: group.over, looks: group.looks.as_ref(), smear: &group.smear, sheet: group.sheet.as_ref(), solid: group.solid.as_deref(), work: Vec::new() });
                }
            }
        }
        // A layer drawn alone has a texture of its own, as large as what it can
        // show, unless the last frame left it as it is now.
        let plans: Vec<Option<window::Plan>> = stages
            .iter()
            .zip(&firsts)
            .map(|(s, first)| {
                let canvas = area_of(&|scope| scope.groups.contains(first));
                // Seen through altogether, or scaled to nothing.
                let nothing = s.looks.is_some_and(|l| l.fade <= 0.0 || l.place.scale() < 1.0e-9);
                if !s.alone() || nothing {
                    return None;
                }
                if let Some(sheet) = s.sheet {
                    let reaches = s.looks.map_or(Vec::new(), |l| l.reaches());
                    let seen = lying::needed(sheet, lying::reach(s.ink(), s.radius as i64, &reaches, sheet)?, canvas)?;
                    return window::plan(seen, s.ink(), s.radius as i64, &reaches);
                }
                // What the canvas shows of it at any moment, with no more room round it than there is for an effect.
                let seen = if s.smear.is_empty() { canvas } else { through(s.smear.iter().copied(), canvas)?.both(canvas.grown(window::MOST)) };
                if seen.is_empty() {
                    return None;
                }
                // A scene may show anywhere on the canvas.
                window::plan(seen, if s.solid.is_some() { Some(Area::new(0, 0, w as i64, h as i64)) } else { s.ink() }, s.radius as i64, &s.looks.map_or(Vec::new(), |l| l.reaches()))
            })
            .collect();
        let mut left = std::mem::take(&mut self.finished);
        let mut finished: Vec<Finished> = Vec::new();
        let layers: Vec<Option<(LayerKey, Option<usize>)>> = stages
            .iter()
            .zip(&plans)
            .map(|(stage, plan)| {
                let plan = plan.as_ref()?;
                let key = stage.key();
                let again = left.iter().position(|f| f.key == key && f.plan == *plan).map(|at| {
                    finished.push(left.swap_remove(at));
                    finished.len() - 1
                });
                Some((key, again))
            })
            .collect();
        spare.borrow_mut().textures.extend(left.into_iter().map(|f| f.texture));
        // Which of the others are kept for the next frame: first those that were
        // there in the last one too and had no room, as they seem to stand still.
        let mut room = self.keep_bytes.saturating_sub(finished.iter().map(|f| f.plan.bytes()).sum());
        let mut keep = vec![false; stages.len()];
        for stood in [true, false] {
            for (i, layer) in layers.iter().enumerate() {
                if let (Some((key, None)), Some(plan)) = (layer, &plans[i]) {
                    if !keep[i] && self.seen.contains(key) == stood && plan.bytes() <= room {
                        room -= plan.bytes();
                        keep[i] = true;
                    }
                }
            }
        }
        self.seen = layers.iter().flatten().map(|(key, _)| *key).collect();
        // The coverage atlas is as large as the largest target, so any tile, clipped to its target, fits.
        let (mut lw, mut lh) = areas.iter().fold((w, h), |(w, h), a| (w.max(size(*a).0), h.max(size(*a).1)));
        for (plan, layer) in plans.iter().zip(&layers) {
            if let (Some(plan), Some((_, None))) = (plan, layer) {
                lw = lw.max((plan.window.x1 - plan.window.x0) as u32);
                lh = lh.max((plan.window.y1 - plan.window.y0) as u32);
            }
        }

        let out_tex = tex("out", w, h, F::Rgba8Unorm, U::RENDER_ATTACHMENT | U::COPY_SRC | U::TEXTURE_BINDING);
        let acc_tex = tex("coverage", lw, lh, self.coverage, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING);
        let out_view = out_tex.create_view(&Default::default());
        let acc_view = acc_tex.create_view(&Default::default());
        let atlas_uniform = buffer("atlas", bytemuck::cast_slice(&[lw as f32, lh as f32, w as f32, h as f32, 0.0, 0.0, 0.0, 0.0]), wgpu::BufferUsages::UNIFORM);
        let bind = |label: &str, layout: &wgpu::BindGroupLayout, buf: &wgpu::Buffer, view: Option<&wgpu::TextureView>| {
            let mut entries = vec![wgpu::BindGroupEntry { binding: 0, resource: buf.as_entire_binding() }];
            if let Some(v) = view {
                entries.push(wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(v) });
            }
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(label), layout, entries: &entries })
        };
        let acc_bind = bind("coverage", &self.uniform_layout, &atlas_uniform, None);
        let comp_bind = bind("composite", &self.tex_layout, &atlas_uniform, Some(&acc_view));

        // The passes that make RGB8 of decoders' planes, before all others.
        let converts: RefCell<Vec<(wgpu::BindGroup, wgpu::TextureView)>> = RefCell::default();
        let upload = |label: &str, image: Image| {
            let write = |to: &wgpu::Texture, bytes: &[u8], row: u32| queue.write_texture(whole(to), bytes, layout(row, to.height()), to.size());
            match image {
                Image::Rgba(img) => {
                    let src = tex(label, img.width, img.height, F::Rgba8Unorm, U::TEXTURE_BINDING | U::COPY_DST);
                    write(&src, &img.data, img.width * 4);
                    src
                }
                Image::Planes(yuv::Planes { shape, data }) => {
                    let sample = shape.kind.sample() as u32;
                    let planes = shape.planes().map(|(from, w, h)| {
                        let plane = tex("plane", w, h, yuv_pass::format(shape.kind), U::TEXTURE_BINDING | U::COPY_DST);
                        write(&plane, &data[from..][..(w * sample) as usize * h as usize], w * sample);
                        plane.create_view(&Default::default())
                    });
                    let given = yuv_pass::Given::of(shape);
                    let table = |label: &str, bytes: &[u8]| buffer(label, bytes, wgpu::BufferUsages::STORAGE);
                    let (uniform, across, down) = (buffer("planes", &given.uniform, wgpu::BufferUsages::UNIFORM), table("planes across", &given.across), table("planes down", &given.down));
                    let src = tex(label, shape.width, shape.height, F::Rgba8Unorm, U::TEXTURE_BINDING | U::RENDER_ATTACHMENT);
                    let pipe = self.yuv_pipe.get_or_init(|| yuv_pass::Pipe::new(device));
                    converts.borrow_mut().push((pipe.bind(device, [&uniform, &across, &down], [&planes[0], &planes[1], &planes[2]]), src.create_view(&Default::default())));
                    src
                }
            }
        };
        let bg_bind = background.map(|img| {
            let src = upload("background", img);
            let uniform = buffer("background", bytemuck::cast_slice(&[0.0, 0.0, img.width() as f32, img.height() as f32, w as f32, h as f32, 0.0, 0.0]), wgpu::BufferUsages::UNIFORM);
            bind("background", &self.tex_layout, &uniform, Some(&src.create_view(&Default::default())))
        });

        // A blurred plate: drawn at its framed size into `framed`, blurred
        // across into `across` and down into `blurred`, which is then placed.
        struct Prepared {
            framed: wgpu::TextureView,
            framing: wgpu::BindGroup,
            clear: bool,
            across: wgpu::TextureView,
            blur_across: wgpu::BindGroup,
            blurred: wgpu::TextureView,
            blur_down: wgpu::BindGroup,
        }
        let mut prepared: Vec<Prepared> = Vec::new();
        let mut mask_passes: Vec<mask_pass::Pass> = Vec::new();
        // The passes of all masks are drawn one after the other, after those of all effects: one can
        // draw into what an earlier one of them is done with, and no effect can.
        let mask_idle: RefCell<Vec<mask_pass::Held>> = RefCell::default();
        let as_held = |texture: wgpu::Texture| mask_pass::Held { view: texture.create_view(&Default::default()), texture };
        let lent = mask_pass::Lent {
            device,
            target: &|label, w, h, format| {
                let at = mask_idle.borrow().iter().position(|t| (t.texture.width(), t.texture.height(), t.texture.format()) == (w, h, format));
                match at {
                    Some(at) => mask_idle.borrow_mut().swap_remove(at),
                    None => as_held(tex(label, w, h, format, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING)),
                }
            },
            done: &|held| mask_idle.borrow_mut().push(held),
            upload: &|label, w, h, bytes| {
                let t = tex(label, w, h, F::R8Unorm, U::TEXTURE_BINDING | U::COPY_DST);
                queue.write_texture(whole(&t), bytes, layout(w, h), wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
                as_held(t)
            },
            uniform: &|label, data| buffer(label, bytemuck::cast_slice(data), wgpu::BufferUsages::UNIFORM),
            blur: &|label, uniform, view| bind(label, &self.tex_layout, uniform, Some(view)),
        };
        // The passes that effect files draw, in order.
        let mut runs: Vec<effects::Run> = Vec::new();
        // Each with the part of it that is held, which is another where an effect draws past its edge.
        let (plate_binds, parts): (Vec<wgpu::BindGroup>, Vec<Lies>) = plates
            .iter()
            .zip(&plate_sizes)
            .map(|(plate, (w, h))| {
                let (w, h) = (*w, *h);
                let img = plate.image;
                let src = upload("plate", img);
                // The framed picture is held at most as large as a texture may be;
                // past that it is held smaller, and blurred less by as much.
                let (fw, fh): (u32, u32) = [plate.width, plate.height].map(|side| ((side * plate.held).round() as u32).clamp(1, MAX_FRAMED)).into();
                let blur = if self.smaller.is_some() { plate.blur.min(MAX_BLUR) } else { plate.blur };
                let sigma = blur * (fw as f64 / plate.width.max(1.0)).min(fh as f64 / plate.height.max(1.0)).min(1.0);
                let radius = blur_radius(sigma);
                let mut part = Lies::of(plate);
                let make = effects::Make { tex: &scratch, done: &done, buffer: &buffer, bind: &bind, files: &files };
                // On a smaller canvas a picture that was read whole has many pixels for one: all of them count. Not where
                // the edge of a cutout is worked out of them, nor before a blur, which takes them all by itself.
                let mut source = (src.create_view(&Default::default()), (img.width(), img.height()));
                if self.smaller.is_some() && plate.mask.is_none_or(|m| m.edge.clean <= 0.0) && (radius == 0 || !plate.steps.is_empty()) {
                    let largest = plate.moves.iter().map(|m| m.scale).fold(plate.scale, f64::max);
                    let shown = if plate.steps.is_empty() { largest } else { plate.held };
                    let times = effects::thinned(source.1, (plate.width * shown / f64::from(source.1.0)).max(plate.height * shown / f64::from(source.1.1)));
                    source = self.halved(source.0, source.1, times, &make, &mut runs);
                }
                let (src, (sw, sh)) = if !plate.steps.is_empty() {
                    let (made, held, lies) = self.steps(plate, &source.0, source.1, (fw, fh), (w, h), &make, &mut runs);
                    part = lies;
                    (made, (held.0 as f64, held.1 as f64))
                } else if radius == 0 {
                    (source.0, (f64::from(source.1.0), f64::from(source.1.1)))
                } else {
                    let target = |label: &str, format| tex(label, fw, fh, format, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING).create_view(&Default::default());
                    let (framed, across, blurred) = (target("framed", F::Rgba8Unorm), target("framed blurred across", F::Rgba16Float), target("framed blurred", F::Rgba16Float));
                    let (hw, hh) = (fw as f64 / 2.0, fh as f64 / 2.0);
                    let data = [1.0, 0.0, 0.0, 1.0, hw, hh, hw, hh, img.width() as f64, img.height() as f64, fw as f64, fh as f64, 1.0, 1.0, 0.0, 0.0].map(|v| v as f32);
                    let framing = bind("framing", &self.tex_layout, &buffer("framing", bytemuck::cast_slice(&data), wgpu::BufferUsages::UNIFORM), Some(&src.create_view(&Default::default())));
                    let weights = gaussian(sigma, radius);
                    let uniform = |label: &str, step: [f32; 2]| {
                        // The fourth value asks for the edge pixels to be repeated past the edge.
                        let mut data = vec![step[0], step[1], radius as f32, 1.0, fw as f32, fh as f32, 0.0, 0.0];
                        data.extend_from_slice(&weights);
                        buffer(label, bytemuck::cast_slice(&data), wgpu::BufferUsages::UNIFORM)
                    };
                    let blur_across = bind("plate blur across", &self.tex_layout, &uniform("plate blur across", [1.0, 0.0]), Some(&framed));
                    let blur_down = bind("plate blur down", &self.tex_layout, &uniform("plate blur down", [0.0, 1.0]), Some(&across));
                    let view = blurred.clone();
                    prepared.push(Prepared { framed, framing, clear: plate.clear, across, blur_across, blurred, blur_down });
                    let (view, (sw, sh)) = self.halve(plate, view, (fw, fh), &make, &mut runs);
                    (view, (sw as f64, sh as f64))
                };
                // A canvas pixel goes back into the picture by the opposite turn and scale.
                let (cos, sin) = turn(plate.rotation);
                let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
                let data = [
                    cos / plate.scale, sin / plate.scale, -sin / plate.scale, cos / plate.scale,
                    cx + plate.x, cy + plate.y, part.middle.0, part.middle.1,
                    sw, sh, part.size.0, part.size.1,
                    plate.scale, plate.opacity, 0.0, 0.0,
                ]
                .map(|v| v as f32);
                // Beside that, for one that moves while the shutter is open, all its places.
                let alpha = !plate.steps.is_empty() || plate.clear;
                let while_open = |head: Vec<f32>| {
                    if plate.moves.is_empty() {
                        return head;
                    }
                    let count = [plate.moves.len().min(shutter::MOST) as f32, alpha as u8 as f32, 0.0, 0.0];
                    let rows = plate.moves.iter().map(|m| {
                        let (cos, sin) = turn(m.rotation);
                        [cos / m.scale, sin / m.scale, -sin / m.scale, cos / m.scale, cx + m.x, cy + m.y, m.scale, 0.0]
                    });
                    moments(&[&head[..], &count[..]].concat(), rows)
                };
                if let Some(mask) = plate.mask {
                    let source = self.masks.upload(mask, &lent);
                    let grid = [mask.fit.width as f64 / plate.width, mask.fit.height as f64 / plate.height, mask.fit.margin as f64, mask.invert as u8 as f64].map(|v| v as f32);
                    let edge = mask.edge;
                    let soft = edge.background.map(|s| if self.smaller.is_some() { s.min(MAX_BLUR) } else { s }).map(|s| s * (fw as f64 / plate.width.max(1.0)).min(1.0));
                    // From nothing to a pixel and a half the soft background comes in, so a focus pull starts at the picture itself.
                    let behind = [soft.map_or(0.0, |s| (s / 1.5).min(1.0)), edge.background_only as u8 as f64, 0.0, 0.0].map(|v| v as f32);
                    let mut own = src.clone();
                    // Of the background alone nobody sees the edge.
                    let shown = if edge.clean > 0.0 && !edge.background_only {
                        let size = (sw as u32, sh as u32);
                        let fine = !plate.steps.is_empty() || radius > 0;
                        let sides = self.masks.sides(mask, &source, &src, size, &lent, &mut mask_passes);
                        let refined = self.masks.refined(mask, &source, &sides, &src, edge.clean, &lent, &mut mask_passes);
                        own = self.masks.cleaned(mask, &refined, &sides, &src, size, edge.clean, fine, &lent, &mut mask_passes).view;
                        sides.done(&lent);
                        let shown = self.masks.plan(mask, &refined.view, &lent, &mut mask_passes);
                        (lent.done)(refined);
                        shown
                    } else {
                        self.masks.plan(mask, &source.view, &lent, &mut mask_passes)
                    };
                    let uniform = buffer("masked plate", bytemuck::cast_slice(&while_open([&data[..], &grid[..], &behind[..]].concat())), wgpu::BufferUsages::UNIFORM);
                    if let Some(sigma) = soft {
                        let behind = self.masks.behind(mask, &src, &shown.view, (fw, fh), sigma, &lent, &mut mask_passes);
                        return (self.masks.bind_before(device, &uniform, [&own, &shown.view, &behind.view, &src]), part);
                    }
                    return (self.masks.bind(device, &uniform, &own, &shown.view), part);
                }
                let uniform = buffer("plate", bytemuck::cast_slice(&while_open(data.to_vec())), wgpu::BufferUsages::UNIFORM);
                (bind("plate", &self.tex_layout, &uniform, Some(&src)), part)
            })
            .unzip();

        // Two plates made one by a transition: each drawn alone on a canvas of
        // its own, and the effect file from those two onto a third.
        struct Joined {
            alone: Vec<(wgpu::TextureView, Option<usize>)>,
            run: Vec<effects::Run>,
            laid: wgpu::BindGroup,
        }
        let joined: Vec<Option<Joined>> = plates
            .iter()
            .enumerate()
            .map(|(i, plate)| {
                let (Step::Look(look), side) = plate.join? else { return None };
                let area = area_of(&|s| s.plates.contains(&i));
                let ((cw, ch), (w, h)) = ((w, h), size(area));
                let float = |label: &str| scratch(label, w, h, F::Rgba16Float, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING);
                let (from, to) = match side {
                    Side::In { with } => (i.checked_sub(1).filter(|_| with), Some(i)),
                    Side::Out => (Some(i), None),
                };
                let (before, after, made) = (float("transition from"), float("transition to"), float("transition"));
                let view = |t: &wgpu::Texture| t.create_view(&Default::default());
                let (from, to) = ((view(&before), from), (view(&after), to));
                let mut run = Vec::new();
                let make = effects::Make { tex: &scratch, done: &done, buffer: &buffer, bind: &bind, files: &files };
                self.look(look, &self.canvas(cw, ch).from(area.x0, area.y0), [0, 0, w, h], (&from.0, Some(&to.0)), &made, &make, &mut run);
                done(before);
                done(after);
                let whole = buffer("paste", bytemuck::cast_slice(&[0.0f32, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]), wgpu::BufferUsages::UNIFORM);
                Some(Joined { alone: vec![from, to], run, laid: bind("paste", &self.tex_layout, &whole, Some(&view(&made))) })
            })
            .collect();

        // Shelf-pack each shape's bounds inside its stage's target into the
        // atlas. A batch is one coverage pass plus one composite pass;
        // overflow starts a new batch. A stage without a blur targets the
        // canvas; one drawn alone targets its own window.
        let mut segs: Vec<f32> = Vec::new();
        let mut tiles: Vec<f32> = Vec::new();
        // What the gradients are, four numbers a pixel.
        let mut inks: Vec<[f32; 4]> = Vec::new();
        for (((stage, plan), layer), first) in stages.iter_mut().zip(&plans).zip(&layers).zip(&firsts) {
            if stage.alone() && layer.is_none_or(|(_, again)| again.is_some()) {
                continue;
            }
            // The target in canvas coordinates.
            let target = plan.as_ref().map_or_else(|| area_of(&|s| s.groups.contains(first)), |p| p.window);
            let [left, top, right, bottom] = [target.x0, target.y0, target.x1, target.y1].map(|v| v as f64);
            let (mut cx, mut cy, mut shelf) = (0u32, 0u32, 0u32);
            let mut seg_start = (segs.len() / SEG_FLOATS) as u32;
            // Of the tiles of this batch, up to where each run of gradients or of colours goes.
            let mut alike: Vec<(std::ops::Range<u32>, bool)> = Vec::new();
            // The faded groups that are open, each with the box round what is in it.
            let mut open: Vec<((u32, f32), Option<Area>)> = Vec::new();
            for paint in stage.paints.iter().map(Some).chain([None]) {
                if paint.is_some_and(|p| p.color[3] <= 0.0) {
                    continue;
                }
                let folds = paint.map_or(&[][..], |p| &p.folds);
                let same = open.iter().zip(folds).take_while(|(o, f)| o.0 == **f).count();
                if same < open.len() || same < folds.len() {
                    if !alike.is_empty() {
                        stage.work.push(Work::Ink(Batch { segs: seg_start..(segs.len() / SEG_FLOATS) as u32, tiles: std::mem::take(&mut alike) }));
                    }
                    seg_start = (segs.len() / SEG_FLOATS) as u32;
                    (cx, cy, shelf) = (0, 0, 0);
                    while open.len() > same {
                        let ((_, fade), holds) = open.pop().expect("there is one");
                        stage.work.push(Work::Close(open.len(), fade, holds.map(|a| a.within(&target))));
                        if let Some((outer, holds)) = open.last_mut().zip(holds) {
                            outer.1 = Some(outer.1.map_or(holds, |a| a.round(holds)));
                        }
                    }
                    for fold in &folds[same..] {
                        stage.work.push(Work::Open(open.len()));
                        open.push((*fold, None));
                    }
                }
                let Some(paint) = paint else { break };
                for shape in paint.shapes.iter().copied() {
                    let tx0 = shape.bounds.x0.floor().max(left);
                    let ty0 = shape.bounds.y0.floor().max(top);
                    let tx1 = shape.bounds.x1.ceil().min(right);
                    let ty1 = shape.bounds.y1.ceil().min(bottom);
                    if shape.is_empty() || tx1 <= tx0 || ty1 <= ty0 {
                        continue;
                    }
                    let (tw, th) = ((tx1 - tx0) as u32, (ty1 - ty0) as u32);
                    if cx + tw > lw {
                        cx = 0;
                        cy += shelf;
                        shelf = 0;
                    }
                    if cy + th > lh {
                        stage.work.push(Work::Ink(Batch { segs: seg_start..(segs.len() / SEG_FLOATS) as u32, tiles: std::mem::take(&mut alike) }));
                        seg_start = (segs.len() / SEG_FLOATS) as u32;
                        (cx, cy, shelf) = (0, 0, 0);
                    }
                    let (ax, ay) = (cx as f32, cy as f32);
                    cx += tw;
                    shelf = shelf.max(th);
                    // Coverage adds up in 16-bit floats, which hold steps of 1/256 exactly up to 8. With
                    // so many edges what rounding leaves could be seen beside the shape, so their
                    // heights are put on such steps: at most 1/512 of a pixel off.
                    let many = shape.segs.len() > MANY_EDGES;
                    let step = |y: f64| if many { (y * 256.0).round() / 256.0 } else { y };
                    for s in &shape.segs {
                        let (mut x0, mut y0, mut x1, mut y1) = (s[0], s[1], s[2], s[3]);
                        if y0.max(y1) <= ty0 || y0.min(y1) >= ty1 || x0.min(x1) >= tx1 {
                            continue;
                        }
                        // Clip to the tile's rows in f64, then make everything relative to
                        // the tile corner before the f32 cast.
                        let (sx0, sy0, dxdy) = (x0, y0, (x1 - x0) / (y1 - y0));
                        let clip = |y: f64| (sx0 + (y.clamp(ty0, ty1) - sy0) * dxdy, y.clamp(ty0, ty1));
                        (x0, y0) = clip(y0);
                        (x1, y1) = clip(y1);
                        (y0, y1) = (step(y0), step(y1));
                        // Level as the card sees it, in 32 bits: the edge has no area, and the shader
                        // would divide by its height, spoiling the row up to the right of the tile.
                        if (y0 - ty0) as f32 == (y1 - ty0) as f32 || x0.min(x1) >= tx1 {
                            continue;
                        }
                        if x0.max(x1) <= tx0 {
                            // Entirely left of the tile: every pixel is fully to its right.
                            x0 = tx0 - 1.0;
                            x1 = tx0 - 1.0;
                        }
                        let rx0 = x0.min(x1).floor().max(tx0);
                        let (ry0, ry1) = (y0.min(y1).floor(), y0.max(y1).ceil());
                        segs.extend_from_slice(&[
                            (rx0 - tx0) as f32, (ry0 - ty0) as f32, (tx1 - tx0) as f32, (ry1 - ty0) as f32,
                            (x0 - tx0) as f32, (y0 - ty0) as f32, (x1 - tx0) as f32, (y1 - ty0) as f32,
                            ax, ay,
                        ]);
                    }
                    // Where the tile lands in its target, in the target's own pixels.
                    let dst = [(tx0 - left) as u32, (ty0 - top) as u32, (tx1 - left) as u32, (ty1 - top) as u32];
                    tiles.extend_from_slice(&[dst[0] as f32, dst[1] as f32, dst[2] as f32, dst[3] as f32, ax, ay, if paint.even_odd { 1.0 } else { 0.0 }, 0.0]);
                    match &paint.brush {
                        None => tiles.extend_from_slice(&paint.color),
                        Some(brush) => {
                            tiles.extend_from_slice(&[inks.len() as f32, 0.0, 0.0, paint.color[3]]);
                            inks.extend(brush.texels((tx0, ty0)));
                        }
                    }
                    let (n, shaded) = ((tiles.len() / TILE_FLOATS) as u32, paint.brush.is_some());
                    match alike.last_mut().filter(|(_, was)| *was == shaded) {
                        Some((run, _)) => run.end = n,
                        None => alike.push((n - 1..n, shaded)),
                    }
                    if let Some((_, holds)) = open.last_mut() {
                        let tile = Area::new(tx0 as i64, ty0 as i64, tx1 as i64, ty1 as i64);
                        *holds = Some(holds.map_or(tile, |a| a.round(tile)));
                    }
                }
            }
            if !alike.is_empty() {
                stage.work.push(Work::Ink(Batch { segs: seg_start..(segs.len() / SEG_FLOATS) as u32, tiles: alike }));
            }
        }
        if inks.len() as u32 > INK_ROW * 8192 {
            return Err(err("the gradients of this frame are more than a graphics card takes at once"));
        }
        // The gradients of all stages on one texture, row by row.
        let inks_view = (!inks.is_empty()).then(|| {
            let rows = (inks.len() as u32).div_ceil(INK_ROW);
            inks.resize((rows * INK_ROW) as usize, [0.0; 4]);
            let held = tex("gradients", INK_ROW, rows, F::Rgba32Float, U::TEXTURE_BINDING | U::COPY_DST);
            queue.write_texture(whole(&held), bytemuck::cast_slice(&inks), layout(INK_ROW * 16, rows), wgpu::Extent3d { width: INK_ROW, height: rows, depth_or_array_layers: 1 });
            held.create_view(&Default::default())
        });
        let seg_buf = buffer("segments", bytemuck::cast_slice(&segs), wgpu::BufferUsages::VERTEX);
        let tile_buf = buffer("tiles", bytemuck::cast_slice(&tiles), wgpu::BufferUsages::VERTEX);

        // What each layer drawn alone needs to be made, and to be laid down.
        struct Alone {
            making: Option<Making>,
            laid: wgpu::BindGroup,
            /// What makes the smaller pictures that its far parts are laid from.
            halves: Vec<lying::Half>,
        }
        struct Making {
            /// The picture of a 3D scene, laid on the layer first, and where.
            solid: Option<(wgpu::BindGroup, [u32; 4])>,
            layer: wgpu::TextureView,
            ink: wgpu::BindGroup,
            /// Across and down, when it has a blur of its own.
            blur: Vec<effects::Run>,
            steps: Vec<effects::Run>,
        }
        // A picture that lies at `from`, laid at every moment onto one whose corner is that of `onto`.
        let smeared = |smear: &[Affine], from: Area, onto: Area, fade: f32| {
            let head = [-from.x0 as f32, -from.y0 as f32, fade, smear.len().min(shutter::MOST) as f32];
            let (x, y) = (onto.x0 as f64, onto.y0 as f64);
            let data = moments(&head, smear.iter().map(|[a, b, c, d, e, f]| [*a, *c, a * x + c * y + e, 0.0, *b, *d, b * x + d * y + f, 0.0]));
            buffer("smear", bytemuck::cast_slice(&data), wgpu::BufferUsages::UNIFORM)
        };
        const LAYER: wgpu::TextureUsages = U::RENDER_ATTACHMENT.union(U::TEXTURE_BINDING);
        // Scenes are drawn before the frame itself, each look of them handed to the card by itself.
        let mut solids: Vec<Option<wgpu::Texture>> = Vec::new();
        if stages.iter().all(|s| s.solid.is_none()) {
            // No scene in sight: what the last one needed goes back, but for what a preview has made ready.
            drawer.iter_mut().for_each(|d| if self.readied { d.pause() } else { d.release() });
        }
        for (stage, layer) in stages.iter().zip(&layers) {
            let wanted = stage.solid.filter(|_| matches!(layer, Some((_, None))));
            solids.push(wanted.map(|frame| drawer.get_or_insert_with(|| crate::solid::draw::Gpu::new(device, queue)).draw(device, queue, frame, (w, h))).transpose()?);
        }
        let alone: Vec<Option<Alone>> = stages
            .iter()
            .zip(&plans)
            .zip(&layers)
            .enumerate()
            .map(|(i, ((stage, plan), layer))| {
                let (plan, (key, again)) = (plan.as_ref()?, layer.as_ref()?);
                let window = plan.window;
                // Laid on a scope's canvas, a pixel there is another of the picture's.
                let onto = area_of(&|s| s.groups.contains(&firsts[i]));
                let (tw, th) = ((window.x1 - window.x0) as u32, (window.y1 - window.y0) as u32);
                let make = effects::Make { tex: &scratch, done: &done, buffer: &buffer, bind: &bind, files: &files };
                let lay = |view: &wgpu::TextureView| {
                    let fade = stage.looks.map_or(1.0, |l| l.fade);
                    if let Some(sheet) = stage.sheet {
                        return self.lie(sheet, view, (window, plan.laid), onto, fade, &make);
                    }
                    if !stage.smear.is_empty() {
                        return (bind("smear", &self.tex_layout, &smeared(&stage.smear, window, onto, fade), Some(view)), Vec::new());
                    }
                    let uniform = buffer("paste", bytemuck::cast_slice(&[(onto.x0 - window.x0) as f32, (onto.y0 - window.y0) as f32, fade, 0.0, 0.0, 0.0, 0.0, 0.0]), wgpu::BufferUsages::UNIFORM);
                    (bind("paste", &self.tex_layout, &uniform, Some(view)), Vec::new())
                };
                if let Some(again) = again {
                    let view = finished[*again].texture.1.create_view(&Default::default());
                    let (laid, halves) = lay(&view);
                    return Some(Alone { making: None, laid, halves });
                }
                self.asked.layers.set(self.asked.layers.get() + 1);
                // Two textures, drawn into in turn.
                let one = scratch("layer", tw, th, F::Rgba16Float, LAYER);
                let view = one.create_view(&Default::default());
                let uniform = buffer("layer", bytemuck::cast_slice(&[lw as f32, lh as f32, tw as f32, th as f32, 0.0, 0.0, 0.0, 0.0]), wgpu::BufferUsages::UNIFORM);
                let ink = bind("layer", &self.tex_layout, &uniform, Some(&acc_view));
                let solid = solids[i].as_ref().map(|picture| {
                    let uniform = buffer("paste", bytemuck::cast_slice(&[window.x0 as f32, window.y0 as f32, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]), wgpu::BufferUsages::UNIFORM);
                    (bind("3D scene", &self.tex_layout, &uniform, Some(&picture.create_view(&Default::default()))), canvas.within(&window))
                });
                let mut turn = effects::Turn::new((tw, th), one);
                let mut blur = Vec::new();
                if stage.radius > 0 {
                    self.blurred(stage.sigma, true, plan.blur.map(|a| a.within(&window)), &mut turn, &make, &mut blur);
                }
                let mut steps = Vec::new();
                if let Some(looks) = stage.looks {
                    let areas: Vec<[u32; 4]> = plan.steps.iter().map(|a| a.within(&window)).collect();
                    let place = looks.place.from(window.x0, window.y0);
                    self.chain(&looks.steps, &areas, &place, looks.place.scale(), &mut turn, &make, &mut steps);
                }
                let last = turn.last();
                let (laid, halves) = lay(&last.create_view(&Default::default()));
                turn.rest().into_iter().for_each(&done);
                // Out of the pool, so that no other layer draws over it, or free once it is laid down.
                let at = used.borrow().textures.iter().position(|(_, t)| *t == last);
                match at.filter(|_| keep[i]) {
                    Some(at) => {
                        let texture = used.borrow_mut().textures.swap_remove(at);
                        finished.push(Finished { key: *key, plan: plan.clone(), texture });
                    }
                    None => done(last),
                }
                Some(Alone { making: Some(Making { solid, layer: view, ink, blur, steps }), laid, halves })
            })
            .collect();

        // Everything that is drawn, in its order, and which stretch of that each scope is.
        let mut order: Vec<Drawn> = Vec::new();
        let mut next = 0;
        for (s, stage) in stages.iter().enumerate() {
            let over = stage.over.min(plates.len());
            order.extend((next..over).map(Drawn::Plate));
            next = next.max(over);
            order.push(Drawn::Stage(s));
        }
        order.extend((next..plates.len()).map(Drawn::Plate));
        // A canvas for each depth and size, drawn into by one scope after the other.
        let mut canvases: Vec<(usize, wgpu::Texture)> = Vec::new();
        struct Whole {
            from: usize,
            to: usize,
            canvas: wgpu::TextureView,
            steps: Vec<effects::Run>,
            laid: wgpu::BindGroup,
            /// What of the canvas and round it is on its own.
            area: Area,
            lies: bool,
            halves: Vec<lying::Half>,
            smears: bool,
            /// What it is laid on, where that is known and not all.
            reach: Option<[u32; 4]>,
        }
        let mut wholes: Vec<Whole> = Vec::new();
        for ((scope, area), shows) in scopes.iter().zip(&areas).zip(&shows) {
            let (w, h) = size(*area);
            let holds = |d: &Drawn| match d {
                Drawn::Plate(i) => scope.plates.contains(i),
                Drawn::Stage(s) => scope.groups.contains(&firsts[*s]),
            };
            let (Some(from), Some(last)) = (order.iter().position(holds), order.iter().rposition(holds)) else { continue };
            let depth = wholes.iter().filter(|w| w.from <= from && last < w.to).count();
            let first = match canvases.iter().find(|(d, t)| *d == depth && (t.width(), t.height()) == (w, h)) {
                Some((_, there)) => there.clone(),
                None => {
                    let new = tex("group", w, h, F::Rgba16Float, LAYER);
                    canvases.push((depth, new.clone()));
                    new
                }
            };
            let onto = wholes.iter().rfind(|w: &&Whole| w.from <= from && last < w.to).map_or(canvas, |w| w.area);
            let canvas_view = first.create_view(&Default::default());
            let make = effects::Make { tex: &scratch, done: &done, buffer: &buffer, bind: &bind, files: &files };
            let mut turn = effects::Turn::new((w, h), first.clone());
            let mut steps = Vec::new();
            let (mut place, mut part) = (self.canvas(canvas.x1 as u32, canvas.y1 as u32).from(area.x0, area.y0), self.smaller.map_or(1.0, |s| s.part));
            if scope.on != crate::svg::IDENTITY {
                (place.there, part) = (crate::svg::compose(scope.on, place.there), part * scope.on[0]);
            }
            self.chain(&scope.steps, &vec![[0, 0, w, h]; scope.steps.len()], &place, part, &mut turn, &make, &mut steps);
            let held = turn.last();
            let smears = !scope.smear.is_empty();
            let view = held.create_view(&Default::default());
            let laid = match (&scope.sheet, smears) {
                (Some(sheet), _) => Err(self.lie(sheet, &view, (*area, *area), onto, scope.fade, &make)),
                (None, true) => Ok(smeared(&scope.smear, *area, onto, scope.fade)),
                (None, false) => Ok(buffer("group", bytemuck::cast_slice(&[(onto.x0 - area.x0) as f32, (onto.y0 - area.y0) as f32, scope.fade, 0.0, 0.0, 0.0, 0.0, 0.0]), wgpu::BufferUsages::UNIFORM)),
            };
            let (laid, halves) = laid.map_or_else(|lies| lies, |uniform| (bind("group", &self.tex_layout, &uniform, Some(&view)), Vec::new()));
            // What it was drawn through serves again, but for the canvas: the next scope of this depth starts there.
            turn.rest().into_iter().chain([held]).filter(|t| *t != first).for_each(&done);
            wholes.push(Whole { from, to: last + 1, canvas: canvas_view, steps, laid, area: *area, lies: scope.sheet.is_some(), halves, smears, reach: shows.map(|s| s.within(&onto)) });
        }

        // A stage that goes straight onto a canvas of another size than the picture's.
        let straight: Vec<Option<wgpu::BindGroup>> = stages
            .iter()
            .zip(&firsts)
            .map(|(stage, first)| {
                let area = area_of(&|s| s.groups.contains(first));
                (!stage.alone() && area != canvas).then(|| {
                    let (w, h) = size(area);
                    let uniform = buffer("atlas", bytemuck::cast_slice(&[lw as f32, lh as f32, w as f32, h as f32, 0.0, 0.0, 0.0, 0.0]), wgpu::BufferUsages::UNIFORM);
                    bind("composite", &self.tex_layout, &uniform, Some(&acc_view))
                })
            })
            .collect();

        // What a stage needs beside that: the gradients for its canvas, and one more canvas for each group faded in it.
        struct Extra {
            shades: Option<wgpu::BindGroup>,
            folds: Vec<wgpu::TextureView>,
            closes: Vec<wgpu::BindGroup>,
        }
        let mut sheets: Vec<(usize, wgpu::Texture)> = Vec::new();
        let extras: Vec<Extra> = stages
            .iter()
            .zip(&plans)
            .zip(&firsts)
            .map(|((stage, plan), first)| {
                let (w, h) = size(plan.as_ref().map_or_else(|| area_of(&|s| s.groups.contains(first)), |p| p.window));
                let shaded = stage.work.iter().any(|w| matches!(w, Work::Ink(b) if b.tiles.iter().any(|t| t.1)));
                let shades = inks_view.as_ref().filter(|_| shaded).map(|inks| {
                    let uniform = buffer("atlas", bytemuck::cast_slice(&[lw as f32, lh as f32, w as f32, h as f32, 0.0, 0.0, 0.0, 0.0]), wgpu::BufferUsages::UNIFORM);
                    let views = [&acc_view, inks].into_iter().zip(1..).map(|(v, binding)| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(v) });
                    let entries: Vec<_> = std::iter::once(wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }).chain(views).collect();
                    device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("gradients"), layout: &self.ink_layout, entries: &entries })
                });
                let deepest = stage.work.iter().filter_map(|w| if let Work::Open(depth) = w { Some(depth + 1) } else { None }).max().unwrap_or(0);
                let folds: Vec<wgpu::TextureView> = (0..deepest)
                    .map(|depth| {
                        let there = sheets.iter().find(|(d, t)| *d == depth && (t.width(), t.height()) == (w, h)).map(|(_, t)| t.clone());
                        let sheet = there.unwrap_or_else(|| {
                            let new = tex("faded group of a drawing", w, h, F::Rgba16Float, LAYER);
                            sheets.push((depth, new.clone()));
                            new
                        });
                        sheet.create_view(&Default::default())
                    })
                    .collect();
                let closes = stage.work.iter().filter_map(|work| {
                    let Work::Close(depth, fade, _) = work else { return None };
                    let uniform = buffer("paste", bytemuck::cast_slice(&[0.0, 0.0, *fade, 0.0, 0.0, 0.0, 0.0, 0.0]), wgpu::BufferUsages::UNIFORM);
                    Some(bind("faded group of a drawing", &self.tex_layout, &uniform, Some(&folds[*depth])))
                });
                Extra { shades, closes: closes.collect(), folds }
            })
            .collect();

        inject(injected, device, &self.faults);
        self.sound()?;
        let clock = crate::timing::add("gpu: make textures and upload", clock);
        if let Some(told) = told {
            told.start(queue);
        }
        let mut enc = device.create_command_encoder(&Default::default());
        let marks = Marks::new(device);
        let mark = |enc: &mut wgpu::CommandEncoder, name| marks.iter().for_each(|m| m.at(enc, name));
        mark(&mut enc, "");
        let attach = |view, load| Some(wgpu::RenderPassColorAttachment { view, resolve_target: None, ops: wgpu::Operations { load, store: wgpu::StoreOp::Store } });
        for (bind, onto) in converts.borrow().iter() {
            self.yuv_pipe.get().expect("made for the first").draw(&mut enc, bind, onto);
        }
        mark(&mut enc, "card: colours of the clips");
        for p in &prepared {
            for (label, view, pipe, bind) in [("framing", &p.framed, if p.clear { &self.framing_pipe } else { &self.plate_pipe }, &p.framing), ("plate blur across", &p.across, &self.blur_pipe, &p.blur_across), ("plate blur down", &p.blurred, &self.blur_pipe, &p.blur_down)] {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some(label), color_attachments: &[attach(view, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT))], ..Default::default() });
                pass.set_pipeline(pipe);
                pass.set_bind_group(0, bind, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        mark(&mut enc, "card: frame and blur clips");
        self.run(&mut enc, &runs)?;
        mark(&mut enc, "card: effect files");
        for p in &mask_passes {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some(p.label), color_attachments: &[attach(&p.target, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT))], ..Default::default() });
            pass.set_pipeline(self.masks.of(&p.pipe, [&self.blur_pipe, &self.blur_one_pipe]));
            pass.set_bind_group(0, &p.bind, &[]);
            pass.draw(0..3, 0..1);
        }
        mark(&mut enc, "card: masks");
        // What effect files leave has an alpha of its own, premultiplied; a mask applies to either.
        let smear_pipe = |deep: bool| self.smear_pipes[deep as usize].get_or_init(|| if deep { Onto::Group } else { Onto::Picture }.pipeline(device, &self.tex_layout, &self.shader, "vs_full", "fs_smear"));
        let moving = |plate: &Plate, onto: Onto| match (plate.mask.is_some(), plate.softens()) {
            (true, before) => self.masks.moving(device, before, onto),
            (false, _) => self.moving_pipes[onto as usize].get_or_init(|| onto.pipeline(device, &self.tex_layout, &self.shader, "vs_full", "fs_plate_moving")),
        };
        let plate_pipe = |plate: &Plate, added: bool| match (plate.mask.is_some(), plate.steps.is_empty() && !plate.clear, added) {
            _ if !plate.moves.is_empty() => moving(plate, if added { Onto::Added } else { Onto::Picture }),
            _ if plate.softens() => if added { &self.masks.before_added } else { &self.masks.before },
            (false, true, false) => &self.plate_pipe,
            (false, false, false) => &self.alpha_pipe,
            (true, true, false) => &self.masks.plate,
            (true, false, false) => &self.masks.plate_alpha,
            (false, true, true) => &self.add_pipe,
            (false, false, true) => &self.add_alpha_pipe,
            (true, true, true) => &self.masks.plate_added,
            (true, false, true) => &self.masks.plate_alpha_added,
        };
        // Only the pixels a plate can reach are worked out: a small picture costs what it covers.
        let scissor = |p: &mut wgpu::RenderPass, i: usize| {
            let (w, h) = plate_sizes[i];
            let reach = plates[i].reach(parts[i], w, h);
            reach.map(|[x, y, width, height]| p.set_scissor_rect(x, y, width, height)).is_some()
        };
        // One of two that a dissolve mixes, added to what the layer holds.
        let draw_one = |p: &mut wgpu::RenderPass, i: usize| {
            if scissor(p, i) {
                p.set_pipeline(plate_pipe(&plates[i], true));
                p.set_bind_group(0, &plate_binds[i], &[]);
                p.draw(0..3, 0..1);
            }
        };
        // Two that a dissolve mixes are added up on a layer of their own first.
        let mut mixes: Vec<Option<wgpu::BindGroup>> = (0..plates.len()).map(|_| None).collect();
        let pairs = (0..plates.len().saturating_sub(1)).filter(|i| plates[*i].mixed);
        let layers_of: Vec<(usize, wgpu::TextureView)> = pairs.map(|i| (i, tex("two clips mixed", plate_sizes[i].0, plate_sizes[i].1, F::Rgba16Float, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING).create_view(&Default::default()))).collect();
        for (i, view) in &layers_of {
            let i = *i;
            {
                let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("two clips mixed"), color_attachments: &[attach(view, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT))], ..Default::default() });
                draw_one(&mut p, i);
                draw_one(&mut p, i + 1);
            }
            let uniform = buffer("two clips mixed", bytemuck::cast_slice(&[0f32; 8]), wgpu::BufferUsages::UNIFORM);
            mixes[i] = Some(bind("two clips mixed", &self.tex_layout, &uniform, Some(view)));
        }
        let draw_plate = |p: &mut wgpu::RenderPass, i: usize, deep: Option<&deep::Pipes>| {
            if matches!(plates.get(i + 1), Some(Plate { join: Some((_, Side::In { with: true })), .. })) {
                return;
            }
            if i > 0 && mixes[i - 1].is_some() {
                return;
            }
            let (w, h) = plate_sizes[i];
            if let Some(mixed) = &mixes[i] {
                p.set_scissor_rect(0, 0, w, h);
                p.set_pipeline(deep.map_or(&self.paste_pipe, |d| &d.paste));
                p.set_bind_group(0, mixed, &[]);
            } else if let Some(joined) = &joined[i] {
                p.set_scissor_rect(0, 0, w, h);
                p.set_pipeline(deep.map_or(&self.fade_pipe, |d| &d.fade));
                p.set_bind_group(0, &joined.laid, &[]);
            } else if scissor(p, i) {
                p.set_pipeline(match deep {
                    Some(_) if !plates[i].moves.is_empty() => moving(&plates[i], Onto::Group),
                    Some(d) => d.plate(&plates[i]),
                    None => plate_pipe(&plates[i], false),
                });
                p.set_bind_group(0, &plate_binds[i], &[]);
            } else {
                return;
            }
            p.draw(0..3, 0..1);
        };
        for joined in joined.iter().flatten() {
            for (target, plate) in &joined.alone {
                let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("transition"), color_attachments: &[attach(target, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT))], ..Default::default() });
                let Some(i) = plate.filter(|i| scissor(&mut p, *i)) else { continue };
                p.set_pipeline(match (plates[i].mask.is_some(), plates[i].steps.is_empty() && !plates[i].clear) {
                    _ if !plates[i].moves.is_empty() => moving(&plates[i], Onto::Alone),
                    _ if plates[i].softens() => &self.masks.before_solo,
                    (false, true) => &self.solo.plate,
                    (false, false) => &self.solo.alpha,
                    (true, true) => &self.masks.solo,
                    (true, false) => &self.masks.solo_alpha,
                });
                p.set_bind_group(0, &plate_binds[i], &[]);
                p.draw(0..3, 0..1);
            }
            self.run(&mut enc, &joined.run)?;
        }
        let clear = wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT);
        // The scopes that begin at a place in the order, the outer ones first, and where they all end or begin.
        let begins = |at: usize| wholes.iter().enumerate().filter(move |(_, s)| s.from == at).map(|(i, _)| i);
        let bounds = |at: usize| wholes.iter().any(|s| s.from == at || s.to == at);
        // Plates next to each other from `at` on, up to the edge of a scope.
        let run = |at: usize| (at..order.len()).take_while(|i| matches!(order[*i], Drawn::Plate(_)) && (*i == at || !bounds(*i))).count();
        // The plates below every group go down with the background.
        let mut at = if begins(0).next().is_some() { 0 } else { run(0) };
        {
            let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("background"),
                color_attachments: &[attach(&out_view, wgpu::LoadOp::Clear(wgpu::Color::BLACK))],
                ..Default::default()
            });
            if let Some(bg_bind) = &bg_bind {
                p.set_pipeline(&self.bg_pipe);
                p.set_bind_group(0, bg_bind, &[]);
                p.draw(0..3, 0..1);
            }
            for drawn in &order[..at] {
                if let Drawn::Plate(i) = drawn {
                    draw_plate(&mut p, *i, None);
                }
            }
        }
        mark(&mut enc, "card: lay background and clips");
        // Those being drawn, the innermost last.
        let mut open: Vec<usize> = Vec::new();
        loop {
            while let Some(whole) = open.last().map(|i| &wholes[*i]).filter(|s| s.to == at) {
                // It is all there: its effects, and down with it on what it lies on.
                open.pop();
                self.run(&mut enc, &whole.steps)?;
                self.shrink_far(&mut enc, &whole.halves);
                let (onto, pipe) = match open.last() {
                    Some(outer) if whole.lies => (&wholes[*outer].canvas, self.sheet_pipe(true)),
                    None if whole.lies => (&out_view, self.sheet_pipe(false)),
                    Some(outer) => (&wholes[*outer].canvas, if whole.smears { smear_pipe(true) } else { self.deep.as_ref().map_or(&self.fade_pipe, |d| &d.fade) }),
                    None => (&out_view, if whole.smears { smear_pipe(false) } else { &self.fade_pipe }),
                };
                let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("group"), color_attachments: &[attach(onto, wgpu::LoadOp::Load)], ..Default::default() });
                p.set_pipeline(pipe);
                p.set_bind_group(0, &whole.laid, &[]);
                match whole.reach {
                    Some([.., 0, _] | [.., 0]) => continue,
                    Some([x, y, across, down]) => p.set_scissor_rect(x, y, across, down),
                    None => {}
                }
                p.draw(0..3, 0..1);
                drop(p);
                mark(&mut enc, "card: groups as one picture");
            }
            if at == order.len() {
                break;
            }
            for i in begins(at) {
                drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("group"), color_attachments: &[attach(&wholes[i].canvas, clear)], ..Default::default() }));
                open.push(i);
            }
            // The picture, or the canvas of the innermost scope.
            let (onto, deep, area) = match open.last() {
                Some(i) => (&wholes[*i].canvas, self.deep.as_ref(), wholes[*i].area),
                None => (&out_view, None, canvas),
            };
            let s = match order[at] {
                Drawn::Stage(s) => s,
                Drawn::Plate(_) => {
                    let count = run(at);
                    let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("plates"), color_attachments: &[attach(onto, wgpu::LoadOp::Load)], ..Default::default() });
                    for drawn in &order[at..at + count] {
                        if let Drawn::Plate(i) = drawn {
                            draw_plate(&mut p, *i, deep);
                        }
                    }
                    drop(p);
                    at += count;
                    mark(&mut enc, "card: lay background and clips");
                    continue;
                }
            };
            at += 1;
            let (stage, plan, alone) = (&stages[s], &plans[s], &alone[s]);
            let making = alone.as_ref().and_then(|a| a.making.as_ref());
            // Where the stage's tiles are composited: the picture, or a layer of its own.
            let (target, pipe, target_bind) = match making {
                Some(m) => (&m.layer, &self.layer_pipe, &m.ink),
                None => (onto, if deep.is_some() { &self.layer_pipe } else { &self.comp_pipe }, straight[s].as_ref().unwrap_or(&comp_bind)),
            };
            if making.is_some() {
                // Start the layer empty, also when it has no batches to draw.
                drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("layer"), color_attachments: &[attach(target, clear)], ..Default::default() }));
            }
            if let (Some((bind, [x, y, across, down])), Some(d)) = (making.and_then(|m| m.solid.as_ref()), self.deep.as_ref()) {
                if *across > 0 && *down > 0 {
                    let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("3D scene"), color_attachments: &[attach(target, wgpu::LoadOp::Load)], ..Default::default() });
                    p.set_pipeline(&d.paste);
                    p.set_bind_group(0, bind, &[]);
                    p.set_scissor_rect(*x, *y, *across, *down);
                    p.draw(0..3, 0..1);
                }
            }
            let extra = &extras[s];
            let mut closes = extra.closes.iter();
            // What the tiles go on now: the target, or the canvas of a group faded in the drawing.
            let mut on: Option<usize> = None;
            for work in &stage.work {
                let b = match work {
                    Work::Ink(b) => b,
                    Work::Open(depth) => {
                        drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("faded group"), color_attachments: &[attach(&extra.folds[*depth], clear)], ..Default::default() }));
                        on = Some(*depth);
                        continue;
                    }
                    Work::Close(depth, _, holds) => {
                        on = depth.checked_sub(1);
                        let laid = closes.next().expect("one for each");
                        let Some([x, y, across, down]) = holds.filter(|a| a[2] > 0 && a[3] > 0) else { continue };
                        let (onto, float) = on.map_or((target, making.is_some() || deep.is_some()), |d| (&extra.folds[d], true));
                        let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("faded group"), color_attachments: &[attach(onto, wgpu::LoadOp::Load)], ..Default::default() });
                        p.set_pipeline(self.deep.as_ref().filter(|_| float).map_or(&self.fade_pipe, |d| &d.fade));
                        p.set_bind_group(0, laid, &[]);
                        p.set_scissor_rect(x, y, across, down);
                        p.draw(0..3, 0..1);
                        drop(p);
                        mark(&mut enc, "card: groups as one picture");
                        continue;
                    }
                };
                let (target, pipe) = on.map_or((target, pipe), |d| (&extra.folds[d], &self.layer_pipe));
                let float = on.is_some() || making.is_some() || deep.is_some();
                {
                    let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("coverage"), color_attachments: &[attach(&acc_view, clear)], ..Default::default() });
                    if !b.segs.is_empty() {
                        p.set_pipeline(&self.acc_pipe);
                        p.set_bind_group(0, &acc_bind, &[]);
                        p.set_vertex_buffer(0, seg_buf.slice(..));
                        p.draw(0..4, b.segs.clone());
                    }
                }
                mark(&mut enc, "card: rasterise outlines");
                let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("composite"), color_attachments: &[attach(target, wgpu::LoadOp::Load)], ..Default::default() });
                p.set_vertex_buffer(0, tile_buf.slice(..));
                for (tiles, shaded) in &b.tiles {
                    match extra.shades.as_ref().filter(|_| *shaded) {
                        None => {
                            p.set_pipeline(pipe);
                            p.set_bind_group(0, target_bind, &[]);
                        }
                        Some(shades) => {
                            p.set_pipeline(self.shade_pipe(float));
                            p.set_bind_group(0, shades, &[]);
                        }
                    }
                    p.draw(0..4, tiles.clone());
                }
                drop(p);
                mark(&mut enc, "card: lay text and shapes");
            }
            if let Some(m) = making {
                self.run(&mut enc, &m.blur)?;
                self.run(&mut enc, &m.steps)?;
            }
            let (Some(alone), Some(plan)) = (alone, plan) else { continue };
            self.shrink_far(&mut enc, &alone.halves);
            let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("paste"), color_attachments: &[attach(onto, wgpu::LoadOp::Load)], ..Default::default() });
            // Without effects there is no opacity to come: the layer as it is.
            let how = stage.looks.map_or(Blend::Normal, |l| l.blend);
            let blended = (!how.is_normal()).then(|| {
                let (onto, entry) = (deep.is_some(), if stage.sheet.is_some() { "fs_sheet" } else if stage.smear.is_empty() { "fs_paste_faded" } else { "fs_smear" });
                let new = || mask_pass::blended(how, onto, device, if stage.sheet.is_some() { self.sheet_layout() } else { &self.tex_layout }, &self.shader, entry);
                self.blend_pipes.borrow_mut().entry((how, onto, entry)).or_insert_with(new).clone()
            });
            p.set_pipeline(match (stage.looks.is_some(), deep) {
                _ if blended.is_some() => blended.as_ref().expect("it is there"),
                _ if stage.sheet.is_some() => self.sheet_pipe(deep.is_some()),
                _ if !stage.smear.is_empty() => smear_pipe(deep.is_some()),
                (true, None) => &self.fade_pipe,
                (false, None) => &self.paste_pipe,
                (true, Some(d)) => &d.fade,
                (false, Some(d)) => &d.paste,
            });
            p.set_bind_group(0, &alone.laid, &[]);
            let laid = if let Some(sheet) = stage.sheet { sheet.shows(lying::rect(plan.laid), lying::rect(area)).map(|r| lying::area(r).grown(1)) } else if stage.smear.is_empty() { Some(plan.laid) } else { through(stage.smear.iter().filter_map(|m| shutter::inverse(*m)), plan.laid) };
            let Some([x, y, across, down]) = laid.map(|a| a.within(&area)).filter(|a| a[2] > 0 && a[3] > 0) else { continue };
            p.set_scissor_rect(x, y, across, down);
            p.draw(0..3, 0..1);
            drop(p);
            mark(&mut enc, "card: blur layers");
        }
        // For a viewer of another size, the picture is laid on one of that size as a clip would be.
        let (out_tex, w, h) = match self.view.filter(|view| *view != (w, h)) {
            None => (out_tex, w, h),
            Some((vw, vh)) => {
                let small = tex("view", vw, vh, F::Rgba8Unorm, U::RENDER_ATTACHMENT | U::COPY_SRC);
                let [w, h, dw, dh] = [w, h, vw, vh].map(|v| v as f32);
                let data = [1.0, 0.0, 0.0, 1.0, dw / 2.0, dh / 2.0, dw / 2.0, dh / 2.0, w, h, dw, dh, 1.0, 1.0, 0.0, 0.0];
                let laid = bind("view", &self.tex_layout, &buffer("view", bytemuck::cast_slice(&data), wgpu::BufferUsages::UNIFORM), Some(&out_view));
                let view = small.create_view(&Default::default());
                let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("view"), color_attachments: &[attach(&view, wgpu::LoadOp::Clear(wgpu::Color::BLACK))], ..Default::default() });
                p.set_pipeline(self.shrink.as_ref().filter(|_| self.shrinking).unwrap_or(&self.plate_pipe));
                p.set_bind_group(0, &laid, &[]);
                p.draw(0..3, 0..1);
                drop(p);
                (small, vw, vh)
            }
        };
        // Rows in the readback buffer are padded to wgpu's 256-byte alignment.
        let padded = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = kept_buffer("readback", padded as u64 * h as u64, wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
        enc.copy_texture_to_buffer(
            whole(&out_tex),
            wgpu::TexelCopyBufferInfo { buffer: &readback, layout: layout(padded, h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        if let Some(told) = told {
            told.collect(&mut enc);
        }
        mark(&mut enc, "card: copy for reading back");
        if let Some(marks) = &marks {
            marks.collect(&mut enc, device);
        }
        let commands = enc.finish();
        self.sound()?;
        let submitted = queue.submit([commands]);
        crate::timing::add("gpu: encode and submit", clock);
        self.sound()?;
        let (tx, mapped) = std::sync::mpsc::channel();
        readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        if let Some(told) = told {
            told.ask();
        }
        self.finished = finished;
        self.solid = drawer;
        Ok(Flight { width: w, height: h, row: padded, rgba: self.view.is_some(), readback, submitted, mapped, used: used.take(), asked: asked.clone(), marks, files: if told.is_some() { files } else { Vec::new() } })
    }

    fn read(&mut self, flight: Flight) -> Result<Vec<u8>> {
        let clock = crate::timing::start();
        let Flight { width: w, height: h, row, rgba, readback, submitted, mapped, used, marks, files, .. } = flight;
        // For this frame alone: the next one may be on its way.
        let there = self.wait(wgpu::Maintain::WaitForSubmissionIndex(submitted.clone()), || {
            let _ = self.device.poll(wgpu::Maintain::Poll);
            match mapped.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                there => Some(there),
            }
        })?;
        there.map_err(|e| err(e.to_string()))?.map_err(|e| err(format!("map readback: {e}")))?;
        let clock = crate::timing::add("gpu: wait for the frame", clock);
        let mut rgb = vec![0u8; (w * h * if rgba { 4 } else { 3 }) as usize];
        if rgba {
            let data = readback.slice(..).get_mapped_range();
            data.chunks_exact(row as usize).zip(rgb.chunks_exact_mut((w * 4) as usize)).for_each(|(row, out)| out.copy_from_slice(&row[..out.len()]));
        } else {
            let data = readback.slice(..).get_mapped_range();
            for (row, out) in data.chunks_exact(row as usize).zip(rgb.chunks_exact_mut((w * 3) as usize)) {
                for (px, o) in row[..(w * 4) as usize].chunks_exact(4).zip(out.chunks_exact_mut(3)) {
                    o.copy_from_slice(&px[..3]);
                }
            }
        }
        readback.unmap();
        let spent = if files.is_empty() { Vec::new() } else { self.told.as_ref().map_or(Ok(Vec::new()), |told| told.answer(&files))? };
        self.pools.push(used);
        if !spent.is_empty() {
            // Not kept: the next frame with such a layer has to say so too.
            self.forget();
            self.spent = spent;
        }
        crate::timing::add("cpu: copy the frame out as RGB", clock);
        if let Some(marks) = &marks {
            marks.report(&self.device, submitted, self.queue.get_timestamp_period());
        }
        Ok(rgb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// wgpu gives up a wait after a minute and says that all is done. See [`Renderer::finish`].
    #[test]
    fn nothing_waits_for_the_card_but_what_really_waits() {
        let mut open = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        let mut found = Vec::new();
        while let Some(dir) = open.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    open.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let waits = std::fs::read_to_string(&path).unwrap().matches(concat!("Maintain::", "Wait")).count();
                    found.extend((waits > 0).then(|| (path.file_name().unwrap().to_string_lossy().into_owned(), waits)));
                }
            }
        }
        found.sort();
        // What `finish` and `read` give to `wait`, two that take times when TOMADA_TIMING asks for them, and that of
        // a card's trial, which has a device of its own and looks at how long it took.
        assert_eq!(found, [("draw.rs".to_string(), 1), ("render.rs".to_string(), 3), ("yuv_pass.rs".to_string(), 1)], "wait with Renderer::finish");
    }

    #[test]
    fn a_fault_is_told_by_its_words() {
        assert_eq!(Fault::of("Validation Error\n\nCaused by:\n  In Device::create_texture, label = 'out'\n    Not enough memory left.\n"), Fault::Memory);
        assert_eq!(Fault::of("Out of Memory"), Fault::Memory);
        assert_eq!(Fault::of("wgpu error: Parent device is lost"), Fault::Lost);
        assert_eq!(Fault::of("In Device::poll\n Device with 'tomada' label is invalid"), Fault::Lost);
        // Words that only look like them, such as a room or a zoom, stay what they are.
        assert!(matches!(Fault::of("Dimension X is over the limit; there is no room to zoom"), Fault::Refused(_)));
    }

    fn picture(width: u32, height: u32, seed: u32) -> Rgba {
        Rgba { width, height, data: Arc::new((0..width * height * 4).map(|i| if i % 4 == 3 { 255 } else { (i * 7 + seed * 31) as u8 }).collect()) }
    }

    fn plate(image: &Rgba, blur: f64) -> Plate<'_> {
        Plate { image: image.into(), width: image.width as f64, height: image.height as f64, x: 5.0, y: -3.0, scale: 0.6, rotation: 20.0, held: 1.0, opacity: 0.7, blur, mask: None, steps: &[], join: None, clear: false, mixed: false, halved: false, moves: &[] }
    }

    fn square(at: f64, side: f64) -> Shape {
        let (a, b) = (at, at + side);
        Shape { segs: vec![[b, a, b, b], [a, b, a, a]], bounds: crate::contract::Rect { x0: a, y0: a, x1: b, y1: b } }
    }

    /// Frames of different sizes, with more and fewer plates, with and
    /// without blur, one after another in one renderer: each is the frame a
    /// new renderer draws, so nothing an earlier one left shows.
    #[test]
    fn a_used_renderer_draws_what_a_new_one_does() {
        let (one, two, small) = (picture(64, 48, 1), picture(64, 48, 2), picture(20, 30, 3));
        let (near, far) = (square(4.0, 20.0), square(30.0, 9.0));
        let (red, veil) = ([1.0, 0.0, 0.0, 1.0], [0.0, 0.4, 1.0, 0.5]);
        let ink = |blur: f64| {
            let paints = |shape, color| vec![Paint { shapes: vec![shape], color, even_odd: false, ..Default::default() }];
            vec![Group { paints: paints(&near, red), blur, over: 0, looks: None, smear: Vec::new(), sheet: None, solid: None }, Group { paints: paints(&far, veil), blur: 0.0, over: 1, looks: None, smear: Vec::new(), sheet: None, solid: None }]
        };
        type Drawing<'a> = Box<dyn Fn(&mut Renderer) -> Vec<u8> + 'a>;
        let drawings: Vec<Drawing> = vec![
            Box::new(|r| r.render(64, 48, Some(&one), &[], &[]).unwrap()),
            Box::new(|r| r.render(64, 48, Some(&two), &[plate(&one, 0.0), plate(&two, 3.0)], &ink(0.0)).unwrap()),
            Box::new(|r| r.render(64, 48, None, &[], &[]).unwrap()),
            Box::new(|r| r.render(64, 48, None, &[plate(&small, 2.0)], &ink(4.0)).unwrap()),
            Box::new(|r| r.render(100, 40, Some(&small), &[plate(&two, 0.0)], &ink(4.0)).unwrap()),
            Box::new(|r| r.render(64, 48, None, &[], &ink(0.0)).unwrap()),
            Box::new(|r| r.render(16, 16, None, &[plate(&one, 0.0), plate(&small, 0.0), plate(&two, 0.0)], &[]).unwrap()),
        ];
        let fresh: Vec<Vec<u8>> = drawings.iter().map(|d| d(&mut Renderer::new().unwrap())).collect();
        let mut used = Renderer::new().unwrap();
        // Every drawing after every other.
        for first in 0..drawings.len() {
            for second in 0..drawings.len() {
                assert!(drawings[first](&mut used) == fresh[first], "{first} before {second}");
                assert!(drawings[second](&mut used) == fresh[second], "{second} after {first}");
            }
        }
        used.release();
        assert!(drawings[1](&mut used) == fresh[1], "and after a release");
    }

    /// A layer drawn alone is made once for as long as nothing in it changes,
    /// and what is kept of it is what would be drawn.
    #[test]
    fn a_layer_that_stays_as_it_is_is_drawn_once() {
        let (one, two) = (picture(64, 48, 1), picture(64, 48, 2));
        let (near, far) = (square(4.0, 20.0), square(30.0, 9.0));
        let group = |shape, color, blur: f64, looks: Option<Looks>| Group { paints: vec![Paint { shapes: vec![shape], color, even_odd: false, ..Default::default() }], blur, over: 0, looks, smear: Vec::new(), sheet: None, solid: None };
        let looks = |sigma: f64, at: f64, fade: f32| {
            let place = crate::effects::look::Place::layer(crate::contract::Rect { x0: 0.0, y0: 0.0, x1: 40.0, y1: 40.0 }, [1.0, 0.0, 0.0, 1.0, at, 0.0]);
            Some(Looks { steps: vec![Step::Blur(sigma)], place, fade, blend: Default::default() })
        };
        let red = [1.0, 0.0, 0.0, 1.0];
        let mut renderer = Renderer::new().unwrap();
        // Which of the two layers of each frame is made, after the frame before it.
        let frames: Vec<(u64, &Rgba, Vec<Group>)> = vec![
            (2, &one, vec![group(&near, red, 2.0, None), group(&far, red, 0.0, looks(1.5, 0.0, 1.0))]),
            (0, &two, vec![group(&near, red, 2.0, None), group(&far, red, 0.0, looks(1.5, 0.0, 1.0))]),
            // Opacity comes after the effects, and an order of layers after both.
            (0, &two, vec![group(&far, red, 0.0, looks(1.5, 0.0, 0.4)), group(&near, red, 2.0, None)]),
            (1, &two, vec![group(&far, red, 0.0, looks(1.6, 0.0, 0.4)), group(&near, red, 2.0, None)]),
            (1, &two, vec![group(&far, red, 0.0, looks(1.6, 1.0, 0.4)), group(&near, red, 2.0, None)]),
            (1, &two, vec![group(&far, red, 0.0, looks(1.6, 1.0, 0.4)), group(&near, [1.0, 0.0, 0.1, 1.0], 2.0, None)]),
            (1, &two, vec![group(&far, red, 0.0, looks(1.6, 1.0, 0.4)), group(&far, [1.0, 0.0, 0.1, 1.0], 2.0, None)]),
            // The same layer twice is two layers.
            (1, &two, vec![group(&far, red, 0.0, looks(1.6, 1.0, 0.4)), group(&far, red, 0.0, looks(1.6, 1.0, 0.4))]),
        ];
        for (i, (made, under, groups)) in frames.iter().enumerate() {
            let before = renderer.asked.layers.get();
            let drawn = renderer.render(64, 48, Some(under), &[], groups).unwrap();
            assert_eq!(renderer.asked.layers.get() - before, *made, "frame {i}");
            assert!(drawn == Renderer::new().unwrap().render(64, 48, Some(under), &[], groups).unwrap(), "frame {i}");
        }
        renderer.forget();
        let before = renderer.asked.layers.get();
        let (_, under, groups) = &frames[7];
        renderer.render(64, 48, Some(under), &[], groups).unwrap();
        assert_eq!(renderer.asked.layers.get() - before, 2, "a clean render starts from nothing");
    }

    /// A clip with a shadow takes textures as large as what shows of it, however
    /// large it is, and the picture is the same whatever is left out: each
    /// small canvas is the middle of a large one.
    #[test]
    fn past_its_edge_a_clip_is_held_only_as_far_as_it_shows() {
        let file = crate::effects::builtin::find("soft_shadow").unwrap();
        let params = serde_json::from_str(r#"{ "radius": 9, "offset": { "x": 7, "y": -5 }, "opacity": 0.8 }"#).unwrap();
        let shadow = Step::Look(crate::effects::look::Look::new(file, &params, 0.0, "s"));
        let steps = [Step::Blur(1.0), shadow, Step::Blur(1.5)];
        let image = picture(64, 48, 1);
        let mut renderer = Renderer::new().unwrap();
        for (width, x, y, scale, rotation) in [(900.0, 300.0, 440.0, 1.0, 0.0), (900.0, -455.0, 0.0, 1.0, 20.0), (40.0, 9.5, -6.25, 0.8, -33.0), (70.0, 0.0, 0.0, 1.0, 0.0), (300.0, 0.0, 0.0, 0.15, 0.0), (40.0, 900.0, 0.0, 1.0, 0.0)] {
            let plate = Plate { width, height: width, x, y, scale, rotation, opacity: 0.9, steps: &steps, ..plate(&image, 0.0) };
            let plates = std::slice::from_ref(&plate);
            let white = Rgba { width: 1, height: 1, data: Arc::new(vec![255; 4]) };
            let small = renderer.render(64, 48, Some(&white), plates, &[]).unwrap();
            let floats = renderer.pools.iter().flat_map(|p| &p.textures).filter(|t| t.0 .2 == wgpu::TextureFormat::Rgba16Float && t.0 .0.max(t.0 .1) > 512);
            // The first blur keeps to the clip's own edge, and is held at the clip's size; one that shows little is not.
            assert!(floats.count() <= 2, "{width}");
            let large = renderer.render(640, 480, Some(&white), plates, &[]).unwrap();
            let middle: Vec<u8> = (0..48).flat_map(|row| large[((216 + row) * 640 + 288) * 3..][..64 * 3].to_vec()).collect();
            let far = small.iter().zip(&middle).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(far <= 1, "{width} {rotation}: {far}");
        }
    }

    /// A stack of effects on layers takes two textures for each, however long
    /// it is.
    #[test]
    fn steps_take_two_textures_in_turn() {
        let far = square(30.0, 9.0);
        let textures = |steps: usize| {
            let place = crate::effects::look::Place::whole(64, 48);
            let looks = Looks { steps: vec![Step::Blur(1.0); steps], place: crate::effects::look::Place { open: true, ..place }, fade: 1.0, blend: Default::default() };
            let group = Group { paints: vec![Paint { shapes: vec![&far], color: [1.0; 4], even_odd: false, ..Default::default() }], blur: 0.0, over: 0, looks: Some(looks), smear: Vec::new(), sheet: None, solid: None };
            let image = picture(64, 48, 1);
            let steps = vec![Step::Blur(1.0); steps];
            let mut renderer = Renderer::new().unwrap();
            renderer.render(64, 48, None, &[Plate { steps: &steps, ..plate(&image, 0.0) }], &[group]).unwrap();
            let floats = |t: &(TextureKey, wgpu::Texture)| t.0 .2 == wgpu::TextureFormat::Rgba16Float;
            renderer.pools.iter().flat_map(|p| &p.textures).filter(|t| floats(t)).count() + renderer.finished.len()
        };
        assert_eq!((textures(1), textures(2), textures(6)), (4, 4, 4));
    }

    /// Many layers with effects take the room of a few: two textures that all
    /// draw into, and what is kept, which has a limit. The ones that stand still
    /// are what is kept.
    #[test]
    fn many_layers_share_what_they_draw_into() {
        let shapes: Vec<Shape> = (0..8).map(|i| square(2.0 + i as f64, 40.0)).collect();
        let drawn = |renderer: &mut Renderer, moved: f32| {
            let groups: Vec<Group> = shapes
                .iter()
                .enumerate()
                .map(|(i, shape)| {
                    let place = crate::effects::look::Place { open: true, ..crate::effects::look::Place::whole(64, 48) };
                    let blur = if i == 0 { 2.0 } else { 0.0 };
                    let looks = Some(Looks { steps: vec![Step::Blur(1.0 + i as f64 / 8.0), Step::Blur(1.0)], place, fade: 0.9, blend: Default::default() });
                    // The first one moves on in every frame.
                    let color = [if i == 0 { moved } else { 0.5 }, i as f32 / 8.0, 0.3, 0.6];
                    Group { paints: vec![Paint { shapes: vec![shape], color, even_odd: false, ..Default::default() }], blur, over: 0, looks, smear: Vec::new(), sheet: None, solid: None }
                })
                .collect();
            let before = renderer.asked.layers.get();
            let rgb = renderer.render(64, 48, None, &[], &groups).unwrap();
            (rgb, renderer.asked.layers.get() - before)
        };
        let float = |t: &(TextureKey, wgpu::Texture)| if t.0 .2 == wgpu::TextureFormat::Rgba16Float { t.0 .0 as u64 * t.0 .1 as u64 * 8 } else { 0 };
        let one = 64 * 64 * 8;
        let mut small = Renderer::new().unwrap();
        small.keep_bytes = one * 3;
        let mut made = Vec::new();
        for frame in 0..5 {
            let (rgb, layers) = drawn(&mut small, frame as f32 / 8.0);
            made.push(layers);
            assert!(rgb == drawn(&mut Renderer::new().unwrap(), frame as f32 / 8.0).0, "frame {frame}");
            let held: u64 = small.pools.iter().flat_map(|p| &p.textures).map(float).sum::<u64>() + small.finished.iter().map(|f| float(&f.texture)).sum::<u64>();
            assert!(held <= one * 5, "frame {frame}: {held} bytes, {} of them kept", small.finished.len());
        }
        // Room for three of the seven that stand still, once it is seen which they are.
        assert_eq!(made, [8, 6, 5, 5, 5]);
    }

    /// A plate is drawn only inside the box it can reach, and that box holds
    /// all of it: with the whole canvas open, no other pixel is drawn.
    /// Pictures and layers that move while the shutter is open are the mean of
    /// what they are at each moment, however they are drawn.
    #[test]
    fn what_moves_is_the_mean_of_its_moments() {
        let image = picture(24, 16, 5);
        let mut renderer = Renderer::new().unwrap();
        let mean = |frames: &[Vec<u8>]| -> Vec<f64> { (0..frames[0].len()).map(|i| frames.iter().map(|f| f[i] as f64).sum::<f64>() / frames.len() as f64).collect() };
        let near = |rgb: &[u8], want: &[f64], most: f64, what: &str| {
            let off = rgb.iter().zip(want).map(|(a, b)| (*a as f64 - b).abs()).fold(0.0, f64::max);
            assert!(off <= most, "{what}: {off}");
        };
        let moves: Vec<Move> = (0..7).map(|i| Move { x: i as f64 * 3.3 - 12.0, y: i as f64 * 1.7 - 5.0, scale: 0.8 + i as f64 * 0.1, rotation: i as f64 * 11.0 }).collect();
        for blur in [0.0, 2.0] {
            let whole = Plate { opacity: 0.8, ..plate(&image, blur) };
            let each: Vec<Vec<u8>> = moves.iter().map(|m| renderer.render(64, 48, None, &[Plate { x: m.x, y: m.y, scale: m.scale, rotation: m.rotation, ..whole }], &[]).unwrap()).collect();
            let made = renderer.render(64, 48, None, &[Plate { moves: &moves, ..whole }], &[]).unwrap();
            near(&made, &mean(&each), 1.0, "a picture");
        }
        // A square carried across, turned and made larger, also in from outside the canvas.
        for from in [10.0, -14.0] {
            // All four sides: turned, the level ones count too.
            let (a, b) = (from, from + 12.0);
            let shape = Shape { segs: vec![[b, a, b, b], [b, b, a, b], [a, b, a, a], [a, a, b, a]], ..square(from, 12.0) };
            let maps: Vec<Affine> = (0..9).map(|i| { let (cos, sin) = turn(i as f64 * 4.0 - 16.0); let k = 1.0 + i as f64 * 0.03; [cos * k, sin * k, -sin * k, cos * k, i as f64 * 2.5, i as f64] }).collect();
            let group = |shape, smear| Group { paints: vec![Paint { shapes: vec![shape], color: [1.0, 0.5, 0.2, 0.9], even_odd: false, ..Default::default() }], blur: 0.0, over: 0, looks: None, smear, sheet: None, solid: None };
            let carried: Vec<Shape> = maps.iter().map(|m| {
                let segs = shape.segs.iter().map(|s| { let (a, b) = (crate::svg::point(*m, s[0], s[1]), crate::svg::point(*m, s[2], s[3])); [a.0, a.1, b.0, b.1] }).collect::<Vec<_>>();
                let x = segs.iter().flat_map(|s| [s[0], s[2]]);
                let y = segs.iter().flat_map(|s| [s[1], s[3]]);
                let bounds = crate::contract::Rect { x0: x.clone().fold(f64::MAX, f64::min), y0: y.clone().fold(f64::MAX, f64::min), x1: x.fold(f64::MIN, f64::max), y1: y.fold(f64::MIN, f64::max) };
                Shape { segs, bounds }
            }).collect();
            let each: Vec<Vec<u8>> = carried.iter().map(|s| renderer.render(64, 48, None, &[], &[group(s, Vec::new())]).unwrap()).collect();
            let back: Vec<Affine> = maps.iter().map(|m| shutter::inverse(*m).unwrap()).collect();
            let made = renderer.render(64, 48, None, &[], &[group(&shape, back)]).unwrap();
            // Its edges are drawn once and then turned, which softens them a little.
            near(&made, &mean(&each), 14.0, "a layer");
            assert!(made.iter().any(|v| *v > 60));
        }
    }

    #[test]
    fn a_plate_stays_inside_its_reach() {
        let white = Rgba { width: 8, height: 8, data: Arc::new(vec![255; 8 * 8 * 4]) };
        let mut renderer = Renderer::new().unwrap();
        for i in 0..60u32 {
            let f = |k: u32| ((i * k) % 97) as f64;
            let plate = Plate { image: (&white).into(), width: 3.0 + f(13), height: 2.0 + f(29), x: f(31) - 48.3, y: f(17) - 40.7, scale: 0.2 + f(7) / 60.0, rotation: f(41) * 3.7, held: 1.0, opacity: 1.0, blur: 0.0, mask: None, steps: &[], join: None, clear: false, mixed: false, halved: false, moves: &[] };
            let [x, y, w, h] = plate.reach(Lies::of(&plate), 96, 64).unwrap_or([0; 4]);
            let rgb = renderer.render(96, 64, None, std::slice::from_ref(&plate), &[]).unwrap();
            let ink = |px: u32, py: u32| rgb[((py * 96 + px) * 3) as usize] > 0;
            // Work the coverage out as the shader does, on every pixel.
            let (cos, sin) = turn(plate.rotation);
            for py in 0..64u32 {
                for px in 0..96u32 {
                    let (dx, dy) = (px as f64 + 0.5 - 48.0 - plate.x, py as f64 + 0.5 - 32.0 - plate.y);
                    let (qx, qy) = ((cos * dx + sin * dy) / plate.scale + plate.width / 2.0, (-sin * dx + cos * dy) / plate.scale + plate.height / 2.0);
                    let inside = qx.min(plate.width - qx).min(qy).min(plate.height - qy) * plate.scale;
                    let boxed = (x..x + w).contains(&px) && (y..y + h).contains(&py);
                    assert!(boxed || inside + 0.5 <= 0.0, "{i}: pixel {px},{py} is covered and outside {:?}", [x, y, w, h]);
                    assert!(inside + 0.5 < 0.01 || ink(px, py), "{i}: pixel {px},{py} is covered and was not drawn");
                }
            }
        }
    }

    /// A long export asks the card for one frame's textures and buffers, once.
    #[test]
    fn three_hundred_frames_make_no_more_than_the_first() {
        let (one, two) = (picture(64, 48, 1), picture(64, 48, 2));
        let mut renderer = Renderer::new().unwrap();
        let mut held = Vec::new();
        for frame in 0..300 {
            let (under, over) = if frame % 2 == 0 { (&one, &two) } else { (&two, &one) };
            renderer.render(64, 48, Some(under), &[plate(over, 3.0)], &[]).unwrap();
            held.push((renderer.asked.made.get(), renderer.pools[0].textures.len(), renderer.pools[0].buffers.len()));
        }
        assert_eq!(held[0].0 as usize, held[0].1 + held[0].2, "all the first frame made is kept");
        assert!(held.iter().all(|h| *h == held[0]), "{:?} at first, {:?} at the end", held[0], held[299]);
    }

    /// Two frames on the card at once: each lands as itself, and keeps its own
    /// number and count for the log line, whichever was launched last.
    #[test]
    fn frames_in_flight_keep_their_own_account() {
        let (one, two) = (picture(64, 48, 1), picture(64, 48, 2));
        let mut renderer = Renderer::new().unwrap();
        let plain = renderer.render(64, 48, Some(&one), &[], &[]).unwrap();
        let busy = renderer.render(64, 48, Some(&two), &[plate(&one, 3.0)], &[]).unwrap();
        let first = renderer.launch(64, 48, Some((&one).into()), &[], &[], &[]).unwrap();
        let second = renderer.launch(64, 48, Some((&two).into()), &[plate(&one, 3.0)], &[], &[]).unwrap();
        assert_eq!((first.asked.frames.get(), second.asked.frames.get()), (3, 4));
        assert!(first.asked.textures.get() < second.asked.textures.get());
        assert!(renderer.land(first).unwrap() == plain);
        assert!(renderer.land(second).unwrap() == busy);
    }
}
