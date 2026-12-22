//! The engine's side of a live preview, as a process of its own: lines in and
//! out over stdio, frames through shared memory or a local connection.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use super::{layout, Answer, Ask, Head, Ring, Say, Shared, MAGIC};
use crate::{Code, Error, Film, Result, Workspace};

/// How often clips are looked for ahead while playing, in frames.
const LOOK_EVERY: i32 = 10;
/// How long a frame rests before clips are opened for playing on from it, and
/// copies made. Somebody who drags, or clicks from place to place, asks for the
/// next sooner, and those would only be in the way. Playing opens them itself.
const RESTED: Duration = Duration::from_millis(500);
/// How long the soft picture of a new place stands before the sharp one is
/// begun. A dragging hand asks for the next place sooner.
const SETTLED: Duration = Duration::from_millis(40);
/// How long the page may take to send the few lines that ask for the stream.
const ASK_WAIT: Duration = Duration::from_secs(5);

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
    /// The connection the page reads frames from, once it has asked.
    stream: Option<TcpStream>,
    /// Counts the opens, so that a connection meant for one before is not used.
    opens: u32,
}

impl Asked {
    fn past(&self, id: i32) -> bool {
        self.closed || self.open.is_some() || self.newest != id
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
            Ask::Open { .. } => {
                (asked.open, asked.next) = (Some(ask), None);
                asked.hang_up();
            }
            Ask::Show { id, frame, .. } | Ask::Play { id, frame, .. } if id > asked.newest => (asked.newest, asked.at, asked.next) = (id, frame, Some(ask)),
            Ask::Rest { id } if id > asked.newest => (asked.newest, asked.next) = (id, Some(ask)),
            // An id that does not go up is older than what is wanted.
            _ => {}
        }
        self.rung.notify_all();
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

    /// Hand a frame over, waiting for room. False when it is no longer wanted.
    fn put(&mut self, desk: &Desk, head: &Head, pixels: &[u8]) -> Result<bool> {
        match self {
            Way::Ring(ring, _) => {
                while !desk.past(head.request) {
                    if ring.put(head, pixels)? {
                        return Ok(true);
                    }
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
                Ok(true)
            }
        }
    }
}

/// Memory another process made, seen from this one until it is dropped.
struct Mapped(*mut u8);

#[cfg(windows)]
impl Mapped {
    fn new(shared: Shared) -> Result<Mapped> {
        use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
        use windows_sys::Win32::System::Memory::{MapViewOfFile, FILE_MAP_READ, FILE_MAP_WRITE};
        let handle = shared.handle as usize as *mut core::ffi::c_void;
        // SAFETY: a handle that is none, or memory smaller than was said, is refused by the call.
        let view = unsafe { MapViewOfFile(handle, FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, shared.bytes as usize) };
        if view.Value.is_null() {
            let why = unsafe { GetLastError() };
            return Err(Error::new(Code::InvalidRequest, format!("the shared memory could not be opened (Windows error {why})")));
        }
        // The view keeps the memory; the handle was made for this process alone.
        unsafe { CloseHandle(handle) };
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
    fn new(_: Shared) -> Result<Mapped> {
        Err(Error::new(Code::InvalidRequest, "memory is shared with the page only on Windows; open without shared, and read the stream"))
    }
}

/// 128 bits nobody can guess: the keys the standard library's hash maps get from the system.
fn token() -> String {
    let part = || RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", part(), part())
}

/// Wait on this computer alone for the page to ask for `/<token>`, once.
fn listen(desk: Arc<Desk>, opens: u32) -> Result<String> {
    let io = |e: std::io::Error| Error::new(Code::Io, format!("opening a local connection for the live preview: {e}"));
    let listener = TcpListener::bind("127.0.0.1:0").map_err(io)?;
    let (port, token) = (listener.local_addr().map_err(io)?.port(), token());
    let address = format!("http://127.0.0.1:{port}/{token}");
    let wanted = format!("GET /{token} HTTP/1.1");
    std::thread::Builder::new()
        .name("tomada-live-stream".into())
        .spawn(move || {
            for mut stream in listener.incoming().flatten() {
                if !asks(&mut stream, &wanted) {
                    let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    continue;
                }
                let _ = stream.set_nodelay(true);
                // The address is the secret, so any page that knows it may read: the app's own has no fixed origin.
                let said = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nCache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n");
                let mut asked = desk.look();
                if said.is_ok() && asked.opens == opens && !asked.closed {
                    asked.stream = Some(stream);
                    desk.rung.notify_all();
                }
                return;
            }
        })
        .map_err(io)?;
    Ok(address)
}

/// Whether what comes in is the request `wanted`.
fn asks(stream: &mut TcpStream, wanted: &str) -> bool {
    let _ = stream.set_read_timeout(Some(ASK_WAIT));
    let (mut said, mut some) = (Vec::new(), [0; 1024]);
    while !said.windows(4).any(|w| w == b"\r\n\r\n") {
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
    /// The revision whose effect files are compiled.
    compiled: Option<i64>,
}

/// Serve a live preview until `input` ends. See `docs/live-preview.md`.
pub fn serve(ws: &mut Workspace, input: impl BufRead + Send + 'static, mut output: impl Write + Send + 'static) -> std::io::Result<()> {
    ws.watch_live();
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
            match asked.open.take().or_else(|| asked.next.take()) {
                Some(ask) => (ask, heard),
                None => {
                    drop(desk.rung.wait_timeout(asked, Duration::from_millis(200)));
                    continue;
                }
            }
        };
        match ask {
            Ask::Open { id, project, width, height, shared } => {
                // What was open is let go of first: its memory may be the app's to free.
                opened = None;
                match open(ws, &desk, project, (width, height), shared) {
                    Ok((now, said, film)) => {
                        opened = Some(now);
                        say(id, said)?;
                        // While the page hears it and asks for its first frame.
                        ws.live_prepare(&film);
                    }
                    Err(e) => say(id, failed(e))?,
                }
            }
            Ask::Show { id, frame, revision, width, height } => match draw(ws, &desk, opened.as_mut(), id, frame, revision, (width, height), false, heard) {
                Ok(_) => {}
                Err(e) => say(id, failed(e))?,
            },
            Ask::Play { id, frame, revision, width, height } => match draw(ws, &desk, opened.as_mut(), id, frame, revision, (width, height), true, heard) {
                Ok(true) => say(id, Say::Ended {})?,
                Ok(false) => {}
                Err(e) => say(id, failed(e))?,
            },
            Ask::Rest { .. } => ws.live_rest(),
            Ask::At { .. } => {}
        }
    }
}

fn open(ws: &mut Workspace, desk: &Arc<Desk>, project: String, most: (u32, u32), shared: Option<Shared>) -> Result<(Opened, Say, Film)> {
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
            let memory = Mapped::new(shared)?;
            // SAFETY: the view is `bytes` long, starts on a page, and is dropped after the ring.
            (Way::Ring(unsafe { Ring::new(memory.0, shared.bytes as usize, most.0, most.1) }?, memory), None)
        }
        None => (Way::Stream(None), Some(listen(desk.clone(), opens)?)),
    };
    Ok((Opened { project, way, most, compiled: None }, Say::Opened { frames: film.frames, frame_rate: film.frame_rate, stream }, film))
}

/// Draw one frame, or with `play` those from it on, until something else is
/// asked. True when the film has ended.
#[allow(clippy::too_many_arguments)]
fn draw(ws: &mut Workspace, desk: &Desk, opened: Option<&mut Opened>, id: i32, frame: i32, revision: i64, view: (u32, u32), play: bool, heard: f64) -> Result<bool> {
    let Opened { project, way, most, compiled } = opened.ok_or_else(|| Error::new(Code::InvalidRequest, "no project is open; open one first"))?;
    if view.0 == 0 || view.1 == 0 || view.0 > most.0 || view.1 > most.1 {
        return Err(Error::new(Code::InvalidRequest, format!("frames of {}x{} do not fit the {}x{} this was opened for", view.0, view.1, most.0, most.1)));
    }
    let begun = now();
    let film = ws.live_film(project, Some(revision))?;
    let read = now();
    ws.live_arrive(&film, i64::from(frame))?;
    let mut soft_at = 0.0;
    let mut k = frame;
    loop {
        if desk.past(id) {
            return Ok(false);
        }
        if play {
            // What the clock has passed is not drawn.
            k = k.max(way.at(desk));
            if i64::from(k) >= film.frames {
                return Ok(true);
            }
        }
        let head = |part: i32| Head { request: id, frame: k, revision: revision as i32, width: view.0, height: view.1, part, ready: now(), heard };
        if k == frame {
            // At once from small copies, if they are there. What fails here is told by the sharp one.
            if let Ok(Some(soft)) = ws.live_soft(&film, i64::from(k), view) {
                soft_at = now();
                if !way.put(desk, &head(2), &soft)? || !play && !desk.rests(id, SETTLED) {
                    return Ok(false);
                }
            }
        }
        let pixels = one(ws, &film, k, view)?;
        if !way.put(desk, &head(1), &pixels)? {
            return Ok(false);
        }
        if k == frame && crate::timing::on() {
            let soft = if soft_at > 0.0 { format!(", soft after {:.0}", soft_at - heard) } else { String::new() };
            eprintln!("[tomada] live: request {id}, frame {k}: begun {:.0} ms after it was heard, project read after {:.0}{soft}, sharp after {:.0}", begun - heard, read - heard, now() - heard);
        }
        // With the first frame on the screen: what playing on from here will need.
        if play && (k - frame) % LOOK_EVERY == 0 || !play && desk.rests(id, RESTED) {
            ws.live_ahead(&film, i64::from(k), || desk.past(id))?;
        }
        if !play {
            // An effect that may not be drawn is told by the frame that has it.
            if *compiled != Some(revision) && !desk.past(id) {
                let _ = ws.live_effects(&film);
                *compiled = Some(revision);
            }
            if !desk.past(id) {
                let _ = ws.live_copies(&film, i64::from(k));
            }
            return Ok(false);
        }
        k += 1;
    }
}

/// In milliseconds since 1970.
fn now() -> f64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0.0, |t| t.as_secs_f64() * 1e3)
}

/// One frame. A card that was lost or was full is tried once more: the
/// engine starts anew on it by itself.
fn one(ws: &mut Workspace, film: &Film, frame: i32, view: (u32, u32)) -> Result<Arc<Vec<u8>>> {
    match ws.live_frame(film, i64::from(frame), view) {
        Err(e) if matches!(e.code, Code::GpuLost | Code::GpuMemory) => ws.live_frame(film, i64::from(frame), view),
        done => done,
    }
}
