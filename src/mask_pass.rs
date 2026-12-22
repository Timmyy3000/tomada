//! The passes that turn a mask's opacity into the one its picture is drawn
//! with. See `mask.wgsl`.

use wgpu::{BindGroup, BindGroupLayout, Buffer, RenderPipeline, TextureFormat, TextureView};

use crate::mask::Image;
use crate::render::{blur_radius, gaussian};

pub struct Pipes {
    layout: BindGroupLayout,
    load: RenderPipeline,
    seed: RenderPipeline,
    flood: RenderPipeline,
    edge: RenderPipeline,
    /// A picture with a mask, over what is drawn.
    pub plate: RenderPipeline,
    /// The same for a picture with an alpha of its own, premultiplied.
    pub plate_alpha: RenderPipeline,
    apart: RenderPipeline,
    small: RenderPipeline,
    fill: RenderPipeline,
    /// With the picture's own background behind it, made soft.
    pub before: RenderPipeline,
    before_layout: BindGroupLayout,
}

/// Which pipeline a pass uses: one here, or the renderer's blur.
pub enum Pipe {
    Load,
    Seed,
    Flood,
    Edge,
    Blur,
    Apart,
    Small,
    Fill,
}

/// How many times smaller the picture is that fills the deep of the gap, and
/// the σ of its blur in its own pixels.
const SMALLER: u32 = 16;
const WIDE: f64 = 16.0;

pub struct Pass {
    pub label: &'static str,
    pub pipe: Pipe,
    pub target: TextureView,
    pub bind: BindGroup,
}

/// Makes a one-byte-a-pixel texture: its label, size and pixels.
pub type Upload<'a> = dyn Fn(&str, u32, u32, &[u8]) -> TextureView + 'a;

/// What a frame lends the passes: its textures and buffers.
pub struct Lent<'a> {
    pub device: &'a wgpu::Device,
    pub target: &'a dyn Fn(&str, u32, u32) -> TextureView,
    /// One byte a pixel.
    pub upload: &'a Upload<'a>,
    pub uniform: &'a dyn Fn(&str, &[f32]) -> Buffer,
    /// For the renderer's own blur.
    pub blur: &'a dyn Fn(&str, &Buffer, &TextureView) -> BindGroup,
}

impl Pipes {
    pub fn new(device: &wgpu::Device, over: wgpu::BlendState, premultiplied_over: wgpu::BlendState) -> Pipes {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mask"),
            source: wgpu::ShaderSource::Wgsl(include_str!("mask.wgsl").into()),
        });
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let uniform = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mask"),
            entries: &[uniform, texture(1), texture(2)],
        });
        let before_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mask before"),
            entries: &[uniform, texture(1), texture(2), texture(3)],
        });
        let of = |layout: &BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("mask"),
                bind_group_layouts: &[layout],
                push_constant_ranges: &[],
            })
        };
        let (whole, whole_before) = (of(&layout), of(&before_layout));
        let pipe_in = |whole: &wgpu::PipelineLayout, entry: &str, format, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(whole),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview: None,
                cache: None,
            })
        };
        let pipe = |entry: &str, format, blend| pipe_in(&whole, entry, format, blend);
        let float = |entry| pipe(entry, TextureFormat::Rgba16Float, None);
        let (load, seed, flood, edge) = (float("fs_load"), float("fs_seed"), float("fs_flood"), float("fs_edge"));
        let (apart, small, fill) = (float("fs_apart"), float("fs_small"), float("fs_fill"));
        let before = pipe_in(&whole_before, "fs_before", TextureFormat::Rgba8Unorm, Some(premultiplied_over));
        let plate = pipe("fs_masked", TextureFormat::Rgba8Unorm, Some(over));
        let plate_alpha = pipe("fs_masked_alpha", TextureFormat::Rgba8Unorm, Some(premultiplied_over));
        Pipes {
            layout,
            load,
            seed,
            flood,
            edge,
            plate,
            plate_alpha,
            apart,
            small,
            fill,
            before,
            before_layout,
        }
    }

    pub fn of<'a>(&'a self, pipe: &Pipe, blur: &'a RenderPipeline) -> &'a RenderPipeline {
        match pipe {
            Pipe::Load => &self.load,
            Pipe::Seed => &self.seed,
            Pipe::Flood => &self.flood,
            Pipe::Edge => &self.edge,
            Pipe::Blur => blur,
            Pipe::Apart => &self.apart,
            Pipe::Small => &self.small,
            Pipe::Fill => &self.fill,
        }
    }

    pub fn bind(&self, device: &wgpu::Device, uniform: &Buffer, one: &TextureView, two: &TextureView) -> BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mask"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(one),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(two),
                },
            ],
        })
    }

    /// For [`Pipes::before`]: the picture, its mask and its soft background.
    pub fn bind_before(&self, device: &wgpu::Device, uniform: &Buffer, views: [&TextureView; 3]) -> BindGroup {
        let textures = views.iter().zip(1..).map(|(view, binding)| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        });
        let first = wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        };
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mask before"),
            layout: &self.before_layout,
            entries: &std::iter::once(first).chain(textures).collect::<Vec<_>>(),
        })
    }

    /// The passes that make `picture` soft at `w` by `h` pixels without what
    /// `mask`, worked out as `shown`, shows of it, and where that ends up.
    pub fn behind(&self, mask: &Image, picture: &TextureView, shown: &TextureView, (w, h): (u32, u32), sigma: f64, lent: &Lent, passes: &mut Vec<Pass>) -> TextureView {
        let mut add = |label, pipe, (w, h), v: [f64; 4], one: &TextureView, two: &TextureView| {
            let target = (lent.target)(label, w, h);
            let uniform = (lent.uniform)("mask", &[v[0] as f32, v[1] as f32, v[2] as f32, v[3] as f32, 0.0, 0.0, 0.0, 0.0]);
            passes.push(Pass {
                label,
                pipe,
                target: target.clone(),
                bind: self.bind(lent.device, &uniform, one, two),
            });
            target
        };
        let little = (w.div_ceil(SMALLER), h.div_ceil(SMALLER));
        let apart = add("background apart", Pipe::Apart, (w, h), [1.0 / w as f64, 1.0 / h as f64, mask.fit.margin as f64, mask.invert as u8 as f64], picture, shown);
        let small = add("background small", Pipe::Small, little, [SMALLER as f64, 0.0, 0.0, 0.0], &apart, &apart);
        let near = soften(apart, (w, h), sigma, lent, passes);
        let wide = soften(small, little, WIDE, lent, passes);
        let target = (lent.target)("background filled", w, h);
        let uniform = (lent.uniform)("mask", &[SMALLER as f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        passes.push(Pass {
            label: "background filled",
            pipe: Pipe::Fill,
            target: target.clone(),
            bind: self.bind(lent.device, &uniform, &near, &wide),
        });
        target
    }

    /// The passes that work a mask out, in order, and where it ends up.
    pub fn plan(&self, mask: &Image, lent: &Lent, passes: &mut Vec<Pass>) -> TextureView {
        let fit = mask.fit;
        let (w, h) = (fit.width + 2 * fit.margin, fit.height + 2 * fit.margin);
        let values = |v: [f64; 4]| (lent.uniform)("mask", &[v[0] as f32, v[1] as f32, v[2] as f32, v[3] as f32, 0.0, 0.0, 0.0, 0.0]);
        let bind = |v: [f64; 4], one: &TextureView, two: &TextureView| self.bind(lent.device, &values(v), one, two);
        let source = (lent.upload)("mask", mask.width, mask.height, &mask.alpha);
        let inward = fit.grow < 0.0;
        let mut at = (lent.target)("mask", w, h);
        passes.push(Pass {
            label: "mask",
            pipe: Pipe::Load,
            target: at.clone(),
            bind: bind(
                [mask.width as f64 / w as f64, mask.height as f64 / h as f64, inward as u8 as f64, 0.0],
                &source,
                &source,
            ),
        });
        if fit.grow != 0.0 {
            let by = fit.grow.abs();
            let loaded = at;
            let (mut from, mut to) = ((lent.target)("mask seeds", w, h), (lent.target)("mask seeds", w, h));
            passes.push(Pass {
                label: "mask seeds",
                pipe: Pipe::Seed,
                target: from.clone(),
                bind: bind([0.0; 4], &loaded, &loaded),
            });
            // Halving steps reach every pixel within `by`; the last step again mends what they miss.
            let mut step = (by.ceil() as u32 + 2).next_power_of_two() / 2;
            let mut steps = Vec::new();
            while step > 0 {
                steps.push(step);
                step /= 2;
            }
            steps.push(1);
            for step in steps {
                passes.push(Pass {
                    label: "mask flood",
                    pipe: Pipe::Flood,
                    target: to.clone(),
                    bind: bind([step as f64, 0.0, 0.0, 0.0], &from, &from),
                });
                std::mem::swap(&mut from, &mut to);
            }
            passes.push(Pass {
                label: "mask edge",
                pipe: Pipe::Edge,
                target: to.clone(),
                bind: bind([by, inward as u8 as f64, 0.0, 0.0], &from, &loaded),
            });
            at = to;
        }
        soften(at, (w, h), fit.sigma, lent, passes)
    }
}

/// The passes that blur `at` across and down, and where that ends up.
fn soften(mut at: TextureView, (w, h): (u32, u32), sigma: f64, lent: &Lent, passes: &mut Vec<Pass>) -> TextureView {
    let radius = blur_radius(sigma);
    if radius == 0 {
        return at;
    }
    let weights = gaussian(sigma, radius);
    for (label, step) in [("mask soft across", [1.0, 0.0]), ("mask soft down", [0.0, 1.0])] {
        // As the renderer's own: the edge pixels go on past the edge.
        let mut data = vec![step[0], step[1], radius as f32, 1.0, w as f32, h as f32, 0.0, 0.0];
        data.extend_from_slice(&weights);
        let target = (lent.target)("mask soft", w, h);
        passes.push(Pass {
            label,
            pipe: Pipe::Blur,
            target: target.clone(),
            bind: (lent.blur)(label, &(lent.uniform)(label, &data), &at),
        });
        at = target;
    }
    at
}
