//! The passes that turn a mask's opacity into the one its picture is drawn
//! with. See `mask.wgsl`.

use wgpu::{BindGroup, BindGroupLayout, Buffer, RenderPipeline, TextureFormat, TextureView};

use crate::contract::Blend;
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
    own_fine: RenderPipeline,
    refine: RenderPipeline,
    /// With the picture's own background behind it, made soft.
    pub before: RenderPipeline,
    pub before_added: RenderPipeline,
    pub before_solo: RenderPipeline,
    before_layout: BindGroupLayout,
    /// For five textures.
    edge_layout: BindGroupLayout,
    shader: wgpu::ShaderModule,
    /// By what they are drawn onto, each without a soft background and with one.
    moving: [std::cell::OnceCell<RenderPipeline>; 8],
}

/// The pictures with a mask onto the clear canvas of a group.
pub struct Deep {
    pub plate: RenderPipeline,
    pub plate_alpha: RenderPipeline,
    pub before: RenderPipeline,
}

/// A pipeline that draws `entry` of `shader` over the whole target.
fn drawing(device: &wgpu::Device, shader: &wgpu::ShaderModule, layout: &BindGroupLayout, entry: &str, format: TextureFormat, blend: Option<wgpu::BlendState>) -> RenderPipeline {
    let whole = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("mask"), bind_group_layouts: &[layout], push_constant_ranges: &[] });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(entry),
        layout: Some(&whole),
        vertex: wgpu::VertexState { module: shader, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview: None,
        cache: None,
    })
}

/// Which pipeline a pass uses: one here, or the renderer's blur.
pub enum Pipe {
    Load,
    Seed,
    Flood,
    Edge,
    Blur,
    /// The same for one channel.
    BlurOne,
    Apart,
    Small,
    Fill,
    Side,
    Spread,
    Own,
    OwnFine,
    Refine,
}

/// How a mask is held, and how a picture is while it is worked on.
const ONE: TextureFormat = TextureFormat::R16Float;
const FOUR: TextureFormat = TextureFormat::Rgba16Float;

/// The longer side of the picture that fills the deep of the gap, and the σ of
/// its blur in its own pixels. That of a smaller one yet reaches from side to side.
const FAR_GRID: u32 = 120;
const WIDE: f64 = 16.0;

/// The widest grid the colours along an edge are worked out on.
const EDGE_GRID: u32 = 960;
/// How many times smaller those are for what lies further from the edge.
const EDGE_SMALLER: u32 = 8;

/// What is known of a mask's edge: the colour of the side the mask is white on
/// and of the other, and the mask itself, softened.
pub struct Sides {
    white: Held,
    black: Held,
    soft: Held,
}

impl Sides {
    /// They are of no more use.
    pub fn done(self, lent: &Lent) {
        [self.white, self.black, self.soft].into_iter().for_each(lent.done);
    }
}

/// A texture of this frame.
#[derive(Clone)]
pub struct Held {
    pub texture: wgpu::Texture,
    pub view: TextureView,
}

pub struct Pass {
    pub label: &'static str,
    pub pipe: Pipe,
    pub target: TextureView,
    pub bind: BindGroup,
}

/// Makes a one-byte-a-pixel texture: its label, size and pixels.
pub type Upload<'a> = dyn Fn(&str, u32, u32, &[u8]) -> Held + 'a;

/// What a picture that moves is drawn onto, premultiplied.
#[derive(Clone, Copy, Debug)]
pub enum Onto {
    /// Over what is there.
    Picture,
    /// Added to the other one of a dissolve.
    Added,
    /// Alone, for a transition.
    Alone,
    /// Over what the canvas of a group holds.
    Group,
}

impl Onto {
    pub fn pipeline(self, device: &wgpu::Device, layout: &BindGroupLayout, shader: &wgpu::ShaderModule, vertex: &str, entry: &str) -> RenderPipeline {
        let part = |src_factor, dst_factor| wgpu::BlendComponent { src_factor, dst_factor, operation: wgpu::BlendOperation::Add };
        use wgpu::BlendFactor::{One, OneMinusSrcAlpha, Zero};
        let (format, blend) = match self {
            Onto::Picture => (TextureFormat::Rgba8Unorm, Some(wgpu::BlendState { color: part(One, OneMinusSrcAlpha), alpha: part(Zero, One) })),
            Onto::Added => (TextureFormat::Rgba16Float, Some(wgpu::BlendState { color: part(One, One), alpha: part(One, One) })),
            Onto::Alone => (TextureFormat::Rgba16Float, None),
            Onto::Group => (TextureFormat::Rgba16Float, Some(wgpu::BlendState { color: part(One, OneMinusSrcAlpha), alpha: part(One, OneMinusSrcAlpha) })),
        };
        laid(device, layout, shader, (vertex, entry), format, blend)
    }
}

/// How a finished layer with a blend of its own is laid down: on the picture,
/// or on the `deep` canvas of a group, which keeps an alpha.
pub fn blended(how: Blend, deep: bool, device: &wgpu::Device, layout: &BindGroupLayout, shader: &wgpu::ShaderModule, entry: &str) -> RenderPipeline {
    use wgpu::BlendFactor::{Dst, One, OneMinusSrc, OneMinusSrcAlpha, Zero};
    let part = |src_factor, dst_factor| wgpu::BlendComponent { src_factor, dst_factor, operation: wgpu::BlendOperation::Add };
    // The layer's colour comes multiplied by its alpha.
    let color = match how {
        Blend::Normal => part(One, OneMinusSrcAlpha),
        Blend::Add => part(One, One),
        Blend::Screen => part(One, OneMinusSrc),
        Blend::Multiply => part(Dst, OneMinusSrcAlpha),
    };
    // Light over an empty part of a group's canvas is there; ink that darkens nothing is not.
    let alpha = if deep && how != Blend::Multiply { part(One, OneMinusSrcAlpha) } else { part(Zero, One) };
    let format = if deep { TextureFormat::Rgba16Float } else { TextureFormat::Rgba8Unorm };
    laid(device, layout, shader, ("vs_full", entry), format, Some(wgpu::BlendState { color, alpha }))
}

fn laid(device: &wgpu::Device, layout: &BindGroupLayout, shader: &wgpu::ShaderModule, (vertex, entry): (&str, &str), format: TextureFormat, blend: Option<wgpu::BlendState>) -> RenderPipeline {
        let whole = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(entry), bind_group_layouts: &[layout], push_constant_ranges: &[] });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(entry),
            layout: Some(&whole),
            vertex: wgpu::VertexState { module: shader, entry_point: Some(vertex), compilation_options: Default::default(), buffers: &[] },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview: None,
            cache: None,
        })
}

/// What a frame lends the passes: its textures and buffers.
pub struct Lent<'a> {
    pub device: &'a wgpu::Device,
    pub target: &'a dyn Fn(&str, u32, u32, TextureFormat) -> Held,
    /// Takes back a target no later pass reads what it holds of: a pass made after may draw in it.
    pub done: &'a dyn Fn(Held),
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
        let one = |entry| pipe(entry, ONE, None);
        let (load, seed, flood, edge) = (one("fs_load"), float("fs_seed"), float("fs_flood"), one("fs_edge"));
        let (apart, small) = (float("fs_apart"), float("fs_small"));
        let fill = pipe_in(&whole_before, "fs_fill", FOUR, None);
        let (side, spread) = (float("fs_side"), float("fs_spread"));
        let refine = pipe_in(&whole_edge, "fs_refine", ONE, None);
        let own = pipe_in(&whole_edge, "fs_own", TextureFormat::Rgba8Unorm, None);
        let own_fine = pipe_in(&whole_edge, "fs_own", FOUR, None);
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
            own_fine,
            refine,
            before,
            before_added,
            before_solo,
            before_layout,
            edge_layout,
            shader,
            moving: Default::default(),
        }
    }

    /// Those that draw onto a group's canvas: of a colour with its alpha beside it, and multiplied by it.
    pub fn deep(&self, device: &wgpu::Device, straight: wgpu::BlendState, multiplied: wgpu::BlendState) -> Deep {
        let pipe = |layout, entry, blend| drawing(device, &self.shader, layout, entry, FOUR, Some(blend));
        Deep { plate: pipe(&self.layout, "fs_masked", straight), plate_alpha: pipe(&self.layout, "fs_masked_alpha", multiplied), before: pipe(&self.before_layout, "fs_before", multiplied) }
    }

    /// For a masked picture its keys move while the shutter is open, before its soft background or not.
    /// Made when one is first drawn, as few films have any.
    pub fn moving(&self, device: &wgpu::Device, before: bool, onto: Onto) -> &RenderPipeline {
        self.moving[onto as usize * 2 + before as usize].get_or_init(|| {
            let (layout, entry) = if before { (&self.before_layout, "fs_before_moving") } else { (&self.layout, "fs_masked_moving") };
            onto.pipeline(device, layout, &self.shader, "vs", entry)
        })
    }

    /// `blur`: the renderer's, of four channels and of one.
    pub fn of<'a>(&'a self, pipe: &Pipe, blur: [&'a RenderPipeline; 2]) -> &'a RenderPipeline {
        match pipe {
            Pipe::Load => &self.load,
            Pipe::Seed => &self.seed,
            Pipe::Flood => &self.flood,
            Pipe::Edge => &self.edge,
            Pipe::Blur => blur[0],
            Pipe::BlurOne => blur[1],
            Pipe::Apart => &self.apart,
            Pipe::Small => &self.small,
            Pipe::Fill => &self.fill,
            Pipe::Side => &self.side,
            Pipe::Spread => &self.spread,
            Pipe::Own => &self.own,
            Pipe::OwnFine => &self.own_fine,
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
    pub fn upload(&self, mask: &Image, lent: &Lent) -> Held {
        (lent.upload)("mask", mask.width, mask.height, &mask.alpha)
    }

    /// Have `pipe` draw a new texture of this size from `one` and `two`.
    #[allow(clippy::too_many_arguments)]
    fn add(&self, label: &'static str, pipe: Pipe, (w, h): (u32, u32), format: TextureFormat, v: &[f64], one: &TextureView, two: &TextureView, lent: &Lent, passes: &mut Vec<Pass>) -> Held {
        let target = (lent.target)(label, w, h, format);
        let mut data: Vec<f32> = v.iter().map(|v| *v as f32).collect();
        data.resize(8, 0.0);
        passes.push(Pass { label, pipe, target: target.view.clone(), bind: self.bind(lent.device, &(lent.uniform)("mask", &data), one, two) });
        target
    }

    /// The passes that work out which colours of `picture`, `size` pixels large,
    /// meet along the edge of a mask, and what they end up as.
    pub fn sides(&self, mask: &Image, source: &Held, picture: &TextureView, size: (u32, u32), lent: &Lent, passes: &mut Vec<Pass>) -> Sides {
        let less = mask.width.div_ceil(EDGE_GRID);
        let (w, h) = (mask.width.div_ceil(less), mask.height.div_ceil(less));
        // A matte's edge is some pixels wide, and wider in a large one.
        let unit = (mask.height as f64 / 400.0).max(1.0) / less as f64;
        let to = [mask.width as f64 / w as f64, mask.height as f64 / h as f64];
        let loaded = self.add("mask on the edge's grid", Pipe::Load, (w, h), ONE, &to, &source.view, &source.view, lent, passes);
        let soft = soften(loaded, (w, h), 2.2 * unit, lent, passes);
        let across = size.0.div_ceil(w).clamp(1, 4) as f64;
        let small = (w.div_ceil(EDGE_SMALLER), h.div_ceil(EDGE_SMALLER));
        let by = [EDGE_SMALLER as f64];
        let mut side = |hidden: f64| {
            let sure = self.add("one side", Pipe::Side, (w, h), FOUR, &[hidden, across], picture, &soft.view, lent, passes);
            let little = self.add("one side small", Pipe::Small, small, FOUR, &by, &sure.view, &sure.view, lent, passes);
            let near = soften(sure, (w, h), 3.0 * unit, lent, passes);
            let far = soften(little, small, 2.0 * unit, lent, passes);
            let spread = self.add("one side spread", Pipe::Spread, (w, h), FOUR, &by, &near.view, &far.view, lent, passes);
            (lent.done)(near);
            (lent.done)(far);
            spread
        };
        let (white, black) = (side(0.0), side(1.0));
        Sides { white, black, soft }
    }

    /// The passes that read the unsure edge of the mask `source` from `picture`,
    /// by `clean` from 0 to 1, and where that ends up.
    pub fn refined(&self, mask: &Image, source: &Held, sides: &Sides, picture: &TextureView, clean: f64, lent: &Lent, passes: &mut Vec<Pass>) -> Held {
        let size = (mask.width, mask.height);
        let target = (lent.target)("edge from the picture", size.0, size.1, ONE);
        let uniform = (lent.uniform)("mask", &[clean as f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        passes.push(Pass {
            label: "edge from the picture",
            pipe: Pipe::Refine,
            target: target.view.clone(),
            bind: Pipes::bind_all(lent.device, &self.edge_layout, &uniform, &[picture, &source.view, &sides.white.view, &sides.black.view, &sides.soft.view]),
        });
        // The noise of the picture goes, and the steps of a small matte with it.
        soften(target, size, 0.6 * clean * (mask.height as f64 / 400.0).max(1.0), lent, passes)
    }

    /// The pass that gives `picture`, `size` pixels large, its own colours along
    /// the edge of the mask `source`, by `clean` from 0 to 1. `fine`: the picture
    /// has more than eight bits to a colour.
    #[allow(clippy::too_many_arguments)]
    pub fn cleaned(&self, mask: &Image, source: &Held, sides: &Sides, picture: &TextureView, size: (u32, u32), clean: f64, fine: bool, lent: &Lent, passes: &mut Vec<Pass>) -> Held {
        let target = (lent.target)("own colours", size.0, size.1, if fine { FOUR } else { TextureFormat::Rgba8Unorm });
        let uniform = (lent.uniform)("mask", &[clean as f32, mask.invert as u8 as f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        let (front, back) = if mask.invert { (&sides.black, &sides.white) } else { (&sides.white, &sides.black) };
        passes.push(Pass {
            label: "own colours",
            pipe: if fine { Pipe::OwnFine } else { Pipe::Own },
            target: target.view.clone(),
            bind: Pipes::bind_all(lent.device, &self.edge_layout, &uniform, &[picture, &source.view, &front.view, &back.view, &sides.soft.view]),
        });
        target
    }

    /// The passes that make `picture`, `w` by `h` pixels as it is framed, soft
    /// without what `mask`, worked out as `shown`, shows of it, and where that
    /// ends up. A strong blur is worked out smaller, where nobody can tell.
    pub fn behind(&self, mask: &Image, picture: &TextureView, shown: &TextureView, (w, h): (u32, u32), sigma: f64, lent: &Lent, passes: &mut Vec<Pass>) -> Held {
        // The gap is filled from as far as the frame is large, whatever its size.
        let smaller = w.max(h).div_ceil(FAR_GRID).max(4);
        let shrink = [4, 2].into_iter().find(|n| sigma >= 3.0 * *n as f64).unwrap_or(1u32);
        let (w, h, sigma) = (w.div_ceil(shrink), h.div_ceil(shrink), sigma / shrink as f64);
        let smaller = smaller.div_ceil(shrink);
        let little = (w.div_ceil(smaller), h.div_ceil(smaller));
        let again = little.0.max(little.1).div_ceil(3 * WIDE as u32);
        let least = (little.0.div_ceil(again), little.1.div_ceil(again));
        let grid = [1.0 / w as f64, 1.0 / h as f64, mask.fit.margin as f64, mask.invert as u8 as f64, shrink as f64];
        let apart = self.add("background apart", Pipe::Apart, (w, h), FOUR, &grid, picture, shown, lent, passes);
        let small = self.add("background small", Pipe::Small, little, FOUR, &[smaller as f64], &apart.view, &apart.view, lent, passes);
        let least_of = self.add("background smallest", Pipe::Small, least, FOUR, &[again as f64], &small.view, &small.view, lent, passes);
        let near = soften(apart, (w, h), sigma, lent, passes);
        let wide = soften(small, little, WIDE, lent, passes);
        let far = soften(least_of, least, WIDE, lent, passes);
        let target = (lent.target)("background filled", w, h, FOUR);
        let uniform = (lent.uniform)("mask", &[smaller as f32, again as f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        passes.push(Pass {
            label: "background filled",
            pipe: Pipe::Fill,
            target: target.view.clone(),
            bind: Pipes::bind_all(lent.device, &self.before_layout, &uniform, &[&near.view, &wide.view, &far.view, &far.view]),
        });
        [near, wide, far].into_iter().for_each(lent.done);
        target
    }

    /// The passes that work a mask out, in order, and where it ends up.
    /// `source` is the mask as [`Pipes::upload`] or [`Pipes::refined`] gave it.
    pub fn plan(&self, mask: &Image, source: &TextureView, lent: &Lent, passes: &mut Vec<Pass>) -> Held {
        let fit = mask.fit;
        let (w, h) = (fit.width + 2 * fit.margin, fit.height + 2 * fit.margin);
        let inward = fit.grow < 0.0;
        let to = [mask.width as f64 / w as f64, mask.height as f64 / h as f64, inward as u8 as f64];
        let mut at = self.add("mask", Pipe::Load, (w, h), ONE, &to, source, source, lent, passes);
        if fit.grow != 0.0 {
            let by = fit.grow.abs();
            let loaded = at;
            let mut from = self.add("mask seeds", Pipe::Seed, (w, h), FOUR, &[], &loaded.view, &loaded.view, lent, passes);
            // Halving steps reach every pixel within `by`; the last step again mends what they miss.
            let mut step = (by.ceil() as u32 + 2).next_power_of_two() / 2;
            let mut steps = Vec::new();
            while step > 0 {
                steps.push(step);
                step /= 2;
            }
            steps.push(1);
            for step in steps {
                let to = self.add("mask flood", Pipe::Flood, (w, h), FOUR, &[step as f64], &from.view, &from.view, lent, passes);
                (lent.done)(std::mem::replace(&mut from, to));
            }
            at = self.add("mask edge", Pipe::Edge, (w, h), ONE, &[by, inward as u8 as f64], &from.view, &loaded.view, lent, passes);
            (lent.done)(from);
            (lent.done)(loaded);
        }
        soften(at, (w, h), fit.sigma, lent, passes)
    }
}

/// The passes that blur `at` across and down, and where that ends up. What `at`
/// held is of no more use after.
fn soften(mut at: Held, (w, h): (u32, u32), sigma: f64, lent: &Lent, passes: &mut Vec<Pass>) -> Held {
    let radius = blur_radius(sigma);
    if radius == 0 {
        return at;
    }
    let weights = gaussian(sigma, radius);
    let format = at.texture.format();
    for (label, step) in [("mask soft across", [1.0, 0.0]), ("mask soft down", [0.0, 1.0])] {
        // As the renderer's own: the edge pixels go on past the edge.
        let mut data = vec![step[0], step[1], radius as f32, 1.0, w as f32, h as f32, 0.0, 0.0];
        data.extend_from_slice(&weights);
        let target = (lent.target)("mask soft", w, h, format);
        passes.push(Pass {
            label,
            pipe: if format == ONE { Pipe::BlurOne } else { Pipe::Blur },
            target: target.view.clone(),
            bind: (lent.blur)(label, &(lent.uniform)(label, &data), &at.view),
        });
        (lent.done)(std::mem::replace(&mut at, target));
    }
    at
}
