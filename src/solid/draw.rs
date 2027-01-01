//! Draws a scene as the mean of many simple looks at it: each from another point of the
//! lens and of the pixel, with another point of the key light and another direction of the
//! sky. That one loop gives soft shadows, light from all round, smooth edges, depth of
//! field and motion blur. Which points is decided by the number of the look alone, so a
//! frame is the same whatever was drawn before it.
//!
//! Each look is a piece of work of its own for the card, which is free for others in between.

use std::collections::HashMap;
use std::num::NonZeroU64;
use std::sync::Arc;

use wgpu::util::DeviceExt;
use wgpu::TextureFormat as F;

use super::copies::{moved_by, Crowd, ALONE, ROW};
use super::glb::Pic;
use super::math::{across, add, beside, cosine, dot, facing, flat, looking, mirror, moved, mul, perspective, point, scaled, seen_by, sine, sub, times, turned, unit, M4, V3};
use super::shelf::{self, Leaf};
use super::{GroundKind, Shape};
use crate::contract::Result;
use crate::svg::Affine;

/// How a thing is clear: it is there in as many looks as there is of it, or cut out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clear {
    /// How much of it there has to be for it to be there at all, or [`Clear::EVEN`] or [`Clear::ALL_OVER`].
    pub least: f64,
    /// How much there is of all that is there.
    pub opacity: f64,
    /// Which of those it is, all through the film: it goes by one of the [`ORDERS`].
    pub nth: usize,
}

impl Clear {
    /// As clear as its picture and its material are.
    pub const EVEN: f64 = -1.0;
    /// Whatever these are.
    pub const ALL_OVER: f64 = -2.0;
}

/// So many ways for a clear thing to be there in its share of the looks.
pub const ORDERS: usize = 16;

/// What is there to 30 % is there in 30 % of the looks: those that a row has the lowest numbers for. Two things one behind
/// the other go by two rows, and have to be there together in 9 % of them: were they there in the same ones, one would
/// hide the other. Eight that follow each other, or are 3, 5 or 7 rows apart, let through what all of them leave. A look is
/// also a moment of the shutter, so the ones that a thing is there in lie all through the row. The rows were searched for,
/// and `clear_things_are_there_in_looks_of_their_own` holds them to it.
#[rustfmt::skip]
const WHOLE: [&str; ORDERS] = [
    "8mlvgo50dsha2qj61nue4rk7pb3itcf9",
    "i6ekuo4b2gs8q1nc97jvlp3drmf50hat",
    "h74k2qfud6obmj1s83vg5ernia0l9tpc",
    "0avfp3gmt5bdr4ik6o9hle2us71jqnc8",
    "6d2vk7sg1pm9bircul03e8jont54fqah",
    "dv0oi84lr6te2cgmu7kpb1h9sjqfna53",
    "dv96rhn1o2be7tilafp3um0cgkj85sq4",
    "ql69vci1bo5sn3egp2u87kjdm0atfr4h",
    "rt06f7jnhub4ldp19eiq5m3scoagk8v2",
    "i5nfp93she1vaol6r28jbumdq7g0ckt4",
    "tb7iro2ange5j80ulq3cfms49v1dphk6",
    "3j8pug7mfn1car2tek9i6q4vbdol5h0s",
    "9kfvm4p0dgatq82j7uen13oilhr65bsc",
    "pcl794uj1mrgae6t2khnbvd5ifq8so30",
    "2ql9gse814jumodbi36r7kft0nhcvpa5",
    "d2mcgtp54rbi9k1un6fsq83evjalh0o7",
];
/// The same for the looks of a draft.
#[rustfmt::skip]
const DRAFTED: [&str; ORDERS] = [
    "04721356",
    "47123560",
    "24731605",
    "61540723",
    "03174562",
    "64150372",
    "32175046",
    "35624170",
    "05472631",
    "71362540",
    "46032715",
    "71320645",
    "02571463",
    "27160354",
    "50362147",
    "61523470",
];

/// The place that look `i` of `n` has for what goes by order `k`.
pub fn turn(k: usize, i: usize, n: usize) -> usize {
    let row = match n {
        LOOKS => WHOLE[k],
        DRAFT_LOOKS => DRAFTED[k],
        // Two looks, which nobody sees.
        _ => return (i + k) % n,
    };
    (row.as_bytes()[i] as char).to_digit(32).expect("rows are numbers") as usize
}

/// How many looks a frame is the mean of.
pub const LOOKS: usize = 32;
/// And in a draft: shadows are still soft with them.
pub const DRAFT_LOOKS: usize = 8;

/// One shape at one moment.
#[derive(Clone)]
pub struct Thing {
    pub shape: Arc<Shape>,
    pub place: M4,
    pub base: [f64; 4],
    pub metal: f64,
    pub rough: f64,
    pub coat: f64,
    pub glow: V3,
    /// Its glow is a picture that is shown as it is, under glass.
    pub screen: bool,
    /// Its picture lies over its colour, which shows where the picture is clear.
    pub print: bool,
    /// Which of the shape's pictures count.
    pub pics: [bool; 4],
    /// How brightly a copy glows in the colour of its own.
    pub tints: f64,
    /// Columns and rows of cells in its picture, and how many cells it has gone on.
    pub sheet: Option<V3>,
    /// It isn't solid all over.
    pub clear: Option<Clear>,
    /// Drawn at each of these places within its own.
    pub copies: Option<Arc<Crowd>>,
}

/// The scene at one moment.
#[derive(Clone)]
pub struct Moment {
    pub eye: V3,
    pub at: V3,
    /// Up in its picture.
    pub up: V3,
    pub fov: f64,
    pub blur: f64,
    pub tint: V3,
    pub turn: f64,
    pub ground: GroundKind,
    pub ground_color: V3,
    pub ground_size: f64,
    pub things: Vec<Thing>,
}

/// All that decides one picture of a scene.
#[derive(Clone)]
pub struct Frame {
    /// One, or one for each look while the shutter is open.
    pub moments: Vec<Moment>,
    pub middle: V3,
    /// The light and its shadows are laid out for a scene so large.
    pub size: f64,
    /// How the layer lies on the canvas.
    pub lay: Affine,
    /// The same bytes for the same picture.
    pub key: Vec<u8>,
    /// Not as the finished film has it.
    pub coarse: Option<Coarse>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Coarse {
    /// The part of the canvas' width and height it is drawn at, with fewer looks. It is laid on the
    /// canvas as large as ever.
    Draft(f64),
    /// Two looks at full size, to find out how long one takes: see [`Gpu::tasted`].
    Taste,
    /// A draft that is timed: see [`Gpu::tasted`].
    Sample(f64),
}

impl Coarse {
    /// Layers are kept by their key: what this adds to it keeps them apart from the film's.
    pub fn mark(self) -> [u8; 9] {
        let (kind, part) = match self {
            Coarse::Draft(part) => (1, part),
            Coarse::Taste => (2, 1.0),
            Coarse::Sample(part) => (3, part),
        };
        let mut mark = [kind; 9];
        mark[1..].copy_from_slice(&part.to_le_bytes());
        mark
    }

    /// How often what [`Gpu::tasted`] says of a scene lies in the time of drawing it.
    pub fn times(self) -> f64 {
        if self == Coarse::Taste { 2.0 } else { 1.0 }
    }
}


struct SoftBox {
    at: V3,
    wide: f64,
    high: f64,
    light: f64,
    tint: V3,
}

/// The lights of the studio, for a scene of size 1. The first casts the shadows.
const STUDIO: [SoftBox; 6] = [
    SoftBox { at: [-2.4, 3.7, 3.0], wide: 1.5, high: 1.5, light: 8.0, tint: [1.0, 0.97, 0.93] },
    // Two tall strips that draw the edges, and a wide one behind.
    SoftBox { at: [5.0, 1.6, 0.6], wide: 0.5, high: 2.6, light: 6.0, tint: [0.9, 0.95, 1.0] },
    SoftBox { at: [-5.0, 1.4, -1.6], wide: 0.45, high: 2.4, light: 5.0, tint: [0.93, 0.96, 1.0] },
    SoftBox { at: [0.6, 3.0, -5.0], wide: 2.4, high: 0.7, light: 4.0, tint: [1.0, 0.98, 0.95] },
    // Low in front, so that upright faces have a light to pass by as they turn.
    SoftBox { at: [2.6, 0.2, 5.0], wide: 0.7, high: 2.2, light: 1.6, tint: [1.0; 3] },
    SoftBox { at: [-3.4, 0.6, 4.4], wide: 0.35, high: 2.2, light: 1.4, tint: [1.0; 3] },
];
const SKY: V3 = [0.5, 0.52, 0.56];
/// How brightly the table glows.
const GLOW: f64 = 0.75;

/// A picture on the card, and its bytes there: with its smaller sizes it takes a third more.
struct OnCard {
    view: wgpu::TextureView,
    bytes: u64,
}

/// A shape on the card.
struct Held {
    key: String,
    /// Of its triangles.
    bytes: u64,
    /// The drawing that used it last: see [`Gpu::drawn`].
    used: u64,
    passing: bool,
    /// How near its scene is to the picture that the film rested at last, from 0 on: see [`Gpu::prepare`].
    far: usize,
    verts: wgpu::Buffer,
    index: wgpu::Buffer,
    count: u32,
    pics: wgpu::BindGroup,
    /// Kept for as long as the shape: see [`Gpu::pics`].
    views: Vec<Arc<OnCard>>,
    has: [bool; 4],
}

/// What is drawn into, for one size of picture.
struct Targets {
    size: (u32, u32),
    key_map: wgpu::TextureView,
    sky_map: wgpu::TextureView,
    one: wgpu::TextureView,
    depth: wgpu::TextureView,
    mirror: wgpu::TextureView,
    sum: wgpu::TextureView,
}

/// Most bytes of pictures unpacked and handed to the card in one go, and of such that nobody waits for: somebody who asks
/// for a picture then waits at most until the card has them, as they are unpacked beside it: see [`shelf::beside`].
const AT_ONCE: usize = 64 << 20;
const AT_ONCE_AHEAD: usize = 32 << 20;
/// Most bytes of shapes and pictures kept for later, and of those that the last drawings used: a frame may
/// show several scenes, and none of them may throw out what the next frame needs of the others.
pub const KEEP: u64 = 256 << 20;
const KEEP_USED: u64 = 1536 << 20;
const LAST: u64 = 16;
/// One frame of a video may show for longer than one of the film.
const LAST_FILM: u64 = 3;

/// The card has once had too little memory: from then on no more is kept than for later.
static SHORT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Scenes lie on the card that nobody has asked for: see [`Gpu::prepare`].
static READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Said by whoever hears it from the card. The renderer that was at work is let go with all it kept. Where scenes had been
/// made ready it was those that were too much, and what is kept without them stays as it was.
pub fn memory_was_short() {
    use std::sync::atomic::Ordering::Relaxed;
    if !READY.swap(false, Relaxed) {
        SHORT.store(true, Relaxed);
    }
}

/// Whether that was said.
pub fn is_short() -> bool {
    short()
}

/// The renderer is let go, and all that lay ready with it.
pub fn nothing_is_ready() {
    READY.store(false, std::sync::atomic::Ordering::Relaxed);
}

fn short() -> bool {
    SHORT.load(std::sync::atomic::Ordering::Relaxed)
}

/// Whether what was used in drawing `used` counts as used lately: one frame of a video does not for long.
fn lately(used: u64, passing: bool, now: u64) -> bool {
    used + if passing { LAST_FILM } else { LAST } > now
}

/// Which of these are let go, in the order of [`Held::rank`]: each with its bytes, the drawing that used it last, and
/// whether it is one frame of a video, which is soon over. `later`: how much stays that was not used lately. `more`: bytes
/// that room is made for. `short`: see [`memory_was_short`].
fn let_go(held: &[(u64, u64, bool)], now: u64, later: u64, more: u64, short: bool) -> Vec<bool> {
    let mut all: u64 = more + held.iter().map(|h| h.0).sum::<u64>();
    let gone = held.iter().map(|(bytes, used, passing)| {
        let most = if lately(*used, *passing, now) && !short { KEEP_USED } else if *passing { KEEP } else { later };
        let go = *used < now && all > most;
        if go { all -= bytes; }
        go
    });
    gone.collect()
}

impl Held {
    /// In which order they go: video frames that are over, then what was not used lately, the furthest first, and then
    /// the rest, the oldest first.
    fn rank(&self, now: u64) -> (u8, std::cmp::Reverse<usize>, u64) {
        match (lately(self.used, self.passing, now), self.passing) {
            (true, _) => (2, std::cmp::Reverse(0), self.used),
            (false, true) => (0, std::cmp::Reverse(0), self.used),
            (false, false) => (1, std::cmp::Reverse(self.far), self.used),
        }
    }
}

pub struct Gpu {
    /// In the order of [`Held::rank`].
    shapes: Vec<Held>,
    targets: Option<Targets>,
    /// The pictures of the shapes above: many shapes may share one, and it goes with the last of them.
    pics: Vec<(std::sync::Weak<Leaf>, bool, std::sync::Weak<OnCard>)>,
    /// The shapes whose pictures could not be read when they were to be made ready.
    unread: std::collections::HashSet<String>,
    /// How many scenes have been drawn.
    drawn: u64,
    /// Most bytes of shapes and pictures that stay for later: see [`Gpu::prepare`].
    later: u64,
    look_bgl: wgpu::BindGroupLayout,
    thing_bgl: wgpu::BindGroupLayout,
    pics_bgl: wgpu::BindGroupLayout,
    maps_bgl: wgpu::BindGroupLayout,
    sum_bgl: wgpu::BindGroupLayout,
    module: wgpu::ShaderModule,
    /// `key`, `sky` and `thing` for what is clear, made when the first of it comes.
    holed: Option<[wgpu::RenderPipeline; 3]>,
    key: wgpu::RenderPipeline,
    sky: wgpu::RenderPipeline,
    thing: wgpu::RenderPipeline,
    table: wgpu::RenderPipeline,
    shadow: wgpu::RenderPipeline,
    add: wgpu::RenderPipeline,
    out: wgpu::RenderPipeline,
    blank: Vec<wgpu::TextureView>,
    /// The pictures of what has none.
    bare: wgpu::BindGroup,
    /// The one place of what has no copies.
    alone: wgpu::Buffer,
    /// Two triangles on the ground.
    ground: wgpu::Buffer,
    /// Seconds of the second look of each scene drawn as a [`Coarse::Taste`], and of all of one drawn as a
    /// [`Coarse::Sample`], until they are asked for.
    pub tasted: Vec<f64>,
}

/// Bytes from one look or thing to the next, and what the shader reads of each.
const LOOK: u64 = 768;
const LOOK_READ: u64 = 736;
/// Places within a look's own share of a light: see `share` in the shader.
const SHARE: usize = 4;
const THING_READ: u64 = 224;
const THING: u64 = 256;
const D: F = F::Depth32Float;
const HDR: F = F::Rgba16Float;

/// Points that fill the unit square evenly. `way` is odd, so that each use takes the points in another order.
fn spread(i: usize, n: usize, way: usize) -> (f64, f64) {
    let k = ((i * way) % n) as f64;
    ((0.5 + k * 0.754_877_666_246_692_7).fract(), (0.5 + k * 0.569_840_290_998_053_2).fract())
}

/// A point of the square on the round disc, as evenly.
fn on_disc((x, y): (f64, f64)) -> (f64, f64) {
    (x.sqrt() * cosine(y * 360.0), x.sqrt() * sine(y * 360.0))
}

/// Degrees the key light's map takes in, and how much larger than life it is then.
const KEY_FOV: f64 = 42.0;
fn key_wide() -> f64 {
    cosine(KEY_FOV / 2.0) / sine(KEY_FOV / 2.0)
}

/// Place `k` of [`SHARE`] in a look's share of a light, which is one wide: more of them in its middle, and turned
/// another way in each look, so that the shares of all looks run into each other. As far out in it as no other look's.
fn in_share(k: usize, i: usize) -> (f64, f64) {
    let out = ((k as f64 + (0.5 + i as f64 * 0.618_034).fract()) / SHARE as f64).sqrt();
    let far = 0.95 * out * (0.55 + 0.45 * out);
    let way = k as f64 * 137.507_764 + i as f64 * 222.492_236;
    (far * cosine(way), far * sine(way))
}

/// `fs`: its name, and what it draws to. `depth`: the bias of what stands in the scene.
fn pipeline(device: &wgpu::Device, module: &wgpu::ShaderModule, vs: &str, fs: Option<(&str, Option<(F, Option<wgpu::BlendState>)>)>, groups: &[&wgpu::BindGroupLayout], depth: Option<i32>) -> wgpu::RenderPipeline {
    let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2];
    let copy = wgpu::vertex_attr_array![3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x2];
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: groups, push_constant_ranges: &[] });
    let buffers = [wgpu::VertexBufferLayout { array_stride: 32, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attrs }, wgpu::VertexBufferLayout { array_stride: 4 * ROW as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &copy }];
    let targets: Vec<_> = fs.iter().filter_map(|f| f.1).map(|(format, blend)| Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })).collect();
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(vs),
        layout: Some(&layout),
        vertex: wgpu::VertexState { module, entry_point: Some(vs), compilation_options: Default::default(), buffers: if depth.is_some() { &buffers } else { &[] } },
        primitive: Default::default(),
        depth_stencil: depth.map(|bias| wgpu::DepthStencilState { format: D, depth_write_enabled: true, depth_compare: wgpu::CompareFunction::Less, stencil: Default::default(), bias: wgpu::DepthBiasState { constant: bias, slope_scale: bias as f32, clamp: 0.0 } }),
        multisample: Default::default(),
        fragment: fs.map(|(name, _)| wgpu::FragmentState { module, entry_point: Some(name), compilation_options: Default::default(), targets: &targets }),
        multiview: None,
        cache: None,
    })
}

impl Gpu {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Gpu {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("3D"), source: wgpu::ShaderSource::Wgsl(include_str!("solid.wgsl").into()) });
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: both, ty, count: None };
        let uniform = |size| wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: NonZeroU64::new(size) };
        let tex = |sample_type| wgpu::BindingType::Texture { sample_type, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false };
        let (soft, hard) = (wgpu::TextureSampleType::Float { filterable: true }, wgpu::TextureSampleType::Float { filterable: false });
        let group = |entries: &[_]| device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries });
        let look_bgl = group(&[entry(0, uniform(LOOK_READ))]);
        let thing_bgl = group(&[entry(0, uniform(THING_READ))]);
        let pics_bgl = group(&[entry(0, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)), entry(1, tex(soft)), entry(2, tex(soft)), entry(3, tex(soft)), entry(4, tex(soft))]);
        let maps_bgl = group(&[entry(0, tex(wgpu::TextureSampleType::Depth)), entry(1, tex(wgpu::TextureSampleType::Depth)), entry(2, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison)), entry(3, tex(hard))]);
        let sum_bgl = group(&[entry(0, tex(hard))]);
        let pipe = |vs: &str, fs: (&str, F, Option<wgpu::BlendState>), groups: &[&wgpu::BindGroupLayout], depth: Option<i32>| pipeline(device, &module, vs, Some((fs.0, Some((fs.1, fs.2)))), groups, depth);
        let map = |vs: &str| pipeline(device, &module, vs, None, &[&look_bgl, &thing_bgl], Some(2));
        let add = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let all = [&look_bgl, &thing_bgl, &pics_bgl, &maps_bgl];
        let over = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let blank: Vec<wgpu::TextureView> = [[255u8; 4], [255; 4], [128, 128, 255, 255], [255; 4]].iter().map(|c| texture(device, queue, &Pic { width: 1, height: 1, data: c.to_vec() }, false)).collect();
        let sampler = device.create_sampler(&Default::default());
        let mut entries = vec![wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Sampler(&sampler) }];
        entries.extend(blank.iter().enumerate().map(|(i, v)| wgpu::BindGroupEntry { binding: i as u32 + 1, resource: wgpu::BindingResource::TextureView(v) }));
        let bare = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("3D pictures"), layout: &pics_bgl, entries: &entries });
        Gpu {
            key: map("vs_key"),
            sky: map("vs_sky"),
            thing: pipe("vs_thing", ("fs_thing", HDR, None), &all, Some(0)),
            table: pipe("vs_thing", ("fs_table", HDR, None), &all, Some(0)),
            shadow: pipe("vs_thing", ("fs_shadow", HDR, over), &all, Some(0)),
            add: pipe("vs_full", ("fs_add", HDR, Some(wgpu::BlendState { color: add, alpha: add })), &[&look_bgl, &sum_bgl], None),
            out: pipe("vs_full", ("fs_out", HDR, None), &[&look_bgl, &sum_bgl], None),
            alone: device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("3D copies"), contents: bytemuck::cast_slice(&ALONE), usage: wgpu::BufferUsages::VERTEX }),
            ground: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("3D ground"),
                contents: bytemuck::cast_slice(&[[-1.0f32, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|p| [p[0], 0.0, p[1], 0.0, 1.0, 0.0, 0.0, 0.0])),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            holed: None,
            tasted: Vec::new(),
            shapes: Vec::new(),
            // So that nothing that is only made ready counts as drawn lately.
            drawn: LAST,
            later: KEEP,
            unread: Default::default(),
            targets: None,
            pics: Vec::new(),
            bare,
            blank,
            look_bgl,
            thing_bgl,
            pics_bgl,
            maps_bgl,
            sum_bgl,
            module,
        }
    }

    /// Give back what was kept for the next frame.
    pub fn release(&mut self) {
        READY.store(false, std::sync::atomic::Ordering::Relaxed);
        self.shapes.clear();
        self.targets = None;
        self.pics.clear();
        self.unread.clear();
    }

    /// The view of a picture that is on the card, for colours as they are `encoded` or for plain numbers.
    fn view(&self, sheet: &Arc<Leaf>, encoded: bool) -> Option<Arc<OnCard>> {
        self.pics.iter().find(|(there, e, _)| *e == encoded && std::ptr::eq(there.as_ptr(), Arc::as_ptr(sheet))).and_then(|(.., view)| view.upgrade())
    }

    /// Give the card the pictures of `shapes` that it does not have: a few at a time, so that they need not all be
    /// unpacked at once, nor wait in memory for the card at once. `stop`: nobody waits for them, and None when it ended this.
    fn hand_over(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, shapes: &[&Shape], stop: Option<&dyn Fn() -> bool>) -> Result<Option<Vec<Arc<OnCard>>>> {
        self.pics.retain(|(pic, _, view)| pic.strong_count() > 0 && view.strong_count() > 0);
        let mut there = Vec::new();
        let mut wanted: Vec<(Arc<Leaf>, bool)> = Vec::new();
        for (i, sheet) in shapes.iter().flat_map(|s| s.pics.iter().enumerate()).filter_map(|(i, p)| Some((i, p.as_ref()?))) {
            match self.view(sheet, i % 3 == 0) {
                Some(view) => there.push(view),
                None if wanted.iter().any(|(w, e)| *e == (i % 3 == 0) && Arc::ptr_eq(w, sheet)) => {}
                None => wanted.push((sheet.clone(), i % 3 == 0)),
            }
        }
        let _now = (!wanted.is_empty() && stop.is_none()).then(shelf::now);
        let mut from = 0;
        while from < wanted.len() {
            let mut bytes = 0;
            let count = match stop {
                None => wanted[from..].iter().take_while(|(s, _)| { bytes += s.bytes(); bytes <= AT_ONCE }).count().max(1),
                Some(stop) if stop() => return Ok(None),
                Some(_) => wanted[from..].iter().take_while(|(s, _)| { bytes += s.whole(); bytes <= AT_ONCE_AHEAD }).count().max(1),
            };
            let some = &wanted[from..from + count];
            let sheets: Vec<Arc<Leaf>> = some.iter().map(|(s, _)| s.clone()).collect();
            let pics = match stop {
                None => shelf::unpacked(&sheets)?,
                Some(stop) => match shelf::beside(&sheets, stop)? {
                    Some(pics) => pics,
                    None => return Ok(None),
                },
            };
            for ((sheet, encoded), pic) in some.iter().zip(pics) {
                let view = Arc::new(OnCard { view: texture(device, queue, &pic, *encoded), bytes: pic.data.len() as u64 / 3 * 4 });
                self.pics.push((Arc::downgrade(sheet), *encoded, Arc::downgrade(&view)));
                there.push(view);
            }
            from += count;
            if from < wanted.len() {
                // What lies ready for the card is let go once it has it.
                queue.submit([]);
                idle_until(device, stop.unwrap_or(&|| false));
            }
        }
        Ok(Some(there))
    }

    /// The shapes with their bytes, as [`let_go`] takes them. A picture that several have counts with the last of them:
    /// it goes with that.
    fn sizes(&self) -> Vec<(u64, u64, bool)> {
        self.sizes_beside(&[])
    }

    /// The same without these pictures, which stay whatever goes.
    fn sizes_beside(&self, stay: &[Arc<OnCard>]) -> Vec<(u64, u64, bool)> {
        let mut pictures: std::collections::HashSet<*const OnCard> = stay.iter().map(Arc::as_ptr).collect();
        let mut held: Vec<(u64, u64, bool)> = self.shapes.iter().rev().map(|s| (s.bytes + s.views.iter().filter(|v| pictures.insert(Arc::as_ptr(v))).map(|v| v.bytes).sum::<u64>(), s.used, s.passing)).collect();
        held.reverse();
        held
    }

    /// No scene is in sight: give back what was drawn into, and of the scenes all but what stays for later. None of them counts
    /// as drawn lately.
    pub fn pause(&mut self) {
        self.targets = None;
        let now = self.drawn + LAST;
        self.shapes.sort_by_key(|s| s.rank(now));
        let mut gone = let_go(&self.sizes(), now, if short() { KEEP } else { self.later }, 0, short()).into_iter();
        self.shapes.retain(|_| !gone.next().unwrap_or(false));
    }

    /// These are used in the next drawings, those that are there: they stay as if they had been drawn, until a picture without
    /// a scene ([`Gpu::pause`]). Whether all are.
    pub fn touch(&mut self, shapes: &[Arc<Shape>]) -> bool {
        let wanted: std::collections::HashSet<&str> = shapes.iter().map(|s| s.key.as_str()).collect();
        let now = self.drawn;
        self.shapes.iter_mut().filter(|s| wanted.contains(s.key.as_str())).map(|s| s.used = now).count() == wanted.len()
    }

    /// The pictures of these that the card has, each once.
    fn views(&self, shapes: &[&Shape]) -> Vec<Arc<OnCard>> {
        let mut seen = std::collections::HashSet::new();
        let pics = shapes.iter().flat_map(|s| s.pics.iter().enumerate()).filter_map(|(i, p)| self.view(p.as_ref()?, i % 3 == 0));
        pics.filter(|v| seen.insert(Arc::as_ptr(v))).collect()
    }

    /// What `shape` takes on the card beside what is there, and what is in `new` already.
    fn takes(&self, shape: &Shape, new: &mut std::collections::HashSet<(*const Leaf, bool)>) -> u64 {
        self.lacks(shape, new, |p| p.bytes() as u64 / 3 * 4) + shape.mesh.bytes() as u64
    }

    /// `of` each picture of `shape` that is neither there nor in `new` already, together.
    fn lacks(&self, shape: &Shape, new: &mut std::collections::HashSet<(*const Leaf, bool)>, of: impl Fn(&Leaf) -> u64) -> u64 {
        let pics = shape.pics.iter().enumerate().filter_map(|(i, p)| Some((p.as_ref()?, i % 3 == 0)));
        pics.filter(|(p, encoded)| self.view(p, *encoded).is_none() && new.insert((Arc::as_ptr(p), *encoded))).map(|(p, _)| of(p)).sum()
    }

    /// What all of these take on the card, each shape and picture once.
    pub fn all(scenes: &[Vec<Arc<Shape>>]) -> u64 {
        let (mut shapes, mut pictures) = (std::collections::HashSet::new(), std::collections::HashSet::new());
        let each = scenes.iter().flatten().filter(|s| shapes.insert(s.key.as_str())).map(|s| {
            let pics = s.pics.iter().enumerate().filter_map(|(i, p)| Some((p.as_ref()?, i % 3 == 0)));
            s.mesh.bytes() as u64 + pics.filter(|(p, encoded)| pictures.insert((Arc::as_ptr(p), *encoded))).map(|(p, _)| p.bytes() as u64 / 3 * 4).sum::<u64>()
        });
        each.sum()
    }

    /// Bytes of all shapes and pictures kept.
    pub fn bytes(&self) -> u64 {
        self.sizes().iter().map(|h| h.0).sum()
    }

    /// Give the card the scenes of a film, the nearest first, while nobody waits for a picture: those that have room in
    /// `later`, which is how much stays from now on of what was not drawn lately. A further one makes room for a nearer
    /// one, and what is in none of them goes. It ends when `stop` says so, and what is there by then stays.
    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scenes: &[Vec<Arc<Shape>>], later: u64, stop: &dyn Fn() -> bool) {
        self.later = if short() { KEEP } else { later };
        // Before the first is there: that one can be too much already.
        READY.store(!scenes.is_empty(), std::sync::atomic::Ordering::Relaxed);
        let now = self.drawn;
        let mut far: HashMap<&str, usize> = HashMap::new();
        for (i, shapes) in scenes.iter().enumerate() {
            shapes.iter().for_each(|s| { far.entry(s.key.as_str()).or_insert(i); });
        }
        self.shapes.retain_mut(|s| {
            s.far = far.get(s.key.as_str()).copied().unwrap_or(usize::MAX);
            if s.passing { lately(s.used, true, now) } else { s.far < usize::MAX }
        });
        for (i, shapes) in scenes.iter().enumerate() {
            let there: std::collections::HashSet<&str> = self.shapes.iter().map(|s| s.key.as_str()).collect();
            let mut seen = std::collections::HashSet::new();
            let new: Vec<&Shape> = shapes.iter().map(|s| &**s).filter(|s| !there.contains(s.key.as_str()) && seen.insert(s.key.as_str())).collect();
            let large = |s: &Shape| s.pics.iter().flatten().any(|p| p.too_large());
            if new.is_empty() || new.iter().any(|s| self.unread.contains(&s.key) || large(s)) {
                continue;
            }
            let mut pictures = std::collections::HashSet::new();
            let takes: Vec<u64> = new.iter().map(|s| self.takes(s, &mut pictures)).collect();
            // So few at a time that little is lost when it is ended before they are whole.
            let mut pictures = std::collections::HashSet::new();
            let loads: Vec<u64> = new.iter().zip(&takes).map(|(s, takes)| self.lacks(s, &mut pictures, |p| p.whole() as u64).max(*takes)).collect();
            self.shapes.sort_by_key(|s| s.rank(now));
            // What they share with others is there, and stays.
            let stay = self.views(&new);
            let sizes = self.sizes_beside(&stay);
            let all = sizes.iter().map(|h| h.0).chain(stay.iter().map(|v| v.bytes)).chain(takes.iter().copied()).sum::<u64>();
            let over = all.saturating_sub(self.later);
            // Those that may go for it are the first in this order.
            let (mut freed, mut gone) = (0, 0);
            while freed < over && self.shapes.get(gone).is_some_and(|s| s.far > i && !lately(s.used, s.passing, now)) {
                (freed, gone) = (freed + sizes[gone].0, gone + 1);
            }
            if freed < over {
                continue;
            }
            self.shapes.drain(..gone);
            let mut from = 0;
            while from < new.len() {
                let mut bytes = 0;
                let count = loads[from..].iter().take_while(|b| { bytes += **b; bytes <= AT_ONCE_AHEAD as u64 }).count().max(1);
                let some = &new[from..from + count];
                // One that cannot be read is told by the frame that needs it, and no room is made for it again.
                let _there = match self.hand_over(device, queue, some, Some(stop)) {
                    Ok(Some(there)) => there,
                    Ok(None) => return,
                    Err(_) => {
                        self.unread.extend(some.iter().map(|s| s.key.clone()));
                        break;
                    }
                };
                for shape in some {
                    let made = self.held(device, shape);
                    // Behind all that was drawn.
                    self.shapes.push(Held { used: now.saturating_sub(LAST), far: i, ..made });
                }
                queue.submit([]);
                idle_until(device, stop);
                from += count;
            }
        }
        self.shapes.sort_by_key(|s| s.rank(now));
        // It came to the end: what lay ready for it and was drawn meanwhile is of no more use.
        shelf::let_go();
    }

    /// Its pictures are on the card.
    fn held(&mut self, device: &wgpu::Device, shape: &Shape) -> Held {
        let buffer = |contents: &[u8], usage| device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("3D shape"), contents, usage });
        let mut views: Vec<Arc<OnCard>> = Vec::new();
        for i in 0..4 {
            let encoded = i % 3 == 0;
            views.push(match &shape.pics[i] {
                None => Arc::new(OnCard { view: self.blank[i].clone(), bytes: 0 }),
                Some(sheet) => self.view(sheet, encoded).expect("handed over before"),
            });
        }
        let linear = wgpu::FilterMode::Linear;
        let [across, down] = shape.repeats.map(|yes| if yes { wgpu::AddressMode::Repeat } else { wgpu::AddressMode::ClampToEdge });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { address_mode_u: across, address_mode_v: down, mag_filter: linear, min_filter: linear, mipmap_filter: linear, anisotropy_clamp: 8, ..Default::default() });
        let mut entries = vec![wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Sampler(&sampler) }];
        entries.extend(views.iter().enumerate().map(|(i, v)| wgpu::BindGroupEntry { binding: i as u32 + 1, resource: wgpu::BindingResource::TextureView(&v.view) }));
        let (verts, index): (&[u8], &[u8]) = (bytemuck::cast_slice(&shape.mesh.verts), bytemuck::cast_slice(&shape.mesh.index));
        Held {
            key: shape.key.clone(),
            bytes: (verts.len() + index.len()) as u64,
            used: self.drawn,
            far: 0,
            passing: shape.passing,
            verts: buffer(verts, wgpu::BufferUsages::VERTEX),
            index: buffer(index, wgpu::BufferUsages::INDEX),
            count: shape.mesh.index.len() as u32,
            pics: device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("3D pictures"), layout: &self.pics_bgl, entries: &entries }),
            views,
            has: [0, 1, 2, 3].map(|i| shape.pics[i].is_some()),
        }
    }

    /// The picture of a frame, as large as the canvas: colours times alpha.
    pub fn draw(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: &Frame, full: (u32, u32)) -> Result<wgpu::Texture> {
        if self.holed.is_none() && frame.moments.iter().any(|m| m.things.iter().any(|t| t.clear.is_some())) {
            let groups = [&self.look_bgl, &self.thing_bgl, &self.pics_bgl, &self.maps_bgl];
            let map = |vs: &str| pipeline(device, &self.module, vs, Some(("fs_hole", None)), &groups[..3], Some(2));
            self.holed = Some([map("vs_key_clear"), map("vs_sky_clear"), pipeline(device, &self.module, "vs_thing", Some(("fs_clear", Some((HDR, None)))), &groups, Some(0))]);
        }
        let (looks, (w, h)) = match frame.coarse {
            None => (LOOKS, full),
            Some(Coarse::Taste) => (2, full),
            Some(Coarse::Draft(part) | Coarse::Sample(part)) => (DRAFT_LOOKS, (((full.0 as f64 * part).round() as u32).max(1), ((full.1 as f64 * part).round() as u32).max(1))),
        };
        let parts = [w as f64 / full.0 as f64, h as f64 / full.1 as f64];
        let clock = crate::timing::start();
        // The shapes of this frame go last, then the oldest are let go.
        self.drawn += 1;
        let mut seen = std::collections::HashSet::new();
        let wanted: Vec<&Arc<Shape>> = frame.moments.iter().flat_map(|m| &m.things).map(|t| &t.shape).filter(|s| seen.insert(s.key.as_str())).collect();
        // A model may have a thousand pieces: each is found at once and not by going through all.
        let there: HashMap<&str, usize> = self.shapes.iter().enumerate().map(|(i, s)| (s.key.as_str(), i)).collect();
        let found: Vec<Option<usize>> = wanted.iter().map(|s| there.get(s.key.as_str()).copied()).collect();
        let new: Vec<&Shape> = wanted.iter().zip(&found).filter(|(_, at)| at.is_none()).map(|(s, _)| &***s).collect();
        found.iter().flatten().for_each(|at| self.shapes[*at].used = self.drawn);
        // Room is made before it is filled.
        let mut pictures = std::collections::HashSet::new();
        let stay = self.views(&new);
        let more = new.iter().map(|s| self.takes(s, &mut pictures)).chain(stay.iter().map(|v| v.bytes)).sum();
        let now = self.drawn;
        self.shapes.sort_by_key(|s| s.rank(now));
        let mut gone = let_go(&self.sizes_beside(&stay), now, if short() { KEEP } else { self.later }, more, short()).into_iter();
        self.shapes.retain(|_| !gone.next().unwrap_or(false));
        // Held until the shapes have them.
        let _there = self.hand_over(device, queue, &new, None)?;
        for shape in new {
            let made = self.held(device, shape);
            self.shapes.push(made);
        }
        let clock = crate::timing::add("gpu: give a 3D scene its shapes and pictures", clock);
        let index: HashMap<&str, usize> = self.shapes.iter().enumerate().map(|(i, s)| (s.key.as_str(), i)).collect();
        if self.targets.as_ref().is_none_or(|t| t.size != (w, h)) {
            self.targets = None;
            self.targets = Some(Targets::new(device, (w, h)));
        }
        let targets = self.targets.as_ref().expect("made above");

        let nearer = device.create_sampler(&wgpu::SamplerDescriptor { compare: Some(wgpu::CompareFunction::LessEqual), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let view = |binding, v| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(v) };
        let maps = |m| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("3D maps"),
                layout: &self.maps_bgl,
                entries: &[view(0, &targets.key_map), view(1, &targets.sky_map), wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&nearer) }, view(3, m)],
            })
        };
        let (maps_main, maps_mirror) = (maps(&targets.mirror), maps(&self.blank[0]));
        let sum_of = |v| device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("3D sum"), layout: &self.sum_bgl, entries: &[view(0, v)] });
        let (one_in, sum_in) = (sum_of(&targets.one), sum_of(&targets.sum));
        // Its own, as a frame may show more than one scene.
        let picture = Targets::texture(device, full, HDR);
        let out = picture.create_view(&Default::default());

        let uniform = |data: &[f32]| device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("3D numbers"), contents: bytemuck::cast_slice(data), usage: wgpu::BufferUsages::UNIFORM });
        let bind = |layout, buffer: &wgpu::Buffer, size| {
            let resource = wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer, offset: 0, size: NonZeroU64::new(size) });
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("3D numbers"), layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource }] })
        };
        // The places of copies are the same in all moments: what moves is their part, and which cell they show.
        let mut crowds: HashMap<*const Crowd, wgpu::Buffer> = HashMap::new();
        for (crowd, place, eye) in frame.moments.iter().flat_map(|m| m.things.iter().filter_map(|t| Some((t.copies.as_ref()?, t.place, m.eye)))) {
            crowds.entry(Arc::as_ptr(crowd)).or_insert_with(|| device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("3D copies"), contents: bytemuck::cast_slice(&nearest_first(crowd, place, eye)), usage: wgpu::BufferUsages::VERTEX }));
        }
        let of = |moment: &Moment| {
            let held: Vec<&Held> = moment.things.iter().map(|t| &self.shapes[index[t.shape.key.as_str()]]).collect();
            let thing = bind(&self.thing_bgl, &uniform(&numbers(frame, moment, &held)), THING_READ);
            (held, thing)
        };
        let mut things = of(&frame.moments[0]);
        let taste = frame.coarse == Some(Coarse::Taste);
        let sample = matches!(frame.coarse, Some(Coarse::Sample(_)));
        if sample {
            idle(device);
        }
        let mut begun = std::time::Instant::now();
        for i in 0..looks {
            // With fewer looks than moments, those in the middle of each few.
            let each = frame.moments.len() / looks;
            let moment = &frame.moments[if each == 0 { 0 } else { i * each + each / 2 }];
            if frame.moments.len() > 1 && i > 0 {
                things = of(moment);
            }
            let (held, thing) = (&things.0, &things.1);
            let look = bind(&self.look_bgl, &uniform(&frame.look(moment, (i, looks), full, parts)), LOOK_READ);
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("3D look") });
            let color = |view, load| Some(wgpu::RenderPassColorAttachment { view, resolve_target: None, ops: wgpu::Operations { load, store: wgpu::StoreOp::Store } });
            let clear = wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT);
            let mut pass = |to: Option<wgpu::RenderPassColorAttachment>, depth: Option<&wgpu::TextureView>, work: &dyn Fn(&mut wgpu::RenderPass)| {
                let to = if to.is_some() { vec![to] } else { vec![] };
                let depth = depth.map(|view| wgpu::RenderPassDepthStencilAttachment { view, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }), stencil_ops: None });
                work(&mut encoder.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("3D"), color_attachments: &to, depth_stencil_attachment: depth, ..Default::default() }));
            };
            let all = |pass: &mut wgpu::RenderPass, (pipe, holed): (&wgpu::RenderPipeline, usize), second: bool, maps: Option<&wgpu::BindGroup>, slab: bool| {
                pass.set_pipeline(pipe);
                pass.set_bind_group(0, &look, &[if second { LOOK as u32 } else { 0 }]);
                if let Some(maps) = maps {
                    pass.set_bind_group(3, maps, &[]);
                }
                let mut now = false;
                for (k, (shape, thing_of)) in held.iter().zip(&moment.things).enumerate() {
                    if (shape.key == "table") != slab {
                        continue;
                    }
                    let clear = thing_of.clear.is_some();
                    if clear != now {
                        pass.set_pipeline(self.holed.as_ref().filter(|_| clear).map_or(pipe, |h| &h[holed]));
                        now = clear;
                    }
                    pass.set_bind_group(1, thing, &[k as u32 * THING as u32]);
                    if maps.is_some() || clear {
                        pass.set_bind_group(2, &shape.pics, &[]);
                    }
                    pass.set_vertex_buffer(0, shape.verts.slice(..));
                    pass.set_index_buffer(shape.index.slice(..), wgpu::IndexFormat::Uint32);
                    let (places, many) = thing_of.copies.as_ref().map_or((&self.alone, 1), |c| (&crowds[&Arc::as_ptr(c)], c.rows.len() as u32));
                    pass.set_vertex_buffer(1, places.slice(..));
                    pass.draw_indexed(0..shape.count, 0, 0..many);
                }
            };
            // The table keeps no light from what stands on it, and is not on itself.
            pass(None, Some(&targets.key_map), &|p| all(p, (&self.key, 0), false, None, false));
            pass(None, Some(&targets.sky_map), &|p| all(p, (&self.sky, 1), false, None, false));
            if moment.ground == GroundKind::Table {
                pass(color(&targets.mirror, clear), Some(&targets.depth), &|p| all(p, (&self.thing, 2), true, Some(&maps_mirror), false));
            }
            pass(color(&targets.one, clear), Some(&targets.depth), &|p| {
                all(p, (&self.thing, 2), false, Some(&maps_main), false);
                let pipe = match moment.ground {
                    GroundKind::None => return,
                    GroundKind::Shadow => &self.shadow,
                    GroundKind::Table => &self.table,
                };
                p.set_pipeline(pipe);
                p.set_bind_group(0, &look, &[0]);
                // After the things, the ground is one more.
                p.set_bind_group(1, thing, &[held.len() as u32 * THING as u32]);
                p.set_bind_group(2, &self.bare, &[]);
                p.set_bind_group(3, &maps_main, &[]);
                p.set_vertex_buffer(0, self.ground.slice(..));
                p.set_vertex_buffer(1, self.alone.slice(..));
                p.draw(0..6, 0..1);
                // The slab last: what its own light covers, which is nearly all of it, need not be worked out.
                if moment.ground == GroundKind::Table {
                    all(p, (&self.thing, 2), false, Some(&maps_main), true);
                }
            });
            pass(color(&targets.sum, if i == 0 { clear } else { wgpu::LoadOp::Load }), None, &|p| {
                p.set_pipeline(&self.add);
                p.set_bind_group(0, &look, &[0]);
                p.set_bind_group(1, &one_in, &[]);
                p.draw(0..3, 0..1);
            });
            if i + 1 == looks {
                pass(color(&out, clear), None, &|p| {
                    p.set_pipeline(&self.out);
                    p.set_bind_group(0, &look, &[0]);
                    p.set_bind_group(1, &sum_in, &[]);
                    p.draw(0..3, 0..1);
                });
            }
            queue.submit([encoder.finish()]);
            if sample && i + 1 == looks {
                idle(device);
                self.tasted.push(begun.elapsed().as_secs_f64());
            }
            if taste {
                // What was given to the card before, and what a first look sets up, is not in the second's time.
                idle(device);
                if i + 1 == looks {
                    self.tasted.push(begun.elapsed().as_secs_f64());
                }
                begun = std::time::Instant::now();
            }
        }
        if clock.is_some() {
            // Only when timing: otherwise nothing waits for the card here.
            let _ = device.poll(wgpu::Maintain::Wait);
            let seconds = clock.map_or(0.0, |c| c.elapsed().as_secs_f64());
            (0..looks).for_each(|_| crate::timing::put("card: one look at a 3D scene", seconds / looks as f64));
        }
        Ok(picture)
    }
}

impl Targets {
    fn texture(device: &wgpu::Device, (width, height): (u32, u32), format: F) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("3D"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
    }

    fn new(device: &wgpu::Device, size: (u32, u32)) -> Targets {
        let view = |size, format| Targets::texture(device, size, format).create_view(&Default::default());
        Targets { size, key_map: view((2048, 2048), D), sky_map: view((1536, 1536), D), one: view(size, HDR), depth: view(size, D), mirror: view(size, HDR), sum: view(size, HDR) }
    }
}

/// Copies in the order in which they are drawn: what lies behind others is then not worked out, however many of
/// them fill the picture.
fn nearest_first(crowd: &Crowd, place: M4, eye: V3) -> Vec<[f32; ROW]> {
    let far = |row: &[f32; ROW]| { let to = sub(point(mul(place, moved_by(row)), [0.0; 3]), eye); dot(to, to) };
    let mut order: Vec<(f64, &[f32; ROW])> = crowd.rows.iter().map(|r| (far(r), r)).collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    order.into_iter().map(|(_, row)| *row).collect()
}

/// What the shaders take of each thing of a moment, and last of the ground.
fn numbers(frame: &Frame, moment: &Moment, held: &[&Held]) -> Vec<f32> {
    let mut data: Vec<f32> = Vec::with_capacity((moment.things.len() + 1) * THING as usize / 4);
    let mut put = |place: M4, rest: [f64; 28]| {
        data.extend(place.iter().flatten().map(|v| *v as f32));
        facing(place).iter().map(|c| unit_or(*c)).for_each(|c| data.extend([c[0] as f32, c[1] as f32, c[2] as f32, 0.0]));
        data.extend(rest.map(|v| v as f32));
        data.resize(data.len().next_multiple_of(THING as usize / 4), 0.0);
    };
    let yes = |v: bool| if v { 1.0 } else { 0.0 };
    // Between two of the steps a frame has, one for each look, a grain finer than one of them. In a draft, which has
    // fewer, it would show.
    let grain = yes(!frame.quick());
    for (t, shape) in moment.things.iter().zip(held) {
        let [a, b, c, d] = [0, 1, 2, 3].map(|i| yes(shape.has[i] && t.pics[i]));
        let [columns, rows, on] = t.sheet.filter(|_| shape.has[0]).unwrap_or_default();
        let [across, down, levels] = t.shape.cells;
        put(t.place, [t.base[0], t.base[1], t.base[2], t.base[3], t.metal, t.rough, t.coat, yes(t.screen), t.glow[0], t.glow[1], t.glow[2], yes(t.print && shape.has[0]), a, b, c, d, columns, rows, on, t.tints, across, down, levels, 0.0, t.clear.map_or(0.0, |c| c.least), t.clear.map_or(0.0, |c| c.nth as f64), grain, t.clear.map_or(1.0, |c| c.opacity)]);
    }
    let place = match moment.ground {
        GroundKind::Shadow => mul(moved(frame.middle[0], 0.0, frame.middle[2]), scaled(6.0 * frame.size, 1.0, 6.0 * frame.size)),
        _ => scaled(moment.ground_size, 1.0, moment.ground_size),
    };
    put(place, [0.0; 28]);
    data
}

/// Cofactors of a small scale are small: only their direction counts, and one length for all three.
fn unit_or(c: V3) -> V3 {
    times(c, 1.0 / dot(c, c).sqrt().max(1e-30))
}

impl Frame {
    /// A draft, or part of finding out how long one takes.
    fn quick(&self) -> bool {
        matches!(self.coarse, Some(Coarse::Draft(_) | Coarse::Sample(_)))
    }

    /// From the world to the canvas, before any look's own shift.
    pub fn view(&self, moment: &Moment, size: (u32, u32)) -> M4 {
        self.seen(moment, size, (0.0, 0.0), (0.0, 0.0)).0
    }

    /// The same from a point of the lens and a part of a pixel to the side, and where that point is.
    fn seen(&self, moment: &Moment, (w, h): (u32, u32), (lx, ly): (f64, f64), (px, py): (f64, f64)) -> (M4, V3) {
        let (w, h) = (w as f64, h as f64);
        let toward = unit(sub(moment.at, moment.eye));
        let (u, v) = beside(times(toward, -1.0), moment.up);
        let eye = add(moment.eye, add(times(u, lx), times(v, ly)));
        // The lens moves and the plane in focus stays: a sheared view, not a turned one.
        let far = dot(sub(moment.at, moment.eye), toward).max(1e-6);
        let look = mul(moved(-lx, -ly, 0.0), seen_by(moment.eye, moment.at, (u, v)));
        let away = sub(self.middle, moment.eye);
        let mut lens = perspective(moment.fov, w / h, 0.01 * far.min(self.size), dot(away, away).sqrt() + 30.0 * self.size);
        lens[2][0] -= lens[0][0] * lx / far;
        lens[2][1] -= lens[1][1] * ly / far;
        // The layer's own place on the canvas, in pixels from its corner, as the card counts.
        let [a, b, c, d, e, f] = self.lay;
        let mut lay = super::math::ONE;
        lay[0] = [a, -b * w / h, 0.0, 0.0];
        lay[1] = [-c * h / w, d, 0.0, 0.0];
        lay[3] = [a + c * h / w + 2.0 * e / w - 1.0 + px / w, 1.0 - b * w / h - d - 2.0 * f / h + py / h, 0.0, 1.0];
        (mul(lay, mul(lens, look)), eye)
    }

    /// The numbers of a look, and after them the same from below the table, for the mirror image.
    /// Places are those on the whole canvas, `w` x `h`; the look is drawn at `parts` of that.
    fn look(&self, moment: &Moment, (i, n): (usize, usize), (w, h): (u32, u32), parts: [f64; 2]) -> Vec<f32> {
        let (px, py) = spread(i, n, 1);
        let (lx, ly) = on_disc(spread(i, n, 5));
        let (view, eye) = self.seen(moment, (w, h), (lx * moment.blur, ly * moment.blur), ((px * 2.0 - 1.0) / parts[0], (py * 2.0 - 1.0) / parts[1]));

        let size = self.size;
        let studio = turned(1, moment.turn);
        let key = &STUDIO[0];
        let faces = unit(times(point(studio, key.at), -1.0));
        let (ku, kv) = across(times(faces, -1.0));
        let (a, b) = spread(i, n, 3);
        let from = add(times(ku, (a * 2.0 - 1.0) * key.wide), times(kv, (b * 2.0 - 1.0) * key.high));
        let key_at = add(self.middle, times(add(point(studio, key.at), from), size));
        let key_view = mul(perspective(KEY_FOV, 1.0, size, 14.0 * size), looking(key_at, self.middle));
        let (a, b) = spread(i, n, 7);
        // Never quite level: a shadow from there would have no end.
        let up = 0.04 + 0.96 * a;
        let level = (1.0 - up * up).sqrt();
        let sky_dir = [level * cosine(b * 360.0), up, level * sine(b * 360.0)];
        let sky_view = mul(flat(2.4 * size, 0.0, 12.0 * size), looking(add(self.middle, times(sky_dir, 6.0 * size)), self.middle));

        // What a map's x and y change by when a light's point moves, for one of the map's depth between what is in
        // the way and what is lit. For the key light depth goes with one over the distance, as this does.
        let on_map = |view: &M4, d: V3, by: f64| [0, 1].map(|r| (view[0][r] * d[0] + view[1][r] * d[1] + view[2][r] * d[2]) * by * if r == 0 { 0.5 } else { -0.5 });
        let one = 1.0 / (n as f64).sqrt();
        let (near, far) = (size, 14.0 * size);
        // For each map: how its depth goes on to the side on what faces the light, for the key light from one away,
        // and what turns a distance into its depth.
        let (wide, deep) = (1.0 / key_wide(), near * far / (far - near));
        let depths = [2.0 * deep * wide * wide, deep, 2.0 * (2.4 * size).powi(2) / (12.0 * size), 1.0 / (12.0 * size)];
        let (su, sv) = across(sky_dir);
        let shares: Vec<[f64; 4]> = (0..SHARE)
            .map(|k| {
                let (x, y) = in_share(k, i);
                let on_key = add(times(ku, x * 2.0 * key.wide * one * size), times(kv, y * 2.0 * key.high * one * size));
                // A look has as much of the half sky, whose area is two pi.
                let wide = (2.0 * std::f64::consts::PI).sqrt() * one;
                let on_sky = add(times(su, x * wide), times(sv, y * wide));
                let (a, b) = (on_map(&key_view, on_key, (far - near) / (near * far)), on_map(&sky_view, on_sky, 12.0 * size));
                [a[0], a[1], b[0], b[1]]
            })
            .collect();

        // The mirror's own unevenness: a little tilt, another one in every look, blurs what is further off it.
        let (gx, gz) = on_disc(spread(i, n, 11));
        let under = mirror(unit([gx * 0.012, 1.0, gz * 0.012]));
        let tinted = |v: V3| [v[0] * moment.tint[0], v[1] * moment.tint[1], v[2] * moment.tint[2]];
        let kind = match moment.ground {
            GroundKind::None => 0.0,
            GroundKind::Shadow => 1.0,
            GroundKind::Table => 2.0,
        };
        let mut out = Vec::with_capacity(LOOK as usize / 2);
        for (view, eye, below) in [(view, eye, 0.0), (mul(view, under), point(under, eye), 1.0)] {
            for m in [view, key_view, sky_view] {
                out.extend(m.iter().flatten().map(|v| *v as f32));
            }
            let mut four = |v: V3, w: f64| out.extend([v[0] as f32, v[1] as f32, v[2] as f32, w as f32]);
            four(eye, 1.0);
            four(key_at, 4.0 * key.wide * key.high * size * size);
            four(tinted(times(key.tint, key.light)), 0.0);
            four(faces, n as f64);
            four(sky_dir, 0.0);
            // A draft has the quicker shadows, which each have an edge: see `seen` in the shader.
            let quick = self.quick();
            four(tinted(SKY), if quick { -1.0 } else { (i as f64 * 0.754_877_7).fract() });
            for b in &STUDIO {
                let (dir, far) = (unit(point(studio, b.at)), dot(b.at, b.at).sqrt());
                four(dir, b.wide / far);
                four(across(dir).0, b.high / far);
                four(tinted(times(b.tint, b.light)), 0.025);
            }
            four([kind, moment.ground_size, GLOW], size);
            four(moment.ground_color, parts[1]);
            four(self.middle, parts[0]);
            four([STUDIO.len() as f64, 1.0 / n as f64, 1.0], below);
            shares.iter().chain([&depths]).for_each(|s| four([s[0], s[1], s[2]], s[3]));
            // Four to a number, six bits each: a float holds as many whole.
            let turns = |from: usize| (0..4).rev().fold(0, |all, k| all * 64 + turn(from + k, i, n)) as f64;
            four([turns(0), turns(4), turns(8)], turns(12));
            out.resize(out.len().next_multiple_of(LOOK as usize / 4), 0.0);
        }
        out
    }
}

/// Until the card has done what it was given. It is asked and not waited for, as in `Renderer::finish`;
/// one that has failed never is done, which whoever draws next finds out.
fn idle(device: &wgpu::Device) {
    idle_until(device, &|| false);
}

fn idle_until(device: &wgpu::Device, stop: &dyn Fn() -> bool) {
    let begun = std::time::Instant::now();
    while !device.poll(wgpu::Maintain::Poll).is_queue_empty() && begun.elapsed().as_secs() < 60 && !stop() {
        std::thread::sleep(std::time::Duration::from_micros(200));
    }
}

/// With every smaller size down to one pixel, so that nothing shimmers far away.
fn texture(device: &wgpu::Device, queue: &wgpu::Queue, pic: &Pic, encoded: bool) -> wgpu::TextureView {
    let sizes = 32 - pic.width.max(pic.height).leading_zeros();
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: pic.width, height: pic.height, depth_or_array_layers: 1 },
        mip_level_count: sizes,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: if encoded { F::Rgba8UnormSrgb } else { F::Rgba8Unorm },
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut smaller: Option<Pic> = None;
    for k in 0..sizes {
        if k > 0 {
            smaller = Some(smaller.as_ref().unwrap_or(pic).half());
        }
        let p = smaller.as_ref().unwrap_or(pic);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &t, mip_level: k, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &p.data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * p.width), rows_per_image: None },
            wgpu::Extent3d { width: p.width, height: p.height, depth_or_array_layers: 1 },
        );
    }
    t.create_view(&Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scene_keeps_its_pictures_while_another_is_drawn() {
        const MB: u64 = 1 << 20;
        let gone = |held: &[(u64, u64, bool)], now| let_go(held, now, KEEP, 0, false).into_iter().filter(|g| *g).count();
        // A wheel of 40 pictures, 500 MB, and a small thing in a scene of its own: drawn in turn, all stay.
        let wheel = |used| vec![(12 * MB + MB / 2, used, false); 40];
        assert_eq!(gone(&[wheel(7), vec![(MB, 8, false)]].concat(), 8), 0);
        // Not drawn for a while, as many go as have to.
        assert_eq!(gone(&[wheel(7), vec![(MB, 40, false)]].concat(), 40), 20);
        // The frames of a video that have been shown go soon, and what lies between them stays.
        let film = [vec![(12 * MB, 4, true)], wheel(7), vec![(12 * MB, 5, true), (12 * MB, 7, true), (12 * MB, 8, true)]].concat();
        let let_go_of = let_go(&film, 8, KEEP, 0, false);
        assert!(let_go_of[0] && let_go_of[41] && !let_go_of[42] && gone(&film, 8) == 2);
        // On a card that had too little memory no more stays than for later, but for what is being drawn.
        assert_eq!(let_go(&[wheel(7), vec![(MB, 8, false)]].concat(), 8, KEEP, 0, true).iter().filter(|g| **g).count(), 20);
        assert!(let_go(&wheel(8), 8, KEEP, 0, true).iter().all(|g| !g));
        // What was drawn lately goes too when there is far too much, and what is being drawn never.
        assert_eq!(gone(&[(900 * MB, 1, false), (900 * MB, 2, false)], 2), 1);
        assert_eq!(gone(&[(9000 * MB, 2, false)], 2), 0);
        // With much kept for later, the frames of a video that are over still go as soon as there is as much as before.
        let ready = [vec![(12 * MB, 4, true); 3], vec![(100 * MB, 0, false); 8]].concat();
        let let_go_of = let_go(&ready, 40, 1024 * MB, 0, false);
        assert!(let_go_of[..3].iter().all(|g| *g) && let_go_of[3..].iter().all(|g| !g));
        // And room for more is made before that is there.
        assert_eq!(let_go(&ready[3..], 40, 1024 * MB, 400 * MB, false).iter().filter(|g| **g).count(), 2);
    }

    #[test]
    fn copies_are_drawn_from_the_nearest_on() {
        let copies: crate::solid::Part = serde_json::from_value(serde_json::json!({ "shape": "box", "copies": { "places": [{ "at": [0, 0, -5] }, { "at": [0, 0, 3] }, { "at": [1, 0, 0] }] } })).unwrap();
        let crowd = copies.copies.unwrap().laid(None, super::super::math::ONE, 1.0, 1);
        let z = |place: M4| nearest_first(&crowd, place, [0.0, 0.0, 10.0]).iter().map(|r| r[11]).collect::<Vec<_>>();
        assert_eq!(z(super::super::math::ONE), [3.0, 0.0, -5.0]);
        // Turned round, the last is the first.
        assert_eq!(z(turned(1, 180.0)), [-5.0, 0.0, 3.0]);
    }
}
