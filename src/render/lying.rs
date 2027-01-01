//! What lays a flat picture that lies in a 3D scene into the frame: see [`crate::sheet`].

use std::cell::OnceCell;

use super::effects::Make;
use super::window::Area;
use super::{blur_radius, box_of, through, Group, Renderer, MAX_FRAMED};
use crate::contract::Rect;
use crate::mask_pass::Onto;
use crate::sheet::{most, mul, Sheet};
use crate::shutter;

/// Sides of a flat picture are whole numbers of these, so that it can be halved so often.
const STEP: i64 = 1 << crate::sheet::HALVES;

#[derive(Default)]
pub(super) struct Pipes {
    layout: OnceCell<wgpu::BindGroupLayout>,
    /// On the picture, and on the canvas of a group.
    laid: [OnceCell<wgpu::RenderPipeline>; 2],
    half: OnceCell<wgpu::RenderPipeline>,
}

/// One pass that makes a picture half as large.
pub(super) struct Half {
    onto: wgpu::TextureView,
    from: wgpu::BindGroup,
    area: [u32; 4],
    /// Nothing is there yet.
    first: bool,
}

pub(super) fn rect(a: Area) -> Rect {
    Rect { x0: a.x0 as f64, y0: a.y0 as f64, x1: a.x1 as f64, y1: a.y1 as f64 }
}

pub(super) fn area(r: Rect) -> Area {
    let whole = |v: f64| v.clamp(-1.0e6, 1.0e6) as i64;
    Area::new(whole(r.x0.floor()), whole(r.y0.floor()), whole(r.x1.ceil()), whole(r.y1.ceil()))
}

/// How far what is painted in `ink`, with a blur and steps, can show on its flat picture. One that does not
/// say how far it draws has all of the thing at rest.
pub(super) fn reach(ink: Option<Area>, blur: i64, reaches: &[Option<i64>], sheet: &Sheet) -> Option<Area> {
    let all = reaches.iter().any(Option::is_none).then(|| area(sheet.rest));
    let grown = ink.filter(|i| !i.is_empty()).map(|i| i.grown(blur + reaches.iter().map(|r| r.unwrap_or(64)).sum::<i64>()));
    all.into_iter().chain(grown).reduce(Area::round)
}

/// The part of the flat picture that `frame` shows of `ink`, in whole steps.
pub(super) fn needed(sheet: &Sheet, ink: Area, frame: Area) -> Option<Area> {
    let of = |ink: Area| sheet.needs(rect(ink), rect(frame)).map(|r| area(r).grown(1).both(ink.grown(1))).filter(|a| !a.is_empty());
    let large = |a: &Area| (a.x1 - a.x0).max(a.y1 - a.y0) > MAX_FRAMED as i64 || (a.x1 - a.x0) as f64 * (a.y1 - a.y0) as f64 > 1.5 * most(rect(frame));
    // Of what is far too large only what is where the thing rests, which is never that.
    let a = of(ink).and_then(|a| if large(&a) { of(ink.both(area(sheet.rest))) } else { Some(a) })?;
    let long = |from: i64, to: i64| ((to - from + STEP - 1) / STEP * STEP).min(MAX_FRAMED as i64);
    Some(Area::new(a.x0, a.y0, a.x0 + long(a.x0, a.x1), a.y0 + long(a.y0, a.y1)))
}

impl Group<'_> {
    /// Where it can be on the flat picture it is on.
    pub(super) fn reach(&self, sheet: &Sheet) -> Option<Area> {
        let ink = self.paints.iter().flat_map(|p| &p.shapes).filter(|s| !s.is_empty()).map(box_of).reduce(Area::round);
        let there = reach(ink, blur_radius(self.blur) as i64, &self.looks.as_ref().map_or(Vec::new(), |l| l.reaches()), sheet)?;
        if self.smear.is_empty() { Some(there) } else { through(self.smear.iter().filter_map(|m| shutter::inverse(*m)), there) }
    }
}

impl Renderer {
    pub(super) fn sheet_layout(&self) -> &wgpu::BindGroupLayout {
        self.lying.layout.get_or_init(|| {
            let picture = |binding| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None };
            let numbers = wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::VERTEX_FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None };
            self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("uniform+three textures"), entries: &[numbers, picture(1), picture(2), picture(3)] })
        })
    }

    pub(super) fn sheet_pipe(&self, deep: bool) -> &wgpu::RenderPipeline {
        self.lying.laid[deep as usize].get_or_init(|| if deep { Onto::Group } else { Onto::Picture }.pipeline(&self.device, self.sheet_layout(), &self.shader, "vs_full", "fs_sheet"))
    }

    /// What lays the picture in `view` onto one whose corner is that of `onto`. It is `window` of the flat picture, with something in `laid`.
    pub(super) fn lie(&self, sheet: &Sheet, view: &wgpu::TextureView, (window, laid): (Area, Area), onto: Area, fade: f32, make: &Make) -> (wgpu::BindGroup, Vec<Half>) {
        const F: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
        const U: wgpu::TextureUsages = wgpu::TextureUsages::RENDER_ATTACHMENT.union(wgpu::TextureUsages::TEXTURE_BINDING);
        let (wide, high) = ((window.x1 - window.x0) as u32, (window.y1 - window.y0) as u32);
        let count = sheet.halves(rect(laid), rect(onto));
        // Each is made of the one before, which is in the other texture.
        let sizes = [(wide / 2, high / 2 + high / 8 + high / 32), (wide / 4, high / 4 + high / 16 + high / 64)];
        let textures: Vec<wgpu::Texture> = (0..count.min(2) as usize).map(|i| (make.tex)("far parts", sizes[i].0, sizes[i].1, F, U)).collect();
        let views: Vec<wgpu::TextureView> = textures.iter().map(|t| t.create_view(&Default::default())).collect();
        let top = |level: u32| (1..level).rev().skip(1).step_by(2).map(|l| high >> l).sum::<u32>();
        let halves = (1..=count).map(|level| {
            let from = if level == 1 { view } else { &views[level as usize % 2] };
            let uniform = (make.buffer)("far parts", bytemuck::cast_slice(&[if level == 1 { 0.0 } else { top(level - 1) as f32 }, top(level) as f32, 0.0, 0.0]), wgpu::BufferUsages::UNIFORM);
            Half { onto: textures[(level as usize + 1) % 2].create_view(&Default::default()), from: (make.bind)("far parts", &self.tex_layout, &uniform, Some(from)), area: [0, top(level), wide >> level, high >> level], first: level <= 2 }
        });
        let halves = halves.collect();
        let mut data = vec![fade, sheet.back.len() as f32, sheet.looks() as f32, count as f32];
        // From the pixels of the one to the texels of the other.
        let (into, from) = ([[1.0, 0.0, -window.x0 as f64], [0.0, 1.0, -window.y0 as f64], [0.0, 0.0, 1.0]], [[1.0, 0.0, onto.x0 as f64], [0.0, 1.0, onto.y0 as f64], [0.0, 0.0, 1.0]]);
        data.extend(sheet.back.iter().take(shutter::MOST).flat_map(|m| mul(&mul(&into, m), &from)).flat_map(|r| [r[0] as f32, r[1] as f32, r[2] as f32, 0.0]));
        data.resize(4 + shutter::MOST * 12, 0.0);
        let uniform = (make.buffer)("sheet", bytemuck::cast_slice(&data), wgpu::BufferUsages::UNIFORM);
        let pictures = [view, views.first().unwrap_or(view), views.get(1).unwrap_or(view)].into_iter().zip(1..).map(|(v, binding)| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(v) });
        let entries: Vec<_> = std::iter::once(wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }).chain(pictures).collect();
        let laid = self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("sheet"), layout: self.sheet_layout(), entries: &entries });
        // Each is made and read before the next begins.
        textures.into_iter().for_each(make.done);
        (laid, halves)
    }

    pub(super) fn shrink_far(&self, enc: &mut wgpu::CommandEncoder, halves: &[Half]) {
        for h in halves {
            let pipe = self.lying.half.get_or_init(|| Onto::Alone.pipeline(&self.device, &self.tex_layout, &self.shader, "vs_full", "fs_half"));
            let load = if h.first { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) } else { wgpu::LoadOp::Load };
            let to = wgpu::RenderPassColorAttachment { view: &h.onto, resolve_target: None, ops: wgpu::Operations { load, store: wgpu::StoreOp::Store } };
            let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("far parts"), color_attachments: &[Some(to)], ..Default::default() });
            p.set_pipeline(pipe);
            p.set_bind_group(0, &h.from, &[]);
            p.set_scissor_rect(h.area[0], h.area[1], h.area[2], h.area[3]);
            p.draw(0..3, 0..1);
        }
    }
}
