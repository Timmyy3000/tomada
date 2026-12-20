//! Headless wgpu compositor.
//!
//! 1. Background: the still, stretched to the canvas with hand-written
//!    bilinear weights (identity when sizes match).
//! 2. Coverage: every flattened outline segment is one instanced quad that
//!    adds the exact signed area of each pixel to its right into an R16Float
//!    atlas. Summed over a closed outline that is analytic area coverage.
//!    Each glyph gets its own atlas tile and all geometry is made relative to
//!    the tile corner in f64 before the f32 cast, so a glyph rasterises the
//!    same wherever it sits on the canvas or in the atlas.
//! 3. Composite: one quad per tile, straight-alpha source-over. Coverage is
//!    the winding sum clamped to one, or folded to parity for even-odd fills.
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

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter: Adapter,
    tex_layout: wgpu::BindGroupLayout,
    uniform_layout: wgpu::BindGroupLayout,
    bg_pipe: wgpu::RenderPipeline,
    acc_pipe: wgpu::RenderPipeline,
    comp_pipe: wgpu::RenderPipeline,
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
        let acc_pipe = pipeline("coverage", &uniform_layout, "vs_acc", "fs_acc", &[instanced(SEG_FLOATS, &seg_attrs)], strip, F::R16Float, Some(wgpu::BlendState { color: add, alpha: add }));
        let comp_pipe = pipeline("composite", &tex_layout, "vs_comp", "fs_comp", &[instanced(TILE_FLOATS, &tile_attrs)], strip, F::Rgba8Unorm, Some(over));

        let adapter = Adapter {
            name: info.name.clone(),
            backend: format!("{:?}", info.backend),
            device_type: format!("{:?}", info.device_type),
            driver: format!("{} {}", info.driver, info.driver_info).trim().to_string(),
            software: info.device_type == wgpu::DeviceType::Cpu,
        };
        eprintln!("[tomada] adapter: {} | {} | {}", adapter.name, adapter.backend, adapter.device_type);
        Ok(Renderer { device, queue, adapter, tex_layout, uniform_layout, bg_pipe, acc_pipe, comp_pipe })
    }

    pub fn adapter(&self) -> &Adapter {
        &self.adapter
    }

    /// Draw one frame. Returns packed RGB8, `width * height * 3` bytes.
    /// Without a background the canvas starts black.
    pub fn render(&mut self, width: u32, height: u32, background: Option<&Rgba>, paints: &[Paint]) -> Result<Vec<u8>> {
        let (w, h) = (width, height);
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

        // The coverage atlas is canvas-sized, so any tile (clipped to the canvas) fits.
        let out_tex = tex("out", w, h, F::Rgba8Unorm, U::RENDER_ATTACHMENT | U::COPY_SRC);
        let acc_tex = tex("coverage", w, h, F::R16Float, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING);
        let out_view = out_tex.create_view(&Default::default());
        let acc_view = acc_tex.create_view(&Default::default());
        let atlas_uniform = buffer("atlas", bytemuck::cast_slice(&[w as f32, h as f32, w as f32, h as f32, 0.0, 0.0, 0.0, 0.0]), wgpu::BufferUsages::UNIFORM);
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

        // Shelf-pack each glyph's on-canvas bounds into the atlas. A batch is one
        // coverage pass plus one composite pass; overflow starts a new batch.
        let mut segs: Vec<f32> = Vec::new();
        let mut tiles: Vec<f32> = Vec::new();
        let mut batches: Vec<Batch> = Vec::new();
        let (mut cx, mut cy, mut shelf) = (0u32, 0u32, 0u32);
        let (mut seg_start, mut tile_start) = (0u32, 0u32);
        for paint in paints {
            if paint.color[3] <= 0.0 {
                continue;
            }
            for shape in paint.shapes.iter().copied() {
                let tx0 = shape.bounds.x0.floor().max(0.0);
                let ty0 = shape.bounds.y0.floor().max(0.0);
                let tx1 = shape.bounds.x1.ceil().min(w as f64);
                let ty1 = shape.bounds.y1.ceil().min(h as f64);
                if shape.is_empty() || tx1 <= tx0 || ty1 <= ty0 {
                    continue;
                }
                let (tw, th) = ((tx1 - tx0) as u32, (ty1 - ty0) as u32);
                if cx + tw > w {
                    cx = 0;
                    cy += shelf;
                    shelf = 0;
                }
                if cy + th > h {
                    batches.push(Batch { segs: seg_start..(segs.len() / SEG_FLOATS) as u32, tiles: tile_start..(tiles.len() / TILE_FLOATS) as u32 });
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
                tiles.extend_from_slice(&[tx0 as f32, ty0 as f32, tx1 as f32, ty1 as f32, ax, ay, if paint.even_odd { 1.0 } else { 0.0 }, 0.0]);
                tiles.extend_from_slice(&paint.color);
            }
        }
        if tiles.len() / TILE_FLOATS > tile_start as usize {
            batches.push(Batch { segs: seg_start..(segs.len() / SEG_FLOATS) as u32, tiles: tile_start..(tiles.len() / TILE_FLOATS) as u32 });
        }
        let seg_buf = buffer("segments", bytemuck::cast_slice(&segs), wgpu::BufferUsages::VERTEX);
        let tile_buf = buffer("tiles", bytemuck::cast_slice(&tiles), wgpu::BufferUsages::VERTEX);

        let mut enc = device.create_command_encoder(&Default::default());
        let attach = |view, load| Some(wgpu::RenderPassColorAttachment { view, resolve_target: None, ops: wgpu::Operations { load, store: wgpu::StoreOp::Store } });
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
        }
        for b in &batches {
            {
                let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("coverage"),
                    color_attachments: &[attach(&acc_view, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT))],
                    ..Default::default()
                });
                if !b.segs.is_empty() {
                    p.set_pipeline(&self.acc_pipe);
                    p.set_bind_group(0, &acc_bind, &[]);
                    p.set_vertex_buffer(0, seg_buf.slice(..));
                    p.draw(0..4, b.segs.clone());
                }
            }
            let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("composite"),
                color_attachments: &[attach(&out_view, wgpu::LoadOp::Load)],
                ..Default::default()
            });
            p.set_pipeline(&self.comp_pipe);
            p.set_bind_group(0, &comp_bind, &[]);
            p.set_vertex_buffer(0, tile_buf.slice(..));
            p.draw(0..4, b.tiles.clone());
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
        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::Maintain::Wait);
        rx.recv().map_err(|e| err(e.to_string()))?.map_err(|e| err(format!("map readback: {e}")))?;
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        {
            let data = slice.get_mapped_range();
            for row in data.chunks_exact(padded as usize) {
                for px in row[..(w * 4) as usize].chunks_exact(4) {
                    rgb.extend_from_slice(&px[..3]);
                }
            }
        }
        readback.unmap();
        Ok(rgb)
    }
}
