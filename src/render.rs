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
//!
//! All colour maths is on sRGB-encoded 8-bit values; targets are never *Srgb.

use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex};

use crate::contract::{Adapter, Code, Error, Result};
use crate::effects::look::Step;
use crate::image::Rgba;
use crate::mask_pass;
use crate::text::Shape;

mod effects;
pub use effects::{apart, files, Frame, Limit, Looks, Raw};

const SEG_FLOATS: usize = 10;
const TILE_FLOATS: usize = 12;
/// A shape with more edges than this has their heights put on steps. See [`Renderer::render`].
const MANY_EDGES: usize = 1000;

/// Shapes painted with one straight-alpha colour. Each shape is filled on
/// its own: glyphs and non-zero paths by winding, `even_odd` paths by parity.
pub struct Paint<'a> {
    pub shapes: Vec<&'a Shape>,
    pub color: [f32; 4],
    pub even_odd: bool,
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
pub struct Plate<'a> {
    pub image: &'a Rgba,
    pub width: f64,
    pub height: f64,
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub rotation: f64,
    pub opacity: f64,
    pub blur: f64,
    /// Which part of the picture shows, on its framed size.
    pub mask: Option<&'a crate::mask::Image>,
    pub steps: &'a [Step],
    /// The picture has an alpha of its own, and its colours are multiplied by it.
    pub clear: bool,
    /// It is drawn together with the next one, each as strongly as it says,
    /// rather than one over the other: what both leave clear shows what is below.
    pub mixed: bool,
}

impl Plate<'_> {
    /// The pixels of a `w` x `h` canvas the picture can reach, as x, y, width
    /// and height: the box round it as it lies there, and a pixel more for
    /// its soft edge. `None`: it lies off the canvas.
    fn reach(&self, w: u32, h: u32) -> Option<[u32; 4]> {
        let (cos, sin) = turn(self.rotation);
        let (hw, hh) = (self.width / 2.0 * self.scale, self.height / 2.0 * self.scale);
        let side = |middle: f64, half: f64, most: u32| {
            let within = |v: f64| v.clamp(0.0, most as f64) as u32;
            (within((middle - half - 1.0).floor()), within((middle + half + 1.0).ceil()))
        };
        let (x0, x1) = side(w as f64 / 2.0 + self.x, cos.abs() * hw + sin.abs() * hh, w);
        let (y0, y1) = side(h as f64 / 2.0 + self.y, sin.abs() * hw + cos.abs() * hh, h);
        (x1 > x0 && y1 > y0).then(|| [x0, y0, x1 - x0, y1 - y0])
    }
}

/// Every effect step of a frame.
pub fn steps_of<'a>(plates: &'a [Plate], groups: &'a [Group]) -> impl Iterator<Item = &'a Step> {
    plates.iter().flat_map(|p| p.steps).chain(groups.iter().filter_map(|g| g.looks.as_ref()).flat_map(|l| &l.steps))
}

/// Cosine and sine of an angle in degrees, exact at every quarter turn.
fn turn(degrees: f64) -> (f64, f64) {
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
    if sigma > 0.0 {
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

/// A run of groups drawn to one target.
struct Stage<'a> {
    paints: Vec<&'a Paint<'a>>,
    sigma: f64,
    /// Zero: straight to the picture.
    radius: u32,
    /// How many plates are drawn before it.
    over: usize,
    looks: Option<&'a Looks>,
    batches: Vec<Batch>,
    /// The box round every tile, in the target's own pixels.
    ink: Option<[u32; 4]>,
}

impl Stage<'_> {
    /// Whether it is composited alone and then laid over the picture.
    fn alone(&self) -> bool {
        self.radius > 0 || self.looks.is_some()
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
            Fault::Memory => Error::new(Code::GpuMemory, "There isn't enough graphics memory. Close other apps that use the graphics card, then try again."),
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
        None | Some(GpuFault::LostLate) => {}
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
    readback: wgpu::Buffer,
    submitted: wgpu::SubmissionIndex,
    mapped: std::sync::mpsc::Receiver<std::result::Result<(), wgpu::BufferAsyncError>>,
    /// What it draws with, for a later frame once it has landed.
    used: Pool,
    /// What it asked for: a later frame may be drawing when this one fails.
    asked: Asked,
    marks: Option<Marks>,
}

pub struct Renderer {
    asked: Asked,
    /// One for each frame that was in flight at once.
    pools: Vec<Pool>,
    faults: Faults,
    injected: Option<GpuFault>,
    /// Frames given to the card and not fetched since.
    flying: u32,
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter: Adapter,
    tex_layout: wgpu::BindGroupLayout,
    uniform_layout: wgpu::BindGroupLayout,
    bg_pipe: wgpu::RenderPipeline,
    plate_pipe: wgpu::RenderPipeline,
    acc_pipe: wgpu::RenderPipeline,
    comp_pipe: wgpu::RenderPipeline,
    /// The composite, into a float layer with premultiplied alpha.
    layer_pipe: wgpu::RenderPipeline,
    blur_pipe: wgpu::RenderPipeline,
    paste_pipe: wgpu::RenderPipeline,
    /// A layer that effects have drawn on.
    fade_pipe: wgpu::RenderPipeline,
    masks: mask_pass::Pipes,
    /// A plate that effect files have drawn on.
    alpha_pipe: wgpu::RenderPipeline,
    /// A picture with alpha at its framed size, onto nothing.
    pub(crate) framing_pipe: wgpu::RenderPipeline,
    /// Plates added up in a layer: opaque ones, and those with alpha.
    add_pipe: wgpu::RenderPipeline,
    add_alpha_pipe: wgpu::RenderPipeline,
    /// Effect files compiled so far, by hash.
    compiled: effects::Compiled,
}

fn err(msg: impl Into<String>) -> Error {
    Error::new(Code::Render, msg)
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

    fn report(&self, device: &wgpu::Device, period: f32) {
        self.read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::Maintain::Wait);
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

struct Batch {
    segs: std::ops::Range<u32>,
    tiles: std::ops::Range<u32>,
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
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("tomada"),
                required_features: if crate::timing::on() { adapter.features() & Marks::NEEDS } else { wgpu::Features::empty() },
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
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("uniform"), entries: &[uniform_entry] });

        let seg_attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x2];
        let tile_attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];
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
        let acc_pipe = pipeline("coverage", &uniform_layout, "vs_acc", "fs_acc", &[instanced(SEG_FLOATS, &seg_attrs)], strip, F::R16Float, Some(wgpu::BlendState { color: add, alpha: add }));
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
        let paste_pipe = pipeline("paste", &tex_layout, "vs_full", "fs_paste", &[], list, F::Rgba8Unorm, Some(premultiplied_over));
        let fade_pipe = pipeline("paste faded", &tex_layout, "vs_full", "fs_paste_faded", &[], list, F::Rgba8Unorm, Some(premultiplied_over));
        let alpha_pipe = pipeline("plate with alpha", &tex_layout, "vs_full", "fs_plate_alpha", &[], list, F::Rgba8Unorm, Some(premultiplied_over));

        let framing_pipe = pipeline("framing with alpha", &tex_layout, "vs_full", "fs_plate_alpha", &[], list, F::Rgba8Unorm, None);
        let add_up = wgpu::BlendState { color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add }, alpha: add };
        let add_pipe = pipeline("plate added", &tex_layout, "vs_full", "fs_plate", &[], list, F::Rgba16Float, Some(add_up));
        let add_alpha_pipe = pipeline("plate with alpha added", &tex_layout, "vs_full", "fs_plate_alpha", &[], list, F::Rgba16Float, Some(wgpu::BlendState { color: add, alpha: add }));

        let masks = mask_pass::Pipes::new(&device, over, premultiplied_over);
        let adapter = Adapter {
            name: info.name.clone(),
            backend: format!("{:?}", info.backend),
            device_type: format!("{:?}", info.device_type),
            driver: format!("{} {}", info.driver, info.driver_info).trim().to_string(),
            software: info.device_type == wgpu::DeviceType::Cpu,
        };
        eprintln!("[tomada] adapter: {} | {} | {}", adapter.name, adapter.backend, adapter.device_type);
        Ok(Renderer { asked: Asked::default(), pools: Vec::new(), faults, injected: None, flying: 0, device, queue, adapter, tex_layout, uniform_layout, bg_pipe, plate_pipe, acc_pipe, comp_pipe, layer_pipe, blur_pipe, paste_pipe, fade_pipe, alpha_pipe, framing_pipe, add_pipe, add_alpha_pipe, compiled: Default::default(), masks })
    }

    pub fn adapter(&self) -> &Adapter {
        &self.adapter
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
        let flight = self.launch(width, height, background, plates, groups)?;
        self.land(flight)
    }

    /// Give a frame to the card and return while it is drawn; [`Renderer::land`]
    /// waits for its pixels. The next frame can be launched before this one lands.
    pub fn launch(&mut self, width: u32, height: u32, background: Option<&Rgba>, plates: &[Plate], groups: &[Group]) -> Result<Flight> {
        let faults = self.faults.clone();
        let late = self.injected == Some(GpuFault::LostLate);
        self.asked.start();
        let out = faults.watch(|| {
            self.compile(effects::files(steps_of(plates, groups)))?;
            self.draw(width, height, background, plates, groups)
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

    /// Wait until the card has drawn all it was given, and fail if that failed.
    /// What is given to it next then answers for its own faults and time only.
    pub fn settle(&mut self) -> Result<()> {
        let faults = self.faults.clone();
        let out = faults.watch(|| {
            let _ = self.device.poll(wgpu::Maintain::Wait);
            self.sound()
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

    /// Give back the textures and buffers kept for the next frame.
    pub fn release(&mut self) {
        self.pools.clear();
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

    fn draw(&mut self, width: u32, height: u32, background: Option<&Rgba>, plates: &[Plate], groups: &[Group]) -> Result<Flight> {
        let (w, h) = (width, height);
        let clock = crate::timing::start();
        let injected = self.injected.take();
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
        for group in groups {
            let radius = blur_radius(group.blur);
            match stages.last_mut() {
                Some(last) if radius == 0 && group.looks.is_none() && !last.alone() && last.over == group.over => last.paints.extend(group.paints.iter()),
                _ => stages.push(Stage { paints: group.paints.iter().collect(), sigma: group.blur, radius, over: group.over, looks: group.looks.as_ref(), batches: Vec::new(), ink: None }),
            }
        }
        // Blurred layers are drawn with this margin round the canvas. The
        // coverage atlas is as large, so any tile (clipped to its target) fits.
        let margin = stages.iter().map(|s| s.radius + s.looks.map_or(0, |l| l.reach())).max().unwrap_or(0);
        let (lw, lh) = (w + 2 * margin, h + 2 * margin);

        let out_tex = tex("out", w, h, F::Rgba8Unorm, U::RENDER_ATTACHMENT | U::COPY_SRC);
        let acc_tex = tex("coverage", lw, lh, F::R16Float, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING);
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

        let bg_bind = background.map(|img| {
            let src = tex("background", img.width, img.height, F::Rgba8Unorm, U::TEXTURE_BINDING | U::COPY_DST);
            queue.write_texture(whole(&src), &img.data, layout(img.width * 4, img.height), wgpu::Extent3d { width: img.width, height: img.height, depth_or_array_layers: 1 });
            let uniform = buffer("background", bytemuck::cast_slice(&[0.0, 0.0, img.width as f32, img.height as f32, w as f32, h as f32, 0.0, 0.0]), wgpu::BufferUsages::UNIFORM);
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
        let lent = mask_pass::Lent {
            device,
            target: &|label, w, h| tex(label, w, h, F::Rgba16Float, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING).create_view(&Default::default()),
            upload: &|label, w, h, bytes| {
                let t = tex(label, w, h, F::R8Unorm, U::TEXTURE_BINDING | U::COPY_DST);
                queue.write_texture(whole(&t), bytes, layout(w, h), wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
                t.create_view(&Default::default())
            },
            uniform: &|label, data| buffer(label, bytemuck::cast_slice(data), wgpu::BufferUsages::UNIFORM),
            blur: &|label, uniform, view| bind(label, &self.tex_layout, uniform, Some(view)),
        };
        // The passes that effect files draw, in order.
        let mut runs: Vec<effects::Run> = Vec::new();
        let plate_binds: Vec<wgpu::BindGroup> = plates
            .iter()
            .map(|plate| {
                let img = plate.image;
                let src = tex("plate", img.width, img.height, F::Rgba8Unorm, U::TEXTURE_BINDING | U::COPY_DST);
                queue.write_texture(whole(&src), &img.data, layout(img.width * 4, img.height), wgpu::Extent3d { width: img.width, height: img.height, depth_or_array_layers: 1 });
                // The framed picture is held at most as large as a texture may be;
                // past that it is held smaller, and blurred less by as much.
                let (fw, fh) = ((plate.width.round() as u32).clamp(1, MAX_FRAMED), (plate.height.round() as u32).clamp(1, MAX_FRAMED));
                let sigma = plate.blur * (fw as f64 / plate.width.max(1.0)).min(fh as f64 / plate.height.max(1.0)).min(1.0);
                let radius = blur_radius(sigma);
                let (src, (sw, sh)) = if !plate.steps.is_empty() {
                    let made = self.steps(plate, &src.create_view(&Default::default()), (fw, fh), &effects::Make { tex: &tex, buffer: &buffer, bind: &bind }, &mut runs);
                    (made, (fw as f64, fh as f64))
                } else if radius == 0 {
                    (src.create_view(&Default::default()), (img.width as f64, img.height as f64))
                } else {
                    let target = |label: &str, format| tex(label, fw, fh, format, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING).create_view(&Default::default());
                    let (framed, across, blurred) = (target("framed", F::Rgba8Unorm), target("framed blurred across", F::Rgba16Float), target("framed blurred", F::Rgba16Float));
                    let (hw, hh) = (fw as f64 / 2.0, fh as f64 / 2.0);
                    let data = [1.0, 0.0, 0.0, 1.0, hw, hh, hw, hh, img.width as f64, img.height as f64, fw as f64, fh as f64, 1.0, 1.0, 0.0, 0.0].map(|v| v as f32);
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
                    (view, (fw as f64, fh as f64))
                };
                // A canvas pixel goes back into the picture by the opposite turn and scale.
                let (cos, sin) = turn(plate.rotation);
                let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
                let data = [
                    cos / plate.scale, sin / plate.scale, -sin / plate.scale, cos / plate.scale,
                    cx + plate.x, cy + plate.y, plate.width / 2.0, plate.height / 2.0,
                    sw, sh, plate.width, plate.height,
                    plate.scale, plate.opacity, 0.0, 0.0,
                ]
                .map(|v| v as f32);
                if let Some(mask) = plate.mask {
                    let shown = self.masks.plan(mask, &lent, &mut mask_passes);
                    let grid = [mask.fit.width as f64 / plate.width, mask.fit.height as f64 / plate.height, mask.fit.margin as f64, mask.invert as u8 as f64].map(|v| v as f32);
                    let uniform = buffer("masked plate", bytemuck::cast_slice(&[&data[..], &grid[..]].concat()), wgpu::BufferUsages::UNIFORM);
                    return self.masks.bind(device, &uniform, &src, &shown);
                }
                let uniform = buffer("plate", bytemuck::cast_slice(&data), wgpu::BufferUsages::UNIFORM);
                bind("plate", &self.tex_layout, &uniform, Some(&src))
            })
            .collect();

        // Shelf-pack each shape's bounds inside its stage's target into the
        // atlas. A batch is one coverage pass plus one composite pass;
        // overflow starts a new batch. A stage without a blur targets the
        // canvas; a blurred one targets the canvas with the margin round it.
        let mut segs: Vec<f32> = Vec::new();
        let mut tiles: Vec<f32> = Vec::new();
        for stage in &mut stages {
            // The target in canvas coordinates.
            let pad = if stage.alone() { margin as f64 } else { 0.0 };
            let (left, top, right, bottom) = (-pad, -pad, w as f64 + pad, h as f64 + pad);
            let (mut cx, mut cy, mut shelf) = (0u32, 0u32, 0u32);
            let (mut seg_start, mut tile_start) = ((segs.len() / SEG_FLOATS) as u32, (tiles.len() / TILE_FLOATS) as u32);
            for paint in &stage.paints {
                if paint.color[3] <= 0.0 {
                    continue;
                }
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
                        stage.batches.push(Batch { segs: seg_start..(segs.len() / SEG_FLOATS) as u32, tiles: tile_start..(tiles.len() / TILE_FLOATS) as u32 });
                        seg_start = (segs.len() / SEG_FLOATS) as u32;
                        tile_start = (tiles.len() / TILE_FLOATS) as u32;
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
                    stage.ink = Some(match stage.ink {
                        None => dst,
                        Some(u) => [u[0].min(dst[0]), u[1].min(dst[1]), u[2].max(dst[2]), u[3].max(dst[3])],
                    });
                    tiles.extend_from_slice(&[dst[0] as f32, dst[1] as f32, dst[2] as f32, dst[3] as f32, ax, ay, if paint.even_odd { 1.0 } else { 0.0 }, 0.0]);
                    tiles.extend_from_slice(&paint.color);
                }
            }
            if tiles.len() / TILE_FLOATS > tile_start as usize {
                stage.batches.push(Batch { segs: seg_start..(segs.len() / SEG_FLOATS) as u32, tiles: tile_start..(tiles.len() / TILE_FLOATS) as u32 });
            }
        }
        let seg_buf = buffer("segments", bytemuck::cast_slice(&segs), wgpu::BufferUsages::VERTEX);
        let tile_buf = buffer("tiles", bytemuck::cast_slice(&tiles), wgpu::BufferUsages::VERTEX);

        // What a blurred stage needs: two float layers the size of the padded
        // canvas, and for each stage its two sets of weights.
        struct Blurred {
            /// Across and down, when it is blurred.
            blur: Option<(wgpu::BindGroup, wgpu::BindGroup)>,
            /// The passes of its effects, and how what they leave is laid down.
            looks: Option<(Vec<effects::Run>, wgpu::BindGroup)>,
        }
        let layers = stages.iter().any(|s| s.alone()).then(|| {
            let make = |label: &str| tex(label, lw, lh, F::Rgba16Float, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING).create_view(&Default::default());
            let (a, b) = (make("layer"), make("layer blurred across"));
            let layer_uniform = buffer("layer", bytemuck::cast_slice(&[lw as f32, lh as f32, lw as f32, lh as f32, 0.0, 0.0, 0.0, 0.0]), wgpu::BufferUsages::UNIFORM);
            let layer_bind = bind("layer", &self.tex_layout, &layer_uniform, Some(&acc_view));
            let paste_uniform = buffer("paste", bytemuck::cast_slice(&[margin as f32, margin as f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]), wgpu::BufferUsages::UNIFORM);
            let paste_bind = bind("paste", &self.tex_layout, &paste_uniform, Some(&a));
            (a, b, layer_bind, paste_bind)
        });
        let blurred: Vec<Option<Blurred>> = stages
            .iter()
            .map(|stage| {
                let (a, b, ..) = layers.as_ref().filter(|_| stage.alone() && stage.ink.is_some())?;
                let blur = (stage.radius > 0).then(|| {
                    let weights = gaussian(stage.sigma, stage.radius);
                    let uniform = |label: &str, step: [f32; 2]| {
                        let mut data = vec![step[0], step[1], stage.radius as f32, 0.0, lw as f32, lh as f32, 0.0, 0.0];
                        data.extend_from_slice(&weights);
                        buffer(label, bytemuck::cast_slice(&data), wgpu::BufferUsages::UNIFORM)
                    };
                    (bind("blur across", &self.tex_layout, &uniform("blur across", [1.0, 0.0]), Some(a)), bind("blur down", &self.tex_layout, &uniform("blur down", [0.0, 1.0]), Some(b)))
                });
                let looks = stage.looks.map(|looks| {
                    let mut runs = Vec::new();
                    let made = self.chain(&looks.steps, a.clone(), (lw, lh), &looks.place.padded(margin as f64), looks.place.scale(), &effects::Make { tex: &tex, buffer: &buffer, bind: &bind }, &mut runs);
                    let uniform = buffer("paste faded", bytemuck::cast_slice(&[margin as f32, margin as f32, looks.fade, 0.0, 0.0, 0.0, 0.0, 0.0]), wgpu::BufferUsages::UNIFORM);
                    (runs, bind("paste faded", &self.tex_layout, &uniform, Some(&made)))
                });
                Some(Blurred { blur, looks })
            })
            .collect();

        inject(injected, device, &self.faults);
        self.sound()?;
        let clock = crate::timing::add("gpu: make textures and upload", clock);
        let mut enc = device.create_command_encoder(&Default::default());
        let marks = Marks::new(device);
        let mark = |enc: &mut wgpu::CommandEncoder, name| marks.iter().for_each(|m| m.at(enc, name));
        mark(&mut enc, "");
        let attach = |view, load| Some(wgpu::RenderPassColorAttachment { view, resolve_target: None, ops: wgpu::Operations { load, store: wgpu::StoreOp::Store } });
        for p in &prepared {
            for (label, view, pipe, bind) in [("framing", &p.framed, if p.clear { &self.framing_pipe } else { &self.plate_pipe }, &p.framing), ("plate blur across", &p.across, &self.blur_pipe, &p.blur_across), ("plate blur down", &p.blurred, &self.blur_pipe, &p.blur_down)] {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some(label), color_attachments: &[attach(view, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT))], ..Default::default() });
                pass.set_pipeline(pipe);
                pass.set_bind_group(0, bind, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        mark(&mut enc, "card: frame and blur clips");
        effects::draw(&mut enc, &runs);
        mark(&mut enc, "card: effect files");
        for p in &mask_passes {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some(p.label), color_attachments: &[attach(&p.target, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT))], ..Default::default() });
            pass.set_pipeline(self.masks.of(&p.pipe, &self.blur_pipe));
            pass.set_bind_group(0, &p.bind, &[]);
            pass.draw(0..3, 0..1);
        }
        mark(&mut enc, "card: masks");
        // What effect files leave has an alpha of its own, premultiplied; a mask applies to either.
        let plate_pipe = |plate: &Plate, added: bool| match (plate.mask.is_some(), plate.steps.is_empty() && !plate.clear, added) {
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
        let draw_one = |p: &mut wgpu::RenderPass, i: usize, added: bool| {
            let Some([x, y, width, height]) = plates[i].reach(w, h) else { return };
            p.set_scissor_rect(x, y, width, height);
            p.set_pipeline(plate_pipe(&plates[i], added));
            p.set_bind_group(0, &plate_binds[i], &[]);
            p.draw(0..3, 0..1);
        };
        // Two that a dissolve mixes are added up on a layer of their own first.
        let mut mixes: Vec<Option<wgpu::BindGroup>> = (0..plates.len()).map(|_| None).collect();
        let pairs = (0..plates.len().saturating_sub(1)).filter(|i| plates[*i].mixed);
        let layers_of: Vec<(usize, wgpu::TextureView)> = pairs.map(|i| (i, tex("two clips mixed", w, h, F::Rgba16Float, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING).create_view(&Default::default()))).collect();
        for (i, view) in &layers_of {
            let i = *i;
            {
                let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("two clips mixed"), color_attachments: &[attach(view, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT))], ..Default::default() });
                draw_one(&mut p, i, true);
                draw_one(&mut p, i + 1, true);
            }
            let uniform = buffer("two clips mixed", bytemuck::cast_slice(&[0f32; 8]), wgpu::BufferUsages::UNIFORM);
            mixes[i] = Some(bind("two clips mixed", &self.tex_layout, &uniform, Some(view)));
        }
        let draw_plate = |p: &mut wgpu::RenderPass, i: usize| {
            if let Some(mixed) = &mixes[i] {
                p.set_scissor_rect(0, 0, w, h);
                p.set_pipeline(&self.paste_pipe);
                p.set_bind_group(0, mixed, &[]);
                p.draw(0..3, 0..1);
            } else if i == 0 || mixes[i - 1].is_none() {
                draw_one(p, i, false);
            }
        };
        // The plates below every group go down with the background.
        let mut drawn = stages.first().map_or(plate_binds.len(), |s| s.over.min(plate_binds.len()));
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
            (0..drawn).for_each(|i| draw_plate(&mut p, i));
        }
        mark(&mut enc, "card: lay background and clips");
        // The plates from `from` up to `to`, over what is there.
        let lay = |enc: &mut wgpu::CommandEncoder, from: usize, to: usize| {
            if to <= from {
                return;
            }
            let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("plates"), color_attachments: &[attach(&out_view, wgpu::LoadOp::Load)], ..Default::default() });
            (from..to).for_each(|i| draw_plate(&mut p, i));
        };
        let clear = wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT);
        for (stage, blurred) in stages.iter().zip(&blurred) {
            lay(&mut enc, drawn, stage.over.min(plate_binds.len()));
            drawn = drawn.max(stage.over.min(plate_binds.len()));
            mark(&mut enc, "card: lay background and clips");
            // Where the stage's tiles are composited: the picture, or the layer.
            let (target, pipe, target_bind) = match (blurred, &layers) {
                (Some(_), Some((a, _, layer_bind, _))) => (a, &self.layer_pipe, layer_bind),
                _ if stage.alone() => continue, // one with no ink on its target
                _ => (&out_view, &self.comp_pipe, &comp_bind),
            };
            if blurred.is_some() {
                // Start the layer empty, also when it has no batches to draw.
                drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("layer"), color_attachments: &[attach(target, clear)], ..Default::default() }));
            }
            for b in &stage.batches {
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
                p.set_pipeline(pipe);
                p.set_bind_group(0, target_bind, &[]);
                p.set_vertex_buffer(0, tile_buf.slice(..));
                p.draw(0..4, b.tiles.clone());
                drop(p);
                mark(&mut enc, "card: lay text and shapes");
            }
            let (Some(blurred), Some((a, b, _, paste_bind)), Some(ink)) = (blurred, &layers, stage.ink) else { continue };
            // Only pixels the ink can reach are worked out: its box widened by
            // the radius, first across and then down. Everything else stays empty.
            let r = stage.radius;
            let across = [ink[0].saturating_sub(r), ink[1], (ink[2] + r).min(lw), ink[3]];
            let down = [across[0], ink[1].saturating_sub(r), across[2], (ink[3] + r).min(lh)];
            for (label, view, bind, area) in blurred.blur.iter().flat_map(|(x, y)| [("blur across", b, x, across), ("blur down", a, y, down)]) {
                let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some(label), color_attachments: &[attach(view, clear)], ..Default::default() });
                p.set_pipeline(&self.blur_pipe);
                p.set_bind_group(0, bind, &[]);
                p.set_scissor_rect(area[0], area[1], area[2] - area[0], area[3] - area[1]);
                p.draw(0..3, 0..1);
            }
            if let Some((runs, laid)) = &blurred.looks {
                // An effect can draw anywhere, so all of the canvas is laid down.
                effects::draw(&mut enc, runs);
                let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("paste faded"), color_attachments: &[attach(&out_view, wgpu::LoadOp::Load)], ..Default::default() });
                p.set_pipeline(&self.fade_pipe);
                p.set_bind_group(0, laid, &[]);
                p.draw(0..3, 0..1);
                continue;
            }
            // The part of the blurred box that is on the canvas.
            let (x0, y0) = (down[0].max(margin) - margin, down[1].max(margin) - margin);
            let (x1, y1) = (down[2].min(margin + w).saturating_sub(margin), down[3].min(margin + h).saturating_sub(margin));
            if x1 > x0 && y1 > y0 {
                let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("paste"), color_attachments: &[attach(&out_view, wgpu::LoadOp::Load)], ..Default::default() });
                p.set_pipeline(&self.paste_pipe);
                p.set_bind_group(0, paste_bind, &[]);
                p.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                p.draw(0..3, 0..1);
            }
            mark(&mut enc, "card: blur layers");
        }
        lay(&mut enc, drawn, plate_binds.len());
        mark(&mut enc, "card: lay background and clips");
        // Rows in the readback buffer are padded to wgpu's 256-byte alignment.
        let padded = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = kept_buffer("readback", padded as u64 * h as u64, wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
        enc.copy_texture_to_buffer(
            whole(&out_tex),
            wgpu::TexelCopyBufferInfo { buffer: &readback, layout: layout(padded, h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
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
        Ok(Flight { width, height, row: padded, readback, submitted, mapped, used: used.take(), asked: asked.clone(), marks })
    }

    fn read(&mut self, flight: Flight) -> Result<Vec<u8>> {
        let clock = crate::timing::start();
        let Flight { width: w, height: h, row, readback, submitted, mapped, used, marks, .. } = flight;
        let _ = self.device.poll(wgpu::Maintain::WaitForSubmissionIndex(submitted));
        self.sound()?;
        mapped.recv().map_err(|e| err(e.to_string()))?.map_err(|e| err(format!("map readback: {e}")))?;
        let clock = crate::timing::add("gpu: wait for the frame", clock);
        let mut rgb = vec![0u8; (w * h * 3) as usize];
        {
            let data = readback.slice(..).get_mapped_range();
            for (row, out) in data.chunks_exact(row as usize).zip(rgb.chunks_exact_mut((w * 3) as usize)) {
                for (px, o) in row[..(w * 4) as usize].chunks_exact(4).zip(out.chunks_exact_mut(3)) {
                    o.copy_from_slice(&px[..3]);
                }
            }
        }
        readback.unmap();
        if let Some(marks) = &marks {
            marks.report(&self.device, self.queue.get_timestamp_period());
        }
        self.pools.push(used);
        crate::timing::add("cpu: copy the frame out as RGB", clock);
        Ok(rgb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        Rgba { width, height, data: (0..width * height * 4).map(|i| if i % 4 == 3 { 255 } else { (i * 7 + seed * 31) as u8 }).collect() }
    }

    fn plate(image: &Rgba, blur: f64) -> Plate<'_> {
        Plate { image, width: image.width as f64, height: image.height as f64, x: 5.0, y: -3.0, scale: 0.6, rotation: 20.0, opacity: 0.7, blur, mask: None, steps: &[], clear: false, mixed: false }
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
            let paints = |shape, color| vec![Paint { shapes: vec![shape], color, even_odd: false }];
            vec![Group { paints: paints(&near, red), blur, over: 0, looks: None }, Group { paints: paints(&far, veil), blur: 0.0, over: 1, looks: None }]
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

    /// A plate is drawn only inside the box it can reach, and that box holds
    /// all of it: with the whole canvas open, no other pixel is drawn.
    #[test]
    fn a_plate_stays_inside_its_reach() {
        let white = Rgba { width: 8, height: 8, data: vec![255; 8 * 8 * 4] };
        let mut renderer = Renderer::new().unwrap();
        for i in 0..60u32 {
            let f = |k: u32| ((i * k) % 97) as f64;
            let plate = Plate { image: &white, width: 3.0 + f(13), height: 2.0 + f(29), x: f(31) - 48.3, y: f(17) - 40.7, scale: 0.2 + f(7) / 60.0, rotation: f(41) * 3.7, opacity: 1.0, blur: 0.0, mask: None, steps: &[], clear: false, mixed: false };
            let [x, y, w, h] = plate.reach(96, 64).unwrap_or([0; 4]);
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
        let first = renderer.launch(64, 48, Some(&one), &[], &[]).unwrap();
        let second = renderer.launch(64, 48, Some(&two), &[plate(&one, 3.0)], &[]).unwrap();
        assert_eq!((first.asked.frames.get(), second.asked.frames.get()), (3, 4));
        assert!(first.asked.textures.get() < second.asked.textures.get());
        assert!(renderer.land(first).unwrap() == plain);
        assert!(renderer.land(second).unwrap() == busy);
    }
}
