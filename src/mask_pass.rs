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
    /// Both, added up in a layer.
    pub plate_added: RenderPipeline,
    pub plate_alpha_added: RenderPipeline,
    /// The same two into an empty float texture, premultiplied.
    pub solo: RenderPipeline,
    pub solo_alpha: RenderPipeline,
    apart: RenderPipeline,
    small: RenderPipeline,
    fill: RenderPipeline,
    side: RenderPipeline,
    spread: RenderPipeline,
    own: RenderPipeline,
    refine: RenderPipeline,
    /// With the picture's own background behind it, made soft.
    pub before: RenderPipeline,
    pub before_added: RenderPipeline,
    pub before_solo: RenderPipeline,
    before_layout: BindGroupLayout,
    /// For five textures.
    edge_layout: BindGroupLayout,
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
    Side,
    Spread,
    Own,
    Refine,
}

/// How many times smaller the picture is that fills the deep of the gap, and
/// the σ of its blur in its own pixels.
const SMALLER: u32 = 16;
const WIDE: f64 = 16.0;

/// The widest grid the colours along an edge are worked out on.
const EDGE_GRID: u32 = 960;
/// How many times smaller those are for what lies further from the edge.
const EDGE_SMALLER: u32 = 8;

/// What is known of a mask's edge: the colour of the side the mask is white on
/// and of the other, and the mask itself, softened.
pub struct Sides {
    white: TextureView,
    black: TextureView,
    soft: TextureView,
}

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
    pub fn new(device: &wgpu::Device, over: wgpu::BlendState, premultiplied_over: wgpu::BlendState, premultiply: wgpu::BlendState) -> Pipes {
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
            entries: &[uniform, texture(1), texture(2), texture(3), texture(4)],
        });
        let edge_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mask edge"),
            entries: &[uniform, texture(1), texture(2), texture(3), texture(4), texture(5)],
        });
        let of = |layout: &BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("mask"),
                bind_group_layouts: &[layout],
                push_constant_ranges: &[],
            })
        };
        let (whole, whole_before, whole_edge) = (of(&layout), of(&before_layout), of(&edge_layout));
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
        let (side, spread) = (float("fs_side"), float("fs_spread"));
        let refine = pipe_in(&whole_edge, "fs_refine", TextureFormat::Rgba16Float, None);
        let own = pipe_in(&whole_edge, "fs_own", TextureFormat::Rgba16Float, None);
        let before = pipe_in(&whole_before, "fs_before", TextureFormat::Rgba8Unorm, Some(premultiplied_over));
        let plate = pipe("fs_masked", TextureFormat::Rgba8Unorm, Some(over));
        let plate_alpha = pipe("fs_masked_alpha", TextureFormat::Rgba8Unorm, Some(premultiplied_over));
        let add = |src_factor| wgpu::BlendComponent {
            src_factor,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let added = |color| Some(wgpu::BlendState { color: add(color), alpha: add(wgpu::BlendFactor::One) });
        let plate_added = pipe("fs_masked", TextureFormat::Rgba16Float, added(wgpu::BlendFactor::SrcAlpha));
        let plate_alpha_added = pipe("fs_masked_alpha", TextureFormat::Rgba16Float, added(wgpu::BlendFactor::One));
        let before_added = pipe_in(&whole_before, "fs_before", TextureFormat::Rgba16Float, added(wgpu::BlendFactor::One));
        let before_solo = pipe_in(&whole_before, "fs_before", TextureFormat::Rgba16Float, None);
        let solo = pipe("fs_masked", TextureFormat::Rgba16Float, Some(premultiply));
        let solo_alpha = pipe("fs_masked_alpha", TextureFormat::Rgba16Float, None);
        Pipes {
            layout,
            load,
            seed,
            flood,
            edge,
            plate,
            plate_alpha,
            plate_added,
            plate_alpha_added,
            solo,
            solo_alpha,
            apart,
            small,
            fill,
            side,
            spread,
            own,
            refine,
            before,
            before_added,
            before_solo,
            before_layout,
            edge_layout,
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
            Pipe::Side => &self.side,
            Pipe::Spread => &self.spread,
            Pipe::Own => &self.own,
            Pipe::Refine => &self.refine,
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

    /// For [`Pipes::before`]: the picture, its mask, its soft background, and the picture before its edge was cleaned.
    pub fn bind_before(&self, device: &wgpu::Device, uniform: &Buffer, views: [&TextureView; 4]) -> BindGroup {
        Pipes::bind_all(device, &self.before_layout, uniform, &views)
    }

    fn bind_all(device: &wgpu::Device, layout: &BindGroupLayout, uniform: &Buffer, views: &[&TextureView]) -> BindGroup {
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
            layout,
            entries: &std::iter::once(first).chain(textures).collect::<Vec<_>>(),
        })
    }

    /// The mask's own pixels on the card, for [`Pipes::plan`] and what comes before it.
    pub fn upload(&self, mask: &Image, lent: &Lent) -> TextureView {
        (lent.upload)("mask", mask.width, mask.height, &mask.alpha)
    }

    /// The passes that work out which colours of `picture`, `size` pixels large,
    /// meet along the edge of a mask, and what they end up as.
    pub fn sides(&self, mask: &Image, source: &TextureView, picture: &TextureView, size: (u32, u32), lent: &Lent, passes: &mut Vec<Pass>) -> Sides {
        let less = mask.width.div_ceil(EDGE_GRID);
        let (w, h) = (mask.width.div_ceil(less), mask.height.div_ceil(less));
        // A matte's edge is some pixels wide, and wider in a large one.
        let unit = (mask.height as f64 / 400.0).max(1.0) / less as f64;
        let add = |label, pipe, (w, h), v: [f64; 4], one: &TextureView, two: &TextureView, passes: &mut Vec<Pass>| {
            let target = (lent.target)(label, w, h);
            let data = [v[0] as f32, v[1] as f32, v[2] as f32, v[3] as f32, 0.0, 0.0, 0.0, 0.0];
            passes.push(Pass { label, pipe, target: target.clone(), bind: self.bind(lent.device, &(lent.uniform)("mask", &data), one, two) });
            target
        };
        let loaded = add("mask on the edge's grid", Pipe::Load, (w, h), [mask.width as f64 / w as f64, mask.height as f64 / h as f64, 0.0, 0.0], source, source, passes);
        let soft = soften(loaded, (w, h), 2.2 * unit, lent, passes);
        let across = size.0.div_ceil(w).clamp(1, 4) as f64;
        let small = (w.div_ceil(EDGE_SMALLER), h.div_ceil(EDGE_SMALLER));
        let by = [EDGE_SMALLER as f64, 0.0, 0.0, 0.0];
        let mut side = |hidden: f64| {
            let sure = add("one side", Pipe::Side, (w, h), [hidden, across, 0.0, 0.0], picture, &soft, passes);
            let little = add("one side small", Pipe::Small, small, by, &sure, &sure, passes);
            let near = soften(sure, (w, h), 3.0 * unit, lent, passes);
            let far = soften(little, small, 2.0 * unit, lent, passes);
            add("one side spread", Pipe::Spread, (w, h), by, &near, &far, passes)
        };
        let (white, black) = (side(0.0), side(1.0));
        Sides { white, black, soft }
    }

    /// The passes that read the unsure edge of the mask `source` from `picture`,
    /// by `clean` from 0 to 1, and where that ends up.
    pub fn refined(&self, mask: &Image, source: &TextureView, sides: &Sides, picture: &TextureView, clean: f64, lent: &Lent, passes: &mut Vec<Pass>) -> TextureView {
        let size = (mask.width, mask.height);
        let target = (lent.target)("edge from the picture", size.0, size.1);
        let uniform = (lent.uniform)("mask", &[clean as f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        passes.push(Pass {
            label: "edge from the picture",
            pipe: Pipe::Refine,
            target: target.clone(),
            bind: Pipes::bind_all(lent.device, &self.edge_layout, &uniform, &[picture, source, &sides.white, &sides.black, &sides.soft]),
        });
        // The noise of the picture goes, and the steps of a small matte with it.
        soften(target, size, 0.6 * clean * (mask.height as f64 / 400.0).max(1.0), lent, passes)
    }

    /// The pass that gives `picture`, `size` pixels large, its own colours along
    /// the edge of the mask `source`, by `clean` from 0 to 1.
    #[allow(clippy::too_many_arguments)]
    pub fn cleaned(&self, mask: &Image, source: &TextureView, sides: &Sides, picture: &TextureView, size: (u32, u32), clean: f64, lent: &Lent, passes: &mut Vec<Pass>) -> TextureView {
        let target = (lent.target)("own colours", size.0, size.1);
        let uniform = (lent.uniform)("mask", &[clean as f32, mask.invert as u8 as f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        let (front, back) = if mask.invert { (&sides.black, &sides.white) } else { (&sides.white, &sides.black) };
        passes.push(Pass {
            label: "own colours",
            pipe: Pipe::Own,
            target: target.clone(),
            bind: Pipes::bind_all(lent.device, &self.edge_layout, &uniform, &[picture, source, front, back, &sides.soft]),
        });
        target
    }

    /// The passes that make `picture`, `w` by `h` pixels as it is framed, soft
    /// without what `mask`, worked out as `shown`, shows of it, and where that
    /// ends up. A strong blur is worked out smaller, where nobody can tell.
    pub fn behind(&self, mask: &Image, picture: &TextureView, shown: &TextureView, (w, h): (u32, u32), sigma: f64, lent: &Lent, passes: &mut Vec<Pass>) -> TextureView {
        let shrink = [4, 2].into_iter().find(|n| sigma >= 3.0 * *n as f64).unwrap_or(1u32);
        let (w, h, sigma) = (w.div_ceil(shrink), h.div_ceil(shrink), sigma / shrink as f64);
        let smaller = SMALLER / shrink;
        let little = (w.div_ceil(smaller), h.div_ceil(smaller));
        let mut add = |label, pipe, (w, h), v: [f64; 5], one: &TextureView, two: &TextureView| {
            let target = (lent.target)(label, w, h);
            let mut data = v.map(|v| v as f32).to_vec();
            data.resize(8, 0.0);
            passes.push(Pass {
                label,
                pipe,
                target: target.clone(),
                bind: self.bind(lent.device, &(lent.uniform)("mask", &data), one, two),
            });
            target
        };
        let grid = [1.0 / w as f64, 1.0 / h as f64, mask.fit.margin as f64, mask.invert as u8 as f64, shrink as f64];
        let apart = add("background apart", Pipe::Apart, (w, h), grid, picture, shown);
        let by = [smaller as f64, 0.0, 0.0, 0.0, 0.0];
        let small = add("background small", Pipe::Small, little, by, &apart, &apart);
        let near = soften(apart, (w, h), sigma, lent, passes);
        let wide = soften(small, little, WIDE, lent, passes);
        let target = (lent.target)("background filled", w, h);
        passes.push(Pass {
            label: "background filled",
            pipe: Pipe::Fill,
            target: target.clone(),
            bind: self.bind(lent.device, &(lent.uniform)("mask", &[smaller as f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]), &near, &wide),
        });
        target
    }

    /// The passes that work a mask out, in order, and where it ends up.
    /// `source` is the mask as [`Pipes::upload`] gave it.
    pub fn plan(&self, mask: &Image, source: &TextureView, lent: &Lent, passes: &mut Vec<Pass>) -> TextureView {
        let fit = mask.fit;
        let (w, h) = (fit.width + 2 * fit.margin, fit.height + 2 * fit.margin);
        let values = |v: [f64; 4]| (lent.uniform)("mask", &[v[0] as f32, v[1] as f32, v[2] as f32, v[3] as f32, 0.0, 0.0, 0.0, 0.0]);
        let bind = |v: [f64; 4], one: &TextureView, two: &TextureView| self.bind(lent.device, &values(v), one, two);
        let inward = fit.grow < 0.0;
        let mut at = (lent.target)("mask", w, h);
        passes.push(Pass {
            label: "mask",
            pipe: Pipe::Load,
            target: at.clone(),
            bind: bind(
                [mask.width as f64 / w as f64, mask.height as f64 / h as f64, inward as u8 as f64, 0.0],
                source,
                source,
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
