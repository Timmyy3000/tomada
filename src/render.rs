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

use crate::contract::{Adapter, Code, Error, Result};
use crate::image::Rgba;
use crate::text::Shape;

const SEG_FLOATS: usize = 10;
const TILE_FLOATS: usize = 12;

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
}

/// A picture drawn over the background and under every group. Stretched to
/// `width` x `height` canvas pixels, it is scaled by `scale` and turned
/// `rotation` degrees clockwise about its centre, which lands `x`, `y`
/// pixels from the centre of the canvas, and is mixed over what is there by
/// `opacity`. Only the canvas edge cuts it off.
///
/// With a `blur`, the picture is first drawn at its framed size, rounded to
/// whole pixels, and blurred there by a Gaussian of that standard deviation
/// with its edge pixels repeated past the edge, before it is placed.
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
fn exp_neg(x: f64) -> f64 {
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
    batches: Vec<Batch>,
    /// The box round every tile, in the target's own pixels.
    ink: Option<[u32; 4]>,
}

pub struct Renderer {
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
}

fn err(msg: impl Into<String>) -> Error {
    Error::new(Code::Render, msg)
}

fn whole(texture: &wgpu::Texture) -> wgpu::TexelCopyTextureInfo<'_> {
    wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All }
}

struct Batch {
    segs: std::ops::Range<u32>,
    tiles: std::ops::Range<u32>,
}

impl Renderer {
    /// Picks the best adapter: discrete, integrated, virtual, other, then CPU.
    /// `TOMADA_ADAPTER=<name substring>` forces one.
    pub fn new() -> Result<Renderer> {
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
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                memory_hints: wgpu::MemoryHints::Performance,
            },
            None,
        ))
        .map_err(|e| err(format!("request_device: {e}")))?;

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

        let adapter = Adapter {
            name: info.name.clone(),
            backend: format!("{:?}", info.backend),
            device_type: format!("{:?}", info.device_type),
            driver: format!("{} {}", info.driver, info.driver_info).trim().to_string(),
            software: info.device_type == wgpu::DeviceType::Cpu,
        };
        eprintln!("[tomada] adapter: {} | {} | {}", adapter.name, adapter.backend, adapter.device_type);
        Ok(Renderer { device, queue, adapter, tex_layout, uniform_layout, bg_pipe, plate_pipe, acc_pipe, comp_pipe, layer_pipe, blur_pipe, paste_pipe })
    }

    pub fn adapter(&self) -> &Adapter {
        &self.adapter
    }

    /// Draw one frame. Returns packed RGB8, `width * height * 3` bytes.
    /// Without a background the canvas starts black. Plates go over it in
    /// order, then groups are painted in order; a group with a blur is composited alone, blurred and then laid
    /// over what is already there.
    pub fn render(&mut self, width: u32, height: u32, background: Option<&Rgba>, plates: &[Plate], groups: &[Group]) -> Result<Vec<u8>> {
        let (w, h) = (width, height);
        let clock = crate::timing::start();
        let (device, queue) = (&self.device, &self.queue);
        use wgpu::TextureFormat as F;
        use wgpu::TextureUsages as U;
        let tex = |label: &str, w: u32, h: u32, format, usage| {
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
        };
        let buffer = |label: &str, bytes: &[u8], usage| {
            let b = device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: bytes.len().max(64).next_multiple_of(4) as u64, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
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
                Some(last) if radius == 0 && last.radius == 0 => last.paints.extend(group.paints.iter()),
                _ => stages.push(Stage { paints: group.paints.iter().collect(), sigma: group.blur, radius, batches: Vec::new(), ink: None }),
            }
        }
        // Blurred layers are drawn with this margin round the canvas. The
        // coverage atlas is as large, so any tile (clipped to its target) fits.
        let margin = stages.iter().map(|s| s.radius).max().unwrap_or(0);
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
            across: wgpu::TextureView,
            blur_across: wgpu::BindGroup,
            blurred: wgpu::TextureView,
            blur_down: wgpu::BindGroup,
        }
        let mut prepared: Vec<Prepared> = Vec::new();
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
                let (src, (sw, sh)) = if radius == 0 {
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
                    prepared.push(Prepared { framed, framing, across, blur_across, blurred, blur_down });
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
            let pad = if stage.radius > 0 { margin as f64 } else { 0.0 };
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
                        if y0 == y1 || x0.min(x1) >= tx1 {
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
            across: wgpu::BindGroup,
            down: wgpu::BindGroup,
        }
        let layers = (margin > 0).then(|| {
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
                let (a, b, ..) = layers.as_ref().filter(|_| stage.radius > 0 && stage.ink.is_some())?;
                let weights = gaussian(stage.sigma, stage.radius);
                let uniform = |label: &str, step: [f32; 2]| {
                    let mut data = vec![step[0], step[1], stage.radius as f32, 0.0, lw as f32, lh as f32, 0.0, 0.0];
                    data.extend_from_slice(&weights);
                    buffer(label, bytemuck::cast_slice(&data), wgpu::BufferUsages::UNIFORM)
                };
                Some(Blurred {
                    across: bind("blur across", &self.tex_layout, &uniform("blur across", [1.0, 0.0]), Some(a)),
                    down: bind("blur down", &self.tex_layout, &uniform("blur down", [0.0, 1.0]), Some(b)),
                })
            })
            .collect();

        let clock = crate::timing::add("gpu: make textures and upload", clock);
        let mut enc = device.create_command_encoder(&Default::default());
        let attach = |view, load| Some(wgpu::RenderPassColorAttachment { view, resolve_target: None, ops: wgpu::Operations { load, store: wgpu::StoreOp::Store } });
        for p in &prepared {
            for (label, view, pipe, bind) in [("framing", &p.framed, &self.plate_pipe, &p.framing), ("plate blur across", &p.across, &self.blur_pipe, &p.blur_across), ("plate blur down", &p.blurred, &self.blur_pipe, &p.blur_down)] {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some(label), color_attachments: &[attach(view, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT))], ..Default::default() });
                pass.set_pipeline(pipe);
                pass.set_bind_group(0, bind, &[]);
                pass.draw(0..3, 0..1);
            }
        }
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
            for plate_bind in &plate_binds {
                p.set_pipeline(&self.plate_pipe);
                p.set_bind_group(0, plate_bind, &[]);
                p.draw(0..3, 0..1);
            }
        }
        let clear = wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT);
        for (stage, blurred) in stages.iter().zip(&blurred) {
            // Where the stage's tiles are composited: the picture, or the layer.
            let (target, pipe, target_bind) = match (blurred, &layers) {
                (Some(_), Some((a, _, layer_bind, _))) => (a, &self.layer_pipe, layer_bind),
                _ if stage.radius > 0 => continue, // a blurred stage with no ink on its target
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
                let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("composite"), color_attachments: &[attach(target, wgpu::LoadOp::Load)], ..Default::default() });
                p.set_pipeline(pipe);
                p.set_bind_group(0, target_bind, &[]);
                p.set_vertex_buffer(0, tile_buf.slice(..));
                p.draw(0..4, b.tiles.clone());
            }
            let (Some(blurred), Some((a, b, _, paste_bind)), Some(ink)) = (blurred, &layers, stage.ink) else { continue };
            // Only pixels the ink can reach are worked out: its box widened by
            // the radius, first across and then down. Everything else stays empty.
            let r = stage.radius;
            let across = [ink[0].saturating_sub(r), ink[1], (ink[2] + r).min(lw), ink[3]];
            let down = [across[0], ink[1].saturating_sub(r), across[2], (ink[3] + r).min(lh)];
            for (label, view, bind, area) in [("blur across", b, &blurred.across, across), ("blur down", a, &blurred.down, down)] {
                let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some(label), color_attachments: &[attach(view, clear)], ..Default::default() });
                p.set_pipeline(&self.blur_pipe);
                p.set_bind_group(0, bind, &[]);
                p.set_scissor_rect(area[0], area[1], area[2] - area[0], area[3] - area[1]);
                p.draw(0..3, 0..1);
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
        }
        // Rows in the readback buffer are padded to wgpu's 256-byte alignment.
        let padded = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: padded as u64 * h as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        enc.copy_texture_to_buffer(
            whole(&out_tex),
            wgpu::TexelCopyBufferInfo { buffer: &readback, layout: layout(padded, h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        queue.submit([enc.finish()]);
        let clock = crate::timing::add("gpu: encode and submit", clock);
        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::Maintain::Wait);
        rx.recv().map_err(|e| err(e.to_string()))?.map_err(|e| err(format!("map readback: {e}")))?;
        let clock = crate::timing::add("gpu: draw and wait for readback", clock);
        let mut rgb = vec![0u8; (w * h * 3) as usize];
        {
            let data = slice.get_mapped_range();
            for (row, out) in data.chunks_exact(padded as usize).zip(rgb.chunks_exact_mut((w * 3) as usize)) {
                for (px, o) in row[..(w * 4) as usize].chunks_exact(4).zip(out.chunks_exact_mut(3)) {
                    o.copy_from_slice(&px[..3]);
                }
            }
        }
        readback.unmap();
        crate::timing::add("cpu: copy the frame out as RGB", clock);
        Ok(rgb)
    }
}
