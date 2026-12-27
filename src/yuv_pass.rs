//! [`crate::yuv`] on the graphics card: a pass that makes of a decoder's
//! planes the very texture that is uploaded otherwise. Whether a card and its
//! driver do whole numbers as they should is tried before the first use. The
//! trial opens the card for itself, so what is refused there is no frame's
//! error. A driver that loses the card over it takes it from everyone.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::yuv::{Kind, Shape};

const SOURCE: &str = include_str!("yuv.wgsl");

pub struct Pipe {
    layout: wgpu::BindGroupLayout,
    pipe: wgpu::RenderPipeline,
}

/// What the pass reads besides the planes, each for a buffer of its own.
pub struct Given {
    pub uniform: Vec<u8>,
    pub across: Vec<u8>,
    pub down: Vec<u8>,
}

impl Given {
    pub fn of(shape: &Shape) -> Given {
        let (n, (across, down)) = (shape.numbers(), shape.taps());
        let uniform = [n.black, n.light, n.red, n.green_red, n.green_blue, n.blue, n.shift as i32, across.each as i32, down.each as i32, 0, 0, 0];
        Given { uniform: bytemuck::cast_slice(&uniform).to_vec(), across: bytemuck::cast_slice(&across.pairs).to_vec(), down: bytemuck::cast_slice(&down.pairs).to_vec() }
    }
}

/// The format of the planes' textures.
pub fn format(kind: Kind) -> wgpu::TextureFormat {
    if kind.sample() == 1 { wgpu::TextureFormat::R8Uint } else { wgpu::TextureFormat::R16Uint }
}

impl Pipe {
    pub fn new(device: &wgpu::Device) -> Pipe {
        Pipe::from(device, SOURCE)
    }

    fn from(device: &wgpu::Device, source: &str) -> Pipe {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("planes to RGB"), source: wgpu::ShaderSource::Wgsl(source.into()) });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
        let buffer = |ty| wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None };
        let plane = wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Uint, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false };
        let table = buffer(wgpu::BufferBindingType::Storage { read_only: true });
        let entries = [entry(0, buffer(wgpu::BufferBindingType::Uniform)), entry(1, plane), entry(2, plane), entry(3, plane), entry(4, table), entry(5, table)];
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("planes"), entries: &entries });
        let whole = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("planes to RGB"), bind_group_layouts: &[&layout], push_constant_ranges: &[] });
        let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("planes to RGB"),
            layout: Some(&whole),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())] }),
            multiview: None,
            cache: None,
        });
        Pipe { layout, pipe }
    }

    /// `buffers`: those of [`Given`], in its order.
    pub fn bind(&self, device: &wgpu::Device, buffers: [&wgpu::Buffer; 3], planes: [&wgpu::TextureView; 3]) -> wgpu::BindGroup {
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let plane = |i: usize| entry(i as u32 + 1, wgpu::BindingResource::TextureView(planes[i]));
        let entries = [entry(0, buffers[0].as_entire_binding()), plane(0), plane(1), plane(2), entry(4, buffers[1].as_entire_binding()), entry(5, buffers[2].as_entire_binding())];
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("planes to RGB"), layout: &self.layout, entries: &entries })
    }

    pub fn draw(&self, enc: &mut wgpu::CommandEncoder, bind: &wgpu::BindGroup, onto: &wgpu::TextureView) {
        let ops = wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store };
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("planes to RGB"), color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: onto, resolve_target: None, ops })], ..Default::default() });
        pass.set_pipeline(&self.pipe);
        pass.set_bind_group(0, bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// The longest a frame of 1080p may take the card. FFmpeg's own conversion takes about 7 ms of it.
const QUICK: Duration = Duration::from_millis(5);

/// Why a card is not used, and whether it was lost over the trial.
#[derive(Debug, PartialEq)]
struct Failed {
    words: String,
    lost: bool,
}

impl From<String> for Failed {
    fn from(words: String) -> Failed {
        let lower = words.to_lowercase();
        Failed { lost: ["device is lost", "device lost"].iter().any(|w| lower.contains(w)), words }
    }
}

/// Wait for all the trial gave to the card. `false`: it was not done in a time that no card needs. wgpu
/// waits a minute at the most and then says that all is done, whether it is or not.
fn done(device: &wgpu::Device) -> bool {
    let begun = std::time::Instant::now();
    let _ = device.poll(wgpu::Maintain::Wait);
    begun.elapsed() < crate::render::BELIEVED
}

/// What a card that hangs is told of. The mark stays: another engine would hang as well.
fn hangs() -> Failed {
    Failed { words: "it was not done with the trial after a minute".into(), lost: true }
}

/// Convert a trial frame of every kind on `adapter` and hold it against what
/// the processor makes of it. The error says what differs. With `timed`, `false`
/// when all is right but it takes longer than [`QUICK`].
fn try_out(adapter: &wgpu::Adapter, source: &str, timed: bool) -> Result<bool, Failed> {
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { label: Some("tomada trial"), ..Default::default() }, None)).map_err(|e| e.to_string())?;
    let wrong: Arc<Mutex<Option<String>>> = Arc::default();
    let heard = wrong.clone();
    device.on_uncaptured_error(Box::new(move |e| {
        heard.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(e.to_string());
    }));
    let heard = wrong.clone();
    device.set_device_lost_callback(move |reason, words| {
        // It also speaks when the device is let go.
        if reason == wgpu::DeviceLostReason::Unknown {
            *heard.lock().unwrap_or_else(|e| e.into_inner()) = Some(format!("device lost: {words}"));
        }
    });
    let pipe = Pipe::from(&device, source);
    // Every kind at a small size with odd sides, and the far ends of large ones.
    let any = || Kind::all().step_by(7);
    let shapes: Vec<Shape> = Kind::all().map(|k| Shape::new(k, 131, 53)).chain(any().take(2).map(|k| Shape::new(k, 4096, 9))).chain(any().take(2).map(|k| Shape::new(k, 9, 2161))).collect();
    let mut enc = device.create_command_encoder(&Default::default());
    let mut drawn = Vec::new();
    for shape in &shapes {
        let frame = shape.trial();
        let texture = |width, height, format, usage| {
            let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
            device.create_texture(&wgpu::TextureDescriptor { label: Some("trial"), size, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[] })
        };
        let planes = shape.planes().map(|(from, w, h)| {
            let plane = texture(w, h, format(shape.kind), wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
            let row = w * shape.kind.sample() as u32;
            queue.write_texture(plane.as_image_copy(), &frame[from..][..row as usize * h as usize], wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) }, plane.size());
            plane.create_view(&Default::default())
        });
        let buffer = |bytes: &[u8], usage| {
            let b = device.create_buffer(&wgpu::BufferDescriptor { label: Some("trial"), size: bytes.len() as u64, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            queue.write_buffer(&b, 0, bytes);
            b
        };
        let given = Given::of(shape);
        let buffers = [buffer(&given.uniform, wgpu::BufferUsages::UNIFORM), buffer(&given.across, wgpu::BufferUsages::STORAGE), buffer(&given.down, wgpu::BufferUsages::STORAGE)];
        let out = texture(shape.width, shape.height, wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        pipe.draw(&mut enc, &pipe.bind(&device, [&buffers[0], &buffers[1], &buffers[2]], [&planes[0], &planes[1], &planes[2]]), &out.create_view(&Default::default()));
        let row = (shape.width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let read = device.create_buffer(&wgpu::BufferDescriptor { label: Some("trial"), size: row as u64 * shape.height as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        enc.copy_texture_to_buffer(out.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &read, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(shape.height) } }, out.size());
        drawn.push((shape.rgb(&frame), read, row as usize));
    }
    queue.submit([enc.finish()]);
    let mapped: Vec<_> = drawn
        .iter()
        .map(|(_, read, _)| {
            let (give, take) = std::sync::mpsc::channel();
            read.slice(..).map_async(wgpu::MapMode::Read, move |done| _ = give.send(done));
            take
        })
        .collect();
    if !done(&device) {
        return Err(hangs());
    }
    if let Some(words) = wrong.lock().unwrap_or_else(|e| e.into_inner()).take() {
        return Err(words.into());
    }
    for ((shape, (want, read, row)), mapped) in shapes.iter().zip(&drawn).zip(mapped) {
        if !matches!(mapped.try_recv(), Ok(Ok(()))) {
            return Err(Failed { words: "what it drew cannot be read".into(), lost: !alive(&device, &queue) });
        }
        let got = read.slice(..).get_mapped_range();
        let rows = got.chunks_exact(*row).flat_map(|line| line[..shape.width as usize * 4].chunks_exact(4));
        let off = rows.zip(want.chunks_exact(3)).filter(|(got, want)| got[..3] != **want || got[3] != 255).count();
        if off > 0 {
            let words = format!("{off} of {} pixels of {}x{} {:?} differ", want.len() / 3, shape.width, shape.height, shape.kind);
            return Err(Failed { words, lost: !alive(&device, &queue) });
        }
    }
    if timed {
        let took = time(&device, &queue, &pipe).ok_or_else(hangs)?;
        if let Some(words) = wrong.lock().unwrap_or_else(|e| e.into_inner()).take() {
            return Err(words.into());
        }
        if !alive(&device, &queue) {
            return Err(Failed { words: "it was lost over the timing".into(), lost: true });
        }
        if took > QUICK {
            eprintln!("[tomada] FFmpeg makes the colours of videos: the graphics card takes {:.1} ms for a frame of 1080p", took.as_secs_f64() * 1000.0);
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether the card still does what it is told. A driver that hangs is reset by the system after some
/// seconds, and on Windows the wait for it then ends as if all were well: bytes sent there and back
/// show it. One that was only held up by something else is alive.
fn alive(device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
    let sent: Vec<u8> = (1..=64).collect();
    let buffer = |usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some("trial"), size: 64, usage, mapped_at_creation: false });
    let (there, back) = (buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC), buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ));
    queue.write_buffer(&there, 0, &sent);
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_buffer_to_buffer(&there, 0, &back, 0, 64);
    queue.submit([enc.finish()]);
    let (give, take) = std::sync::mpsc::channel();
    back.slice(..).map_async(wgpu::MapMode::Read, move |done| _ = give.send(done));
    done(device) && matches!(take.try_recv(), Ok(Ok(()))) && back.slice(..).get_mapped_range()[..] == sent[..]
}

/// How long the card takes for a frame of 1080p of the most usual kind. `None`: it hangs.
fn time(device: &wgpu::Device, queue: &wgpu::Queue, pipe: &Pipe) -> Option<Duration> {
    let shape = Shape::new(Kind::of("yuv420p", "bt709", false).expect("one of them"), 1920, 1080);
    let texture = |width, height, format, usage| {
        let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        device.create_texture(&wgpu::TextureDescriptor { label: Some("trial"), size, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[] }).create_view(&Default::default())
    };
    let planes = shape.planes().map(|(_, w, h)| texture(w, h, format(shape.kind), wgpu::TextureUsages::TEXTURE_BINDING));
    let given = Given::of(&shape);
    let buffer = |bytes: &[u8], usage| {
        let b = device.create_buffer(&wgpu::BufferDescriptor { label: Some("trial"), size: bytes.len() as u64, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        queue.write_buffer(&b, 0, bytes);
        b
    };
    let buffers = [buffer(&given.uniform, wgpu::BufferUsages::UNIFORM), buffer(&given.across, wgpu::BufferUsages::STORAGE), buffer(&given.down, wgpu::BufferUsages::STORAGE)];
    let bind = pipe.bind(device, [&buffers[0], &buffers[1], &buffers[2]], [&planes[0], &planes[1], &planes[2]]);
    let out = texture(shape.width, shape.height, wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::RENDER_ATTACHMENT);
    let draw = |times: u32| {
        let begun = std::time::Instant::now();
        let mut enc = device.create_command_encoder(&Default::default());
        (0..times).for_each(|_| pipe.draw(&mut enc, &bind, &out));
        queue.submit([enc.finish()]);
        done(device).then(|| begun.elapsed() / times)
    };
    // The first wakes the card up and fills its memory. When the next is far too slow, no more of it.
    draw(1)?;
    match draw(1)? {
        next if next > QUICK * 20 => Some(next),
        _ => Some(draw(4)?.min(draw(4)?).min(draw(4)?)),
    }
}

/// What is known of a card, once it is.
type Answer = Arc<(Mutex<Option<bool>>, Condvar)>;

static TRIED: Mutex<Option<HashMap<String, Answer>>> = Mutex::new(None);

/// The marks of trials under way, to take away when the engine ends as it should.
static MARKS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// A file that is there while a card is tried out, named after the card and its
/// driver. A driver that takes the engine down with it, or the computer, leaves
/// it behind: the next engine then keeps off that card.
///
/// So does an engine that is stopped by force in just that moment, which says
/// nothing of the card. One that has lain for [`REST`] is therefore tried once
/// more, by the engine that makes a second file beside it, [`again`]. When that
/// one is left behind too, both stay.
struct Mark(PathBuf);

/// How long a card is left alone after an engine ended over it for the first time.
const REST: Duration = Duration::from_secs(7 * 24 * 60 * 60);

fn again(mark: &Path) -> PathBuf {
    mark.with_extension("again")
}

/// Whether the mark at `path` is old enough for a second trial. One from the future is not.
fn rested(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.modified().is_ok_and(|at| at.elapsed().is_ok_and(|age| age > REST)))
}

impl Mark {
    /// `Err`: there is one already, or none can be made. Says so.
    fn leave_in(folders: &[PathBuf], card: &str) -> Result<Mark, String> {
        let mut why = "there is no folder for a note of the trial".to_string();
        for folder in folders {
            match Mark::leave(folder, card) {
                Err((false, words)) => why = words,
                Err((true, words)) => return Err(words),
                Ok(mark) => return Ok(mark),
            }
        }
        Err(why)
    }

    /// `Err`: whether there is one already, and words for it.
    fn leave(folder: &Path, card: &str) -> Result<Mark, (bool, String)> {
        let name: String = Sha256::digest(card).iter().take(8).map(|b| format!("{b:02x}")).collect();
        let path = folder.join(format!("card-{name}.trying"));
        let make = |at: &Path, until: &str| -> std::io::Result<()> {
            let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(crate::cache::unlinked(at)?)?;
            // Listed before anything can go wrong, and on the disk before the card is touched.
            MARKS.lock().unwrap_or_else(|e| e.into_inner()).push(path.clone());
            file.write_all(format!("Tomada is trying this graphics card out. If it ended meanwhile, the card is not tried again until {until}.\n{card}\n").as_bytes())?;
            file.sync_all()
        };
        let made = make(&path, "a week has gone by, or this file is deleted, or the driver is another").or_else(|e| {
            if e.kind() != std::io::ErrorKind::AlreadyExists || !rested(&path) {
                return Err(e);
            }
            // Of engines that come at the same time only one can make it.
            make(&again(&path), "this file and the one beside it are deleted or the driver is another")?;
            eprintln!("[tomada] over a week ago an engine ended while it tried this graphics card out; it is tried once more");
            Ok(())
        });
        match made {
            Ok(()) => Ok(Mark(path)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err((true, format!("an engine ended while it tried this graphics card out, or is trying it now; to have it tried again when no other engine runs, delete {} and, if it is there, {}", path.display(), again(&path).display()))),
            Err(e) => {
                Mark(path).sound();
                Err((false, format!("no note of the trial can be kept: {e}")))
            }
        }
    }

    /// The trial is over, and the card is still there.
    fn sound(self) {
        let mut marks = MARKS.lock().unwrap_or_else(|e| e.into_inner());
        // Only one of ours.
        if let Some(at) = marks.iter().position(|m| *m == self.0) {
            take_away(&marks.swap_remove(at));
        }
    }

    /// It stays behind.
    fn lost(self) {
        MARKS.lock().unwrap_or_else(|e| e.into_inner()).retain(|m| *m != self.0);
    }
}

/// The engine ends as it should: a trial still under way is no crash.
pub fn leaving() {
    for mark in MARKS.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
        take_away(&mark);
    }
}

/// The mark, with that of a second trial.
fn take_away(mark: &Path) {
    // The later one last to go: with it alone nothing is tried a third time.
    remove(mark);
    remove(&again(mark));
}

/// A scanner may hold a new file for a moment.
fn remove(mark: &Path) {
    for _ in 0..10 {
        match std::fs::remove_file(mark) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => std::thread::sleep(Duration::from_millis(20)),
            _ => return,
        }
    }
    eprintln!("[tomada] {} could not be deleted: until it is, the graphics card does not make the colours of videos", mark.display());
}

/// Names a card with its driver. On a Mac that comes with the system, and wgpu knows no version of it.
fn name_of(adapter: &wgpu::Adapter, timed: bool) -> String {
    let system = if cfg!(target_os = "macos") { std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist").unwrap_or_default() } else { String::new() };
    format!("{timed} {:?} {}", adapter.get_info(), system.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Try `adapter` out on a thread of its own, once for each card in a process;
/// one that was slow, as while a game runs, again the next time.
/// `timed`: it must also be quick. With `marks`, folders, a [`Mark`] is in
/// the first that takes one meanwhile, and a card that has one is not tried. Nobody waits for it but
/// [`Trial::passed`].
pub fn trial(adapter: &wgpu::Adapter, timed: bool, marks: Option<&[PathBuf]>) -> Trial {
    let mut tried = TRIED.lock().unwrap_or_else(|e| e.into_inner());
    let name = name_of(adapter, timed);
    if let Some(answer) = tried.get_or_insert_default().get(&name) {
        return Trial(answer.clone());
    }
    let mark = match marks.map(|folders| Mark::leave_in(folders, &name)).transpose() {
        Ok(mark) => mark,
        Err(why) => {
            // Not kept: another engine may be at it, and be done by the next export.
            eprintln!("[tomada] FFmpeg makes the colours of videos: {why}");
            return Trial(Arc::new((Mutex::new(Some(false)), Condvar::new())));
        }
    };
    let answer = tried.get_or_insert_default().entry(name.clone()).or_insert_with(|| {
        let answer = Answer::default();
        let (given, adapter) = (answer.clone(), adapter.clone());
        // Without a thread the answer never comes, and is not waited for longer than others.
        let _ = std::thread::Builder::new().name("tomada-card-trial".into()).spawn(move || {
            let clock = crate::timing::start();
            // wgpu panics where it has no way to report.
            let said = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| try_out(&adapter, SOURCE, timed))).unwrap_or_else(|_| Err(Failed { words: "the trial fell over".into(), lost: true }));
            match (mark, &said) {
                (Some(mark), Err(Failed { lost: true, .. })) => mark.lost(),
                (Some(mark), _) => mark.sound(),
                (None, _) => {}
            }
            crate::timing::add("beside: try the card's colours out", clock);
            if let Err(Failed { words, .. }) = &said {
                eprintln!("[tomada] this graphics card does not make the colours of videos, FFmpeg does: {}", words.trim());
            }
            if said == Ok(false) {
                TRIED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().remove(&name);
            }
            *given.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(said == Ok(true));
            given.1.notify_all();
        });
        answer
    });
    Trial(answer.clone())
}

pub struct Trial(Answer);

impl Trial {
    /// Whether the card gives the right bytes. `None`: `within` this time it is not known.
    pub fn passed(&self, within: Duration) -> Option<bool> {
        let known = self.0 .0.lock().unwrap_or_else(|e| e.into_inner());
        let (known, _) = self.0 .1.wait_timeout_while(known, within, |known| known.is_none()).unwrap_or_else(|e| e.into_inner());
        *known
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter() -> wgpu::Adapter {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor { backends: wgpu::Backends::PRIMARY, ..Default::default() });
        instance.enumerate_adapters(wgpu::Backends::PRIMARY).into_iter().next().expect("a graphics adapter")
    }

    #[test]
    fn gpu_a_card_gives_what_the_processor_does() {
        let adapter = adapter();
        assert_eq!(try_out(&adapter, SOURCE, false), Ok(true));
        // Quick or not, that depends on the card.
        let quick = try_out(&adapter, SOURCE, true);
        println!("quick: {quick:?}");
        assert!(quick.is_ok());
        assert_eq!(trial(&adapter, false, None).passed(Duration::from_secs(60)), Some(true));
        // Known by now.
        assert_eq!(trial(&adapter, false, None).passed(Duration::ZERO), Some(true));
    }

    #[test]
    fn gpu_a_card_that_is_off_by_a_little_is_found_out() {
        let adapter = adapter();
        for (right, slightly) in [("(1 << 21)", "(1 << 21) - 4096"), ("s.across + i", "s.across + min(i, 2u)"), ("vec2i(32767)", "vec2i(16000)")] {
            assert!(SOURCE.contains(right), "{right}");
            assert!(try_out(&adapter, &SOURCE.replace(right, slightly), false).unwrap_err().words.contains("differ"), "{slightly}");
        }
        assert!(try_out(&adapter, "this is no shader", false).is_err());
    }

    #[test]
    fn gpu_a_card_the_engine_ended_over_is_not_tried_again() {
        let folder = std::env::temp_dir().join(format!("tomada-marks-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let there = || std::fs::read_dir(&folder).unwrap().count();
        let adapter = adapter();
        // Taken away when the trial is over, whatever it says.
        assert!(trial(&adapter, true, Some(&[folder.join("not there"), folder.clone()])).passed(Duration::from_secs(60)).is_some());
        assert_eq!(there(), 0);
        TRIED.lock().unwrap().take();
        // Left by an engine that ended: the card is not touched, and the mark stays.
        let left = Mark::leave(&folder, &name_of(&adapter, true)).unwrap();
        left.lost();
        assert_eq!(trial(&adapter, true, Some(&[folder.clone()])).passed(Duration::ZERO), Some(false));
        leaving();
        assert_eq!(there(), 1);
        // Another driver is another card. One under way goes when the engine ends as it should.
        let other = Mark::leave(&folder, "true another driver").unwrap();
        assert!(Mark::leave(&folder, "true another driver").is_err());
        assert_eq!(there(), 2);
        leaving();
        assert_eq!(there(), 1);
        other.sound();
        // A week later it is tried once more, by one engine alone.
        let mark_of = |card: &str| {
            let left = Mark::leave(&folder, card).unwrap();
            let path = left.0.clone();
            left.lost();
            path
        };
        let age = |path: &Path, days: u64| std::fs::File::options().write(true).open(path).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(days * 24 * 60 * 60)).unwrap();
        let path = mark_of("true an old card");
        age(&path, 6);
        assert!(Mark::leave(&folder, "true an old card").is_err(), "not before");
        age(&path, 8);
        let second = Mark::leave(&folder, "true an old card").unwrap();
        assert!(Mark::leave(&folder, "true an old card").is_err(), "the new one is another engine's");
        assert!(path.exists() && again(&path).exists());
        // That one ends badly as well: its mark stays, however old it gets.
        second.lost();
        age(&path, 400);
        assert!(Mark::leave(&folder, "true an old card").is_err());
        // One that goes well leaves nothing, and the card is as any other.
        let path = mark_of("true a sound card");
        age(&path, 8);
        Mark::leave(&folder, "true a sound card").unwrap().sound();
        assert!(!path.exists() && !again(&path).exists());
        // Of many engines at once one tries it.
        for turn in 0..20 {
            let card = format!("true card {turn}");
            let path = mark_of(&card);
            age(&path, 8);
            let tried: usize = std::thread::scope(|s| (0..8).map(|_| s.spawn(|| Mark::leave(&folder, &card).is_ok() as usize)).collect::<Vec<_>>().into_iter().map(|t| t.join().unwrap()).sum());
            assert_eq!(tried, 1);
            // The engine ends as it should: that says nothing against the card.
            leaving();
            assert!(!path.exists() && !again(&path).exists());
        }
        // One dated in the future is not old, so it is left alone.
        let path = mark_of("true a card of tomorrow");
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(std::time::SystemTime::now() + REST * 2).unwrap();
        assert!(Mark::leave(&folder, "true a card of tomorrow").is_err());
        // Where no note can be kept the card is not tried either.
        assert!(Mark::leave_in(&[folder.join("not there")], "true a card").is_err() && Mark::leave_in(&[], "true a card").is_err());
        let _ = std::fs::remove_dir_all(&folder);
        for (words, lost) in [("Parent device is lost", true), ("3 of 9 pixels differ", false)] {
            assert_eq!(Failed::from(words.to_string()).lost, lost);
        }
    }

    #[test]
    fn an_answer_that_does_not_come_is_not_waited_for() {
        let asked = Trial(Answer::default());
        let since = std::time::Instant::now();
        assert_eq!(asked.passed(Duration::from_millis(50)), None);
        assert!(since.elapsed() < Duration::from_secs(5));
    }
}
