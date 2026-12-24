//! Drawing onto a clear canvas in 16-bit floats, where a run of plates and
//! groups comes to be one picture. Each pipeline is the twin of one that draws
//! on the frame itself; it keeps the canvas premultiplied and its alpha right.
//! They are made for the first frame that needs them.

use wgpu::{BindGroupLayout, BlendComponent, BlendFactor, BlendOperation, BlendState, Device, RenderPipeline, TextureFormat};

use super::Plate;
use crate::mask_pass;

pub(super) struct Pipes {
    plate: RenderPipeline,
    alpha: RenderPipeline,
    masked: mask_pass::Deep,
    /// A finished layer, and one with an opacity to come.
    pub paste: RenderPipeline,
    pub fade: RenderPipeline,
}

impl Pipes {
    pub fn new(device: &Device, layout: &BindGroupLayout, masks: &mask_pass::Pipes) -> Pipes {
        let part = |src_factor| BlendComponent { src_factor, dst_factor: BlendFactor::OneMinusSrcAlpha, operation: BlendOperation::Add };
        // Of a colour with its alpha beside it, and of one multiplied by it.
        let straight = BlendState { color: part(BlendFactor::SrcAlpha), alpha: part(BlendFactor::One) };
        let multiplied = BlendState { color: part(BlendFactor::One), alpha: part(BlendFactor::One) };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("shaders"), source: wgpu::ShaderSource::Wgsl(include_str!("../shaders.wgsl").into()) });
        let whole = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("group"), bind_group_layouts: &[layout], push_constant_ranges: &[] });
        let pipe = |entry: &str, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&whole),
                vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_full"), compilation_options: Default::default(), buffers: &[] },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: TextureFormat::Rgba16Float, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview: None,
                cache: None,
            })
        };
        Pipes {
            plate: pipe("fs_plate", straight),
            alpha: pipe("fs_plate_alpha", multiplied),
            masked: masks.deep(device, straight, multiplied),
            paste: pipe("fs_paste", multiplied),
            fade: pipe("fs_paste_faded", multiplied),
        }
    }

    pub fn plate(&self, plate: &Plate) -> &RenderPipeline {
        match (plate.mask.is_some(), plate.steps.is_empty() && !plate.clear) {
            _ if plate.softens() => &self.masked.before,
            (false, true) => &self.plate,
            (false, false) => &self.alpha,
            (true, true) => &self.masked.plate,
            (true, false) => &self.masked.plate_alpha,
        }
    }
}
