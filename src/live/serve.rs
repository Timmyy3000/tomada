//! The engine's side of a live preview, as a process of its own: lines in and
//! out over stdio, frames through shared memory or a local connection.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use super::{layout, Answer, Ask, Head, Ring, Say, Shared, MAGIC};
use crate::{stall, Code, Error, Film, Result, Workspace};

/// How often clips are looked for ahead while playing, in frames.
const LOOK_EVERY: i32 = 10;
/// How long a frame rests before clips are opened for playing on from it, and
/// copies made. Somebody who drags, or clicks from place to place, asks for the
/// next sooner, and those would only be in the way. Playing opens them itself.
const RESTED: Duration = Duration::from_millis(500);
/// How long after that before the decoders of the sharp picture make place for those of a playing film, where memory has
/// no room for both. Somebody who steps from picture to picture goes on with the former.
const STEPPED: Duration = Duration::from_millis(1500);
/// How long the soft picture of a new place stands before the sharp one is
/// begun. A dragging hand asks for the next place sooner.
const SETTLED: Duration = Duration::from_millis(40);
/// How long the page may take to send the few lines that ask for the stream, all of them together.
const ASK_WAIT: Duration = Duration::from_secs(5);
/// Connections listened to at once while the page's is waited for.
const ASKING: usize = 16;
/// The most frames that are drawn before the clock is at them: those of a full ring, and one that waits for room.
const AHEAD: i32 = 9;
/// How many frames the clock must go back for playing to start again there. By less it
/// is only put right by the sound, and soon where it was.
const BACK: i32 = 8;
/// While the clock is ahead of the picture, the most frames that are left out between two
/// that are drawn, so that the picture moves while it catches up. More when drawing alone takes longer.
const STRIDE: i32 = 4;
/// And where the decoders are what it waits for, and they are hardly faster than the film: they
/// have to read every frame, so the more are left out the longer the next one takes.
const SLOW: i32 = 6;
/// How much of the film's own time the decoders may take to count as slow.
const KEEPS_UP: f64 = 0.8;
/// Frames a decoder reads in a moment.
const NEAR: i64 = 12;
/// How long the picture may stay more than half a second behind before the
/// clips are opened anew further on, for the clock to come to.
const BEHIND: Duration = Duration::from_millis(300);
/// How long until that is tried again when there was no room for it.
const REFUSED: Duration = Duration::from_secs(1);

/// What the listening thread leaves for the drawing one.
#[derive(Default)]
struct Asked {
    open: Option<Ask>,
    /// The newest `show`, `play` or `rest`, until it is begun.
    next: Option<Ask>,
    /// Its id, also once it is begun.
    newest: i32,
    /// When the newest line came.
    heard: f64,
    /// The page's clock, when it comes in lines.
    at: i32,
    closed: bool,
    /// The project was left, and what was its own is still to be let go of. Kept apart from
    /// `next`, where whatever is asked after it would take its place.
    left: Option<i32>,
    /// The connection the page reads frames from, once it has asked.
    stream: Option<TcpStream>,
    /// Counts the opens, so that a connection meant for one before is not used.
    opens: u32,
}

impl Asked {
    fn past(&self, id: i32) -> bool {
        self.closed || self.open.is_some() || self.newest != id
    }

    /// Whether the connection of this open is still to come.
    fn awaits(&self, opens: u32) -> bool {
        !self.closed && self.opens == opens && self.stream.is_none()
    }

    /// End the connection, and with it a write that waits for the page.
    fn hang_up(&mut self) {
        if let Some(stream) = self.stream.take() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

#[derive(Default)]
struct Desk {
    asked: Mutex<Asked>,
    rung: Condvar,
}

impl Desk {
    fn look(&self) -> MutexGuard<'_, Asked> {
        self.asked.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether `id` is no longer what is wanted.
    fn past(&self, id: i32) -> bool {
        self.look().past(id)
    }

    /// Wait whether anything newer than `id` comes within `time`. True when nothing did.
    fn rests(&self, id: i32, time: Duration) -> bool {
        let until = Instant::now() + time;
        let mut asked = self.look();
        while !asked.past(id) {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return true;
            }
            asked = self.rung.wait_timeout(asked, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        false
    }

    fn take(&self, ask: Ask) {
        let mut asked = self.look();
        if !matches!(ask, Ask::At { .. }) {
            asked.heard = now();
        }
        match ask {
            Ask::At { frame } => asked.at = frame,
            Ask::Open { id, .. } if id > asked.newest => {
                if let Some(Ask::Open { shared: Some(shared), .. }) = asked.open.replace(ask) {
                    // Nobody will open that one any more.
                    drop(Handed(shared));
                }
                (asked.newest, asked.next) = (id, None);
                asked.hang_up();
            }
            Ask::Open { shared: Some(shared), .. } => drop(Handed(shared)),
            Ask::Show { id, frame, .. } | Ask::Play { id, frame, .. } if id > asked.newest => (asked.newest, asked.at, asked.next) = (id, frame, Some(ask)),
            Ask::Rest { id } if id > asked.newest => (asked.newest, asked.next) = (id, Some(ask)),
            Ask::Close { id } if id > asked.newest => {
                if let Some(Ask::Open { shared: Some(shared), .. }) = asked.open.take() {
                    drop(Handed(shared));
                }
                (asked.newest, asked.next, asked.left) = (id, None, Some(id));
                // Nobody reads there any more, so a write would wait for ever.
                asked.hang_up();
            }
            // An id that does not go up is older than what is wanted.
            _ => {}
        }
        self.rung.notify_all();
    }

    /// Whether something was asked that is not begun.
    fn waits(&self) -> bool {
        let asked = self.look();
        asked.closed || asked.left.is_some() || asked.open.is_some() || asked.next.is_some()
    }

    fn close(&self) {
        let mut asked = self.look();
        asked.closed = true;
        asked.hang_up();
        self.rung.notify_all();
    }
}

/// Where frames go.
enum Way {
    Ring(Ring, #[allow(dead_code)] Mapped),
    /// The connection once it is there.
    Stream(Option<TcpStream>),
}

impl Way {
    /// The frame the page's clock is at.
    fn at(&self, desk: &Desk) -> i32 {
        match self {
            Way::Ring(ring, _) => ring.at(),
            Way::Stream(_) => desk.look().at,
        }
    }

    /// The clock went back: the frames that wait for it are not in the way of others.
    fn restart(&mut self) {
        if let Way::Ring(ring, _) = self {
            ring.restart();
        }
    }

    /// Hand a frame over, waiting for room. False when it is no longer wanted: something
    /// else was asked, or the clock went back to before `least` while it waited.
    fn put(&mut self, desk: &Desk, head: &Head, pixels: &[u8], least: i32) -> Result<bool> {
        stall::stage("handing the frame over");
        match self {
            Way::Ring(ring, _) => {
                while !desk.past(head.request) {
                    if ring.put(head, pixels)? {
                        stall::handed();
                        return Ok(true);
                    }
                    if ring.at() < least {
                        return Ok(false);
                    }
                    stall::stage("waiting for room: every frame is still to be shown");
                    std::thread::sleep(Duration::from_millis(1));
                }
                Ok(false)
            }
            Way::Stream(stream) => {
                while stream.is_none() {
                    let asked = desk.look();
                    *stream = asked.stream.as_ref().and_then(|s| s.try_clone().ok());
                    if stream.is_none() {
                        if asked.past(head.request) {
                            return Ok(false);
                        }
                        drop(desk.rung.wait_timeout(asked, Duration::from_millis(100)));
                    }
                }
                if desk.past(head.request) {
                    return Ok(false);
                }
                let to = stream.as_mut().expect("waited for above");
                to.write_all(&head.bytes(MAGIC)).and_then(|()| to.write_all(pixels)).map_err(|e| Error::new(Code::Io, format!("the live preview's connection ended: {e}")))?;
                stall::handed();
                Ok(true)
            }
        }
    }
}

/// A handle the app made for this process alone. Closed on every way out: once the
/// memory is mapped, which keeps it, and when it cannot be or nobody wants it any more.
struct Handed(Shared);

impl Drop for Handed {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            let handle = self.0.handle as usize as *mut core::ffi::c_void;
            // SAFETY: made for this process and closed nowhere else. One that is none is refused by the call.
            unsafe { windows_sys::Win32::Foundation::CloseHandle(handle) };
        }
    }
}

/// Memory another process made, seen from this one until it is dropped.
struct Mapped(*mut u8);

#[cfg(windows)]
impl Mapped {
    fn new(Handed(shared): &Handed) -> Result<Mapped> {
        use windows_sys::Win32::Foundation::GetLastError;
        use windows_sys::Win32::System::Memory::{MapViewOfFile, FILE_MAP_READ, FILE_MAP_WRITE};
        let handle = shared.handle as usize as *mut core::ffi::c_void;
        // SAFETY: a handle that is none, or memory smaller than was said, is refused by the call.
        let view = unsafe { MapViewOfFile(handle, FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, shared.bytes as usize) };
        if view.Value.is_null() {
            let why = unsafe { GetLastError() };
            return Err(Error::new(Code::InvalidRequest, format!("the shared memory could not be opened (Windows error {why})")));
        }
        Ok(Mapped(view.Value as *mut u8))
    }
}

#[cfg(windows)]
impl Drop for Mapped {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Memory::{UnmapViewOfFile, MEMORY_MAPPED_VIEW_ADDRESS};
        unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.0 as *mut core::ffi::c_void }) };
    }
}

#[cfg(not(windows))]
impl Mapped {
    fn new(_: &Handed) -> Result<Mapped> {
        Err(Error::new(Code::InvalidRequest, "memory is shared with the page only on Windows; open without shared, and read the stream"))
    }
}

/// 128 bits nobody can guess: the keys the standard library's hash maps get from the system.
fn token() -> String {
    let part = || RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", part(), part())
}

/// Wait on this computer alone for the page to ask for `/<token>`, once. Whoever
/// connects is listened to beside the others, so that one who says nothing holds nobody up.
fn listen(desk: Arc<Desk>, opens: u32) -> Result<String> {
    let io = |e: std::io::Error| Error::new(Code::Io, format!("opening a local connection for the live preview: {e}"));
    let listener = TcpListener::bind("127.0.0.1:0").map_err(io)?;
    // So that it ends once the page is there, or something else is opened.
    listener.set_nonblocking(true).map_err(io)?;
    let (port, token) = (listener.local_addr().map_err(io)?.port(), token());
    let address = format!("http://127.0.0.1:{port}/{token}");
    let wanted: Arc<str> = format!("GET /{token} HTTP/1.1").into();
    std::thread::Builder::new()
        .name("tomada-live-stream".into())
        .spawn(move || {
            let (began, asking) = (Instant::now(), Arc::new(AtomicUsize::new(0)));
            while desk.look().awaits(opens) {
                match listener.accept() {
                    Ok((stream, _)) if asking.load(Ordering::SeqCst) < ASKING => {
                        let (desk, wanted, here) = (desk.clone(), wanted.clone(), asking.clone());
                        asking.fetch_add(1, Ordering::SeqCst);
                        let started = std::thread::Builder::new().name("tomada-live-asked".into()).spawn(move || {
                            answer(stream, &desk, opens, &wanted);
                            here.fetch_sub(1, Ordering::SeqCst);
                        });
                        if started.is_err() {
                            asking.fetch_sub(1, Ordering::SeqCst);
                        }
                    }
                    // Too many: this one is closed.
                    Ok(_) => {}
                    // The page comes at once, or not for a long time.
                    Err(_) => std::thread::sleep(Duration::from_millis(if began.elapsed() < ASK_WAIT { 2 } else { 50 })),
                }
            }
        })
        .map_err(io)?;
    Ok(address)
}

/// Give the connection to the page if that is who asks, and nothing to anybody else.
fn answer(mut stream: TcpStream, desk: &Desk, opens: u32, wanted: &str) {
    // On Windows it takes after the one that listens.
    if stream.set_nonblocking(false).is_err() {
        return;
    }
    if asks(&mut stream, wanted) {
        let _ = stream.set_nodelay(true);
        let mut asked = desk.look();
        if asked.awaits(opens) {
            // The address is the secret, so any page that knows it may read: the app's own has no fixed origin.
            let said = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nCache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n");
            if said.is_ok() {
                asked.stream = Some(stream);
                desk.rung.notify_all();
            }
            return;
        }
    }
    let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
}

/// Whether what comes in is the request `wanted`, whole within [`ASK_WAIT`].
fn asks(stream: &mut TcpStream, wanted: &str) -> bool {
    let until = Instant::now() + ASK_WAIT;
    let (mut said, mut some) = (Vec::new(), [0; 1024]);
    while !said.windows(4).any(|w| w == b"\r\n\r\n") {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || stream.set_read_timeout(Some(left)).is_err() {
            return false;
        }
        match stream.read(&mut some) {
            Ok(n) if n > 0 && said.len() < 16 << 10 => said.extend_from_slice(&some[..n]),
            _ => return false,
        }
    }
    said.split(|b| *b == b'\r').next() == Some(wanted.as_bytes())
}

/// What is open: the project, where its frames go and how large they may be.
struct Opened {
    project: String,
    way: Way,
    most: (u32, u32),
    /// The state whose effect files are compiled.
    compiled: Option<String>,
    /// The state whose layers are all laid out.
    prepared: Option<String>,
    /// Where it played last, at which revision, and when that was.
    played: Option<(i64, i32, Instant)>,
    copies: Copies,
}

/// How far the small copies of a film that was just opened are seen to. From then on they follow whenever it rests.
#[derive(PartialEq)]
enum Copies {
    None,
    /// Those on disk are being read.
    Read,
    /// The others are being made too, but stand still as long as somebody waits for a picture.
    Made,
    /// It has rested once: nobody is only looking for a place any more.
    Rested,
}

impl Opened {
    /// Lay the layers of this revision out, those that are not yet. True when some were.
    fn prepare(&mut self, ws: &mut Workspace, film: &Film, stop: impl Fn() -> bool) -> bool {
        let still = self.prepared.as_deref() != Some(film.state_hash());
        if still && ws.live_prepare(film, stop) {
            self.prepared = Some(film.state_hash().to_string());
        }
        still
    }

    /// Compile the effect files of this revision, if that is still to be done.
    fn compile(&mut self, ws: &mut Workspace, film: &Film, stop: impl Fn() -> bool) {
        // One that may not be drawn is told by the frame that has it.
        if self.compiled.as_deref() != Some(film.state_hash()) && !matches!(ws.live_effects(film, stop), Ok(false)) {
            self.compiled = Some(film.state_hash().to_string());
        }
    }
}

/// Serve a live preview until `input` ends. See `docs/live-preview.md`.
pub fn serve(ws: &mut Workspace, input: impl BufRead + Send + 'static, mut output: impl Write + Send + 'static) -> std::io::Result<()> {
    ws.watch_live();
    stall::watch();
    let desk = Arc::new(Desk::default());
    let (wrong, refused) = std::sync::mpsc::channel::<Answer>();
    {
        let desk = desk.clone();
        // Not joined: it may sit in a read, and the process ending is what ends it.
        std::thread::spawn(move || {
            for line in input.lines() {
                let Ok(line) = line else { break };
                match serde_json::from_str::<Ask>(&line) {
                    Ok(ask) => desk.take(ask),
                    Err(e) => {
                        let id = serde_json::from_str::<serde_json::Value>(&line).ok().and_then(|v| v["id"].as_i64()).unwrap_or(0) as i32;
                        let _ = wrong.send(Answer { id, say: Say::Failed { code: Code::InvalidRequest, message: format!("a line that is not understood: {e}") } });
                        desk.rung.notify_all();
                    }
                }
            }
            desk.close();
        });
    }
    let mut say = |id: i32, say: Say| -> std::io::Result<()> {
        writeln!(output, "{}", serde_json::to_string(&Answer { id, say }).expect("an answer serialises"))?;
        output.flush()
    };
    let failed = |e: Error| Say::Failed { code: e.code, message: e.message };
    let mut opened: Option<Opened> = None;
    loop {
        while let Ok(answer) = refused.try_recv() {
            say(answer.id, answer.say)?;
        }
        let (ask, heard) = {
            let mut asked = desk.look();
            let heard = asked.heard;
            if asked.closed {
                return Ok(());
            }
            if let Some(id) = asked.left.take() {
                drop(asked);
                opened = None;
                ws.live_rest();
                ws.live_closed();
                say(id, Say::Closed {})?;
                continue;
            }
            match asked.open.take().or_else(|| asked.next.take()) {
                Some(ask) => (ask, heard),
                None => {
                    drop(desk.rung.wait_timeout(asked, Duration::from_millis(200)));
                    continue;
                }
            }
        };
        match ask {
            Ask::Open { id, project, width, height, shared, root } => {
                // What was open is let go of first: its memory may be the app's to free.
                let shared = shared.map(Handed);
                if let Some(root) = root {
                    // Another folder: nothing of the last one stays open.
                    match ws.live_move(&root) {
                        Ok(true) => opened = None,
                        Ok(false) => {}
                        Err(e) => {
                            opened = None;
                            say(id, failed(e))?;
                            continue;
                        }
                    }
                }
                if opened.take().is_some_and(|before| before.project != project) {
                    ws.live_closed();
                }
                match open(ws, &desk, project, (width, height), shared) {
                    Ok((mut now, said, film)) => {
                        say(id, said)?;
                        // While the page hears it and asks for its first frame.
                        now.prepare(ws, &film, || desk.waits());
                        ws.live_effect_files(&film);
                        now.compile(ws, &film, || desk.waits());
                        opened = Some(now);
                    }
                    Err(e) => say(id, failed(e))?,
                }
            }
            Ask::Show { id, frame, revision, width, height, quality } => match draw(ws, &desk, opened.as_mut(), id, frame, revision, ((width, height), quality), false, heard) {
                Ok(_) => {}
                Err(_) if desk.past(id) => {}
                Err(e) => say(id, failed(e))?,
            },
            Ask::Play { id, frame, revision, width, height, quality } => match draw(ws, &desk, opened.as_mut(), id, frame, revision, ((width, height), quality), true, heard) {
                Ok(true) => say(id, Say::Ended {})?,
                Ok(false) => {}
                // What stopped it is that something else was asked: nobody waits for this answer.
                Err(_) if desk.past(id) => {}
                Err(e) => say(id, failed(e))?,
            },
            Ask::Rest { .. } => ws.live_rest(),
            // Neither is left here to be begun: see `Desk::take`.
            Ask::At { .. } | Ask::Close { .. } => {}
        }
    }
}

fn open(ws: &mut Workspace, desk: &Arc<Desk>, project: String, most: (u32, u32), shared: Option<Handed>) -> Result<(Opened, Say, Film)> {
    if layout(most.0, most.1).is_none() {
        return Err(Error::new(Code::InvalidRequest, format!("frames of {}x{} are too large for a live preview", most.0, most.1)));
    }
    let opens = {
        let mut asked = desk.look();
        asked.stream = None;
        asked.opens += 1;
        asked.opens
    };
    let film = ws.live_film(&project, None)?;
    let (way, stream) = match shared {
        Some(shared) => {
            let memory = Mapped::new(&shared)?;
            // SAFETY: the view is `bytes` long, starts on a page, and is dropped after the ring.
            (Way::Ring(unsafe { Ring::new(memory.0, shared.0.bytes as usize, most.0, most.1) }?, memory), None)
        }
        None => (Way::Stream(None), Some(listen(desk.clone(), opens)?)),
    };
    Ok((Opened { project, way, most, compiled: None, prepared: None, played: None, copies: Copies::None }, Say::Opened { frames: film.frames, frame_rate: film.frame_rate, stream }, film))
}

/// Draw one frame, or with `play` those from it on, until something else is
/// asked. True when the film has ended.
#[allow(clippy::too_many_arguments)]
fn draw(ws: &mut Workspace, desk: &Desk, opened: Option<&mut Opened>, id: i32, frame: i32, revision: i64, (view, quality): Asks, play: bool, heard: f64) -> Result<bool> {
    let opened = opened.ok_or_else(|| Error::new(Code::InvalidRequest, "no project is open; open one first"))?;
    let most = opened.most;
    if view.0 == 0 || view.1 == 0 || view.0 > most.0 || view.1 > most.1 {
        return Err(Error::new(Code::InvalidRequest, format!("frames of {}x{} do not fit the {}x{} this was opened for", view.0, view.1, most.0, most.1)));
    }
    if !(0.1..=1.0).contains(&quality) {
        return Err(Error::new(Code::InvalidRequest, "quality is the part of the width and height that is drawn, from 0.1 to 1"));
    }
    if play {
        stall::play(id, frame);
    }
    ws.live_playing(play);
    // For a single picture before anything else is done: what is under way needs a moment until it stands still.
    ws.live_copies_wait(!play && opened.copies == Copies::Made);
    let done = Answered::new(ws, &opened.project, id, revision, (view, quality), heard).and_then(|mut to| {
        let done = match play {
            true => run(ws, desk, opened, &mut to, frame),
            false => still(ws, desk, opened, &mut to, frame).map(|()| false),
        };
        ws.live_keep(to.film);
        done
    });
    ws.live_playing(false);
    // Also when it was given up on the way.
    ws.live_copies_wait(false);
    stall::stop();
    done
}

/// The size of a sharp frame, and at what part of that one is drawn that is seen for a moment.
type Asks = ((u32, u32), f64);

/// What a request is answered with: its film, and where the time went until its first frame.
struct Answered {
    film: Film,
    id: i32,
    view: (u32, u32),
    /// The size of one that is seen for a moment.
    small: (u32, u32),
    heard: f64,
    begun: f64,
    read: f64,
}

impl Answered {
    fn new(ws: &mut Workspace, project: &str, id: i32, revision: i64, (view, quality): Asks, heard: f64) -> Result<Answered> {
        stall::stage("reading the project");
        let begun = now();
        ws.live_view(view, quality);
        let film = ws.live_film(project, Some(revision))?;
        let small = ws.live_size().unwrap_or(view);
        Ok(Answered { film, id, view, small, heard, begun, read: now() })
    }

    /// The head of a frame that is ready now.
    fn head(&self, frame: i32, part: i32, (width, height): (u32, u32)) -> Head {
        Head { request: self.id, frame, revision: self.film.revision() as i32, width, height, part, ready: now(), heard: self.heard }
    }

    /// A new place at once from small copies, if they are there. What fails here is told by the
    /// sharp frame. None: no longer wanted; otherwise when it was handed over, or 0.
    fn soft(&self, ws: &mut Workspace, way: &mut Way, desk: &Desk, frame: i32) -> Result<Option<f64>> {
        let Ok(Some(soft)) = ws.live_soft(&self.film, i64::from(frame), self.small) else { return Ok(Some(0.0)) };
        let at = now();
        Ok(way.put(desk, &self.head(frame, 2, self.small), &soft, i32::MIN)?.then_some(at))
    }

    fn time(&self, frame: i32, soft_at: f64) {
        if crate::timing::on() {
            let (id, heard) = (self.id, self.heard);
            let soft = if soft_at > 0.0 { format!(", soft after {:.0}", soft_at - heard) } else { String::new() };
            eprintln!("[tomada] live: request {id}, frame {frame}: begun {:.0} ms after it was heard, project read after {:.0}{soft}, sharp after {:.0}", self.begun - heard, self.read - heard, now() - heard);
        }
    }
}

/// One frame, and then what is needed to play on from it.
fn still(ws: &mut Workspace, desk: &Desk, opened: &mut Opened, to: &mut Answered, frame: i32) -> Result<()> {
    let id = to.id;
    opened.played = None;
    ws.live_arrive(&to.film, i64::from(frame))?;
    if desk.past(id) {
        return Ok(());
    }
    let Some(soft_at) = to.soft(ws, &mut opened.way, desk, frame)? else { return Ok(()) };
    if soft_at > 0.0 && !desk.rests(id, SETTLED) {
        return Ok(());
    }
    ws.live_make_room(&to.film, i64::from(frame));
    // The first picture of a film: while its clips are read, what an earlier time left on disk is, for the next place.
    if opened.copies == Copies::None {
        opened.copies = Copies::Read;
        let _ = ws.live_copies_first(&to.film, i64::from(frame), false);
    }
    let pixels = one(ws, desk, to, frame, to.view)?;
    if !opened.way.put(desk, &to.head(frame, 1, to.view), &pixels, i32::MIN)? {
        return Ok(());
    }
    ws.live_copies_wait(false);
    to.time(frame, soft_at);
    // And once one is on the screen, those that are missing are made, below the priority of everything else.
    if opened.copies == Copies::Read {
        opened.copies = Copies::Made;
        let _ = ws.live_copies_first(&to.film, i64::from(frame), true);
    }
    // With the frame on the screen: what the next place, and playing on from here, will need.
    if opened.prepare(ws, &to.film, || desk.past(id)) && !desk.past(id) {
        ws.scenes_ahead(&to.film, i64::from(frame))?;
    }
    if desk.rests(id, RESTED) {
        opened.copies = Copies::Rested;
        ws.live_ahead(&to.film, i64::from(frame), || desk.past(id))?;
        to.film.let_go(|| desk.past(id));
    }
    if !desk.past(id) {
        opened.compile(ws, &to.film, || desk.past(id));
    }
    if !desk.past(id) {
        let _ = ws.live_copies(&to.film, i64::from(frame));
    }
    // Nobody steps from picture to picture any more: the next is to play.
    if desk.rests(id, STEPPED) && ws.live_swap(&to.film, i64::from(frame)) {
        ws.live_ahead(&to.film, i64::from(frame), || desk.past(id))?;
    }
    Ok(())
}

/// The frames from `frame` on, until something else is asked. True when the film has ended.
fn run(ws: &mut Workspace, desk: &Desk, opened: &mut Opened, to: &mut Answered, frame: i32) -> Result<bool> {
    let (id, revision) = (to.id, to.film.revision());
    // What was not laid out while it rested: playing does not stop for it on the way.
    opened.prepare(ws, &to.film, || desk.past(id));
    let second = to.film.frame_rate.as_f64().ceil().max(1.0) as i32;
    // It played here just now, and is asked for at another size or quality.
    let on = opened.played.take().filter(|(of, _, when)| *of == revision && when.elapsed() < Duration::from_secs(1)).and_then(|(_, at, _)| goes_on_at(at, frame, second));
    let mut goes_on = on.is_some();
    // Whether the picture is still to come at the place playing starts from.
    let mut start = true;
    let mut k = on.unwrap_or(frame);
    // The furthest the clock has been, and when the last frame was begun.
    let mut furthest = opened.way.at(desk);
    let mut before = Instant::now();
    // And which that was.
    let mut last = k;
    crate::media::waited();
    // The last frame clips were looked for ahead from.
    let mut looked: Option<i32> = None;
    // Since when the picture is far behind, and where it will go on instead.
    let mut behind: Option<Instant> = None;
    let mut leap: Option<i32> = None;
    // When there was last no room to do so.
    let mut refused: Option<Instant> = None;
    loop {
        if desk.past(id) {
            return Ok(false);
        }
        let at = opened.way.at(desk);
        if at < furthest.saturating_sub(BACK) {
            // From there anew.
            opened.way.restart();
            (start, k, furthest) = (true, at, at);
            (looked, behind, leap) = (None, None, None);
        }
        furthest = furthest.max(at);
        // By the time and not by the clock, which may have leapt.
        let took = before.elapsed().as_secs_f64() * f64::from(second);
        before = Instant::now();
        let waited = crate::media::waited().as_secs_f64() * f64::from(second);
        let (drawn, reads) = ((took - waited).max(0.0) as i32, waited / f64::from((k - 1 - last).max(1)));
        last = k - 1;
        if start {
            k = k.max(at);
        } else if at > k {
            // The clock has passed it.
            let late = at - k;
            behind = if late > second / 2 { behind.or_else(|| Some(Instant::now())) } else { None };
            if leap.is_none() && behind.is_some_and(|since| since.elapsed() > BEHIND) && refused.is_none_or(|at| at.elapsed() > REFUSED) {
                // Reading on does not catch up. Where the decoders are to blame, small copies do. Otherwise decoders
                // for a place the clock is still to come to have the time to start.
                let place = at + second;
                if reads >= KEEPS_UP && ws.live_fall(&to.film, i64::from(k)).unwrap_or(false) {
                    (behind, looked) = (None, None);
                } else if i64::from(place) < to.film.frames && ws.live_leap(&to.film, i64::from(place)).unwrap_or(false) {
                    leap = Some(place);
                } else if !ws.live_asks() {
                    refused = Some(Instant::now());
                }
            }
            let far = leap.is_none() && late > second / 2;
            let there = far && (late > 2 * second && reads < KEEPS_UP || ws.live_away(&to.film, i64::from(at)).is_some_and(|n| n <= NEAR));
            k = if there { at } else { k + stride(late, drawn, reads) };
        } else {
            behind = None;
        }
        if let Some(place) = leap.filter(|place| at >= *place || k >= *place) {
            // Those behind go on until the others have a picture, but not for ever.
            let there = ws.live_there(&to.film, i64::from(place));
            if k >= place || at > place + 2 * second || there {
                if there {
                    k = k.max(place);
                } else {
                    ws.live_stay(&to.film, i64::from(place));
                }
                (leap, looked, behind) = (None, None, None);
            }
        }
        if i64::from(k) >= to.film.frames {
            return Ok(true);
        }
        stall::drawing(k);
        let mut soft_at = 0.0;
        if start {
            ws.live_arrive(&to.film, i64::from(k))?;
            let _ = ws.live_copies(&to.film, i64::from(k));
            goes_on = goes_on && ws.live_goes_on(&to.film, i64::from(k));
            if !goes_on {
                match to.soft(ws, &mut opened.way, desk, k)? {
                    Some(at) => soft_at = at,
                    None => return Ok(false),
                }
            }
            // Now rather than in the middle. Most often it is done.
            opened.compile(ws, &to.film, || desk.past(id));
        }
        // A decoder that has no picture yet has until the clock is here.
        while !start && ws.live_starting() && opened.way.at(desk) < k && !desk.past(id) && !ws.live_ready(&to.film, i64::from(k)) {
            stall::stage("the first frame of a decoder");
            std::thread::sleep(Duration::from_millis(2));
        }
        ws.live_hurry(if start { std::mem::take(&mut goes_on) } else { opened.way.at(desk) >= k });
        let pixels = one(ws, desk, to, k, to.small)?;
        if !opened.way.put(desk, &to.head(k, 1, to.small), &pixels, furthest.saturating_sub(BACK))? {
            // Something else was asked, or the clock went back: the start of the loop knows.
            continue;
        }
        if std::mem::take(&mut start) {
            to.time(k, soft_at);
        }
        opened.played = Some((revision, k, Instant::now()));
        // Once some frames wait for the clock, so that this isn't seen, or after a second.
        if k > opened.way.at(desk).saturating_add(AHEAD / 2) || k > frame.saturating_add(second) {
            to.film.let_go(|| desk.past(id));
        }
        // Counted from the last look, not in whole tens: frames are left out when it is late.
        if leap.is_none() && looked.is_none_or(|last| k - last >= LOOK_EVERY) {
            stall::stage("opening clips ahead");
            // Asked for at another size just now: the decoders of before go on until the others are there.
            let place = k + 2 * second;
            if ws.live_resize(&to.film, i64::from(k), i64::from(place)).unwrap_or(false) {
                leap = Some(place);
            } else {
                // A clip that cannot be opened is told by the frame that needs it.
                let _ = ws.live_ahead(&to.film, i64::from(k), || desk.past(id));
            }
            let _ = ws.live_copies(&to.film, i64::from(k));
            looked = Some(k);
        }
        k += 1;
    }
}

/// Where a film goes on that was drawn up to `drawn` and is asked for anew at `frame`: after what was drawn, which is as
/// far ahead of the clock as there is room for frames that wait. The decoders stand there and cannot go back; until the clock
/// is there the picture on screen stays. `None`: that is another place.
fn goes_on_at(drawn: i32, frame: i32, second: i32) -> Option<i32> {
    (-second..=AHEAD).contains(&(drawn - frame)).then(|| frame.max(drawn + 1))
}

/// How many frames to go on by when the clock is `late` frames ahead, to draw one took as long as
/// `drawn` frames last, and the decoders took `reads` of a frame's time for each. They read past what is left out.
fn stride(late: i32, drawn: i32, reads: f64) -> i32 {
    let most = if reads < KEEPS_UP { (f64::from(drawn) / (1.0 - reads)).ceil() as i32 } else { drawn.max(SLOW) };
    late.min(most.max(STRIDE))
}

/// In milliseconds since 1970.
fn now() -> f64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0.0, |t| t.as_secs_f64() * 1e3)
}

/// One frame. A card that was lost or was full is tried once more: the
/// engine starts anew on it by itself. So is a decoder that failed.
fn one(ws: &mut Workspace, desk: &Desk, to: &Answered, frame: i32, view: (u32, u32)) -> Result<Arc<Vec<u8>>> {
    let mut draw = || ws.live_frame(&to.film, i64::from(frame), view);
    match draw() {
        Err(e) if matches!(e.code, Code::GpuLost | Code::GpuMemory) => {
            eprintln!("[tomada] live: frame {frame} is drawn once more: the graphics card failed ({:?})", e.code);
            // What was compiled went with the card. All of it now, rather than each at its own frame.
            let _ = ws.live_effects(&to.film, || desk.past(to.id));
            ws.live_frame(&to.film, i64::from(frame), view)
        }
        Err(e) if e.code == Code::Media => {
            eprintln!("[tomada] live: frame {frame} is drawn once more: a decoder failed");
            draw()
        }
        done => done,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_quality_goes_on_where_the_decoders_are() {
        // Ahead of the clock by a full ring, just behind it, and late.
        assert_eq!([goes_on_at(108, 100, 60), goes_on_at(99, 100, 60), goes_on_at(70, 100, 60)], [Some(109), Some(100), Some(100)]);
        // A click a little further back, and one far ahead.
        assert_eq!([goes_on_at(130, 100, 60), goes_on_at(30, 100, 60)], [None, None]);
    }

    #[test]
    fn a_late_picture_moves_while_it_catches_up() {
        assert_eq!([stride(3, 1, 0.0), stride(24, 1, 0.0), stride(24, 12, 0.0), stride(5, 40, 0.0)], [3, 4, 12, 5]);
        // Reading takes most of a frame's time: further on at once. It takes all of it or more: never further and further.
        assert_eq!([stride(60, 6, 0.5), stride(60, 1, 1.2), stride(60, 20, 1.2)], [12, SLOW, 20]);
        // Drawing takes half a frame's time: from two seconds behind it is there within one.
        let (mut k, mut at, mut drawn) = (0, 60, 0);
        while k < at {
            k += stride(at - k, 1, 0.0) + 1;
            drawn += 1;
            at += drawn % 2;
        }
        assert!(drawn < 20, "{drawn} frames");
    }

    /// Memory that belongs to the test, and so is not given back here.
    #[cfg(not(windows))]
    fn way(memory: &mut [u64]) -> Way {
        // SAFETY: aligned, and it outlives the ring.
        let ring = unsafe { Ring::new(memory.as_mut_ptr() as *mut u8, memory.len() * 8, 4, 4).unwrap() };
        Way::Ring(ring, Mapped(std::ptr::null_mut()))
    }

    #[cfg(not(windows))]
    #[test]
    fn a_full_ring_is_left_when_the_clock_goes_back() {
        let mut memory = vec![0u64; layout(4, 4).unwrap().bytes / 8];
        let (mut way, desk) = (way(&mut memory), Desk::default());
        desk.take(Ask::Play { id: 1, frame: 0, revision: 1, width: 4, height: 4, quality: 1.0 });
        let head = |frame: i32| Head { request: 1, frame, revision: 1, width: 4, height: 4, part: 1, ready: 0.0, heard: 0.0 };
        for frame in 100..108 {
            assert!(way.put(&desk, &head(frame), &[0; 64], 0).unwrap());
        }
        // The clock is at 0 and nothing moves it.
        assert!(!way.put(&desk, &head(108), &[0; 64], 92).unwrap());
        way.restart();
        assert!(way.put(&desk, &head(0), &[0; 64], 0).unwrap());
    }
}
