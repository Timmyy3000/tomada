//! Drawing effect files: each is one full-size pass over the picture it is
//! given, between float textures with premultiplied alpha.
//!
//! What an effect file is given ends: its loops are bounded before it is
//! ever compiled. It may still take too long, or a driver may, so a renderer
//! with one works on a thread of its own, and [`apart`] waits for it with a
//! time limit for each file that is not Tomada's own, see [`Clock`]. Some drivers draw inside the call that submits, and hold on to
//! locks that even giving a texture back needs, so after a timeout nothing
//! outside that thread touches the renderer again.

use std::collections::HashMap;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::window::{self, Area};
use super::{awake, blur_radius, err, gaussian, turn, whole, Group, Lies, Paint, Pixels, Plate, Renderer, Scope, MAX_FRAMED};
use crate::contract::{Blend, Code, Error, Result};
use crate::effects::builtin;
use crate::effects::check::TELLERS;
use crate::effects::file::Kind;
use crate::effects::look::{Look, Place, Step};
use crate::effects::File;
use crate::image::Rgba;
use crate::mask::Image;
use crate::text::Shape;

/// How long one effect file may take over a frame on a graphics card. Windows
/// itself resets a card that is busy for two seconds with one piece of work.
const ON_A_CARD: Duration = Duration::from_secs(5);
/// And on a processor that draws in place of a card, which is slow, not stuck;
/// and compiling, which some drivers take long over the first time.
const AT_LEAST: Duration = Duration::from_secs(60);
/// A processor slower than [`USUAL_MS`] gives an effect more, up to so many times that.
const SLOWEST: f64 = 5.0;
/// What a rented machine of four cores takes to blur a picture of 512 x 512, in milliseconds; one core of it twice that.
const USUAL_MS: f64 = 50.0;
/// Several files of one frame may take so many times what one may, together.
const TOGETHER: u32 = 6;
/// Longest all other work of a frame may take that has effect files in it:
/// only a driver that never answers comes to it. Nor may the files together take longer.
const WHOLE: Duration = Duration::from_secs(600);
/// How often it is looked whether an effect has begun, or taken too long.
const LOOK: Duration = Duration::from_millis(20);

/// The time each effect file takes that is not Tomada's own. It runs only
/// while such a file is compiled or drawn, with all other work of the frame
/// done before and none begun: a slow scene, clip or blur is no fault of an effect.
///
/// A computer that sleeps meanwhile does not make an effect slow: see [`awake`].
pub struct Clock {
    now: std::sync::Mutex<Times>,
    /// What time it is: [`awake`], or a test's own.
    time: fn() -> Duration,
}

impl Default for Clock {
    fn default() -> Clock {
        Clock { now: Default::default(), time: awake }
    }
}

#[derive(Default)]
struct Times {
    running: Option<Running>,
    /// By hash and what was done, the name of each and what it took before in this frame.
    spent: HashMap<(String, &'static str), (String, Duration)>,
}

struct Running {
    hash: String,
    name: String,
    since: Duration,
    most: Duration,
    doing: &'static str,
}

impl Clock {
    fn times(&self) -> std::sync::MutexGuard<'_, Times> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn begin(&self, file: &File, most: Duration, doing: &'static str) {
        self.times().running = Some(Running { hash: file.hash.clone(), name: file.manifest.name.clone(), since: (self.time)(), most, doing });
    }

    fn end(&self) {
        let now = (self.time)();
        let mut times = self.times();
        if let Some(r) = times.running.take() {
            times.spent.entry((r.hash, r.doing)).or_insert_with(|| (r.name, Duration::ZERO)).1 += now.saturating_sub(r.since);
        }
    }

    /// Whether all but the effect files has taken too long since `began`. One at work is
    /// always ended by its own time, and named: so it does not count, nor what others took.
    fn given_up(&self, began: Duration) -> bool {
        let times = self.times();
        let files: Duration = times.spent.values().map(|s| s.1).sum();
        times.running.is_none() && (self.time)().saturating_sub(began + files) > time_in_all()
    }

    /// The hash of the file it runs for.
    fn running(&self) -> Option<String> {
        self.times().running.as_ref().map(|r| r.hash.clone())
    }

    /// The file it runs for, when that has taken more than it may, and what to say of it.
    fn over(&self) -> Option<(String, Error)> {
        let times = self.times();
        let r = times.running.as_ref()?;
        let now = (self.time)().saturating_sub(r.since);
        let spent = times.spent.get(&(r.hash.clone(), r.doing)).map_or(Duration::ZERO, |s| s.1) + now;
        if spent >= r.most {
            let said = format!("{} the effect {:?} took longer than {:.1} s, the most an effect file may take", r.doing, r.name, r.most.as_secs_f64());
            return Some((r.hash.clone(), Error::new(Code::EffectFailed, said)));
        }
        let most = (r.most * TOGETHER).min(WHOLE);
        if times.spent.values().map(|s| s.1).sum::<Duration>() + now < most {
            return None;
        }
        // None by itself: the one that took longest goes.
        let before = times.spent.iter().map(|((hash, _), (name, took))| (hash, name, *took)).filter(|s| *s.0 != r.hash);
        let (hash, name, _) = before.chain([(&r.hash, &r.name, spent)]).max_by_key(|s| s.2)?;
        let said = format!("the effect files of one frame took longer than {:.1} s together, and the effect {name:?} longest of them", most.as_secs_f64());
        Some((hash.clone(), Error::new(Code::EffectFailed, said)))
    }
}

/// What came of work on a thread of its own.
pub struct Ended<T> {
    /// `None`: it stays behind with its thread, which lets it go whenever the card is done.
    pub renderer: Option<Renderer>,
    pub done: Result<T>,
    /// The hash of the effect file that was at work when it failed.
    pub blamed: Option<String>,
}

/// Work with a renderer on a thread of its own, for as long as its [`Clock`]
/// allows each effect file.
pub fn apart<T: Send + 'static>(mut renderer: Renderer, work: impl FnOnce(&mut Renderer) -> Result<T> + Send + 'static) -> Ended<T> {
    let clock = renderer.clock.clone();
    *clock.times() = Times::default();
    let (done, wait) = std::sync::mpsc::channel();
    let started = std::thread::Builder::new().name("effect files".into()).spawn(move || {
        let out = work(&mut renderer);
        let _ = done.send((renderer, out));
    });
    let gone = |e: Error, blamed: Option<String>| Ended { renderer: None, done: Err(e), blamed };
    if let Err(e) = started {
        return gone(err(format!("starting a thread to draw on: {e}")), None);
    }
    let began = awake();
    loop {
        match wait.recv_timeout(LOOK) {
            Ok((renderer, done)) => {
                let blamed = clock.running().filter(|_| done.is_err());
                return Ended { renderer: Some(renderer), done, blamed };
            }
            Err(RecvTimeoutError::Disconnected) => {
                return gone(Error::new(Code::GpuLost, "The graphics card stopped responding while drawing an effect file."), clock.running());
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        if let Some((hash, e)) = clock.over() {
            return gone(e, Some(hash));
        }
        if clock.given_up(began) {
            return gone(err(format!("drawing the frame, or making ready what it needs, took longer than {:.1} minutes and was given up", time_in_all().as_secs_f64() / 60.0)), None);
        }
    }
}

/// [`WHOLE`], or what a test asks for, of a build that is never shipped.
fn time_in_all() -> Duration {
    let asked = std::env::var("TOMADA_TEST_WHOLE_MS").ok().filter(|_| cfg!(debug_assertions));
    asked.and_then(|ms| ms.parse().ok()).map_or(WHOLE, Duration::from_millis)
}

/// For tests, of a build that is never shipped: `TOMADA_TEST_SLOW` with
/// `others:3000` holds up a frame for 3 s before its effects, and with the
/// name of an effect in place of `others` the drawing of that.
pub(super) fn held_up(at: &str) {
    if cfg!(debug_assertions) {
        let asked = std::env::var("TOMADA_TEST_SLOW").unwrap_or_default();
        if let Some(ms) = asked.split_once(':').filter(|(what, _)| *what == at).and_then(|(_, ms)| ms.parse().ok()) {
            std::thread::sleep(Duration::from_millis(ms));
        }
    }
}

/// A [`Paint`] with the shapes themselves.
type OwnPaint = (Vec<Shape>, [f32; 4], bool, Option<crate::svg::Brush>, crate::svg::Folds);

/// One of a frame's groups, with the shapes themselves.
struct OwnGroup {
    paints: Vec<OwnPaint>,
    blur: f64,
    over: usize,
    looks: Option<Looks>,
    smear: Vec<crate::svg::Affine>,
    sheet: Option<crate::sheet::Sheet>,
    solid: Option<std::sync::Arc<crate::solid::draw::Frame>>,
}

/// A plate's picture, steps and mask, and the rest of it: width, height, x, y,
/// scale, rotation, opacity, blur and how small it is held, whether it is clear, mixed and halved, and its transition.
type OwnPlate = (Pixels, Vec<Step>, Option<Image>, [f64; 9], [bool; 3], Option<(Step, Side)>, Vec<crate::shutter::Move>);

/// Which of the two pictures of a transition a plate is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The one coming in. The plate just before it is the one going out, if
    /// that one is `with` it.
    In { with: bool },
    /// The one going out, with nothing coming in.
    Out,
}

/// A whole frame to draw, owned, so that a thread can be left behind with it.
pub struct Frame {
    width: u32,
    height: u32,
    background: Option<Pixels>,
    plates: Vec<OwnPlate>,
    groups: Vec<OwnGroup>,
    scopes: Vec<Scope>,
}

impl Frame {
    pub fn new(width: u32, height: u32, background: Option<super::Image>, plates: &[Plate], groups: &[Group], scopes: &[Scope]) -> Frame {
        Frame {
            scopes: scopes.to_vec(),
            width,
            height,
            background: background.map(|b| b.owned()),
            plates: plates
                .iter()
                .map(|p| {
                    (
                        p.image.owned(),
                        p.steps.to_vec(),
                        p.mask.cloned(),
                        [p.width, p.height, p.x, p.y, p.scale, p.rotation, p.opacity, p.blur, p.held],
                        [p.clear, p.mixed, p.halved],
                        p.join.map(|(step, side)| (step.clone(), side)),
                        p.moves.to_vec(),
                    )
                })
                .collect(),
            groups: groups
                .iter()
                .map(|g| OwnGroup {
                    paints: g
                        .paints
                        .iter()
                        .map(|p| (p.shapes.iter().map(|s| (*s).clone()).collect(), p.color, p.even_odd, p.brush.clone(), p.folds.clone()))
                        .collect(),
                    blur: g.blur,
                    over: g.over,
                    looks: g.looks.clone(),
                    smear: g.smear.clone(),
                    sheet: g.sheet.clone(),
                    solid: g.solid.clone(),
                })
                .collect(),
        }
    }

    pub fn draw(&self, renderer: &mut Renderer) -> Result<Vec<u8>> {
        let plates: Vec<Plate> = self
            .plates
            .iter()
            .map(|(image, steps, mask, [width, height, x, y, scale, rotation, opacity, blur, held], [clear, mixed, halved], join, moves)| Plate {
                moves,
                clear: *clear,
                mixed: *mixed,
                halved: *halved,
                image: image.image(),
                width: *width,
                height: *height,
                x: *x,
                y: *y,
                scale: *scale,
                rotation: *rotation,
                opacity: *opacity,
                blur: *blur,
                held: *held,
                steps,
                mask: mask.as_ref(),
                join: join.as_ref().map(|(step, side)| (step, *side)),
            })
            .collect();
        let groups: Vec<Group> = self
            .groups
            .iter()
            .map(|g| Group {
                paints: g
                    .paints
                    .iter()
                    .map(|(shapes, color, even_odd, brush, folds)| Paint {
                        brush: brush.clone(),
                        folds: folds.clone(),
                        shapes: shapes.iter().collect(),
                        color: *color,
                        even_odd: *even_odd,
                    })
                    .collect(),
                blur: g.blur,
                over: g.over,
                looks: g.looks.clone(),
                smear: g.smear.clone(),
                sheet: g.sheet.clone(),
                solid: g.solid.clone(),
            })
            .collect();
        renderer.render_of(self.width, self.height, self.background.as_ref().map(Pixels::image), &plates, &groups, &self.scopes)
    }
}

/// What is done to a layer once it is drawn alone.
#[derive(Clone, Debug)]
pub struct Looks {
    pub steps: Vec<Step>,
    pub place: Place,
    /// The layer's opacity, which comes after them all.
    pub fade: f32,
    /// How it is then laid on what is below it.
    pub blend: Blend,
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
    /// What `draw` and `raw` are given, and `tell`.
    plain: wgpu::BindGroupLayout,
    telling: wgpu::BindGroupLayout,
}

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
    /// The effect file it is, if it is one.
    file: Option<Arc<File>>,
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
    numbers: wgpu::Buffer,
    read: wgpu::Buffer,
}

impl Told {
    const BYTES: u64 = TELLERS as u64 * 4;

    /// `None`: this card's fragment shaders cannot write to a buffer.
    pub fn new(adapter: &wgpu::Adapter, device: &wgpu::Device) -> Option<Told> {
        use wgpu::BufferUsages as U;
        let can = adapter.get_downlevel_capabilities().flags;
        if !can.contains(wgpu::DownlevelFlags::FRAGMENT_WRITABLE_STORAGE) {
            return None;
        }
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("turns spent"),
                size: Told::BYTES,
                usage,
                mapped_at_creation: false,
            })
        };
        Some(Told {
            numbers: buffer(U::STORAGE | U::COPY_SRC | U::COPY_DST),
            read: buffer(U::MAP_READ | U::COPY_DST),
        })
    }

    /// Start the frame's numbers at zero: before any of its passes is given to the card.
    pub fn start(&self, queue: &wgpu::Queue) {
        queue.write_buffer(&self.numbers, 0, &[0; Told::BYTES as usize]);
    }

    /// Bring them back after it.
    pub fn collect(&self, enc: &mut wgpu::CommandEncoder) {
        enc.copy_buffer_to_buffer(&self.numbers, 0, &self.read, 0, Told::BYTES);
    }

    /// Ask for them once the frame is submitted. One frame with effects is
    /// drawn at a time.
    pub fn ask(&self) {
        self.read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    }

    /// The hashes of those of `files` that ran out, once the card is done.
    pub fn answer(&self, files: &[Arc<File>]) -> Result<Vec<String>> {
        let numbers: Vec<u8> = self.read.slice(..).get_mapped_range().to_vec();
        self.read.unmap();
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
        for file in files.iter().filter(|f| !self.compiled.contains_key(&f.hash)).collect::<Vec<_>>() {
            self.begin(file, "compiling")?;
            self.pipes(file)?;
            self.clock.end();
        }
        Ok(())
    }

    /// Start the clock for a file that is not Tomada's own, once the card has done all it was given.
    fn begin(&self, file: &File, doing: &'static str) -> Result<()> {
        if !builtin::own(&file.hash) {
            self.finish()?;
            self.clock.begin(file, self.most(doing), doing);
        }
        Ok(())
    }

    /// How long a file may take.
    fn most(&self, doing: &str) -> Duration {
        let asked = std::env::var("TOMADA_EFFECT_LIMIT_MS").ok().and_then(|v| v.parse().ok());
        match (doing, asked) {
            ("drawing", Some(ms)) => Duration::from_millis(ms),
            _ if self.adapter.software => AT_LEAST.mul_f64(self.slowness()),
            ("drawing", None) => ON_A_CARD,
            _ => AT_LEAST,
        }
    }

    /// How many times as long as a usual one this processor takes to draw, from 1 to
    /// [`SLOWEST`]: measured with a blur, once for the engine's whole life and before any such
    /// file is drawn. One that was left behind and still runs cannot make the next one's time longer.
    fn slowness(&self) -> f64 {
        static SLOWNESS: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
        *SLOWNESS.get_or_init(|| {
            let source = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("how fast it draws"),
                size: wgpu::Extent3d { width: 512, height: 512, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let blur = || {
                let start = Instant::now();
                self.soft_alone(16.0, false, &source);
                start.elapsed().as_secs_f64() * 1000.0
            };
            // The first one also gets the pipeline ready.
            let ms = [blur(), blur(), blur()].into_iter().fold(f64::INFINITY, f64::min);
            let times = (ms / USUAL_MS).clamp(1.0, SLOWEST);
            eprintln!("[tomada] this processor blurs a test picture in {ms:.1} ms: an effect file gets {:.0} s", AT_LEAST.as_secs_f64() * times);
            times
        })
    }

    /// Put passes on `enc`. An effect file that is not Tomada's own goes to the card by itself,
    /// after all before it is done, and is waited for: that time alone is its own.
    pub(super) fn run(&self, enc: &mut wgpu::CommandEncoder, runs: &[Run]) -> Result<()> {
        let send = |enc: &mut wgpu::CommandEncoder| {
            let next = self.device.create_command_encoder(&Default::default());
            self.queue.submit([std::mem::replace(enc, next).finish()]);
            self.finish()
        };
        for run in runs {
            let one = std::slice::from_ref(run);
            match &run.file {
                Some(file) if !builtin::own(&file.hash) => {
                    send(enc)?;
                    self.begin(file, "drawing")?;
                    held_up(&file.manifest.name);
                    draw(enc, one);
                    // Lost or refused here, the clock goes on, and names the file. Some drivers
                    // tell of a loss only when they are given more, so they are given an empty piece.
                    send(enc)?;
                    self.queue.submit([]);
                    self.sound()?;
                    self.clock.end();
                }
                file => {
                    if let Some(file) = file {
                        held_up(&file.manifest.name);
                    }
                    draw(enc, one);
                }
            }
        }
        Ok(())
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

    /// What an effect file is given: its values, its picture and, when it has
    /// them, the numbers it tells by and a second picture.
    fn look_layout(&self, second: bool, tells: bool) -> wgpu::BindGroupLayout {
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let buffer = |ty| wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let texture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let mut entries = vec![
            entry(0, wgpu::ShaderStages::VERTEX | fragment, buffer(wgpu::BufferBindingType::Uniform)),
            entry(1, fragment, texture),
        ];
        if tells {
            entries.push(entry(2, fragment, buffer(wgpu::BufferBindingType::Storage { read_only: false })));
        }
        if second {
            entries.push(entry(3, fragment, texture));
        }
        self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("effect file"),
            entries: &entries,
        })
    }

    fn look_bind(
        &self,
        layout: &wgpu::BindGroupLayout,
        values: &wgpu::Buffer,
        picture: &wgpu::TextureView,
        told: Option<&wgpu::Buffer>,
        second: Option<&wgpu::TextureView>,
    ) -> wgpu::BindGroup {
        let picture = [(1, wgpu::BindingResource::TextureView(picture))];
        let told = told.map(|b| (2, b.as_entire_binding()));
        let second = second.map(|v| (3, wgpu::BindingResource::TextureView(v)));
        let all = [(0, values.as_entire_binding())].into_iter().chain(picture).chain(told).chain(second);
        let entries: Vec<wgpu::BindGroupEntry> = all.map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource }).collect();
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("effect file"),
            layout,
            entries: &entries,
        })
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
        let second = file.manifest.soft.is_some() || file.manifest.kind == Kind::Transition;
        let (plain, telling) = (self.look_layout(second, false), self.look_layout(second, self.told.is_some()));
        let pipes = Pipes {
            draw: pipe("tomada_draw", &plain, wgpu::TextureFormat::Rgba16Float),
            // Without a loop that counts there is nothing to tell.
            tell: self
                .told
                .as_ref()
                .filter(|_| file.counted > 0)
                .map(|_| pipe("tomada_tell", &telling, wgpu::TextureFormat::Rgba16Float)),
            raw: pipe("tomada_raw", &plain, wgpu::TextureFormat::Rgba32Float),
            plain,
            telling,
        };
        self.sound()?;
        self.compiled.insert(file.hash.clone(), pipes.clone());
        Ok(pipes)
    }

    /// The passes that draw a plate's steps at `width` x `height`, added to
    /// `runs`. Gives the texture the last one leaves, its size, and how it lies:
    /// another part than the plate's own where an effect draws past its edge.
    pub(super) fn steps(
        &self,
        plate: &Plate,
        picture: &wgpu::TextureView,
        source: (u32, u32),
        (width, height): (u32, u32),
        canvas: (u32, u32),
        make: &Make,
        runs: &mut Vec<Run>,
    ) -> (wgpu::TextureView, (u32, u32), Lies) {
        use wgpu::TextureFormat as F;
        use wgpu::TextureUsages as U;
        let uniform = |label: &str, data: &[f32]| (make.buffer)(label, bytemuck::cast_slice(data), wgpu::BufferUsages::UNIFORM);
        // First the picture at its framed size, opaque unless it is clear in places itself.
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
            source.0 as f32,
            source.1 as f32,
            w,
            h,
            1.0,
            1.0,
            0.0,
            0.0,
        ];
        let framed = (make.tex)("framed", width, height, F::Rgba8Unorm, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING);
        // From the first effect that draws past the edge on, the picture lies in
        // a texture with room round it. A mask is laid on the picture's own size.
        let edged = |s: &Step| matches!(s, Step::Look(look) if look.file.manifest.past_edge);
        let first = plate.steps.iter().position(edged).filter(|_| plate.mask.is_none());
        let (inner, outer) = plate.steps.split_at(first.unwrap_or(plate.steps.len()));
        // A picture too large for the card is held smaller, and blurred less by as much.
        let held_at = (width as f64 / plate.width.max(1.0)).min(height as f64 / plate.height.max(1.0)).min(1.0);
        // On a smaller canvas an effect goes on counting in the picture's own pixels.
        let place = match plate.held < 1.0 {
            true => Place { size: (plate.width, plate.height), there: [width as f64 / plate.width, 0.0, 0.0, height as f64 / plate.height, 0.0, 0.0], ..Place::whole(width, height) },
            false => Place::whole(width, height),
        };
        let reaches = |steps: &[Step]| -> Vec<Option<i64>> { steps.iter().map(|s| reach(s, held_at, &place)).collect() };
        let (inner_reaches, outer_reaches) = (reaches(inner), reaches(outer));
        let needed = |reaches: &[Option<i64>], from: Area, whole: Area| {
            let all = reaches.iter().try_fold(0i64, |sum, r| Some(sum + (*r)?));
            if from.is_empty() {
                from
            } else {
                all.map_or(whole, |r| from.grown(r).both(whole))
            }
        };
        // Only what the canvas shows is worked out, and before it what that is
        // made from. Past the edge as for a layer: a texture as large as what
        // shows and as far round that as the effects read.
        let whole = Area::new(0, 0, width as i64, height as i64);
        let visible = visible(plate, canvas, (width, height));
        let plan = (!outer.is_empty()).then(|| {
            window::clip(visible, whole, &outer_reaches).unwrap_or(window::Plan {
                // Nothing of it shows.
                window: Area::new(0, 0, 1, 1),
                blur: [Area::new(0, 0, 0, 0); 2],
                steps: vec![Area::new(0, 0, 0, 0); outer.len()],
                laid: Area::new(0, 0, 0, 0),
            })
        });
        let start = plan.as_ref().map_or(visible, |p| if p.laid.is_empty() { p.laid } else { p.window }).both(whole);
        let inner_areas: Vec<[u32; 4]> = (0..inner.len()).map(|k| needed(&inner_reaches[k + 1..], start, whole).within(&whole)).collect();
        runs.push(Run {
            label: "framing",
            file: None,
            area: Some(needed(&inner_reaches, start, whole).within(&whole)),
            target: framed.create_view(&Default::default()),
            pipe: if plate.clear { self.framing_pipe.clone() } else { self.plate_pipe.clone() },
            bind: (make.bind)("framing", &self.tex_layout, &uniform("framing", &framing), Some(picture)),
            clear: if plate.clear { wgpu::Color::TRANSPARENT } else { wgpu::Color::BLACK },
        });
        let mut turn = Turn::new((width, height), framed);
        self.chain(inner, &inner_areas, &place, held_at, &mut turn, make, runs);
        // How a pixel of the texture is stretched to the plate's own size.
        let (across, down) = (plate.width / width as f64, plate.height / height as f64);
        let mut lies = Lies::of(plate);
        let mut held = (width, height);
        if let Some(plan) = plan {
            let window = plan.window;
            held = ((window.x1 - window.x0) as u32, (window.y1 - window.y0) as u32);
            let middle = (width as f64 / 2.0 - window.x0 as f64, height as f64 / 2.0 - window.y0 as f64);
            lies = Lies {
                size: (held.0 as f64 * across, held.1 as f64 * down),
                middle: (middle.0 * across, middle.1 * down),
            };
            let last = turn.last();
            let roomy = (make.tex)("room", held.0, held.1, F::Rgba16Float, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING);
            let laid = [
                1.0,
                0.0,
                0.0,
                1.0,
                middle.0 as f32,
                middle.1 as f32,
                w / 2.0,
                h / 2.0,
                w,
                h,
                w,
                h,
                1.0,
                1.0,
                0.0,
                0.0,
            ];
            runs.push(Run {
                label: "room",
                file: None,
                area: Some(start.within(&window)),
                target: roomy.create_view(&Default::default()),
                pipe: self.solo.alpha.clone(),
                bind: (make.bind)("room", &self.tex_layout, &uniform("room", &laid), Some(&last.create_view(&Default::default()))),
                clear: wgpu::Color::TRANSPARENT,
            });
            turn.rest().into_iter().chain([last]).for_each(make.done);
            turn = Turn::new(held, roomy);
            let place = Place { open: true, ..place }.from(window.x0, window.y0);
            let areas: Vec<[u32; 4]> = plan.steps.iter().map(|a| a.within(&window)).collect();
            self.chain(outer, &areas, &place, held_at, &mut turn, make, runs);
        }
        let last = turn.last();
        turn.rest().into_iter().for_each(make.done);
        let (view, held) = self.halve(plate, last.create_view(&Default::default()), held, make, runs);
        (view, held, lies)
    }

    /// The passes that halve what `view` holds of a plate, `held` pixels large,
    /// as often as [`halvings`] says: each pixel the mean of four. Gives the
    /// last one's target and its size.
    pub(super) fn halve(&self, plate: &Plate, view: wgpu::TextureView, held: (u32, u32), make: &Make, runs: &mut Vec<Run>) -> (wgpu::TextureView, (u32, u32)) {
        let framed = [plate.width, plate.height].map(|side| (side * plate.held).round().clamp(1.0, MAX_FRAMED as f64));
        self.halved(view, held, halvings(plate, framed.into()), make, runs)
    }

    /// The passes that halve so many `times` a picture of a size.
    pub(super) fn halved(&self, view: wgpu::TextureView, size: (u32, u32), times: u32, make: &Make, runs: &mut Vec<Run>) -> (wgpu::TextureView, (u32, u32)) {
        use wgpu::TextureUsages as U;
        let (mut view, (mut w, mut h)) = (view, size);
        for _ in 0..times {
            let (to_w, to_h) = (w.div_ceil(2), h.div_ceil(2));
            let to = (make.tex)("halved", to_w, to_h, wgpu::TextureFormat::Rgba16Float, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING).create_view(&Default::default());
            let (x, y) = (to_w as f32 / 2.0, to_h as f32 / 2.0);
            let data = [1.0, 0.0, 0.0, 1.0, x, y, x, y, w as f32, h as f32, to_w as f32, to_h as f32, 1.0, 1.0, 0.0, 0.0];
            let uniform = (make.buffer)("halving", bytemuck::cast_slice(&data), wgpu::BufferUsages::UNIFORM);
            runs.push(Run {
                label: "halving",
                file: None,
                area: None,
                target: to.clone(),
                pipe: self.solo.alpha.clone(),
                bind: (make.bind)("halving", &self.tex_layout, &uniform, Some(&view)),
                clear: wgpu::Color::TRANSPARENT,
            });
            (view, w, h) = (to, to_w, to_h);
        }
        (view, (w, h))
    }

    /// The width of a blur that is drawn `scale` times as wide. The most there is of it is counted in the film's
    /// pixels: on a smaller canvas it is cut off at the same place in the picture.
    fn sigma(&self, asked: f64, scale: f64) -> f64 {
        self.smaller.map_or(asked * scale, |s| (asked * scale / s.part).min(super::MAX_BLUR) * s.part)
    }

    /// The passes that draw `steps` one after another over what `turn` holds,
    /// each only in its area. Blurs are drawn `scale` times as wide.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn chain(&self, steps: &[Step], areas: &[[u32; 4]], place: &Place, scale: f64, turn: &mut Turn, make: &Make, runs: &mut Vec<Run>) {
        for (step, area) in steps.iter().zip(areas) {
            match step {
                Step::Blur(sigma) => {
                    let sigma = self.sigma(*sigma, scale);
                    // Across, every row the pass down will read.
                    let (r, height) = (blur_radius(sigma), turn.size.1);
                    let top = area[1].saturating_sub(r);
                    let across = [area[0], top, area[2], (area[1] + area[3] + r).min(height) - top];
                    self.blurred(sigma, place.open, [across, *area], turn, make, runs);
                }
                Step::Look(look) => {
                    let soft = look
                        .soft()
                        .map(|radius| self.softened(self.sigma(radius / 3.0, scale), look.reach_in(place), place.open, *area, turn, make, runs));
                    let from = turn.last().create_view(&Default::default());
                    let second = soft.as_ref().map(|t| t.create_view(&Default::default()));
                    let to = turn.next(make);
                    self.look(look, place, *area, (&from, second.as_ref()), &to, make, runs);
                    soft.into_iter()
                        .filter(|t| *t != turn.last() && Some(t) != turn.other.as_ref())
                        .for_each(make.done);
                }
            }
        }
    }

    /// The pass of one effect file into `to`, from one picture or two.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn look(
        &self,
        look: &Look,
        place: &Place,
        area: [u32; 4],
        (from, second): (&wgpu::TextureView, Option<&wgpu::TextureView>),
        to: &wgpu::Texture,
        make: &Make,
        runs: &mut Vec<Run>,
    ) {
        let mut given = look.given(to.width(), to.height(), place);
        let at = make.files.iter().position(|f| f.hash == look.file.hash).unwrap_or(TELLERS);
        given[7] = at.min(TELLERS - 1) as f32;
        let values = (make.buffer)("effect values", bytemuck::cast_slice(&given), wgpu::BufferUsages::UNIFORM);
        let pipes = &self.compiled[&look.file.hash];
        let (pipe, layout, told) = match (&pipes.tell, &self.told) {
            (Some(tell), Some(told)) => (tell, &pipes.telling, Some(&told.numbers)),
            _ => (&pipes.draw, &pipes.plain, None),
        };
        runs.push(Run {
            label: "effect file",
            file: Some(look.file.clone()),
            target: to.create_view(&Default::default()),
            pipe: pipe.clone(),
            bind: self.look_bind(layout, &values, from, told, second),
            clear: wgpu::Color::TRANSPARENT,
            area: Some(area),
        });
    }

    /// A blurred copy of what `turn` holds, for an effect that draws in `area`
    /// and reads as far as `reach` from there.
    #[allow(clippy::too_many_arguments)]
    fn softened(&self, sigma: f64, reach: Option<i64>, open: bool, area: [u32; 4], turn: &Turn, make: &Make, runs: &mut Vec<Run>) -> wgpu::Texture {
        let (width, height) = turn.size;
        let radius = blur_radius(sigma);
        if radius == 0 {
            return turn.last();
        }
        let whole = Area::new(0, 0, width as i64, height as i64);
        let [x, y, w, h] = area.map(i64::from);
        let down = match reach {
            _ if w == 0 || h == 0 => Area::new(0, 0, 0, 0),
            Some(reach) => Area::new(x, y, x + w, y + h).grown(reach).both(whole),
            None => whole,
        };
        let across = Area::new(down.x0, down.y0 - radius as i64, down.x1, down.y1 + radius as i64);
        let across = if down.is_empty() { down } else { across.both(whole) };
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let texture = || (make.tex)("effect", width, height, wgpu::TextureFormat::Rgba16Float, usage);
        let (half, done) = (texture(), texture());
        let areas = [across.within(&whole), down.within(&whole)];
        self.gaussian(sigma, open, areas, (&turn.last(), &half, &done), make, runs);
        (make.done)(half);
        done
    }

    /// The two passes of a Gaussian. `open`: nothing lies outside the
    /// texture; otherwise its edge goes on.
    pub(super) fn blurred(&self, sigma: f64, open: bool, areas: [[u32; 4]; 2], turn: &mut Turn, make: &Make, runs: &mut Vec<Run>) {
        let from = turn.last();
        let half = turn.next(make);
        let to = turn.next(make);
        self.gaussian(sigma, open, areas, (&from, &half, &to), make, runs);
    }

    fn gaussian(
        &self,
        sigma: f64,
        open: bool,
        areas: [[u32; 4]; 2],
        (from, half, to): (&wgpu::Texture, &wgpu::Texture, &wgpu::Texture),
        make: &Make,
        runs: &mut Vec<Run>,
    ) {
        let radius = blur_radius(sigma);
        let weights = gaussian(sigma, radius);
        let edge = if open { 0.0 } else { 1.0 };
        for (label, way, area, from, to) in [("blur across", [1.0, 0.0], areas[0], from, half), ("blur down", [0.0, 1.0], areas[1], half, to)] {
            let mut data = vec![way[0], way[1], radius as f32, edge, to.width() as f32, to.height() as f32, 0.0, 0.0];
            data.extend_from_slice(&weights);
            let uniform = (make.buffer)(label, bytemuck::cast_slice(&data), wgpu::BufferUsages::UNIFORM);
            runs.push(Run {
                label,
                file: None,
                target: to.create_view(&Default::default()),
                pipe: self.blur_pipe.clone(),
                bind: (make.bind)(label, &self.tex_layout, &uniform, Some(&from.create_view(&Default::default()))),
                clear: wgpu::Color::TRANSPARENT,
                area: Some(area),
            });
        }
    }

    /// Draw an effect file over a whole picture and read its own values.
    pub fn look_raw(&mut self, picture: &Rgba, second: Option<&Rgba>, look: &Look, place: &Place) -> Result<Raw> {
        let faults = self.faults.clone();
        faults.watch(|| {
            self.compile(vec![look.file.clone()])?;
            let pipe = self.pipes(&look.file)?.raw;
            self.begin(&look.file, "drawing")?;
            let (w, h) = (picture.width, picture.height);
            let (target, bind, _) = self.alone(picture, second, look, place, wgpu::TextureFormat::Rgba32Float);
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
                    file: None,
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
            self.finish()?;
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
            self.clock.end();
            Ok(Raw { pixels })
        })
    }

    /// Milliseconds the card takes to draw an effect file once over a
    /// picture, as in a frame: the best of a few tries.
    pub fn time_look(&mut self, picture: &Rgba, second: Option<&Rgba>, look: &Look) -> Result<f64> {
        let faults = self.faults.clone();
        faults.watch(|| {
            self.compile(vec![look.file.clone()])?;
            let pipe = self.pipes(&look.file)?.draw;
            // All tries share the one time.
            self.begin(&look.file, "drawing")?;
            let (target, bind, source) = self.alone(
                picture,
                second,
                look,
                &Place::whole(picture.width, picture.height),
                wgpu::TextureFormat::Rgba16Float,
            );
            let view = target.create_view(&Default::default());
            let time = |times: usize| -> Result<f64> {
                let mut enc = self.device.create_command_encoder(&Default::default());
                for _ in 0..times {
                    draw(
                        &mut enc,
                        &[Run {
                            label: "effect file",
                            file: None,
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
                self.finish()?;
                Ok(start.elapsed().as_secs_f64() * 1000.0 / times as f64)
            };
            // The first draw also uploads the picture and wakes the card.
            let first = time(1)?;
            // A softened copy is made anew for every frame, and is part of what it takes.
            let mut soft = 0.0;
            if let Some(radius) = look.soft() {
                let make = || {
                    let start = Instant::now();
                    self.soft_alone(radius / 3.0, false, &source);
                    start.elapsed().as_secs_f64() * 1000.0
                };
                soft = make().min(make());
                self.sound()?;
            }
            // A slow one is measured well enough by itself.
            if first > 500.0 {
                self.clock.end();
                return Ok(first + soft);
            }
            // Many at once where one is over too soon to measure.
            let times = ((20.0 / first.max(0.05)).ceil() as usize).clamp(1, 32);
            let mut best = f64::INFINITY;
            for _ in 0..3 {
                best = best.min(time(times)?);
            }
            self.clock.end();
            Ok(best + soft)
        })
    }

    /// A target of `format` and what an effect file reads to fill it. `second`
    /// is the picture a transition goes to; a softened copy is made here. The
    /// last is the picture on the card.
    fn alone(
        &self,
        picture: &Rgba,
        second: Option<&Rgba>,
        look: &Look,
        place: &Place,
        format: wgpu::TextureFormat,
    ) -> (wgpu::Texture, wgpu::BindGroup, wgpu::Texture) {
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
        let upload = |picture: &Rgba| {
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
            source
        };
        let source = upload(picture);
        let second = second
            .map(upload)
            .or_else(|| look.soft().map(|radius| self.soft_alone(radius / 3.0 * place.scale(), place.open, &source)));
        let given = look.given(picture.width, picture.height, place);
        let uniform = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("effect values"),
            size: given.len() as u64 * 4,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&uniform, 0, bytemuck::cast_slice(&given));
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let layout = &self.compiled[&look.file.hash].plain;
        let bind = self.look_bind(layout, &uniform, &view(&source), None, second.as_ref().map(view).as_ref());
        (texture("effect result", format, U::RENDER_ATTACHMENT | U::COPY_SRC), bind, source)
    }
}

impl Renderer {
    /// A blurred copy of a whole picture, drawn at once.
    fn soft_alone(&self, sigma: f64, open: bool, source: &wgpu::Texture) -> wgpu::Texture {
        let (width, height) = (source.width(), source.height());
        let tex = |label: &str, width, height, format, usage| {
            self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let buffer = |label: &str, bytes: &[u8], usage| {
            let b = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: bytes.len() as u64,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.queue.write_buffer(&b, 0, bytes);
            b
        };
        let bind = |_: &str, layout: &wgpu::BindGroupLayout, values: &wgpu::Buffer, view: Option<&wgpu::TextureView>| {
            self.look_bind(layout, values, view.expect("a blur reads a picture"), None, None)
        };
        let make = Make {
            tex: &tex,
            buffer: &buffer,
            bind: &bind,
            done: &|_| {},
            files: &[],
        };
        let mut runs = Vec::new();
        let turn = Turn::new((width, height), source.clone());
        let soft = self.softened(sigma, None, open, [0, 0, width, height], &turn, &make, &mut runs);
        let mut enc = self.device.create_command_encoder(&Default::default());
        draw(&mut enc, &runs);
        self.queue.submit([enc.finish()]);
        // Done before anything is timed that reads it. What went wrong is told by what comes next.
        let _ = self.finish();
        soft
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

/// How often a picture has to be halved so that none of its pixels is passed over where one of them
/// takes only `shown` of a pixel.
pub(super) fn thinned((width, height): (u32, u32), shown: f64) -> u32 {
    (0..).take_while(|n| shown * f64::from(2u32 << n) <= 1.0 && width.min(height) >= 2 << n).count() as u32
}

/// How often a plate held at `framed` pixels is halved before it is laid down.
fn halvings(plate: &Plate, framed: (f64, f64)) -> u32 {
    let mut scale = plate.scale * (plate.width / framed.0).max(plate.height / framed.1);
    let mut times = 0;
    while plate.halved && scale <= 0.5 && framed.0.min(framed.1) >= (2u32 << times) as f64 {
        (scale, times) = (scale * 2.0, times + 1);
    }
    times
}

/// What of a plate's framed picture, held at `size`, the canvas can show, and
/// what beside it.
fn visible(plate: &Plate, canvas: (u32, u32), size: (u32, u32)) -> Area {
    if !plate.moves.is_empty() {
        // At any moment the shutter is open.
        let each = plate.moves.iter().map(|m| visible(&Plate { x: m.x, y: m.y, scale: m.scale, rotation: m.rotation, moves: &[], ..*plate }, canvas, size));
        return each.reduce(Area::round).expect("it has moments");
    }
    let (cos, sin) = turn(plate.rotation);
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
    // Two more all round: a pixel laid down lies between four, of those that were halved last.
    let around = around.grown(2 << halvings(plate, (size.0 as f64, size.1 as f64)));
    match plate.mask.map(|m| m.edge) {
        // A soft background is filled from as far as there is anything.
        Some(edge) if edge.background.is_some() => around.grown(size.0.max(size.1) as i64),
        // The colours along an edge are looked for past the canvas too.
        Some(edge) if edge.clean > 0.0 => around.grown((0.04 * size.1 as f64).ceil() as i64),
        _ => around,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> File {
        let own = builtin::all()[0].clone();
        let mut file = File::parse(&crate::effects::TEMPLATE.replace("\"template\"", &format!("{name:?}"))).unwrap();
        assert_ne!(own.hash, file.hash);
        file.hash = name.into();
        file
    }

    thread_local!(static TIME: std::cell::Cell<Duration> = const { std::cell::Cell::new(Duration::ZERO) });

    /// A clock whose time passes only when told.
    fn made_up() -> Clock {
        Clock { now: Default::default(), time: || TIME.get() }
    }

    fn passes(seconds: u64) {
        TIME.set(TIME.get() + Duration::from_secs(seconds));
    }

    #[test]
    fn each_effect_has_a_time_of_its_own() {
        let (clock, most) = (made_up(), Duration::from_secs(60));
        let (a, b) = (file("first"), file("second"));
        let takes = |f: &File, seconds| {
            clock.begin(f, most, "drawing");
            passes(seconds);
        };
        // Two that take long together, and other work between them.
        for f in [&a, &b] {
            takes(f, 40);
            assert!(clock.over().is_none() && clock.running() == Some(f.hash.clone()));
            clock.end();
            passes(3600);
            assert!(clock.over().is_none() && clock.running().is_none(), "nothing runs");
        }
        // The passes of one add up.
        takes(&a, 19);
        assert!(clock.over().is_none(), "59 s in all");
        passes(1);
        let (hash, e) = clock.over().expect("60 s in all");
        assert!(hash == "first" && e.code == Code::EffectFailed && e.message.contains("drawing the effect \"first\" took longer than 60.0 s"), "{e}");
    }

    /// What the engine goes by runs as other clocks do while the computer is awake. That it stands still
    /// while it sleeps is Windows' own word, and that of Linux and a Mac.
    #[test]
    fn time_awake_passes_as_time_does() {
        let (began, clock) = (awake(), Instant::now());
        std::thread::sleep(Duration::from_millis(300));
        let (took, real) = (awake() - began, clock.elapsed());
        assert!(took.abs_diff(real) < Duration::from_millis(100), "{took:?} of {real:?}");
    }

    /// Many files, none of them over its own time, are not for ever either.
    #[test]
    fn many_effects_have_a_time_together() {
        let (clock, most) = (made_up(), Duration::from_secs(60));
        for (i, took) in [45, 50, 45, 50, 59, 51].into_iter().enumerate() {
            clock.times().spent.insert((i.to_string(), "drawing"), (format!("effect {i}"), Duration::from_secs(took)));
        }
        clock.begin(&file("last"), most, "drawing");
        assert!(clock.over().is_none(), "300 s of 360");
        passes(55);
        assert!(clock.over().is_none(), "355 s of 360, and 55 of its own 60");
        clock.end();
        clock.begin(&file("one_more"), most, "drawing");
        passes(5);
        let (hash, e) = clock.over().expect("360 s");
        assert!(hash == "4" && e.code == Code::EffectFailed && e.message.contains("360.0 s together") && e.message.contains("\"effect 4\""), "{e}");
        // Getting one ready is not drawing it: it has its time for each.
        let (clock, one) = (made_up(), file("one"));
        clock.begin(&one, most, "compiling");
        passes(50);
        clock.end();
        clock.begin(&one, most, "drawing");
        passes(50);
        assert!(clock.over().is_none());
    }

    /// On a slow processor one file may take 300 s. Whatever it and others took, one at work is
    /// ended by name, and a frame is given up only for the time of all else.
    #[test]
    fn a_file_at_work_is_always_the_one_that_is_named() {
        let (clock, most) = (made_up(), Duration::from_secs(300));
        let began = (clock.time)();
        // Heavy other work, and then a file that never ends.
        passes(500);
        assert!(!clock.given_up(began));
        clock.begin(&file("endless"), most, "drawing");
        passes(299);
        assert!(!clock.given_up(began) && clock.over().is_none(), "799 s in all, and it still has its time");
        passes(1);
        assert!(!clock.given_up(began) && clock.over().is_some_and(|(hash, _)| hash == "endless"));
        // Three that each keep to theirs: together they are ended too, and by name.
        let clock = made_up();
        let began = (clock.time)();
        for name in ["a", "b"] {
            clock.begin(&file(name), most, "drawing");
            passes(if name == "a" { 280 } else { 250 });
            assert!(clock.over().is_none());
            clock.end();
        }
        clock.begin(&file("c"), most, "drawing");
        passes(70);
        assert!(!clock.given_up(began));
        let (hash, e) = clock.over().expect("600 s together");
        assert!(hash == "a" && e.message.contains("600.0 s together"), "{e}");
        clock.end();
        // And other work that never comes is given up, by nobody's fault.
        passes(599);
        assert!(!clock.given_up(began));
        passes(2);
        assert!(clock.given_up(began));
    }
}
