//! Drawing effect files: each is one full-size pass over the picture it is
//! given, between float textures with premultiplied alpha.
//!
//! What an effect file is given ends: its loops are bounded before it is
//! ever compiled. It may still take too long, or a driver may, so a renderer
//! with one works on a thread of its own, and [`apart`] waits for it with a
//! time limit. Some drivers draw inside the call that submits, and hold on to
//! locks that even giving a texture back needs, so after a timeout nothing
//! outside that thread touches the renderer again.

use std::collections::HashMap;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::window::Area;
use super::{blur_radius, err, gaussian, turn, whole, Group, Paint, Plate, Renderer};
use crate::contract::{Code, Error, Result};
use crate::effects::check::TELLERS;
use crate::effects::look::{Look, Place, Step};
use crate::effects::File;
use crate::image::Rgba;
use crate::mask::Image;
use crate::text::Shape;

/// What a renderer is given time for.
#[derive(Clone, Copy)]
pub enum Limit {
    /// One frame. Windows itself resets a card that is busy for two seconds
    /// with one piece of work.
    Frame,
    /// Compiling, which some drivers take long over the first time.
    Compile,
}

impl Limit {
    fn time(self, software: bool) -> Duration {
        match (self, std::env::var("TOMADA_EFFECT_LIMIT_MS").ok().and_then(|v| v.parse().ok())) {
            (Limit::Frame, Some(ms)) => Duration::from_millis(ms),
            // A processor that draws in place of a card is slow, not stuck.
            (Limit::Frame, None) if !software => Duration::from_secs(5),
            _ => Duration::from_secs(60),
        }
    }
}

/// Work with a renderer on a thread of its own, for as long as `limit`
/// allows. The renderer comes back with the result; after a timeout it stays
/// behind with its thread, which lets it go whenever the card is done.
pub fn apart<T: Send + 'static>(
    mut renderer: Renderer,
    limit: Limit,
    work: impl FnOnce(&mut Renderer) -> Result<T> + Send + 'static,
) -> (Option<Renderer>, Result<T>) {
    let time = limit.time(renderer.adapter.software);
    let (done, wait) = std::sync::mpsc::channel();
    let started = std::thread::Builder::new().name("effect files".into()).spawn(move || {
        let out = work(&mut renderer);
        let _ = done.send((renderer, out));
    });
    if let Err(e) = started {
        return (None, Err(err(format!("starting a thread to draw on: {e}"))));
    }
    match wait.recv_timeout(time) {
        Ok((renderer, out)) => (Some(renderer), out),
        Err(RecvTimeoutError::Timeout) => (
            None,
            Err(Error::new(
                Code::EffectFailed,
                format!(
                    "{} took longer than {:.1} s, the most an effect file may take",
                    if matches!(limit, Limit::Frame) { "drawing" } else { "compiling" },
                    time.as_secs_f64()
                ),
            )),
        ),
        Err(RecvTimeoutError::Disconnected) => (
            None,
            Err(Error::new(Code::GpuLost, "The graphics card stopped responding while drawing an effect file.")),
        ),
    }
}

/// One of a frame's groups, with the shapes themselves.
struct OwnGroup {
    paints: Vec<(Vec<Shape>, [f32; 4], bool)>,
    blur: f64,
    over: usize,
    looks: Option<Looks>,
}

/// A plate's picture, steps and mask, and the rest of it: width, height, x, y,
/// scale, rotation, opacity and blur.
type OwnPlate = (Rgba, Vec<Step>, Option<Image>, [f64; 8]);

/// A whole frame to draw, owned, so that a thread can be left behind with it.
pub struct Frame {
    width: u32,
    height: u32,
    background: Option<Rgba>,
    plates: Vec<OwnPlate>,
    groups: Vec<OwnGroup>,
}

impl Frame {
    pub fn new(width: u32, height: u32, background: Option<&Rgba>, plates: &[Plate], groups: &[Group]) -> Frame {
        Frame {
            width,
            height,
            background: background.cloned(),
            plates: plates
                .iter()
                .map(|p| {
                    (
                        p.image.clone(),
                        p.steps.to_vec(),
                        p.mask.cloned(),
                        [p.width, p.height, p.x, p.y, p.scale, p.rotation, p.opacity, p.blur],
                    )
                })
                .collect(),
            groups: groups
                .iter()
                .map(|g| OwnGroup {
                    paints: g
                        .paints
                        .iter()
                        .map(|p| (p.shapes.iter().map(|s| (*s).clone()).collect(), p.color, p.even_odd))
                        .collect(),
                    blur: g.blur,
                    over: g.over,
                    looks: g.looks.clone(),
                })
                .collect(),
        }
    }

    pub fn draw(&self, renderer: &mut Renderer) -> Result<Vec<u8>> {
        let plates: Vec<Plate> = self
            .plates
            .iter()
            .map(|(image, steps, mask, [width, height, x, y, scale, rotation, opacity, blur])| Plate {
                image,
                width: *width,
                height: *height,
                x: *x,
                y: *y,
                scale: *scale,
                rotation: *rotation,
                opacity: *opacity,
                blur: *blur,
                steps,
                mask: mask.as_ref(),
            })
            .collect();
        let groups: Vec<Group> = self
            .groups
            .iter()
            .map(|g| Group {
                paints: g
                    .paints
                    .iter()
                    .map(|(shapes, color, even_odd)| Paint {
                        shapes: shapes.iter().collect(),
                        color: *color,
                        even_odd: *even_odd,
                    })
                    .collect(),
                blur: g.blur,
                over: g.over,
                looks: g.looks.clone(),
            })
            .collect();
        renderer.render(self.width, self.height, self.background.as_ref(), &plates, &groups)
    }
}

/// What is done to a layer once it is drawn alone.
#[derive(Clone, Debug)]
pub struct Looks {
    pub steps: Vec<Step>,
    pub place: Place,
    /// The layer's opacity, which comes after them all.
    pub fade: f32,
}

impl Looks {
    /// How far from the ink each step can draw, or read what it draws from, in
    /// canvas pixels. `None`: its file does not say.
    pub(super) fn reaches(&self) -> Vec<Option<i64>> {
        self.steps.iter().map(|s| reach(s, self.place.scale(), &self.place)).collect()
    }
}

/// The reach of one step on a picture that lies as `place` says, where a blur
/// is drawn `scale` times as wide.
fn reach(step: &Step, scale: f64, place: &Place) -> Option<i64> {
    match step {
        Step::Blur(sigma) => Some(blur_radius(sigma * scale) as i64),
        Step::Look(look) => look.reach_in(place),
    }
}

/// Textures of one size that passes draw into in turn: each reads what the
/// one before it left.
pub(super) struct Turn {
    size: (u32, u32),
    /// The one to read, and one that is done with.
    held: wgpu::Texture,
    other: Option<wgpu::Texture>,
}

impl Turn {
    /// The textures that held only what the last was made from.
    pub fn rest(self) -> Option<wgpu::Texture> {
        self.other
    }

    pub fn new(size: (u32, u32), first: wgpu::Texture) -> Turn {
        Turn {
            size,
            held: first,
            other: None,
        }
    }

    /// What the last pass left.
    pub fn last(&self) -> wgpu::Texture {
        self.held.clone()
    }

    fn next(&mut self, make: &Make) -> wgpu::Texture {
        use wgpu::TextureUsages as U;
        let (width, height) = self.size;
        let next = self.other.take().unwrap_or_else(|| {
            (make.tex)(
                "effect",
                width,
                height,
                wgpu::TextureFormat::Rgba16Float,
                U::RENDER_ATTACHMENT | U::TEXTURE_BINDING,
            )
        });
        // What a plate starts from has a format of its own, and is not drawn on.
        let before = std::mem::replace(&mut self.held, next.clone());
        if before.format() == next.format() {
            self.other = Some(before);
        } else {
            (make.done)(before);
        }
        next
    }
}

/// The effect files among a frame's steps.
pub fn files<'a>(steps: impl Iterator<Item = &'a Step>) -> Vec<Arc<File>> {
    steps
        .filter_map(|s| if let Step::Look(look) = s { Some(look.file.clone()) } else { None })
        .collect()
}

/// The pipelines of one effect file.
#[derive(Clone)]
pub(super) struct Pipes {
    /// Into the next float texture, cut to 0 .. 1 and premultiplied.
    draw: wgpu::RenderPipeline,
    /// The same, and says when a loop ran out of turns.
    tell: Option<wgpu::RenderPipeline>,
    /// The values just as the author's function returned them.
    raw: wgpu::RenderPipeline,
}

/// A pipeline, the layout it takes and, for one that says when it ran out of
/// turns, where.
type Pipe<'a> = (&'a wgpu::RenderPipeline, &'a wgpu::BindGroupLayout, Option<&'a wgpu::Buffer>);

pub(super) type Compiled = HashMap<String, Pipes>;

/// One pass, ready to be drawn.
pub(super) struct Run {
    label: &'static str,
    target: wgpu::TextureView,
    pipe: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
    clear: wgpu::Color,
    /// x, y, width and height to draw; the rest is left clear. `None`: all.
    area: Option<[u32; 4]>,
}

type MakeTexture<'a> = &'a dyn Fn(&str, u32, u32, wgpu::TextureFormat, wgpu::TextureUsages) -> wgpu::Texture;
type MakeBuffer<'a> = &'a dyn Fn(&str, &[u8], wgpu::BufferUsages) -> wgpu::Buffer;
type MakeBind<'a> = &'a dyn Fn(&str, &wgpu::BindGroupLayout, &wgpu::Buffer, Option<&wgpu::TextureView>) -> wgpu::BindGroup;

/// How the frame being drawn makes what it needs, out of the renderer's pool.
pub(super) struct Make<'a> {
    pub tex: MakeTexture<'a>,
    pub buffer: MakeBuffer<'a>,
    pub bind: MakeBind<'a>,
    /// Give a texture back for a later pass of the frame to draw into.
    pub done: &'a dyn Fn(wgpu::Texture),
    /// The frame's effect files, each once.
    pub files: &'a [Arc<File>],
}

/// Each file once, by hash.
pub(super) fn apart_from_each_other(mut files: Vec<Arc<File>>) -> Vec<Arc<File>> {
    let mut seen = std::collections::HashSet::new();
    files.retain(|f| seen.insert(f.hash.clone()));
    files
}

/// A number on the card for each effect file of a frame, which the file's
/// shader sets when a loop of it ran out of turns.
pub(super) struct Told {
    layout: wgpu::BindGroupLayout,
    numbers: wgpu::Buffer,
    read: wgpu::Buffer,
}

/// The numbers, on their way back.
pub(super) struct Heard<'a> {
    told: &'a Told,
    done: std::sync::mpsc::Receiver<std::result::Result<(), wgpu::BufferAsyncError>>,
}

impl Told {
    const BYTES: u64 = TELLERS as u64 * 4;

    /// `None`: this card's fragment shaders cannot write to a buffer.
    pub fn new(adapter: &wgpu::Adapter, device: &wgpu::Device, given: [wgpu::BindGroupLayoutEntry; 2]) -> Option<Told> {
        use wgpu::BufferUsages as U;
        let can = adapter.get_downlevel_capabilities().flags;
        if !can.contains(wgpu::DownlevelFlags::FRAGMENT_WRITABLE_STORAGE) {
            return None;
        }
        let [given, picture] = given;
        let numbers = wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: false },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("turns spent"),
                size: Told::BYTES,
                usage,
                mapped_at_creation: false,
            })
        };
        Some(Told {
            layout: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("effect file"),
                entries: &[given, picture, numbers],
            }),
            numbers: buffer(U::STORAGE | U::COPY_SRC | U::COPY_DST),
            read: buffer(U::MAP_READ | U::COPY_DST),
        })
    }

    /// Start the frame's numbers at zero, and bring them back after it.
    pub fn collect(&self, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder) {
        queue.write_buffer(&self.numbers, 0, &[0; Told::BYTES as usize]);
        enc.copy_buffer_to_buffer(&self.numbers, 0, &self.read, 0, Told::BYTES);
    }

    /// Ask for them once the frame is submitted.
    pub fn ask(&self) -> Heard<'_> {
        let (tx, done) = std::sync::mpsc::channel();
        self.read.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        Heard { told: self, done }
    }
}

impl Heard<'_> {
    /// The hashes of those of `files` that ran out, once the card is done.
    pub fn answer(self, files: &[Arc<File>]) -> Result<Vec<String>> {
        let done = self.done.recv().map_err(|e| err(e.to_string()))?;
        done.map_err(|e| err(format!("map turns spent: {e}")))?;
        let numbers: Vec<u8> = self.told.read.slice(..).get_mapped_range().to_vec();
        self.told.read.unmap();
        let ran_out = |i: usize| numbers[i.min(TELLERS - 1) * 4..][..4] != [0; 4];
        Ok(files.iter().enumerate().filter(|(i, _)| ran_out(*i)).map(|(_, f)| f.hash.clone()).collect())
    }
}

pub(super) fn draw(enc: &mut wgpu::CommandEncoder, runs: &[Run]) {
    for run in runs {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(run.label),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &run.target,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(run.clear),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&run.pipe);
        pass.set_bind_group(0, &run.bind, &[]);
        if let Some([x, y, width, height]) = run.area {
            if width == 0 || height == 0 {
                continue;
            }
            pass.set_scissor_rect(x, y, width, height);
        }
        pass.draw(0..3, 0..1);
    }
}

/// What an effect file made of one picture, as its function returned it:
/// red, green, blue and straight alpha of every pixel, not cut to 0 .. 1.
pub struct Raw {
    pub pixels: Vec<[f32; 4]>,
}

impl Renderer {
    /// Compile every one of `files` that is not compiled yet.
    pub(super) fn compile(&mut self, files: Vec<Arc<File>>) -> Result<()> {
        files.iter().try_for_each(|file| self.pipes(file).map(|_| ()))
    }

    /// Make sure this card takes these effect files.
    pub fn compile_effects(&mut self, files: Vec<Arc<File>>) -> Result<()> {
        let faults = self.faults.clone();
        faults.watch(|| self.compile(files))
    }

    /// Whether every one of `files` is compiled.
    pub fn compiled(&self, files: &[Arc<File>]) -> bool {
        files.iter().all(|f| self.compiled.contains_key(&f.hash))
    }

    fn pipes(&mut self, file: &File) -> Result<Pipes> {
        if let Some(pipes) = self.compiled.get(&file.hash) {
            return Ok(pipes.clone());
        }
        let device = &self.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("effect file"),
            source: wgpu::ShaderSource::Naga(std::borrow::Cow::Owned(file.module.clone())),
        });
        let pipe = |entry: &str, given: &wgpu::BindGroupLayout, format| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("effect file"),
                bind_group_layouts: &[given],
                push_constant_ranges: &[],
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("effect file"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("tomada_corner"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview: None,
                cache: None,
            })
        };
        let pipes = Pipes {
            draw: pipe("tomada_draw", &self.tex_layout, wgpu::TextureFormat::Rgba16Float),
            // Without a loop that counts there is nothing to tell.
            tell: self
                .told
                .as_ref()
                .filter(|_| file.counted > 0)
                .map(|t| pipe("tomada_tell", &t.layout, wgpu::TextureFormat::Rgba16Float)),
            raw: pipe("tomada_raw", &self.tex_layout, wgpu::TextureFormat::Rgba32Float),
        };
        self.sound()?;
        self.compiled.insert(file.hash.clone(), pipes.clone());
        Ok(pipes)
    }

    /// The passes that draw a plate's steps at `width` x `height`, added to
    /// `runs`, and the texture the last one leaves.
    pub(super) fn steps(
        &self,
        plate: &Plate,
        picture: &wgpu::TextureView,
        (width, height): (u32, u32),
        canvas: (u32, u32),
        make: &Make,
        runs: &mut Vec<Run>,
    ) -> wgpu::TextureView {
        use wgpu::TextureFormat as F;
        use wgpu::TextureUsages as U;
        let uniform = |label: &str, data: &[f32]| (make.buffer)(label, bytemuck::cast_slice(data), wgpu::BufferUsages::UNIFORM);
        // First the picture at its framed size, opaque.
        let (w, h) = (width as f32, height as f32);
        let framing = [
            1.0,
            0.0,
            0.0,
            1.0,
            w / 2.0,
            h / 2.0,
            w / 2.0,
            h / 2.0,
            plate.image.width as f32,
            plate.image.height as f32,
            w,
            h,
            1.0,
            1.0,
            0.0,
            0.0,
        ];
        let framed = (make.tex)("framed", width, height, F::Rgba8Unorm, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING);
        // Only what the canvas shows is worked out, and before it what that is made from.
        let whole = Area::new(0, 0, width as i64, height as i64);
        let shown = shown(plate, canvas, (width, height));
        let place = Place::whole(width, height);
        // A picture too large for the card is held smaller, and blurred less by as much.
        let held_at = (width as f64 / plate.width.max(1.0)).min(height as f64 / plate.height.max(1.0)).min(1.0);
        let reaches: Vec<Option<i64>> = plate.steps.iter().map(|s| reach(s, held_at, &place)).collect();
        let before = |k: usize| {
            reaches[k..]
                .iter()
                .try_fold(0i64, |sum, r| Some(sum + (*r)?))
                .map_or(whole, |r| shown.grown(r).both(whole))
        };
        let areas: Vec<[u32; 4]> = (0..reaches.len())
            .map(|k| if shown.is_empty() { [0; 4] } else { before(k + 1).within(&whole) })
            .collect();
        runs.push(Run {
            label: "framing",
            area: Some(before(0).within(&whole)),
            target: framed.create_view(&Default::default()),
            pipe: self.plate_pipe.clone(),
            bind: (make.bind)("framing", &self.tex_layout, &uniform("framing", &framing), Some(picture)),
            clear: wgpu::Color::BLACK,
        });
        let mut turn = Turn::new((width, height), framed);
        self.chain(plate.steps, &areas, &place, held_at, &mut turn, make, runs);
        let last = turn.last();
        turn.rest().into_iter().for_each(make.done);
        last.create_view(&Default::default())
    }

    /// The passes that draw `steps` one after another over what `turn` holds,
    /// each only in its area. Blurs are drawn `scale` times as wide.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn chain(&self, steps: &[Step], areas: &[[u32; 4]], place: &Place, scale: f64, turn: &mut Turn, make: &Make, runs: &mut Vec<Run>) {
        for (step, area) in steps.iter().zip(areas) {
            match step {
                Step::Blur(sigma) => {
                    let sigma = sigma * scale;
                    // Across, every row the pass down will read.
                    let (r, height) = (blur_radius(sigma), turn.size.1);
                    let top = area[1].saturating_sub(r);
                    let across = [area[0], top, area[2], (area[1] + area[3] + r).min(height) - top];
                    self.blurred(sigma, place.open, [across, *area], turn, make, runs);
                }
                Step::Look(look) => {
                    let mut given = look.given(turn.size.0, turn.size.1, place);
                    let at = make.files.iter().position(|f| f.hash == look.file.hash).unwrap_or(TELLERS);
                    given[7] = at.min(TELLERS - 1) as f32;
                    let pipes = &self.compiled[&look.file.hash];
                    let pipe = match (&pipes.tell, &self.told) {
                        (Some(tell), Some(told)) => (tell, &told.layout, Some(&told.numbers)),
                        _ => (&pipes.draw, &self.tex_layout, None),
                    };
                    self.pass("effect file", pipe, &given, *area, turn, make, runs);
                }
            }
        }
    }

    /// The two passes of a Gaussian. `open`: nothing lies outside the
    /// texture; otherwise its edge goes on.
    pub(super) fn blurred(&self, sigma: f64, open: bool, areas: [[u32; 4]; 2], turn: &mut Turn, make: &Make, runs: &mut Vec<Run>) {
        let radius = blur_radius(sigma);
        let weights = gaussian(sigma, radius);
        for (label, [across, down], area) in [("blur across", [1.0, 0.0], areas[0]), ("blur down", [0.0, 1.0], areas[1])] {
            let edge = if open { 0.0 } else { 1.0 };
            let mut data = vec![across, down, radius as f32, edge, turn.size.0 as f32, turn.size.1 as f32, 0.0, 0.0];
            data.extend_from_slice(&weights);
            self.pass(label, (&self.blur_pipe, &self.tex_layout, None), &data, area, turn, make, runs);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn pass(&self, label: &'static str, (pipe, layout, told): Pipe, data: &[f32], area: [u32; 4], turn: &mut Turn, make: &Make, runs: &mut Vec<Run>) {
        let from = turn.last().create_view(&Default::default());
        let to = turn.next(make);
        let uniform = (make.buffer)(label, bytemuck::cast_slice(data), wgpu::BufferUsages::UNIFORM);
        runs.push(Run {
            label,
            target: to.create_view(&Default::default()),
            pipe: pipe.clone(),
            bind: match told {
                None => (make.bind)(label, layout, &uniform, Some(&from)),
                Some(numbers) => self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(label),
                    layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: uniform.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&from),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: numbers.as_entire_binding(),
                        },
                    ],
                }),
            },
            clear: wgpu::Color::TRANSPARENT,
            area: Some(area),
        });
    }

    /// Draw an effect file over a whole picture and read its own values.
    pub fn look_raw(&mut self, picture: &Rgba, look: &Look, place: &Place) -> Result<Raw> {
        let faults = self.faults.clone();
        faults.watch(|| {
            let pipe = self.pipes(&look.file)?.raw;
            let (w, h) = (picture.width, picture.height);
            let (target, bind) = self.alone(picture, look, place, wgpu::TextureFormat::Rgba32Float);
            let row = (w * 16).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
            let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("effect readback"),
                size: row as u64 * h as u64,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let mut enc = self.device.create_command_encoder(&Default::default());
            draw(
                &mut enc,
                &[Run {
                    label: "effect file",
                    target: target.create_view(&Default::default()),
                    pipe,
                    bind,
                    clear: wgpu::Color::TRANSPARENT,
                    area: None,
                }],
            );
            enc.copy_texture_to_buffer(
                whole(&target),
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(row),
                        rows_per_image: Some(h),
                    },
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            let commands = enc.finish();
            self.sound()?;
            self.queue.submit([commands]);
            let (tx, rx) = std::sync::mpsc::channel();
            readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
            let _ = self.device.poll(wgpu::Maintain::Wait);
            self.sound()?;
            rx.recv().map_err(|e| err(e.to_string()))?.map_err(|e| err(format!("map readback: {e}")))?;
            let data = readback.slice(..).get_mapped_range();
            let pixels = data
                .chunks_exact(row as usize)
                .flat_map(|line| {
                    line[..w as usize * 16]
                        .chunks_exact(16)
                        .map(|px| [0, 4, 8, 12].map(|i| f32::from_le_bytes([px[i], px[i + 1], px[i + 2], px[i + 3]])))
                })
                .collect();
            Ok(Raw { pixels })
        })
    }

    /// Milliseconds the card takes to draw an effect file once over a
    /// picture, as in a frame: the best of a few tries.
    pub fn time_look(&mut self, picture: &Rgba, look: &Look) -> Result<f64> {
        let faults = self.faults.clone();
        faults.watch(|| {
            let pipe = self.pipes(&look.file)?.draw;
            let (target, bind) = self.alone(picture, look, &Place::whole(picture.width, picture.height), wgpu::TextureFormat::Rgba16Float);
            let view = target.create_view(&Default::default());
            let time = |times: usize| -> Result<f64> {
                let mut enc = self.device.create_command_encoder(&Default::default());
                for _ in 0..times {
                    draw(
                        &mut enc,
                        &[Run {
                            label: "effect file",
                            target: view.clone(),
                            pipe: pipe.clone(),
                            bind: bind.clone(),
                            clear: wgpu::Color::TRANSPARENT,
                            area: None,
                        }],
                    );
                }
                let commands = enc.finish();
                self.sound()?;
                let start = Instant::now();
                self.queue.submit([commands]);
                let _ = self.device.poll(wgpu::Maintain::Wait);
                self.sound()?;
                Ok(start.elapsed().as_secs_f64() * 1000.0 / times as f64)
            };
            // The first draw also uploads the picture and wakes the card.
            let first = time(1)?;
            // All tries share one time limit; a slow one is measured well enough by itself.
            if first > 500.0 {
                return Ok(first);
            }
            // Many at once where one is over too soon to measure.
            let times = ((20.0 / first.max(0.05)).ceil() as usize).clamp(1, 32);
            let mut best = f64::INFINITY;
            for _ in 0..3 {
                best = best.min(time(times)?);
            }
            Ok(best)
        })
    }

    /// A target of `format` and what an effect file reads to fill it.
    fn alone(&self, picture: &Rgba, look: &Look, place: &Place, format: wgpu::TextureFormat) -> (wgpu::Texture, wgpu::BindGroup) {
        use wgpu::TextureUsages as U;
        let size = wgpu::Extent3d {
            width: picture.width,
            height: picture.height,
            depth_or_array_layers: 1,
        };
        let texture = |label, format, usage| {
            self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let source = texture("effect picture", wgpu::TextureFormat::Rgba8Unorm, U::TEXTURE_BINDING | U::COPY_DST);
        self.queue.write_texture(
            whole(&source),
            &premultiplied(picture),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(picture.width * 4),
                rows_per_image: Some(picture.height),
            },
            size,
        );
        let given = look.given(picture.width, picture.height, place);
        let uniform = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("effect values"),
            size: given.len() as u64 * 4,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&uniform, 0, bytemuck::cast_slice(&given));
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("effect file"),
            layout: &self.tex_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&source.create_view(&Default::default())),
                },
            ],
        });
        (texture("effect result", format, U::RENDER_ATTACHMENT | U::COPY_SRC), bind)
    }
}

/// A picture's bytes with its colours multiplied by their alpha, as the
/// textures between passes hold them.
fn premultiplied(picture: &Rgba) -> std::borrow::Cow<'_, [u8]> {
    if picture.data.chunks_exact(4).all(|px| px[3] == 255) {
        return picture.data.as_slice().into();
    }
    let times = |v: u8, a: u8| ((v as u32 * a as u32 + 127) / 255) as u8;
    picture
        .data
        .chunks_exact(4)
        .flat_map(|px| [times(px[0], px[3]), times(px[1], px[3]), times(px[2], px[3]), px[3]])
        .collect::<Vec<u8>>()
        .into()
}

/// What of a plate's framed picture, held at `size`, the canvas can show.
fn shown(plate: &Plate, canvas: (u32, u32), size: (u32, u32)) -> Area {
    let (cos, sin) = turn(plate.rotation);
    let whole = Area::new(0, 0, size.0 as i64, size.1 as i64);
    // The canvas's corners carried back into the picture, and the box round them.
    let (across, down) = (size.0 as f64 / plate.width, size.1 as f64 / plate.height);
    let corners = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|(x, y)| {
        let (dx, dy) = (x * canvas.0 as f64 - plate.x, y * canvas.1 as f64 - plate.y);
        (
            (((cos * dx + sin * dy) / plate.scale) + plate.width / 2.0) * across,
            (((cos * dy - sin * dx) / plate.scale) + plate.height / 2.0) * down,
        )
    });
    let most = |of: fn(&(f64, f64)) -> f64| corners.iter().map(of).fold(f64::NEG_INFINITY, f64::max).clamp(-1.0e6, 1.0e6).ceil() as i64;
    let around = Area::new(-most(|c| -c.0), -most(|c| -c.1), most(|c| c.0), most(|c| c.1));
    // Two more all round: a pixel laid down lies between four.
    around.grown(2).both(whole)
}
