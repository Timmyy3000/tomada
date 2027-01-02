//! Media I/O through the `ffmpeg` and `ffprobe` programs. Tomada decides
//! which source frame and sample belongs at each output position; FFmpeg only
//! decodes, converts to RGB8 or float PCM, and encodes the result.
//!
//! `TOMADA_FFMPEG` and `TOMADA_FFPROBE` name the programs; the defaults are
//! found on `PATH`, which [`crate::folder`] has cleaned by then.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::live::budget;
use crate::yuv::{Kind, Shape};
use crate::contract::{AudioInfo, Code, Error, MediaInfo, Quality, Result, Time, VideoInfo};

/// The variables that name the programs: by a path, or by a name alone, which is looked for on `PATH`.
pub(crate) const PROGRAMS: &[&str] = &["TOMADA_FFMPEG", "TOMADA_FFPROBE"];

/// Containers `media_import` accepts, by file extension.
pub const EXTENSIONS: &[&str] = &["mp4", "mov", "m4v", "mkv", "webm", "wav", "m4a", "mp3", "flac", "aac", "ogg", "png", "jpg", "jpeg", "webp"];

/// The demuxers a source file may be read with: those of [`EXTENSIONS`], and
/// no other. FFmpeg goes by a file's content, not its name, and some formats
/// are lists of other files and addresses it would open in turn: ffconcat,
/// HLS, DASH and more. A file in one of those is refused before anything it
/// names is touched. MPEG-TS, AVI, AIFF and W64 hold their own streams like the
/// others, and files in them go about under the names of [`EXTENSIONS`].
const FORMATS: &str = "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,wav,mp3,flac,aac,ogg,mpegts,avi,aiff,w64";

/// Name `file` as the input of an FFmpeg or ffprobe command. Every source file
/// goes through here, so that none is opened without these limits: only the
/// containers of [`FORMATS`], and only from the disk.
fn input(c: &mut Command, file: &Path) {
    c.args(["-format_whitelist", FORMATS, "-protocol_whitelist", "file", "-i"]).arg(file);
}

/// [`input`] for a program that reads `file` for long, with nothing else on its standard input. FFmpeg opens a file on
/// Windows so that nobody can rename or delete it meanwhile. There it is given the file open already, by the engine, which
/// allows both. Elsewhere, and where that can't be done, it is [`input`].
fn long_input(c: &mut Command, file: &Path) {
    c.stdin(Stdio::null());
    #[cfg(windows)]
    if by_what_it_holds(file) && takes_open_files() {
        // A file that can't be opened is told about by FFmpeg.
        if let Ok(open) = std::fs::File::open(file) {
            c.stdin(open).args(["-format_whitelist", FORMATS, "-protocol_whitelist", "fd", "-fd", "0", "-i", "fd:"]);
            return;
        }
    }
    input(c, file);
}

/// Whether FFmpeg knows such a file without its name, which an open one doesn't have for it.
#[cfg(windows)]
fn by_what_it_holds(file: &Path) -> bool {
    file.extension().and_then(|e| e.to_str()).is_some_and(|e| ["mp4", "mov", "m4v", "m4a", "mkv", "webm"].iter().any(|known| e.eq_ignore_ascii_case(known)))
}

/// Whether this FFmpeg reads files that are open already and can seek in them: from 6.1 on. Asked once.
#[cfg(windows)]
fn takes_open_files() -> bool {
    static TAKES: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TAKES.get_or_init(|| {
        let mut c = ffmpeg();
        c.arg("-protocols");
        output(c, "asking FFmpeg what it reads from").is_ok_and(|said| {
            let said = String::from_utf8_lossy(&said);
            said.split("Output:").next().is_some_and(|reads| reads.lines().any(|l| l.trim() == "fd"))
        })
    })
}

/// Ask that aside, so that the first picture of a preview does not wait for it.
pub(crate) fn ask_early() {
    #[cfg(windows)]
    let _ = std::thread::Builder::new().name("tomada-ffmpeg-asked".into()).spawn(takes_open_files);
}

/// An ffprobe command that reads `file`.
fn ffprobe(args: &[&str], file: &Path) -> Command {
    let mut c = Command::new(program("TOMADA_FFPROBE", "ffprobe"));
    c.args(["-v", "error"]).args(args);
    input(&mut c, file);
    c
}

const READS: &str = "The engine reads MP4, MOV, M4V, M4A, MKV, WebM, WAV, MP3, FLAC, AAC and OGG files, PNG, JPEG and WebP pictures, and MPEG-TS, AVI, AIFF and W64 under one of those names, by what they hold and not by their name, and never playlists or other files that point to more files. Convert it to one of those and import that";

/// What went wrong with `file`, in FFmpeg's words, or in ours when it is not
/// one of the containers the engine reads.
fn explain(what: &str, file: Option<&Path>, stderr: &[u8]) -> Error {
    let words = String::from_utf8_lossy(stderr);
    let name = file.and_then(Path::file_name).map(|n| format!("{:?}", n.to_string_lossy()));
    if words.contains("not on whitelist") {
        return err(format!("{} is not a video or sound file the engine reads. {READS}", name.as_deref().unwrap_or("this")));
    }
    let of = name.map(|n| format!(" {n}")).unwrap_or_default();
    if words.contains("Invalid data found when processing input") {
        // Damaged, or of no format at all: FFmpeg's words may say which.
        return err(format!("{what}{of} failed: {}. {READS}", words.trim()));
    }
    err(format!("{what}{of} failed: {}", words.trim()))
}

/// Why FFmpeg, which has ended, did not do `what`: for want of memory, by its own words, or for
/// a reason nobody gives.
fn failed(what: &str, file: Option<&Path>, status: &ExitStatus, stderr: &[u8]) -> Error {
    let words = String::from_utf8_lossy(stderr);
    let words = words.trim();
    let of = file.and_then(Path::file_name).map(|n| format!(" {:?}", n.to_string_lossy())).unwrap_or_default();
    if short_of_memory(status, words) {
        return crate::memory::error(&format!("FFmpeg had too little for {what}{of}."));
    }
    // Ended by the system, or fallen over: what it had said until then is not the reason.
    let struck = status.code().is_none_or(|code| (code as u32) >= 0xC000_0000 && cfg!(windows));
    if !words.is_empty() && !struck {
        return explain(what, file, stderr);
    }
    let said = if words.is_empty() { String::new() } else { format!(". It had said: {}", words.chars().take(500).collect::<String>()) };
    err(format!("{what}{of} failed: FFmpeg ended unexpectedly ({}){}{said}", how(status), crate::memory::hint()))
}

/// Whether FFmpeg says it ended for want of memory. An exit code of it is the error's number, which
/// Unix cuts to a byte; those of Windows itself are no memory and no room in the paging file.
fn short_of_memory(status: &ExitStatus, words: &str) -> bool {
    let codes: &[i32] = if cfg!(windows) { &[-12, 0xC000_0017_u32 as i32, 0xC000_012D_u32 as i32] } else { &[244] };
    let says = ["Cannot allocate memory", "Not enough space", "malloc of size", "bad_alloc", "ut of memory"];
    status.code().is_some_and(|code| codes.contains(&code)) || says.iter().any(|s| words.contains(s))
}

/// [`to_rgb`], made smaller on the way: what is not handed over is neither converted nor copied. Each pixel is made of
/// all it covers, with the same colours.
fn to_rgb_of(matrix: Option<&str>, clear: bool, to: Option<(u32, u32)>) -> String {
    let full = to_rgb(matrix, clear);
    match to {
        Some((w, h)) => full.replacen("scale=", &format!("scale={w}:{h}:"), 1).replacen("flags=accurate_rnd+full_chroma_int+bitexact", "flags=bilinear", 1),
        None => full,
    }
}

/// Colour conversion to RGB8 is part of the rendering profile.
/// `clear`: with the transparency, as RGBA8.
fn to_rgb(matrix: Option<&str>, clear: bool) -> String {
    let read_as = matrix.map(|m| format!("in_color_matrix={m}:")).unwrap_or_default();
    format!("scale={read_as}flags=accurate_rnd+full_chroma_int+bitexact,format={}", if clear { "rgba" } else { "rgb24" })
}

/// Frames of `kind` as the decoder gives them, each with a word on its own form
/// among what the program says ([`said_of`]). A later frame can have another
/// one: it is made into this one, so that all are as large, and then not used.
fn as_it_is(kind: Kind) -> String {
    let name = kind.pix_fmt();
    // The older name of the same samples, which FFmpeg would convert from needlessly.
    let older = name.strip_prefix("yuv").filter(|_| kind.full() && kind.sample() == 1).map(|rest| format!("|yuvj{rest}")).unwrap_or_default();
    format!("showinfo=checksum=0,format={name}{older}")
}

/// What [`as_it_is`] has the program say of each frame.
#[derive(Clone, Debug, PartialEq)]
struct Passed {
    pix_fmt: String,
    size: String,
    /// `None`: in a word that is not known, as when another message ran into it.
    full: Option<bool>,
}

/// Read what the program says, and give each frame's word on. Two lines are of
/// one frame: the first has its format and size, the second its range.
fn said_of(stderr: impl Read + Send + 'static) -> Receiver<Passed> {
    let (give, passed) = channel();
    // Without a thread nothing comes, and the reader goes on with RGB8.
    let _ = std::thread::Builder::new().name("tomada-decoder-says".into()).spawn(move || {
        let mut lines = std::io::BufReader::new(stderr);
        let (mut line, mut first) = (Vec::new(), None);
        // To the end, also when nobody listens any more: a program whose words are not read stops.
        while std::io::BufRead::read_until(&mut lines, b'\n', { line.clear(); &mut line }).is_ok_and(|n| n > 0) {
            let said = String::from_utf8_lossy(&line);
            let Some((_, said)) = said.strip_prefix("[Parsed_showinfo").and_then(|s| s.split_once("] ")) else { continue };
            let word = |key: &str| said.split_whitespace().find_map(|w| w.strip_prefix(key)).map(String::from);
            if said.starts_with("n:") {
                first = word("fmt:").zip(word("s:"));
            } else if let Some(range) = said.starts_with("color_range:").then(|| word("color_range:")).flatten() {
                if let Some((pix_fmt, size)) = first.take() {
                    let full = match range.as_str() {
                        "pc" => Some(true),
                        "tv" | "unknown" => Some(false),
                        _ => None,
                    };
                    let _ = give.send(Passed { pix_fmt, size, full });
                }
            }
        }
    });
    passed
}

/// The output of a program, for which nobody waits longer than so long, or
/// once `stop` says so. `None`: it failed, or it was ended.
fn output_within(mut c: Command, input: Option<Vec<u8>>, longest: Duration, stop: &AtomicBool) -> Option<Vec<u8>> {
    c.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = spawn(c).ok()?;
    let (stdin, mut stdout) = (child.stdin.take(), child.stdout.take()?);
    let (give, made) = channel();
    let begun = std::thread::Builder::new().spawn(move || {
        // It reads all of it before it writes any. One that ends early is found out by what it gave.
        if let Some((mut stdin, input)) = stdin.zip(input) {
            let _ = stdin.write_all(&input);
        }
        let mut out = Vec::new();
        let _ = give.send(stdout.read_to_end(&mut out).is_ok().then_some(out));
    });
    let until = std::time::Instant::now() + longest;
    let out = loop {
        match made.recv_timeout(Duration::from_millis(20)) {
            Ok(out) => break out,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) if begun.is_ok() && !stop.load(Ordering::SeqCst) && std::time::Instant::now() < until => {}
            _ => break None,
        }
    };
    // It has given all it has: what is left is to end.
    while out.is_some() && !stop.load(Ordering::SeqCst) && std::time::Instant::now() < until {
        match child.try_wait() {
            Ok(None) => std::thread::sleep(Duration::from_millis(2)),
            Ok(Some(status)) => return out.filter(|_| status.success()),
            Err(_) => break,
        }
    }
    end(&mut child);
    None
}

/// The longest one program is waited for that is asked about a file or a form.
const ASKED: Duration = Duration::from_secs(10);

/// What a file's first frame says of its form and its colours. The words are
/// FFmpeg's; one it does not say is not there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
struct Says {
    pix_fmt: String,
    range: Option<String>,
    space: Option<String>,
    primaries: Option<String>,
    transfer: Option<String>,
    /// Where the samples of colour lie among those of brightness.
    location: Option<String>,
}

/// The form of the frames of `file`, when the engine can make RGB8 of it as
/// the scaler would. `said` is what the file says of its matrix, and
/// `width` x `height` the size it is known by. It decodes the first frame that shows.
fn form(file: &Path, width: u32, height: u32, said: Option<&str>, stop: &AtomicBool) -> Option<(Kind, Says)> {
    let matrix = read_as(height, said)?;
    let first = |packets: usize| {
        let c = ffprobe(&["-select_streams", "v:0", "-read_intervals", &format!("%+#{packets}"), "-show_entries", "frame=width,height,pix_fmt,color_range,color_space,color_primaries,color_transfer,chroma_location", "-of", "json"], file);
        let mut shown: Value = serde_json::from_slice(&output_within(c, None, ASKED, stop)?).ok()?;
        shown["frames"].as_array_mut().filter(|frames| !frames.is_empty()).map(|frames| frames.swap_remove(0))
    };
    // A file cut without encoding it again begins with packets that are not shown, up to a whole
    // group of frames. They say so themselves, which is known without decoding them.
    let hidden = || {
        let c = ffprobe(&["-select_streams", "v:0", "-read_intervals", "%+#1000", "-show_entries", "packet=flags", "-of", "csv=p=0"], file);
        String::from_utf8(output_within(c, None, ASKED, stop)?).ok()?.lines().position(|flags| !flags.contains('D'))
    };
    let frame = match first(1) {
        Some(frame) => frame,
        None => first(hidden().filter(|n| *n > 0)? + 1)?,
    };
    if (frame["width"].as_u64()?, frame["height"].as_u64()?) != (width as u64, height as u64) {
        return None;
    }
    let word = |key: &str| frame[key].as_str().filter(|w| !["unknown", "unspecified"].contains(w)).map(String::from);
    let says = Says { pix_fmt: word("pix_fmt")?, range: word("color_range"), space: word("color_space"), primaries: word("color_primaries"), transfer: word("color_transfer"), location: word("chroma_location") };
    Some((Kind::of(&says.pix_fmt, matrix, says.range.as_deref() == Some("pc"))?, says))
}

/// Whether the FFmpeg in use makes of frames that are `kind`, and say `says`,
/// what [`Shape::rgb`] does: it is given a trial frame to convert. Versions
/// may differ, and the engine runs with the one it finds.
fn scales_alike(kind: Kind, says: &Says, stop: &AtomicBool) -> bool {
    let shape = Shape::new(kind, 162, 91);
    let frame = shape.trial();
    let mut c = ffmpeg();
    for (option, word) in [("-color_range", &says.range), ("-colorspace", &says.space), ("-color_primaries", &says.primaries), ("-color_trc", &says.transfer), ("-chroma_sample_location", &says.location)] {
        word.iter().for_each(|word| _ = c.args([option, word]));
    }
    c.args(["-f", "rawvideo", "-pix_fmt", &says.pix_fmt, "-s", "162x91", "-protocol_whitelist", "pipe,fd", "-i", "-", "-vf", &to_rgb(Some(kind.matrix()), false), "-f", "rawvideo", "-"]);
    let want = shape.rgb(&frame);
    output_within(c, Some(frame), ASKED, stop).is_some_and(|made| made == want)
}

/// One file to be read as its decoder gives it, if it can be.
pub struct Askable {
    /// The hash of the media it holds, under which the answer is asked for.
    pub media: String,
    pub file: PathBuf,
    pub width: u32,
    pub height: u32,
    /// What the file says of its colours ([`Index::matrix`]).
    pub matrix: Option<String>,
}

/// Which files can be read as their decoders give them. Asked on threads of
/// their own while a render gets under way, and kept.
#[derive(Clone, Default)]
pub struct Forms(Arc<(Mutex<Answers>, std::sync::Condvar)>);

#[derive(Default)]
struct Answers {
    /// By media. `None` while it is being asked.
    files: HashMap<String, Option<Option<Arc<Shape>>>>,
    /// What FFmpeg does with each form. `None` likewise.
    kinds: HashMap<(Kind, Says), Option<bool>>,
    /// How often a decoder went over to RGB8 on its way.
    refused: u64,
    /// One of each, for all files that have it.
    shapes: HashMap<(Kind, u32, u32), Arc<Shape>>,
}

/// Files being asked. When it is let go, whoever wanted to know is done with
/// them: no other is opened, and the programs that read one are ended.
pub struct Asking {
    forms: Forms,
    files: Arc<Mutex<Vec<Askable>>>,
    /// All of them, by media.
    media: Vec<String>,
    stop: Arc<AtomicBool>,
}

impl Drop for Asking {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        held(&self.files).clear();
        // Those without an answer are as if never asked, also the one a program is still at:
        // whoever asks next asks anew.
        let mut known = held(&self.forms.0 .0);
        for media in &self.media {
            if matches!(known.files.get(media), Some(None)) {
                known.files.remove(media);
            }
        }
        drop(known);
        self.forms.0 .1.notify_all();
    }
}

impl Forms {
    /// Ask those of `files` that were not asked before, and return at once.
    pub fn ask(&self, mut files: Vec<Askable>) -> Asking {
        {
            let mut known = held(&self.0 .0);
            files.retain(|f| !known.files.contains_key(&f.media));
            files.iter().for_each(|f| _ = known.files.insert(f.media.clone(), None));
        }
        let hands = files.len().min(side_by_side());
        let media = files.iter().map(|f| f.media.clone()).collect();
        // The first is asked first: it is shown first.
        files.reverse();
        let (files, stop) = (Arc::new(Mutex::new(files)), Arc::<AtomicBool>::default());
        for _ in 0..hands {
            let (own, files, stop) = (self.clone(), files.clone(), stop.clone());
            // Without a thread there is no answer, and FFmpeg goes on converting.
            let _ = std::thread::Builder::new().name("tomada-forms".into()).spawn(move || loop {
                let Some(f) = held(&files).pop() else { break };
                let clock = crate::timing::start();
                let kind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| form(&f.file, f.width, f.height, f.matrix.as_deref(), &stop).filter(|(kind, says)| own.alike(*kind, says, &stop))));
                crate::timing::add("beside: ask a file for its form", clock);
                let mut known = held(&own.0 .0);
                match kind.unwrap_or_default() {
                    // Ended before it could say. By now another may be asking.
                    None if stop.load(Ordering::SeqCst) => {}
                    kind => {
                        let shape = kind.map(|(kind, _)| known.shapes.entry((kind, f.width, f.height)).or_insert_with(|| Arc::new(Shape::new(kind, f.width, f.height))).clone());
                        known.files.insert(f.media, Some(shape));
                    }
                }
                own.0 .1.notify_all();
            });
        }
        Asking { forms: self.clone(), files, media, stop }
    }

    /// [`scales_alike`], each once.
    fn alike(&self, kind: Kind, says: &Says, stop: &AtomicBool) -> bool {
        let key = (kind, says.clone());
        let mut known = held(&self.0 .0);
        loop {
            match known.kinds.get(&key) {
                Some(Some(alike)) => return *alike,
                // Another thread is at it, and answers or gives up.
                Some(None) if !stop.load(Ordering::SeqCst) => known = self.0 .1.wait_timeout(known, Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner()).0,
                Some(None) => return false,
                None => break,
            }
        }
        known.kinds.insert(key.clone(), None);
        drop(known);
        let alike = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| scales_alike(kind, says, stop))).unwrap_or(false);
        let ended = !alike && stop.load(Ordering::SeqCst);
        if !alike && !ended {
            eprintln!("[tomada] FFmpeg goes on converting {}: a trial frame did not come back in the expected colours", kind.pix_fmt());
        }
        let mut known = held(&self.0 .0);
        match ended {
            true => _ = known.kinds.remove(&key),
            false => _ = known.kinds.insert(key, Some(alike)),
        }
        self.0 .1.notify_all();
        alike
    }

    /// The form of the frames of `media`; within it `None` when they are to be
    /// read as RGB8. `None`: `within` this time there is no answer.
    pub fn of(&self, media: &str, within: Duration) -> Option<Option<Arc<Shape>>> {
        let known = held(&self.0 .0);
        let (known, _) = self.0 .1.wait_timeout_while(known, within, |known| matches!(known.files.get(media), Some(None))).unwrap_or_else(|e| e.into_inner());
        known.files.get(media).cloned().unwrap_or(Some(None))
    }

    /// Read `media` as RGB8 from now on: its form changes on the way.
    pub fn refuse(&self, media: &str) {
        let mut known = held(&self.0 .0);
        known.files.insert(media.to_string(), Some(None));
        known.refused += 1;
    }

    /// How often that was. For tests.
    pub fn refused(&self) -> u64 {
        held(&self.0 .0).refused
    }
}

/// The matrix, in the scaler's words, that a picture of `height` lines is read
/// with when its file says `said` ([`Index::matrix`]). What the file says is
/// passed on rather than left to the decoded frames: FFmpeg's VP8 decoder
/// calls every frame BT.601. A file that does not say is taken as Chromium
/// and Firefox take it. `None`: no YUV, or a matrix only the frames can name.
fn read_as(height: u32, said: Option<&str>) -> Option<&'static str> {
    match said? {
        "unknown" if height >= HD => Some("bt709"),
        "unknown" | "smpte170m" | "bt470bg" => Some("bt601"),
        "bt709" => Some("bt709"),
        "fcc" => Some("fcc"),
        "smpte240m" => Some("smpte240m"),
        "bt2020nc" => Some("bt2020"),
        _ => None,
    }
}

/// Have the input that comes next read by a decoder that gives its
/// transparency, when that is wanted of a video of codec `clear`: FFmpeg's own
/// decoders of these two leave it out.
fn keep_clear(c: &mut Command, clear: Option<&str>) {
    match clear {
        Some("vp9") => _ = c.args(["-c:v", "libvpx-vp9"]),
        Some("vp8") => _ = c.args(["-c:v", "libvpx"]),
        _ => {}
    }
}

/// Bytes to a pixel of the frames a decoder gives.
fn bytes_of(clear: bool) -> usize {
    if clear { 4 } else { 3 }
}

/// From this many lines on, a video that does not say is BT.709; below, BT.601.
pub const HD: u32 = 720;

fn err(msg: impl Into<String>) -> Error {
    Error::new(Code::Media, msg)
}

fn program(var: &str, default: &str) -> std::ffi::OsString {
    std::env::var_os(var).filter(|v| !v.is_empty()).unwrap_or_else(|| default.into())
}

fn ffmpeg() -> Command {
    let mut c = Command::new(program("TOMADA_FFMPEG", "ffmpeg"));
    c.args(["-hide_banner", "-nostdin", "-v", "error"]);
    c
}

fn spawn(c: Command) -> Result<Child> {
    spawn_at(c, false)
}

/// [`spawn`], below normal priority with `aside`: for work nobody waits for.
fn spawn_at(mut c: Command, aside: bool) -> Result<Child> {
    // A desktop app has no console. Without this, Windows opens a console
    // window for every decoder the engine starts.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x4000;
        c.creation_flags(CREATE_NO_WINDOW | if aside { BELOW_NORMAL_PRIORITY_CLASS } else { 0 });
    }
    crate::together::with_engine(&mut c);
    let name = c.get_program().to_string_lossy().into_owned();
    // Who started the engine can know a better way (npm/tomada/lib/serve.js).
    let help = || std::env::var("TOMADA_FFMPEG_HELP").unwrap_or_else(|_| "If `npx tomada setup` connected this server, ask the person to run it again (with --print, if the entry was printed) in a terminal of their own, outside this project's folder. Don't run it here, because npx takes settings and programs from the project's folder. Otherwise install FFmpeg, or name it with TOMADA_FFMPEG and TOMADA_FFPROBE".into());
    let child = c.spawn().map_err(|e| if crate::memory::refused(&e) { crate::memory::error("FFmpeg could not be started.") } else { err(format!("cannot run {name:?}: {e}. {}", help())) })?;
    // Elsewhere right after it began: the threads it starts from then on have it too.
    #[cfg(unix)]
    if aside {
        // SAFETY: about a child that is not waited for yet, so the number is still its own.
        unsafe { libc::setpriority(libc::PRIO_PROCESS as _, child.id() as _, 10) };
    }
    Ok(child)
}

/// Run to completion and return stdout, or the program's own error text.
fn output(c: Command, what: &str) -> Result<Vec<u8>> {
    output_of(c, what, None)
}

/// [`output`] of a command that reads `file`, which an error then names.
fn output_of(mut c: Command, what: &str, file: Option<&Path>) -> Result<Vec<u8>> {
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let out = spawn(c)?.wait_with_output().map_err(|e| err(format!("{what}: {e}")))?;
    if !out.status.success() {
        return Err(failed(what, file, &out.status, &out.stderr));
    }
    Ok(out.stdout)
}

/// Run to completion, asked again and again whether it may go on. When not, it is ended, and that is the answer.
fn watched(mut c: Command, what: &str, go_on: &dyn Fn() -> Result<()>) -> Result<()> {
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut child = spawn(c)?;
    // Read meanwhile, or it would wait with much to say.
    let mut stderr = child.stderr.take().expect("it is piped");
    let said = std::thread::spawn(move || {
        let mut said = Vec::new();
        let _ = stderr.read_to_end(&mut said);
        said
    });
    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {}
            Err(e) => break Err(err(format!("{what}: {e}"))),
        }
        if let Err(e) = go_on() {
            break Err(e);
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    };
    let _ = child.kill();
    let _ = child.wait();
    let said = said.join().unwrap_or_default();
    let status = ended?;
    if !status.success() {
        return Err(encoding_error(&String::from_utf8_lossy(&said), &status));
    }
    Ok(())
}

/// Names the decoder: a hash of everything `ffmpeg -version` prints, which
/// covers its version, its libraries and how it was built. Decoded frames
/// kept for later are only reused by the same decoder.
pub fn identity() -> Result<String> {
    Ok(crate::state::sha256_hex(&version_of("TOMADA_FFMPEG", "ffmpeg")?))
}

/// All that `-version` prints. An error when the program doesn't start.
fn version_of(var: &str, name: &str) -> Result<Vec<u8>> {
    let mut c = Command::new(program(var, name));
    c.arg("-version");
    output(c, &format!("{name} -version"))
}

/// Whether FFmpeg and FFprobe start. For work that needs them only at its end, before it begins.
pub(crate) fn at_hand() -> Result<()> {
    version_of("TOMADA_FFMPEG", "ffmpeg")?;
    version_of("TOMADA_FFPROBE", "ffprobe")?;
    Ok(())
}

/// The decoder program as a file: where it is, how large and when it was last
/// written. `None` when it cannot be found by name alone. Cheap, and enough to
/// tell that the program has not been replaced since its identity was read.
pub fn stamp() -> Option<String> {
    let name = program("TOMADA_FFMPEG", "ffmpeg");
    let file = if Path::new(&name).components().count() > 1 {
        std::path::PathBuf::from(&name)
    } else {
        // On Windows the program is found under its name with `.exe`.
        let mut ending = name.clone();
        ending.push(std::env::consts::EXE_SUFFIX);
        let names = [name, ending];
        std::env::split_paths(&std::env::var_os("PATH")?).flat_map(|dir| names.iter().map(move |n| dir.join(n)).collect::<Vec<_>>()).find(|file| file.is_file())?
    };
    let file = std::fs::canonicalize(file).ok()?;
    let meta = std::fs::metadata(&file).ok()?;
    let written = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some(format!("{}\n{}\n{written}", file.display(), meta.len()))
}

/// What the timeline needs to pick a source frame: every video frame's
/// presentation timestamp, in units of `time_base` seconds, in display order.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Index {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_base: Option<Time>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pts: Vec<i64>,
    /// The matrix the file says its colours were made with, in FFmpeg's
    /// words; `unknown` when it does not say. Absent: not looked at, as in a
    /// project from before this was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matrix: Option<String>,
}

/// Whether how `video` is read turns on what its file says of its matrix.
/// Below [`HD`] lines the decoded frames tell as much, except of VP8.
pub fn asks_matrix(video: &VideoInfo) -> bool {
    video.still.is_none() && (video.height >= HD || video.codec == "vp8")
}

/// What files say of their videos' matrices, for indexes made before that
/// was kept, in the order given and several at once.
pub fn matrices(files: &[PathBuf]) -> Result<Vec<String>> {
    let (next, said) = (std::sync::atomic::AtomicUsize::new(0), std::sync::Mutex::new(Vec::new()));
    std::thread::scope(|scope| {
        for _ in 0..files.len().min(side_by_side()) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(file) = files.get(i) else { break };
                let one = matrix(file);
                said.lock().unwrap_or_else(|e| e.into_inner()).push((i, one));
            });
        }
    });
    let mut said = said.into_inner().unwrap_or_else(|e| e.into_inner());
    said.sort_by_key(|(i, _)| *i);
    said.into_iter().map(|(_, one)| one).collect()
}

fn matrix(file: &Path) -> Result<String> {
    let c = ffprobe(&["-select_streams", "v:0", "-show_entries", "stream=color_space", "-of", "json"], file);
    let said: Value = serde_json::from_slice(&output_of(c, "reading", Some(file))?).map_err(|e| err(format!("ffprobe output is unreadable: {e}")))?;
    Ok(matrix_of(&said["streams"][0]))
}

fn matrix_of(stream: &Value) -> String {
    stream["color_space"].as_str().unwrap_or("unknown").to_string()
}

impl Index {
    /// The frame on screen at source time `s`: the last one whose timestamp
    /// is not after `s`. Before the first frame, the first.
    pub fn frame_at(&self, s: Time) -> Result<i64> {
        let tb = self.time_base.ok_or_else(|| Error::new(Code::Corrupt, "media index has no video time base"))?;
        let ticks = s.over(tb)?.floor();
        Ok(self.pts.partition_point(|p| *p <= ticks).max(1) as i64 - 1)
    }

    /// The frame on screen just before source time `s`: what a clip that goes
    /// backwards comes to there. At or before the first frame, the first.
    pub fn frame_before(&self, s: Time) -> Result<i64> {
        let tb = self.time_base.ok_or_else(|| Error::new(Code::Corrupt, "media index has no video time base"))?;
        let ticks = s.over(tb)?.ceil();
        Ok(self.pts.partition_point(|p| *p < ticks).max(1) as i64 - 1)
    }

    /// The first and last frame on screen from `start` to `end`, exclusive.
    pub fn shown(&self, start: Time, end: Time) -> Result<(i64, i64)> {
        let (first, last) = (self.frame_at(start)?, self.frame_at(end)?);
        Ok((first, if last > first && self.time_of(last)? >= end { last - 1 } else { last }))
    }

    /// The source time of a frame, by its own timestamp.
    pub fn time_of(&self, frame: i64) -> Result<Time> {
        let tb = self.time_base.ok_or_else(|| Error::new(Code::Corrupt, "media index has no video time base"))?;
        let pts = usize::try_from(frame).ok().and_then(|i| self.pts.get(i)).ok_or_else(|| Error::new(Code::Corrupt, format!("media index has no frame {frame}")))?;
        Time::int(*pts).times(tb)
    }

    /// The frame whose timestamp is nearest to source time `s`, the earlier of two as near.
    pub fn frame_near(&self, s: Time) -> Result<i64> {
        let i = self.frame_at(s)?;
        if i + 1 >= self.pts.len() as i64 {
            return Ok(i);
        }
        let (before, after) = (s.minus(self.time_of(i)?)?, self.time_of(i + 1)?.minus(s)?);
        Ok(if after < before { i + 1 } else { i })
    }
}

fn rational(v: &Value) -> Option<Time> {
    Time::parse(&v.as_str()?.replace(':', "/"))
}

/// Codecs whose every packet the decoder turns into exactly one frame, with
/// the packet's own timestamp, so the video's frame times can be read from
/// its packets without decoding a picture. A codec not listed here, such as
/// VP8 with its hidden frames or MPEG-4 Part 2 with packed B-frames, is
/// decoded to list its frames.
const ONE_FRAME_PER_PACKET: &[&str] = &["h264", "hevc", "prores", "ffv1", "mjpeg", "dnxhd", "png", "qtrle"];

/// Every video frame's timestamp in display order, by decoding the whole
/// stream: what the decoder gives is what is listed. Slow: as long as
/// decoding every picture.
#[doc(hidden)]
pub fn frame_times(file: &Path) -> Result<Vec<i64>> {
    let c = ffprobe(&["-select_streams", "v:0", "-show_entries", "frame=best_effort_timestamp", "-of", "csv=p=0"], file);
    let listing = String::from_utf8_lossy(&output_of(c, "reading", Some(file))?).into_owned();
    let mut pts = Vec::new();
    for line in listing.lines().map(|l| l.trim().trim_end_matches(',')).filter(|l| !l.is_empty()) {
        pts.push(line.parse::<i64>().map_err(|_| err(format!("video frame {} has no timestamp", pts.len())))?);
    }
    Ok(pts)
}

/// Ask on a thread of its own which key frame a decoder of `file` starts from to get to `frame`, without
/// decoding or reading the whole file. None when that cannot be told, or `frame` is the first.
pub fn key_before(file: &Path, index: &Index, frame: i64) -> Option<Receiver<Option<i64>>> {
    let (at, file) = (index.seek(frame, frame)?.at, file.to_path_buf());
    let (give, answer) = channel();
    std::thread::Builder::new().name("tomada-key-frame".into()).spawn(move || give.send(key_time(&file, &at))).ok()?;
    Some(answer)
}

/// The time of the packet a seek to `at` arrives at.
fn key_time(file: &Path, at: &str) -> Option<i64> {
    let c = ffprobe(&["-select_streams", "v:0", "-read_intervals", &format!("{at}%+#1"), "-show_entries", "packet=pts", "-of", "csv=p=0"], file);
    let said = output_of(c, "reading", Some(file)).ok()?;
    String::from_utf8_lossy(&said).lines().next()?.trim().trim_end_matches(',').parse().ok()
}

/// Every video frame's timestamp in display order, read from the packets
/// the container holds, without decoding: the timestamps of the packets
/// not marked to be discarded, sorted. `None` when that cannot be trusted
/// to equal [`frame_times`]: a packet without a timestamp, two with the
/// same one, or none at all. A demux pass: about a second for ten minutes of 720p.
#[doc(hidden)]
pub fn packet_times(file: &Path) -> Result<Option<Vec<i64>>> {
    let c = ffprobe(&["-select_streams", "v:0", "-show_entries", "packet=pts,flags", "-of", "csv=p=0"], file);
    let listing = String::from_utf8_lossy(&output_of(c, "reading", Some(file))?).into_owned();
    let mut pts = Vec::new();
    for line in listing.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (time, flags) = line.split_once(',').unwrap_or((line, ""));
        if flags.contains('D') {
            continue;
        }
        match time.parse::<i64>() {
            Ok(t) => pts.push(t),
            Err(_) => return Ok(None),
        }
    }
    pts.sort_unstable();
    if pts.is_empty() || pts.windows(2).any(|w| w[1] == w[0]) {
        return Ok(None);
    }
    Ok(Some(pts))
}

/// An audio stream's sample rate, channels and start time, as ffprobe
/// lists them, or why they cannot be used.
fn audio_fields(s: &Value) -> Result<(u32, u32, Time)> {
    let sample_rate = s["sample_rate"].as_str().and_then(|r| r.parse::<u32>().ok()).filter(|r| *r > 0).ok_or_else(|| err("the audio stream has no sample rate"))?;
    let channels = s["channels"].as_u64().filter(|c| *c > 0 && *c <= u32::MAX as u64).ok_or_else(|| err("the audio stream has no channels"))? as u32;
    let start = match (s["start_pts"].as_i64(), rational(&s["time_base"])) {
        (Some(pts), Some(tb)) => Time::int(pts).times(tb).map_err(|_| err("the audio stream's start time is out of range"))?,
        _ => Time::ZERO,
    };
    Ok((sample_rate, channels, start))
}

/// The decode counting a probe's sound samples, stopped and waited for
/// when dropped before [`Counting::finish`] takes its count.
struct Counting {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    handle: Option<std::thread::JoinHandle<Result<u64>>>,
}

impl Counting {
    /// The count, waiting for it. `None` when none was started.
    fn finish(&mut self) -> Option<Result<u64>> {
        let handle = self.handle.take()?;
        Some(handle.join().unwrap_or_else(|_| Err(err("counting audio samples failed"))))
    }
}

impl Drop for Counting {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            let _ = handle.join();
        }
    }
}

/// Name `file` as the input of a command that reads it as a picture of the
/// kind found in it, and as nothing else.
fn still_input(c: &mut Command, file: &Path, demuxer: &str) {
    c.args(["-max_pixels", "64000000", "-f", demuxer, "-protocol_whitelist", "file", "-i"]).arg(file);
}

/// What ffprobe says of a picture file's one stream.
pub(crate) fn still_stream(file: &Path, demuxer: &str) -> Result<Value> {
    let mut c = Command::new(program("TOMADA_FFPROBE", "ffprobe"));
    c.args(["-v", "error", "-show_streams", "-of", "json"]);
    still_input(&mut c, file, demuxer);
    let said: Value = serde_json::from_slice(&output_of(c, "reading", Some(file))?).map_err(|e| err(format!("ffprobe output is unreadable: {e}")))?;
    let first = said["streams"].as_array().and_then(|s| s.first()).cloned();
    first.ok_or_else(|| err(format!("{:?} holds no picture", file.file_name().unwrap_or_default().to_string_lossy())))
}

/// A picture file's rows from the top as they lie in it, RGBA8 with straight alpha.
pub(crate) fn still_rows(file: &Path, demuxer: &str, width: usize, height: usize, mut each: impl FnMut(usize, &[u8])) -> Result<()> {
    let mut c = ffmpeg();
    // One cut off half-way is refused, not filled up with grey.
    c.args(["-noautorotate", "-xerror", "-err_detect", "explode"]);
    still_input(&mut c, file, demuxer);
    // JPEG and WebP are BT.601 at every size. RGB is passed as it is.
    c.args(["-map", "0:v:0", "-vf", "scale=in_color_matrix=bt601:flags=accurate_rnd+full_chroma_int+bitexact,format=rgba", "-frames:v", "1", "-f", "rawvideo", "-"]);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = spawn(c)?;
    let mut stdout = std::io::BufReader::with_capacity(1 << 20, child.stdout.take().unwrap());
    let mut row = vec![0u8; width * 4];
    let read = (0..height).try_for_each(|y| stdout.read_exact(&mut row).map(|_| each(y, &row)));
    if read.is_err() {
        let _ = child.kill();
    }
    // What it says at its end counts as much as what it gave.
    drop(stdout);
    let sound = child.wait().is_ok_and(|status| status.success());
    read.ok().filter(|_| sound).ok_or_else(|| err(format!("{:?} cannot be read as a picture: it is damaged, or an animation", file.file_name().unwrap_or_default().to_string_lossy())))
}

/// Whether a stream's pictures have transparency: by the format of their
/// pixels, or for WebM, whose decoder leaves it out, by its own tag.
pub(crate) fn has_alpha(s: &Value) -> bool {
    let format = s["pix_fmt"].as_str().unwrap_or("");
    let tagged = s["tags"].as_object().is_some_and(|t| t.iter().any(|(k, v)| k.eq_ignore_ascii_case("alpha_mode") && v == "1"));
    tagged || ["yuva", "rgba", "bgra", "argb", "abgr", "gbrap", "ya8", "ya16", "vuya", "ayuv"].iter().any(|with| format.starts_with(with))
}

/// Whether frames come at one rate, as exactly as the file's clock can say:
/// Matroska counts whole milliseconds, so there 30 frames a second are 33, 33
/// and 34 apart. A clock too coarse to tell a missing frame from rounding
/// counts as exact.
fn steady(pts: &[i64]) -> bool {
    let (Some(&first), Some(&last)) = (pts.first(), pts.last()) else { return true };
    let (span, steps) = (i128::from(last) - i128::from(first), pts.len() as i128 - 1);
    // Both ends may be rounded, by half a tick each, and so may the frame looked at.
    let slack = if span >= 4 * steps { steps } else { 0 };
    pts.iter().enumerate().all(|(i, &p)| ((i128::from(p) - i128::from(first)) * steps - span * i as i128).abs() <= slack)
}

/// Read a file's streams and index its video timestamps. The video's frame
/// times come from its packets when its codec allows (see
/// [`ONE_FRAME_PER_PACKET`]) and from decoding it otherwise; the sound is
/// decoded to count its samples, side by side with the video.
pub fn probe(file: &Path, hash: &str, name: &str, path: &str, bytes: u64) -> Result<(MediaInfo, Index)> {
    // A picture by what it holds, whatever its name says.
    if let Some(demuxer) = crate::still::demuxer(file) {
        return crate::still::probe(file, demuxer, hash, name, path, bytes);
    }
    let c = ffprobe(&["-show_streams", "-of", "json"], file);
    let streams: Value = serde_json::from_slice(&output_of(c, "reading", Some(file))?).map_err(|e| err(format!("ffprobe output is unreadable: {e}")))?;
    let streams = streams["streams"].as_array().cloned().unwrap_or_default();
    let first = |kind: &str| streams.iter().find(|s| s["codec_type"] == kind && s["disposition"]["attached_pic"] != 1);
    let text = |s: &Value, key: &str| s[key].as_str().unwrap_or("").to_string();
    let mut warnings = Vec::new();
    let mut index = Index::default();

    // The sound's fields are checked before anything is started, and its
    // samples are counted while the video is indexed. The count is stopped
    // and waited for on any early return: no decode outlives the probe.
    let fields = first("audio").map(audio_fields).transpose()?;
    let mut counting = Counting { stop: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)), handle: None };
    if let Some((_, channels, _)) = fields {
        let (file, stop) = (file.to_path_buf(), counting.stop.clone());
        counting.handle = Some(std::thread::spawn(move || count_samples_until(&file, channels, &stop)));
    }
    let video = (|| -> Result<Option<VideoInfo>> { Ok(match first("video") {
        None => None,
        Some(s) => {
            let tb = rational(&s["time_base"]).filter(|t| t.is_positive()).ok_or_else(|| err("the video stream has no time base"))?;
            let from_packets = match ONE_FRAME_PER_PACKET.contains(&s["codec_name"].as_str().unwrap_or("")) && !packets_off() {
                true => packet_times(file)?,
                false => None,
            };
            let pts = match from_packets {
                Some(pts) => pts,
                None => frame_times(file)?,
            };
            if pts.is_empty() {
                return Err(err("the video stream has no frames"));
            }
            if pts.windows(2).any(|w| w[1] <= w[0]) {
                return Err(err("video timestamps do not increase from frame to frame; this file is not supported"));
            }
            let nominal = [&s["r_frame_rate"], &s["avg_frame_rate"]].into_iter().filter_map(rational).find(|r| r.is_positive());
            // The last frame lasts as long as the one before it, or one nominal frame.
            let last = match (pts.len(), nominal) {
                (n, _) if n > 1 => pts[n - 1] - pts[n - 2],
                (_, Some(rate)) => Time::int(1).over(rate)?.over(tb)?.ceil().max(1),
                _ => 1,
            };
            let ticks = |t: i64| Time::int(t).times(tb);
            let size = |key: &str| s[key].as_u64().filter(|v| (1..=8192).contains(v)).map(|v| v as u32).ok_or_else(|| err(format!("video {key} is outside 1..8192")));
            let rotated = s["side_data_list"].as_array().is_some_and(|l| l.iter().any(|d| d["rotation"].as_i64().unwrap_or(0) != 0));
            if rotated {
                warnings.push("the file carries a rotation tag, which is ignored: frames are used as stored".to_string());
            }
            if s["sample_aspect_ratio"].as_str().is_some_and(|a| a != "1:1" && a != "0:1") {
                warnings.push("pixels are not square; the stored pixel grid is used as is".to_string());
            }
            let nominal = nominal.unwrap_or(Time::ZERO);
            if !steady(&pts) {
                warnings.push("frame times are irregular (variable frame rate); each frame is shown from its own timestamp".to_string());
            }
            let info = VideoInfo {
                width: size("width")?,
                height: size("height")?,
                frames: pts.len() as u64,
                frame_rate: nominal,
                codec: text(s, "codec_name"),
                start: ticks(pts[0])?,
                end: ticks(pts[pts.len() - 1] + last)?,
                still: None,
                clear: Some(has_alpha(s)),
            };
            index = Index { time_base: Some(tb), pts, matrix: Some(matrix_of(s)) };
            Some(info)
        }
    }) })();
    let video = video?;

    let audio = match (first("audio"), fields) {
        (Some(s), Some((sample_rate, channels, start))) => {
            let samples = counting.finish().unwrap_or_else(|| count_samples(file, channels))?;
            Some(AudioInfo { sample_rate, channels, samples, codec: text(s, "codec_name"), start, end: start.plus(Time::new(samples as i64, sample_rate as i64).unwrap())? })
        }
        _ => None,
    };
    if video.is_none() && audio.is_none() {
        return Err(err("the file has no video or audio stream"));
    }
    Ok((MediaInfo { hash: hash.to_string(), name: name.to_string(), path: path.to_string(), bytes, video, audio, warnings }, index))
}

fn audio_command(file: &Path, filter: Option<String>) -> Command {
    let mut c = ffmpeg();
    input(&mut c, file);
    c.args(["-map", "0:a:0"]);
    if let Some(filter) = filter {
        c.args(["-af", &filter]);
    }
    c.args(["-f", "f32le", "-"]);
    c
}

/// `TOMADA_INDEX=decode` lists every video's frames by decoding it, as
/// before packets were read. For comparing the two.
fn packets_off() -> bool {
    std::env::var("TOMADA_INDEX").is_ok_and(|v| v == "decode")
}

fn count_samples(file: &Path, channels: u32) -> Result<u64> {
    count_samples_until(file, channels, &std::sync::atomic::AtomicBool::new(false))
}

/// FFmpeg's messages, read aside so a chatty decoder cannot stall on a full pipe.
fn messages(child: &mut Child) -> std::thread::JoinHandle<Vec<u8>> {
    let mut stderr = child.stderr.take().unwrap();
    std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stderr.read_to_end(&mut text);
        text
    })
}

/// [`count_samples`] that stops, ending its FFmpeg process, once `stop` is set.
fn count_samples_until(file: &Path, channels: u32, stop: &std::sync::atomic::AtomicBool) -> Result<u64> {
    count_from(audio_command(file, None), file, channels, stop)
}

fn count_from(mut c: Command, file: &Path, channels: u32, stop: &std::sync::atomic::AtomicBool) -> Result<u64> {
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = spawn(c)?;
    let mut stdout = child.stdout.take().unwrap();
    let errors = messages(&mut child);
    let (mut total, mut buf) = (0u64, vec![0u8; 1 << 16]);
    loop {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err("counting audio samples was stopped"));
        }
        match stdout.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => total += n as u64,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(err(format!("decoding audio: {e}")));
            }
        }
    }
    let status = child.wait().map_err(|e| err(format!("decoding audio: {e}")))?;
    let text = errors.join().unwrap_or_default();
    if !status.success() {
        return Err(failed("decoding audio of", Some(file), &status, &text));
    }
    Ok(total / (4 * channels as u64))
}

/// Decode a file's whole sound once, at its own rate and with all its
/// channels, handing `each` interleaved floats as they come: whole samples,
/// in order from the first. `each` may stop the decode by failing; the
/// FFmpeg process is then ended and its error returned.
pub fn stream_audio(file: &Path, channels: u32, mut each: impl FnMut(&[f32]) -> Result<()>) -> Result<()> {
    let mut c = audio_command(file, None);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = spawn(c)?;
    let mut stdout = child.stdout.take().unwrap();
    let errors = messages(&mut child);
    let per = channels.max(1) as usize * 4;
    let mut buf = vec![0u8; per * 16384];
    let mut floats = Vec::with_capacity(buf.len() / 4);
    let fed = loop {
        let n = match read_full(&mut stdout, &mut buf) {
            Ok(n) => n,
            Err(e) => break Err(err(format!("decoding audio: {e}"))),
        };
        floats.clear();
        floats.extend(buf[..n / per * per].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])));
        if let Err(e) = each(&floats) {
            break Err(e);
        }
        if n < buf.len() {
            break Ok(());
        }
    };
    if fed.is_err() {
        let _ = child.kill();
    }
    drop(stdout);
    let status = child.wait().map_err(|e| err(format!("decoding audio: {e}")));
    let text = errors.join().unwrap_or_default();
    fed?;
    let status = status?;
    if !status.success() {
        return Err(failed("decoding audio of", Some(file), &status, &text));
    }
    Ok(())
}

/// Decode source samples `first .. end` (per channel, zero-based, in decode
/// order) to interleaved stereo floats. Mono is copied to both channels.
/// Samples before the start and past the end of the stream are silence.
pub fn decode_audio(file: &Path, channels: u32, first: i64, end: i64) -> Result<Vec<f32>> {
    if first < 0 {
        let mut out = vec![0.0; (end.min(0) - first).max(0) as usize * 2];
        if end > 0 {
            out.extend(decode_audio(file, channels, 0, end)?);
        }
        return Ok(out);
    }
    let want = (end - first).max(0) as usize;
    let bytes = output_of(audio_command(file, Some(format!("atrim=start_sample={first}:end_sample={end}"))), "decoding audio of", Some(file))?;
    let mut out = to_stereo(&bytes, channels);
    // Past the end of the stream is silence.
    out.resize(want * 2, 0.0);
    Ok(out)
}

/// How much just-read sound a [`SoundReader`] keeps, in samples per channel,
/// so a request that starts a little before where the last one ended (a
/// resampler's halo, a window that overlaps the last) still reads on. That of
/// a hundred times the speed, from 192 kHz to 48, is 51,200 long.
const SOUND_TAIL: usize = 65536;

/// An FFmpeg process decoding a file's sound from the start, as
/// [`decode_audio`] does, left waiting part-way through: a request for
/// samples further on reads on from it instead of decoding everything
/// before them again. The samples are the same either way, since both count
/// every sample the decoder gives from the start of the stream.
///
/// A compressed stream cannot be entered part-way with the same samples:
/// AAC's noise substitution, for one, draws on a generator whose state
/// depends on everything decoded before. So a read deep into a file costs a
/// decode from the start once, and reading on from there costs only what is new.
pub struct SoundReader {
    child: Child,
    stdout: ChildStdout,
    file: PathBuf,
    channels: u32,
    /// The next sample the decoder gives.
    at: i64,
    /// Interleaved stereo of the samples just before `at`, at most [`SOUND_TAIL`].
    tail: Vec<f32>,
    /// For a decoder started by a seek: how many samples the stream has, so
    /// a seek that lands past the end is an error and not silence.
    samples: Option<i64>,
}

impl SoundReader {
    /// A decoder whose first sample is `first`, at least 0.
    pub fn open(file: &Path, channels: u32, first: i64) -> Result<SoundReader> {
        let mut c = ffmpeg();
        long_input(&mut c, file);
        c.args(["-map", "0:a:0", "-af", &format!("atrim=start_sample={}", first.max(0)), "-f", "f32le", "-"]);
        c.stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = spawn(c)?;
        let stdout = child.stdout.take().unwrap();
        Ok(SoundReader { child, stdout, file: file.to_path_buf(), channels, at: first.max(0), tail: Vec::new(), samples: None })
    }

    /// The file it decodes.
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// The next sample it gives.
    pub fn at(&self) -> i64 {
        self.at
    }

    /// A decoder whose first sample is `first`, started by seeking to
    /// `preroll` seconds before it rather than decoding from the start of
    /// the file. `offset` is the stream's first sample in its own timestamps
    /// (its start time times the sample rate), so sample `n` is the one
    /// stamped `offset + n`. The decoder settles during the preroll, which
    /// is dropped.
    ///
    /// For PCM, FLAC and MP3 the samples are those of a decode from the
    /// start. For AAC they are too, except where the encoder substituted
    /// noise for a band: the noise drawn there differs, because its
    /// generator depends on everything decoded before.
    pub fn open_seek(file: &Path, channels: u32, first: i64, offset: i64, rate: u32, samples: i64, preroll: f64) -> Result<SoundReader> {
        let at = (offset + first) as f64 / rate as f64 - preroll;
        if at <= 0.0 {
            return SoundReader::open(file, channels, first);
        }
        let mut c = ffmpeg();
        // Timestamps as the file has them, so the trim below counts from the stream's own first sample.
        c.args(["-ss", &format!("{at:.6}"), "-copyts"]);
        long_input(&mut c, file);
        c.args(["-map", "0:a:0", "-af", &format!("atrim=start_pts={}", offset + first), "-f", "f32le", "-"]);
        c.stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = spawn(c)?;
        let stdout = child.stdout.take().unwrap();
        Ok(SoundReader { child, stdout, file: file.to_path_buf(), channels, at: first, tail: Vec::new(), samples: Some(samples) })
    }

    /// True when samples from `first` on can be read from here: they lie
    /// ahead, or in the tail just read.
    pub fn serves(&self, first: i64) -> bool {
        first >= self.at - (self.tail.len() / 2) as i64
    }

    /// Samples `first .. end` as interleaved stereo, exactly as
    /// [`decode_audio`] gives them. `first` must be [served](SoundReader::serves).
    /// Returns whether the decoder has more to give, so is worth keeping.
    pub fn read(&mut self, first: i64, end: i64) -> Result<(Vec<f32>, bool)> {
        let want = (end - first).max(0) as usize;
        let mut out = Vec::with_capacity(want * 2);
        let held = (self.tail.len() / 2) as i64;
        if first < self.at {
            let from = (first - (self.at - held)) as usize;
            let upto = ((end.min(self.at) - (self.at - held)) as usize).max(from);
            out.extend_from_slice(&self.tail[from * 2..upto * 2]);
        }
        let mut skip = (first - self.at).max(0) as usize;
        let mut more = true;
        let per = self.channels.max(1) as usize * 4;
        let mut buf = vec![0u8; per * 8192];
        let mut fresh: Vec<f32> = Vec::new();
        while out.len() < want * 2 || skip > 0 {
            let need = if skip > 0 { skip.min(8192) } else { (want - out.len() / 2).min(8192) };
            let bytes = &mut buf[..need * per];
            match read_full(&mut self.stdout, bytes) {
                Ok(n) if n == bytes.len() => {}
                Ok(n) => {
                    // The end of the stream, or a failure: FFmpeg's exit says which.
                    let status = self.child.wait().map_err(|e| err(format!("decoding audio: {e}")))?;
                    if !status.success() {
                        // Run it the plain way, for FFmpeg's own account of what went wrong.
                        decode_audio(&self.file, self.channels, first, end)?;
                        return Err(failed("decoding audio of", Some(&self.file), &status, b""));
                    }
                    more = false;
                    let got = n / per;
                    if let Some(samples) = self.samples.filter(|s| self.at + (got as i64) < *s) {
                        return Err(err(format!("a decode started by a seek ended at sample {} of {samples}", self.at + got as i64)));
                    }
                    let stereo = to_stereo(&bytes[..got * per], self.channels);
                    if skip > 0 {
                        self.remember(&stereo);
                    } else {
                        fresh.extend_from_slice(&stereo);
                        out.extend_from_slice(&stereo);
                    }
                    self.at += got as i64;
                    // Past the end of the stream is silence.
                    out.resize(want * 2, 0.0);
                    break;
                }
                Err(e) => return Err(err(format!("decoding audio: {e}"))),
            }
            let stereo = to_stereo(bytes, self.channels);
            self.at += need as i64;
            if skip > 0 {
                skip -= need;
                self.remember(&stereo);
            } else {
                fresh.extend_from_slice(&stereo);
                out.extend_from_slice(&stereo);
            }
        }
        self.remember(&fresh);
        Ok((out, more))
    }

    fn remember(&mut self, stereo: &[f32]) {
        self.tail.extend_from_slice(stereo);
        let extra = self.tail.len().saturating_sub(SOUND_TAIL * 2);
        self.tail.drain(..extra);
    }
}

impl Drop for SoundReader {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Read until `buf` is full or the stream ends; how much was read.
fn read_full(r: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// Little-endian float samples, one or two channels, to interleaved stereo:
/// mono goes to both sides. A file of more channels cannot be placed.
fn to_stereo(bytes: &[u8], channels: u32) -> Vec<f32> {
    let flat = bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    match channels {
        1 => flat.flat_map(|v| [v, v]).collect(),
        _ => {
            let mut out: Vec<f32> = flat.collect();
            out.truncate(out.len() / 2 * 2);
            out
        }
    }
}

/// Where FFmpeg may start decoding to reach a run of frames, and the
/// timestamps of the run's first and last frame, in the stream's time base.
#[derive(Clone, Debug, PartialEq)]
pub struct Seek {
    /// Seconds, as `-ss` takes them: at or just before the first frame.
    at: String,
    first_pts: i64,
    last_pts: i64,
}

impl Seek {
    /// From where this one starts to where `last` ends.
    pub fn until(&self, last: Option<&Seek>) -> Seek {
        Seek { last_pts: last.map_or(self.last_pts, |last| last.last_pts), ..self.clone() }
    }

    /// The same frames, looked for from so many seconds earlier in the file.
    fn earlier(&self, seconds: f64) -> Seek {
        Seek { at: format!("{:.6}", self.at.parse::<f64>().unwrap_or(0.0) - seconds), ..self.clone() }
    }
}

impl Index {
    /// How to reach frames `first ..= last` without decoding from the start
    /// of the file. None for a run that begins the file, for an index
    /// without timestamps, and when `TOMADA_SEEK=0` turns seeking off.
    pub fn seek(&self, first: i64, last: i64) -> Option<Seek> {
        static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if first <= 0 || *OFF.get_or_init(|| std::env::var("TOMADA_SEEK").is_ok_and(|v| v == "0")) {
            return None;
        }
        let tb = self.time_base?;
        let (first_pts, last_pts) = (*self.pts.get(first as usize)?, *self.pts.get(last.max(first) as usize)?);
        // Whole microseconds, rounded down, so the seek never lands after the frame.
        let micros = (first_pts as i128 * tb.num() as i128 * 1_000_000).div_euclid(tb.den() as i128);
        let at = format!("{}{}.{:06}", if micros < 0 { "-" } else { "" }, micros.abs() / 1_000_000, micros.abs() % 1_000_000);
        Some(Seek { at, first_pts, last_pts })
    }
}

/// Say how the next input of `c` is read, and give the filter that passes its
/// frames `first ..= last` and no others.
fn pick(c: &mut Command, first: i64, last: i64, seek: Option<&Seek>) -> String {
    c.arg("-noautorotate");
    let pick = match seek {
        // Timestamps as the file has them, and a seek to one of them, not to an offset from the file's start.
        Some(s) => {
            c.args(["-copyts", "-seek_timestamp", "1", "-noaccurate_seek", "-ss", &s.at]);
            format!("select='st(0\\,max(ld(0)\\,eq(pts\\,{})))*lte(pts\\,{})'", s.first_pts, s.last_pts)
        }
        None => format!("select='between(n\\,{first}\\,{last})'"),
    };
    pick
}

/// The sum of all of `these`, in halves of halves: FFmpeg 9 refuses an
/// expression more than 100 deep, and a plain sum is as deep as it is long.
fn any(these: &[String]) -> String {
    match these {
        [] => "0".into(),
        [one] => one.clone(),
        _ => {
            let (a, b) = these.split_at(these.len() / 2);
            format!("({}+{})", any(a), any(b))
        }
    }
}

/// [`pick`] for the frames `wanted` alone, in rising order: what lies between
/// them is decoded and neither converted nor passed on.
fn pick_among(c: &mut Command, wanted: &[(i64, i64)], seek: Option<&Seek>) -> String {
    c.arg("-noautorotate");
    let is = |v: &str, of: &dyn Fn(&(i64, i64)) -> i64| any(&wanted.iter().map(|f| format!("eq({v}\\,{})", of(f))).collect::<Vec<_>>());
    let pick = match seek {
        Some(s) => {
            c.args(["-copyts", "-seek_timestamp", "1", "-noaccurate_seek", "-ss", &s.at]);
            // Nothing until the first frame's own timestamp was seen: a seek
            // that lands after it then gives no frame, not the wrong ones.
            format!("select='st(0\\,max(ld(0)\\,eq(pts\\,{})))*({})'", s.first_pts, is("pts", &|f| f.1))
        }
        None => format!("select='{}'", is("n", &|f| f.0)),
    };
    pick
}

/// One frame wanted of one file, for [`frames_at_once`].
pub struct Wanted {
    pub file: PathBuf,
    pub width: u32,
    pub height: u32,
    pub frame: i64,
    pub seek: Option<Seek>,
    /// What the file says of its colours ([`Index::matrix`]).
    pub matrix: Option<String>,
    /// The hash of the media it holds.
    pub media: String,
    /// The codec of a video whose transparency is wanted; its frames are then
    /// RGBA8 with straight alpha. `None`: RGB8, as of any other.
    pub clear: Option<String>,
    /// The size it is handed over at, when not its own.
    pub to: Option<(u32, u32)>,
}

impl Wanted {
    fn given(&self) -> (u32, u32) {
        self.to.unwrap_or((self.width, self.height))
    }

    fn bytes(&self) -> usize {
        let (width, height) = self.given();
        width as usize * height as usize * bytes_of(self.clear.is_some())
    }
}

/// Files one FFmpeg reads for [`frames_at_once`], and how many of them run
/// side by side. Starting the program costs far more than decoding a small
/// frame, so files share one.
const SHARED: usize = 8;
const SIDE_BY_SIDE: usize = 8;
/// The most bytes of pictures one FFmpeg stacks; a frame larger than that has it to itself.
const STACKED: usize = 32 << 20;

/// How many run side by side here: half the processor's threads at most, as
/// each also has the program's own start to get through.
fn side_by_side() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, SIDE_BY_SIDE)
}

/// One frame of each of many files as RGBA8 for the card, in the order asked for:
/// the pixels a [`FrameReader`] gives, without a process for each. Beside the
/// frames themselves it holds at most [`STACKED`] bytes for each process, or
/// one frame where that is more. Also says how many programs were started.
///
/// `live`: for a live preview, whose decoders never read a file from its start
/// because a seek did not arrive; see [`FrameReader::open_live`].
pub fn frames_at_once(wanted: &[Wanted], live: bool) -> Result<(Vec<Vec<u8>>, u64)> {
    // Frames of one width are stacked into one picture, exactly as they are. Those with transparency by themselves.
    let mut widths: std::collections::BTreeMap<(u32, bool), Vec<usize>> = Default::default();
    wanted.iter().enumerate().for_each(|(i, w)| widths.entry((w.given().0, w.clear.is_some())).or_default().push(i));
    let size = |i: usize| wanted[i].bytes();
    let mut batches: Vec<Vec<usize>> = Vec::new();
    for of in widths.values() {
        let (mut batch, mut bytes) = (Vec::new(), 0);
        for i in of {
            if !batch.is_empty() && (batch.len() == SHARED || bytes + size(*i) > STACKED) {
                batches.push(std::mem::take(&mut batch));
                bytes = 0;
            }
            batch.push(*i);
            bytes += size(*i);
        }
        batches.push(batch);
    }
    let (next, made) = (std::sync::atomic::AtomicUsize::new(0), std::sync::Mutex::new(vec![None; wanted.len()]));
    std::thread::scope(|scope| {
        // A live preview has only so much memory.
        let most = if live && (0..wanted.len()).map(size).sum::<usize>() > 2 * STACKED { 2 } else { side_by_side() };
        for _ in 0..batches.len().min(most) {
            scope.spawn(|| {
                while let Some(batch) = batches.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let of: Vec<&Wanted> = batch.iter().map(|i| &wanted[*i]).collect();
                    // Whatever a batch cannot do is read file by file below, which also says what is wrong.
                    let Some(stacked) = stacked(&of) else { continue };
                    let mut rest = &stacked[..];
                    for i in batch {
                        let (frame, after) = rest.split_at(size(*i));
                        let frame = crate::image::drawn(frame, wanted[*i].clear.is_some());
                        made.lock().unwrap_or_else(|e| e.into_inner())[*i] = Some(frame);
                        rest = after;
                    }
                }
            });
        }
    });
    let mut made = made.into_inner().unwrap_or_else(|e| e.into_inner());
    let mut started = batches.len() as u64;
    let failed: Vec<usize> = (0..wanted.len()).filter(|i| made[*i].is_none()).collect();
    if !failed.is_empty() {
        eprintln!("[tomada] {} of {} source frames did not come out of a shared decoder: each is read by one of its own", failed.len(), wanted.len());
    }
    // Each on its own, but side by side: all of a few are started before the first is waited for.
    for some in failed.chunks(if live { SIDE_BY_SIDE / 2 } else { SIDE_BY_SIDE }) {
        let open = |w: &Wanted| match live {
            true => FrameReader::open_live(&w.file, w.width, w.height, w.frame, w.frame, w.seek.clone(), w.matrix.as_deref(), &w.media, 1, w.clear.as_deref(), w.to),
            false => FrameReader::open(&w.file, w.width, w.height, w.frame, w.frame, w.seek.as_ref(), w.matrix.as_deref(), w.clear.as_deref()),
        };
        let mut readers = some.iter().map(|i| open(&wanted[*i])).collect::<Result<Vec<_>>>()?;
        started += readers.len() as u64;
        for (i, reader) in some.iter().zip(&mut readers) {
            made[*i] = Some(crate::image::drawn(reader.frame(wanted[*i].frame)?, wanted[*i].clear.is_some()));
        }
    }
    Ok((made.into_iter().flatten().collect(), started))
}

/// The frames wanted of files of one width, one above the other. `None`
/// when they do not come out whole.
fn stacked(wanted: &[&Wanted]) -> Option<Vec<u8>> {
    let mut c = ffmpeg();
    let (mut graph, mut names) = (String::new(), String::new());
    for (i, w) in wanted.iter().enumerate() {
        c.args(["-threads", "1"]);
        keep_clear(&mut c, w.clear.as_deref());
        let pick = pick(&mut c, w.frame, w.frame, w.seek.as_ref());
        input(&mut c, &w.file);
        // At one time, so that the stack has them all in its first picture.
        graph += &format!("[{i}:v:0]{pick},{},setpts=0[v{i}];", to_rgb_of(read_as(w.height, w.matrix.as_deref()), w.clear.is_some(), w.to));
        names += &format!("[v{i}]");
    }
    let stack = if wanted.len() > 1 { format!("vstack=inputs={}", wanted.len()) } else { "null".into() };
    c.args(["-filter_complex_threads", "1", "-filter_complex", &format!("{graph}{names}{stack}[out]")]);
    c.args(["-map", "[out]", "-fps_mode", "passthrough", "-frames:v", "1", "-f", "rawvideo", "-"]);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let out = spawn(c).ok()?.wait_with_output().ok()?;
    let whole: usize = wanted.iter().map(|w| w.bytes()).sum();
    if out.status.success() && out.stdout.len() == whole {
        return Some(out.stdout);
    }
    let said = String::from_utf8_lossy(&out.stderr);
    let said = crate::stall::without_names(&said, wanted.iter().map(|w| w.file.as_path()));
    let said: String = said.chars().take(500).collect();
    eprintln!("[tomada] a decoder shared by {} files gave {} of {whole} bytes and {}: {said}", wanted.len(), out.stdout.len(), how(&out.status));
    None
}

/// How a program ended.
fn how(status: &ExitStatus) -> String {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(status) {
        return format!("was ended by signal {signal}{}", if signal == 9 { ", as the system does when memory runs out" } else { "" });
    }
    status.code().map_or("was ended".to_string(), |code| if code < 0 { format!("ended with exit code {:#010x}", code as u32) } else { format!("ended with exit code {code}") })
}

/// How a program ended whose output has: it is about to. `None` when it does not, and is made to.
fn ends(child: &mut Child) -> Option<ExitStatus> {
    for _ in 0..200 {
        if let Ok(Some(status)) = child.try_wait() {
            return Some(status);
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    end(child);
    None
}

/// How far ahead of its position a kept decoder is read forward rather than
/// replaced by a new one that seeks, in frames.
pub const WARM_REACH: i64 = 90;
/// And in bytes of frames read on the way, which for large ones comes sooner:
/// 17 frames of 1080p, about what finding the place anew takes.
const WARM_BYTES: i64 = 110_000_000;
/// Where a live preview's decoder starts instead, in seconds before the place it
/// was to go to, when that place never came.
const EARLIER: [f64; 2] = [10.0, 60.0];
/// How many frames past a single preview frame a decoder is opened for, so
/// that the frames after it are already on their way.
pub const LOOK_AHEAD: i64 = 240;

/// How far a decoder of pictures of so many pixels is read forward rather than replaced.
pub fn reach(pixels: usize) -> i64 {
    WARM_REACH.min(WARM_BYTES / (pixels as i64 * 3).max(1))
}

thread_local! {
    static WAITED: std::cell::Cell<Duration> = const { std::cell::Cell::new(Duration::ZERO) };
}

/// How long this thread has waited for decoders since it last asked.
pub fn waited() -> Duration {
    WAITED.take()
}

/// Counts the time until it is dropped as waiting for a decoder.
struct Waits(std::time::Instant);

impl Default for Waits {
    fn default() -> Waits {
        Waits(std::time::Instant::now())
    }
}

impl Drop for Waits {
    fn drop(&mut self) {
        WAITED.set(WAITED.get() + self.0.elapsed());
    }
}

/// What a decoder is started with, to start it again.
struct Run {
    file: PathBuf,
    /// The part of the picture it gives, when not the whole.
    part: Option<(u32, u32, u32, u32)>,
    first: i64,
    last: i64,
    /// The only frames it gives, each with its timestamp, when not every one from `first` to `last`.
    among: Option<Vec<(i64, i64)>>,
    /// The matrix its colours are read with; see [`read_as`].
    matrix: Option<&'static str>,
    /// For a live preview, which keeps what each takes small; otherwise FFmpeg's own choice.
    threads: Option<u32>,
    /// The size its pictures are handed over at, when not their own.
    to: Option<(u32, u32)>,
    /// The codec of a video whose transparency is wanted; its frames are then
    /// RGBA8 with straight alpha. `None`: RGB8, as of any other.
    clear: Option<String>,
    /// The form its frames have in the file and are given in, not made into RGB8.
    planes: Option<Arc<Shape>>,
}

impl Run {
    /// Bytes of one of its frames, `width` x `height`.
    fn bytes(&self, width: u32, height: u32) -> usize {
        self.planes.as_ref().map_or(width as usize * height as usize * bytes_of(self.clear.is_some()), |p| p.bytes())
    }

    fn command(&self, seek: Option<&Seek>) -> Command {
        let mut c = ffmpeg();
        if self.planes.is_some() {
            // It says what each frame is ([`as_it_is`]).
            c.args(["-nostats", "-v", "info"]).env_remove("AV_LOG_FORCE_COLOR");
        }
        if let Some(threads) = self.threads {
            c.args(["-filter_threads", &threads.max(2).to_string(), "-threads", &threads.to_string()]);
        }
        keep_clear(&mut c, self.clear.as_deref());
        let pick = match &self.among {
            Some(wanted) => pick_among(&mut c, wanted, seek),
            None => pick(&mut c, self.first, self.last, seek),
        };
        long_input(&mut c, &self.file);
        // The count matters: without it FFmpeg holds the last selected frame
        // until another arrives, which is the end of the file.
        let count = self.among.as_ref().map_or((self.last - self.first + 1).max(1), |a| a.len() as i64).to_string();
        let crop = self.part.map(|(x, y, w, h)| format!("crop={w}:{h}:{x}:{y}:exact=1,")).unwrap_or_default();
        let made = self.planes.as_ref().map_or_else(|| to_rgb_of(self.matrix, self.clear.is_some(), self.to), |p| as_it_is(p.kind));
        c.args(["-map", "0:v:0", "-vf", &format!("{pick},{crop}{made}"), "-fps_mode", "passthrough", "-frames:v", &count]);
        if let Some(threads) = self.threads {
            // Finished pictures are the largest there are. FFmpeg would keep eight of them waiting for the
            // pipe, and pass them on with a thread for every core, each with a picture or two of its own.
            c.args(["-threads", "1", "-thread_queue_size", &budget::queue(threads).to_string()]);
        }
        c.args(["-f", "rawvideo", "-"]);
        c.stdout(Stdio::piped()).stderr(if self.planes.is_some() { Stdio::piped() } else { Stdio::null() });
        c
    }
}

/// What a decoder has besides that gives its frames as they are.
struct AsTheyAre {
    /// Its word on each frame.
    passed: Receiver<Passed>,
    seek: Option<Seek>,
    /// Cleared when it goes over to RGB8.
    still: Arc<AtomicBool>,
}

/// What a decoder of a live preview has besides.
struct Aside {
    seek: Option<Seek>,
    /// How often it was started again.
    again: usize,
    note: Arc<crate::stall::Decoder>,
}

/// The output of a decoder that was started aside, and the first byte of its first
/// frame. None: it ended without one.
type Started = (ChildStdout, Option<u8>);

/// The process of a decoder. None while it is being started, and after it ended.
type Slot = Arc<Mutex<Option<Child>>>;

/// Decodes a run of source video frames in order as packed RGB8, or as RGBA8
/// with straight alpha where the transparency of the video is wanted.
pub struct FrameReader {
    child: Slot,
    /// Set when nobody wants more of it, from whichever thread.
    ended: Arc<AtomicBool>,
    stdout: Option<ChildStdout>,
    /// Where its output comes from once it is started, for one that is started aside.
    coming: Option<Receiver<Result<Started>>>,
    /// The first byte of the next frame, read already by the thread that started it.
    early: Option<u8>,
    run: Run,
    /// Index of the frame held in `frame`; one before the run's first before any read.
    at: i64,
    frame: Vec<u8>,
    /// Set while the decoder was started part-way into the file: it starts
    /// again from the beginning if the seek did not arrive.
    sought: bool,
    /// Set for one of a live preview.
    aside: Option<Aside>,
    /// Set for one that gives its frames as they are.
    plain: Option<AsTheyAre>,
}

/// Start a decoder on a thread of its own, which also waits for its first frame to begin.
/// Another listens to what it says.
fn start_aside(mut command: Command, child: Slot, ended: Arc<AtomicBool>, note: Arc<crate::stall::Decoder>) -> Receiver<Result<Started>> {
    let (give, coming) = channel();
    // Without a thread nothing is given, which the reader takes for a failure.
    let _ = std::thread::Builder::new().name("tomada-decoder".into()).spawn(move || {
        command.stderr(Stdio::piped());
        let mut new = match spawn(command) {
            Ok(new) => new,
            Err(e) => {
                let _ = give.send(Err(e));
                return;
            }
        };
        let (mut stdout, stderr) = (new.stdout.take().unwrap(), new.stderr.take());
        {
            let mut slot = held(&child);
            // Let go of while it was started: whoever did found nothing to end.
            if ended.load(Ordering::SeqCst) {
                end(&mut new);
                return;
            }
            *slot = Some(new);
        }
        if let Some(stderr) = stderr {
            // Without a thread nobody listens: it is closed, and what is said goes nowhere.
            let _ = std::thread::Builder::new().name("tomada-decoder-says".into()).spawn(move || note.listen(stderr));
        }
        let mut first = [0];
        let first = stdout.read_exact(&mut first).is_ok().then_some(first[0]);
        let _ = give.send(Ok((stdout, first)));
    });
    coming
}

fn end(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Why a decoder gave no frame `index`. It writes nothing about it itself, so
/// the file is asked again: it may be of a kind the engine does not read.
fn stopped(file: &Path, index: i64, status: Option<ExitStatus>) -> Error {
    if let Some(status) = status.as_ref().filter(|status| short_of_memory(status, "")) {
        return failed("reading", Some(file), status, b"");
    }
    match output_of(ffprobe(&["-show_entries", "format=format_name"], file), "reading", Some(file)) {
        Err(e) => e,
        Ok(_) if status.is_some_and(|status| !status.success()) => failed(&format!("reading source frame {index} of"), Some(file), &status.unwrap_or_default(), b""),
        Ok(_) => err(format!("the decoder stopped before source frame {index} of {:?}", file.file_name().unwrap_or_default().to_string_lossy())),
    }
}

impl FrameReader {
    /// Frames `first ..= last`, zero-based in display order, untouched by
    /// any frame-rate conversion.
    ///
    /// Without `seek`, FFmpeg decodes from the start of the file and counts
    /// frames. With it, FFmpeg starts at the keyframe at or before the first
    /// frame and passes frames by their timestamps, beginning only once it
    /// has seen the first frame's own. They are the same frames either way.
    /// If a seek lands somewhere that never shows that timestamp, nothing is
    /// passed and the reader starts again from the beginning of the file.
    ///
    /// `matrix` is what the file says of its colours ([`Index::matrix`]).
    /// `clear` is the codec of a video whose transparency is wanted.
    #[allow(clippy::too_many_arguments)]
    pub fn open(file: &Path, width: u32, height: u32, first: i64, last: i64, seek: Option<&Seek>, matrix: Option<&str>, clear: Option<&str>) -> Result<FrameReader> {
        let run = Run { file: file.to_path_buf(), part: None, first, last, among: None, matrix: read_as(height, matrix), threads: None, to: None, clear: clear.map(String::from), planes: None };
        FrameReader::start(run, (width, height), seek)
    }

    /// [`FrameReader::open`] with so many threads, for one of many that are read at once. With `to` its
    /// pictures are made that size.
    #[allow(clippy::too_many_arguments)]
    pub fn open_small(file: &Path, width: u32, height: u32, first: i64, last: i64, seek: Option<&Seek>, matrix: Option<&str>, clear: Option<&str>, threads: u32, to: Option<(u32, u32)>) -> Result<FrameReader> {
        let run = Run { file: file.to_path_buf(), part: None, first, last, among: None, matrix: read_as(height, matrix), threads: Some(threads), to, clear: clear.map(String::from), planes: None };
        FrameReader::start(run, to.unwrap_or((width, height)), seek)
    }

    /// [`FrameReader::open`] for the frames `wanted` alone, in rising order,
    /// the first and the last of them included. The ones between are decoded
    /// and go no further, which is most of what a frame costs.
    pub fn open_among(file: &Path, width: u32, height: u32, wanted: &[i64], index: &Index, matrix: Option<&str>, clear: Option<&str>, threads: Option<u32>, to: Option<(u32, u32)>) -> Result<FrameReader> {
        let (Some(first), Some(last)) = (wanted.first(), wanted.last()) else { return Err(err("no source frame was asked for")) };
        let among = wanted.iter().map(|f| Some((*f, *index.pts.get(*f as usize)?))).collect::<Option<Vec<_>>>().ok_or_else(|| err(format!("source frame {last} is not in the file")))?;
        let run = Run { file: file.to_path_buf(), part: None, first: *first, last: *last, among: Some(among), matrix: read_as(height, matrix), threads, to, clear: clear.map(String::from), planes: None };
        FrameReader::start(run, to.unwrap_or((width, height)), index.seek(*first, *last).as_ref())
    }

    /// [`FrameReader::open`], or [`FrameReader::open_among`] for the frames `among`, with each
    /// frame as the decoder has it: what [`Shape::rgb`] makes of one are the bytes the others give.
    pub fn open_planes(file: &Path, shape: &Arc<Shape>, first: i64, last: i64, among: Option<&[i64]>, index: &Index) -> Result<FrameReader> {
        let among = among.map(|wanted| wanted.iter().map(|f| Some((*f, *index.pts.get(*f as usize)?))).collect::<Option<Vec<_>>>().ok_or_else(|| err("a source frame is not in the file"))).transpose()?;
        let run = Run { file: file.to_path_buf(), part: None, first, last, among, matrix: Some(shape.kind.matrix()), threads: None, to: None, clear: None, planes: Some(shape.clone()) };
        FrameReader::start(run, (shape.width, shape.height), index.seek(first, last).as_ref())
    }

    /// [`FrameReader::open`] for a live preview, on which nobody waits: the
    /// program is started on a thread of its own, and only the first read waits
    /// for it. It gives the same frames.
    ///
    /// When it ends without a frame it is started again: at the same place if it
    /// failed, and further back if the place never came. It does not read the
    /// file from its start, which can take many seconds. `media` is the hash of
    /// what the file holds, and `threads` how many it may use: more
    /// read faster and take more memory ([`budget::decoder`]). With `to` its pictures are made that size.
    #[allow(clippy::too_many_arguments)]
    pub fn open_live(file: &Path, width: u32, height: u32, first: i64, last: i64, seek: Option<Seek>, matrix: Option<&str>, media: &str, threads: u32, clear: Option<&str>, to: Option<(u32, u32)>) -> Result<FrameReader> {
        let run = Run { file: file.to_path_buf(), part: None, first, last, among: None, matrix: read_as(height, matrix), threads: Some(threads), to, clear: clear.map(String::from), planes: None };
        let (child, ended, note) = (Slot::default(), Arc::<AtomicBool>::default(), crate::stall::Decoder::new(media, file));
        let coming = start_aside(run.command(seek.as_ref()), child.clone(), ended.clone(), note.clone());
        let (width, height) = to.unwrap_or((width, height));
        Ok(FrameReader { child, ended, stdout: None, coming: Some(coming), early: None, at: first - 1, frame: vec![0; width as usize * height as usize * bytes_of(clear.is_some())], run, sought: false, aside: Some(Aside { seek, again: 0, note }), plain: None })
    }

    /// [`FrameReader::open`] for a part of a picture of `lines`: left, top,
    /// width and height, all even except where the picture itself ends. The
    /// colours are those of the whole picture from four pixels inside the cut;
    /// in a picture with an odd side they may lie up to a pixel beside them.
    pub fn open_part(file: &Path, part: (u32, u32, u32, u32), lines: u32, first: i64, last: i64, seek: Option<&Seek>, matrix: Option<&str>) -> Result<FrameReader> {
        let run = Run { file: file.to_path_buf(), part: Some(part), first, last, among: None, matrix: read_as(lines, matrix), threads: None, to: None, clear: None, planes: None };
        FrameReader::start(run, (part.2, part.3), seek)
    }

    fn start(run: Run, (width, height): (u32, u32), seek: Option<&Seek>) -> Result<FrameReader> {
        let mut child = spawn(run.command(seek))?;
        let stdout = child.stdout.take();
        let plain = child.stderr.take().map(|stderr| AsTheyAre { passed: said_of(stderr), seek: seek.cloned(), still: Arc::new(AtomicBool::new(true)) });
        Ok(FrameReader { child: Arc::new(Mutex::new(Some(child))), ended: Arc::default(), stdout, coming: None, early: None, at: run.first - 1, frame: vec![0; run.bytes(width, height)], run, sought: seek.is_some(), aside: None, plain })
    }

    /// True when `index` can still be reached by reading forward.
    pub fn reaches(&self, index: i64) -> bool {
        index <= self.run.last && (index > self.at || (index == self.at && self.at >= self.run.first)) && self.run.among.as_ref().is_none_or(|a| a.binary_search_by_key(&index, |f| f.0).is_ok())
    }

    /// True when this reader, kept from an earlier request, serves a run
    /// `index ..= last` sooner than a new one would: the run lies ahead of
    /// it, within [`WARM_REACH`] frames.
    pub fn serves(&self, index: i64, last: i64) -> bool {
        self.reaches(index) && last <= self.run.last && index - self.at <= reach(self.frame.len() / bytes_of(self.run.clear.is_some()))
    }

    /// How many frames it reads to get to `index`, when it can.
    pub fn away(&self, index: i64) -> Option<i64> {
        self.reaches(index).then_some(index - self.at)
    }

    /// Threads it was given, for one of a live preview.
    pub fn threads(&self) -> Option<u32> {
        self.run.threads
    }

    /// Note why it is not read on to `index`, for the log of a live preview.
    pub fn refused(&self, index: i64) {
        if let Some(aside) = &self.aside {
            aside.note.refused(match self.away(index) {
                Some(n) => format!("frame {index} is {n} frames ahead of it"),
                None if index > self.run.last => format!("frame {index} is past its last"),
                None => format!("frame {index} is behind it"),
            });
        }
    }

    /// Whether [`FrameReader::goto`] can take it to another place at all, so
    /// that it is worth keeping when its place is no longer wanted.
    pub fn moves(&self) -> bool {
        false
    }

    /// Read frames `first ..= last` of the same file from now on, with the
    /// colours and the part of the picture it was opened with. False when it
    /// cannot: open a new one. After an error it is of no more use.
    pub fn goto(&mut self, _first: i64, _last: i64, _seek: Option<&Seek>) -> Result<bool> {
        Ok(false)
    }

    /// True while frames it was opened for are still unread.
    pub fn unfinished(&self) -> bool {
        self.at < self.run.last
    }

    pub fn frame(&mut self, index: i64) -> Result<&[u8]> {
        // One it does not give is never passed off as the one after it.
        if self.at != index && !self.reaches(index) && self.run.among.is_some() {
            return Err(err(format!("source frame {index} was not asked for")));
        }
        let _waits = (self.at < index).then(Waits::default);
        if let Some(aside) = &self.aside {
            aside.note.wants(index);
            if self.at < index {
                crate::stall::stage(if self.at < self.run.first { "the first frame of a decoder" } else { "the next frame of a decoder" });
            }
        }
        while self.at < index {
            if let Some(coming) = self.coming.take() {
                self.started(coming.recv().unwrap_or_else(|_| Err(err("a decoder could not be started"))))?;
            }
            // What is there of it already, and the rest.
            let there = self.early.take().map_or(0, |byte| {
                self.frame[0] = byte;
                1
            });
            let read = self.stdout.as_mut().is_some_and(|from| from.read_exact(&mut self.frame[there..]).is_ok());
            if self.run.planes.is_some() && !(read && self.as_before()) {
                self.to_rgb()?;
                continue;
            }
            if !read {
                match self.aside.is_some() {
                    true => self.again_live(index)?,
                    false => self.again(index)?,
                }
                continue;
            }
            self.at = match &self.run.among {
                Some(among) => among[among.partition_point(|f| f.0 <= self.at)].0,
                None => self.at + 1,
            };
            if let Some(aside) = &self.aside {
                aside.note.gave(self.at);
            }
        }
        Ok(&self.frame)
    }

    fn started(&mut self, started: Result<Started>) -> Result<()> {
        let (stdout, first) = started?;
        (self.stdout, self.early) = (Some(stdout), first);
        Ok(())
    }

    /// Whether its first frame has begun to come, or it failed: reading does not wait for its start.
    pub fn there(&mut self) -> bool {
        match self.coming.as_ref().map(Receiver::try_recv) {
            None | Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => true,
            Some(Err(std::sync::mpsc::TryRecvError::Empty)) => false,
            Some(Ok(started)) => {
                // One that could not be started is told by the read, which finds nothing to read from.
                self.coming = None;
                let _ = self.started(started);
                true
            }
        }
    }

    /// For one that gives its frames as they are: whether it still does, asked of the frame last read.
    pub fn plain(&self) -> Option<Arc<AtomicBool>> {
        self.plain.as_ref().map(|p| p.still.clone())
    }

    /// Whether the frame just read has the form it was opened for.
    fn as_before(&self) -> bool {
        let (Some(shape), Some(plain)) = (&self.run.planes, &self.plain) else { return false };
        // Said before the frame was given. One that does not say it is taken to have another form.
        plain.passed.recv_timeout(Duration::from_secs(5)).is_ok_and(|p| p.full.and_then(|full| Kind::of(&p.pix_fmt, shape.kind.matrix(), full)) == Some(shape.kind) && p.size == format!("{}x{}", shape.width, shape.height))
    }

    /// The form of a frame is another, or none came: read the whole run once more
    /// as RGB8, by the very command that would have been used from the first.
    fn to_rgb(&mut self) -> Result<()> {
        let seek = self.plain.take().and_then(|plain| {
            plain.still.store(false, Ordering::SeqCst);
            plain.seek
        });
        let shape = self.run.planes.take().expect("asked by the caller");
        self.frame = vec![0; self.run.bytes(shape.width, shape.height)];
        self.at = self.run.first - 1;
        self.sought = seek.is_some();
        self.instead(self.run.command(seek.as_ref()))
    }

    /// Read from another program from now on.
    fn instead(&mut self, command: Command) -> Result<()> {
        let mut new = spawn(command)?;
        let stdout = new.stdout.take();
        let mut child = held(&self.child);
        if self.ended.load(Ordering::SeqCst) {
            end(&mut new);
            return Err(err("reading the source frames was ended"));
        }
        if let Some(mut old) = child.replace(new) {
            end(&mut old);
        }
        self.stdout = stdout;
        Ok(())
    }

    /// A seek that did not arrive passes no frame at all. Count from the start instead.
    fn again(&mut self, index: i64) -> Result<()> {
        if !(std::mem::take(&mut self.sought) && self.at == self.run.first - 1) {
            let ended = held(&self.child).as_mut().and_then(ends);
            return Err(stopped(&self.run.file, index, ended));
        }
        eprintln!("[tomada] a decoder did not arrive at source frame {}: the file is read from its start", self.run.first);
        self.instead(self.run.command(None))
    }

    /// The same for a live preview: once more at the same place when the program
    /// failed, and from further back when it ended well and the place never came.
    fn again_live(&mut self, index: i64) -> Result<()> {
        let begun = self.at >= self.run.first;
        let old = held(&self.child).take();
        // Its output has ended, so it is about to.
        let status = old.and_then(|mut old| ends(&mut old));
        let aside = self.aside.as_mut().expect("asked for by the caller");
        aside.note.ended(status.as_ref().map_or("did not end by itself".to_string(), how));
        eprintln!("[tomada] live: a decoder stopped before source frame {index}: {}", aside.note.told());
        let earlier = match (&aside.seek, status.is_some_and(|status| status.success())) {
            _ if begun => None,
            (Some(seek), true) => EARLIER.get(aside.again).map(|seconds| Some(seek.earlier(*seconds))),
            (None, true) => None,
            (seek, false) => (aside.again == 0).then(|| seek.clone()),
        };
        let Some(seek) = earlier else {
            return Err(err(format!("the decoder stopped before source frame {index}")));
        };
        aside.again += 1;
        aside.note.again();
        self.stdout = None;
        self.coming = Some(start_aside(self.run.command(seek.as_ref()), self.child.clone(), self.ended.clone(), aside.note.clone()));
        Ok(())
    }
}

impl Drop for FrameReader {
    fn drop(&mut self) {
        // Said first: one that is only being started is ended by the thread that starts it.
        self.ended.store(true, Ordering::SeqCst);
        if let Some(child) = held(&self.child).as_mut() {
            end(child);
        }
    }
}

fn held<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// Decodes a run of source video frames in order as small JPEGs, in RGB's own
/// range and BT.601, which every reader of JPEGs takes them for.
pub struct Jpegs {
    child: Child,
    stdout: std::io::BufReader<ChildStdout>,
}

impl Jpegs {
    /// Frames `first ..= last` of a picture `lines` high, made `width` x
    /// `height`: the very frames [`FrameReader::open`] gives. With `aside` below normal priority.
    #[allow(clippy::too_many_arguments)]
    pub fn open(file: &Path, (width, height): (u32, u32), lines: u32, first: i64, last: i64, seek: Option<&Seek>, matrix: Option<&str>, aside: bool) -> Result<Jpegs> {
        let mut c = ffmpeg();
        // Aside there is time, and otherwise a film that waits for it.
        c.args(["-threads", if aside { "2" } else { "4" }]);
        let pick = pick(&mut c, first, last, seek);
        input(&mut c, file);
        let read_as = read_as(lines, matrix).map(|m| format!("in_color_matrix={m}:")).unwrap_or_default();
        c.args(["-map", "0:v:0", "-vf", &format!("{pick},scale={width}:{height}:{read_as}out_color_matrix=bt601:out_range=pc:flags=bilinear,format=yuvj420p"), "-fps_mode", "passthrough"]);
        c.args(["-frames:v", &(last - first + 1).max(1).to_string(), "-c:v", "mjpeg", "-q:v", "4", "-huffman", "default", "-f", "image2pipe", "-"]);
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = spawn_at(c, aside)?;
        let stdout = std::io::BufReader::with_capacity(1 << 16, child.stdout.take().unwrap());
        Ok(Jpegs { child, stdout })
    }
}

impl Iterator for Jpegs {
    type Item = Vec<u8>;

    /// The next JPEG. Its end mark stands nowhere else in it: inside the data a byte of 255 is followed by a zero.
    fn next(&mut self) -> Option<Vec<u8>> {
        use std::io::BufRead;
        let mut jpeg = Vec::new();
        while !jpeg.ends_with(&[0xff, 0xd9]) {
            if self.stdout.read_until(0xd9, &mut jpeg).ok()? == 0 {
                return None;
            }
        }
        Some(jpeg)
    }
}

impl Drop for Jpegs {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Reads the frames of a run on a thread of its own, ahead of the frame being
/// drawn, and makes of each what the drawing needs.
pub struct Ahead<T> {
    made: Option<std::sync::mpsc::Receiver<Result<(i64, T)>>>,
    held: Option<(i64, T)>,
    /// The frames still to come, last first.
    coming: Vec<i64>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// The reader's process, to end a read that is under way.
    child: Slot,
    ended: Arc<AtomicBool>,
}

impl<T: Clone + Send + 'static> Ahead<T> {
    /// Read the frames of `run`, in rising order, from `reader`. `make` gets
    /// each frame as the reader gives it. At most `waiting` made frames wait for their turn,
    /// beside one in the making and the one last asked for.
    pub fn new(mut reader: FrameReader, run: Vec<i64>, waiting: usize, make: impl Fn(i64, &[u8]) -> T + Send + 'static) -> Ahead<T> {
        let (give, made) = std::sync::mpsc::sync_channel(waiting);
        let frames = run.clone();
        let (child, ended) = (reader.child.clone(), reader.ended.clone());
        let thread = std::thread::spawn(move || {
            for frame in frames {
                let clock = crate::timing::start();
                let read = reader.frame(frame);
                let clock = crate::timing::add("beside: read a source frame", clock);
                let one = read.map(|rgb| (frame, make(frame, rgb)));
                crate::timing::add("beside: convert a source frame", clock);
                let failed = one.is_err();
                // Nobody waits for more: the render ended early.
                if give.send(one).is_err() || failed {
                    break;
                }
            }
        });
        Ahead { made: Some(made), held: None, coming: run.into_iter().rev().collect(), thread: Some(thread), child, ended }
    }

    /// True when `frame` is the one last given or still to come.
    pub fn reaches(&self, frame: i64) -> bool {
        self.held.as_ref().is_some_and(|(at, _)| *at == frame) || self.coming.binary_search_by(|f| frame.cmp(f)).is_ok()
    }

    pub fn frame(&mut self, frame: i64) -> Result<T> {
        self.frame_unless(frame, &|| Ok(()))
    }

    /// [`Ahead::frame`], asking `stop` now and then while the decoder is on
    /// its way there. Its error ends the wait, and with this the decoder.
    pub fn frame_unless(&mut self, frame: i64, stop: &dyn Fn() -> Result<()>) -> Result<T> {
        use std::sync::mpsc::RecvTimeoutError::Timeout;
        while self.held.as_ref().is_none_or(|(at, _)| *at < frame) {
            let next = loop {
                match self.made.as_ref().map(|made| made.recv_timeout(std::time::Duration::from_millis(50))) {
                    Some(Err(Timeout)) => stop()?,
                    Some(Ok(next)) => break Some(next),
                    _ => break None,
                }
            };
            self.held = Some(next.ok_or_else(|| err(format!("the decoder stopped before source frame {frame}")))??);
            self.coming.pop();
        }
        match &self.held {
            Some((at, made)) if *at == frame => Ok(made.clone()),
            _ => Err(err(format!("source frame {frame} was not asked for ahead"))),
        }
    }
}

impl<T> Drop for Ahead<T> {
    fn drop(&mut self) {
        // The thread stops at the next frame it would give. A read under way, which may take long or
        // never end, ends with its process. Said first, so that no other is started in its place.
        self.made = None;
        self.ended.store(true, Ordering::SeqCst);
        if let Some(child) = held(&self.child).as_mut() {
            let _ = child.kill();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Decode only the frames `wanted` of a file, in order, as packed RGB8,
/// handing each to `each` with its place in the list until that says stop.
/// FFmpeg decodes what lies between but neither converts nor passes it on.
pub fn picked_frames(file: &Path, width: u32, height: u32, index: &Index, wanted: &[i64], mut each: impl FnMut(usize, &[u8]) -> bool) -> Result<()> {
    let (Some(first), Some(last)) = (wanted.first(), wanted.last()) else { return Ok(()) };
    let seek = index.seek(*first, *last);
    // The second go is for a seek that did not arrive, as in `FrameReader`.
    for seek in [seek.as_ref(), None] {
        let mut c = ffmpeg();
        let pick = pick_among(&mut c, &wanted.iter().map(|f| (*f, index.pts[*f as usize])).collect::<Vec<_>>(), seek);
        input(&mut c, file);
        c.args(["-map", "0:v:0", "-vf", &format!("{pick},{}", to_rgb(read_as(height, index.matrix.as_deref()), false)), "-fps_mode", "passthrough", "-frames:v", &wanted.len().to_string(), "-f", "rawvideo", "-"]);
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = spawn(c)?;
        let mut stdout = child.stdout.take().unwrap();
        let mut frame = vec![0u8; width as usize * height as usize * 3];
        let (mut got, mut told) = (0, false);
        while got < wanted.len() && stdout.read_exact(&mut frame).is_ok() {
            got += 1;
            if !each(got - 1, &frame) {
                told = true;
                break;
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        match got {
            0 if seek.is_some() => continue,
            0 => break,
            _ if got < wanted.len() && !told => return Err(err(format!("the decoder stopped before source frame {}", wanted[got]))),
            _ => return Ok(()),
        }
    }
    Err(err(format!("the decoder stopped before source frame {first}")))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Matroska with FFV1 and 32-bit float PCM. Decodes to the exact frames and samples.
    Mkv,
    /// MP4 with H.264 and AAC, for viewing.
    Mp4(Quality),
    /// The same as `standard`, its H.264 made by an NVIDIA card. See [`fast_is_for`] and [`card_encodes`].
    Fast,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Format::Mkv => "mkv",
            Format::Mp4(_) | Format::Fast => "mp4",
        }
    }
}

/// The preset and rate factor of libx264. Those of `standard` are what every
/// `.mp4` had before there was a choice, and stay: the same film is the same file.
fn x264(quality: Quality) -> (&'static str, &'static str) {
    match quality {
        Quality::Draft => ("veryfast", "26"),
        Quality::Standard => ("veryfast", "18"),
        Quality::High => ("veryfast", "14"),
    }
}

/// The encoder of an NVIDIA card, near `standard` in quality by VMAF and PSNR. With `cq` it takes the bytes it needs.
const NVENC: [&str; 10] = ["-c:v", "h264_nvenc", "-preset", "p4", "-rc", "vbr", "-cq", "25", "-b:v", "0"];
/// So long the card may take for one step before it counts as hung, and for the few frames it is tried with.
const HUNG: Duration = Duration::from_secs(60);
const TRYING: Duration = Duration::from_secs(20);

/// How the picture of an `.mp4` is made. The colours are made with the matrix players expect at this size and the
/// file says so, for players that ask and for those that guess. FFmpeg's own choice is BT.601, unsaid.
fn h264(c: &mut Command, format: Format, height: u32) {
    let matrix = if height >= HD { "bt709" } else { "smpte170m" };
    c.args(["-vf", &format!("scale=out_color_matrix={matrix}:out_range=tv:flags=bicubic+accurate_rnd+full_chroma_inp,format=yuv420p,setparams=range=tv:colorspace={matrix}:color_primaries=bt709:color_trc=bt709")]);
    c.args(["-colorspace", matrix, "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"]);
    match format {
        Format::Mp4(quality) => c.args(["-c:v", "libx264", "-preset", x264(quality).0, "-crf", x264(quality).1]),
        _ => c.args(NVENC),
    };
    c.args(["-pix_fmt", "yuv420p"]);
}

/// The most pixels a frame may have for [`Format::Fast`], upright or not. In 4K it saved less time and could make a file
/// a third larger.
const FAST_PIXELS: u64 = 1920 * 1080;

/// Whether [`Format::Fast`] is for frames of this size.
pub fn fast_is_for(width: u32, height: u32) -> bool {
    width as u64 * height as u64 <= FAST_PIXELS
}

/// Whether [`Format::Fast`] works on this computer for frames of this size: the encoder is given a few. An error says
/// why not. What the card is called does not tell: the driver, FFmpeg and the size have a say as well.
pub fn card_encodes(width: u32, height: u32, frame_rate: Time, go_on: &dyn Fn() -> Result<()>) -> Result<()> {
    let mut c = ffmpeg();
    c.args(["-f", "lavfi", "-i", &format!("testsrc2=size={width}x{height}:rate={}/{}", frame_rate.num(), frame_rate.den()), "-frames:v", "8", "-flags:v", "+bitexact"]);
    h264(&mut c, Format::Fast, height);
    c.args(["-f", "null", "-"]);
    let begun = Instant::now();
    watched(c, "trying the card's encoder", &|| if begun.elapsed() > TRYING { Err(err("the card's encoder did not answer")) } else { go_on() })
}

/// How many frames the video of a finished `.mp4` has, as the file itself says.
pub fn frames_in(file: &Path) -> Result<i64> {
    let said = output_of(ffprobe(&["-select_streams", "v:0", "-show_entries", "stream=nb_frames", "-of", "csv=p=0"], file), "reading back", Some(file))?;
    String::from_utf8_lossy(&said).trim().trim_end_matches(',').parse().map_err(|_| err("the file does not say how many frames it has"))
}

/// Ends an encoder that takes nothing for too long, as with a graphics driver that hangs: who waits for it then hears
/// that it has ended, and need not wait for ever.
struct Watch {
    /// Since when it has been waited for.
    waits: Arc<Mutex<Option<Instant>>>,
    _alive: std::sync::mpsc::Sender<()>,
}

impl Watch {
    fn over(child: Arc<Mutex<Child>>, most: Duration) -> Result<Watch> {
        let (waits, (alive, gone)) = (Arc::new(Mutex::new(None::<Instant>)), std::sync::mpsc::channel::<()>());
        let since = waits.clone();
        crate::memory::thread(move || {
            while gone.recv_timeout(most / 20) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                if held(&since).is_some_and(|since| since.elapsed() > most) {
                    let _ = held(&child).kill();
                }
            }
        })?;
        Ok(Watch { waits, _alive: alive })
    }
}

/// Encodes RGB8 frames written one by one, with a finished PCM file as sound.
pub struct Encoder {
    child: Arc<Mutex<Child>>,
    stdin: Option<ChildStdin>,
    /// What it writes.
    file: PathBuf,
    /// Of one that can hang.
    watch: Option<Watch>,
    /// The time of the last grey frame, in milliseconds.
    last: Option<i64>,
}

impl Encoder {
    pub fn start(output: &Path, format: Format, width: u32, height: u32, frame_rate: Time, pcm: &Path, audio_rate: u32) -> Result<Encoder> {
        let mut c = ffmpeg();
        c.args(["-y", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", &format!("{width}x{height}"), "-framerate", &format!("{}/{}", frame_rate.num(), frame_rate.den()), "-i", "-"]);
        c.args(["-f", "f32le", "-ar", &audio_rate.to_string(), "-ac", "2", "-i"]).arg(pcm);
        c.args(["-map", "0:v:0", "-map", "1:a:0", "-map_metadata", "-1", "-fflags", "+bitexact", "-flags:v", "+bitexact", "-flags:a", "+bitexact"]);
        if format == Format::Mkv {
            c.args(["-c:v", "ffv1", "-level", "3", "-pix_fmt", "bgr0", "-c:a", "pcm_f32le", "-f", "matroska"]);
        } else {
            h264(&mut c, format, height);
            // FFmpeg's AAC encoder can put noise in the place of a sharp hiss, such as an "s", and too loud: a click that
            // is not in the mix. Without that (`aac_pns`), and with more room, a peak stays near where the mix has it.
            c.args(["-c:a", "aac", "-aac_pns", "0", "-b:a", "256k", "-movflags", "+faststart", "-f", "mp4"]);
        }
        c.arg(output).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
        Encoder::of(c, output, (format == Format::Fast).then_some(HUNG))
    }

    fn of(c: Command, file: &Path, hung: Option<Duration>) -> Result<Encoder> {
        // One before it can still be letting go of the same file.
        crate::ending::wait(file);
        let mut child = spawn(c)?;
        let stdin = child.stdin.take();
        let child = Arc::new(Mutex::new(child));
        let watch = hung.map(|most| Watch::over(child.clone(), most)).transpose();
        // Made first: without the watch it is ended here.
        let mut e = Encoder { child, stdin, file: file.to_path_buf(), watch: None, last: None };
        e.watch = watch?;
        Ok(e)
    }

    /// From now on it is waited for, or no longer.
    fn waits(&self, now: bool) {
        if let Some(watch) = &self.watch {
            *held(&watch.waits) = now.then(Instant::now);
        }
    }

    /// Encodes packed 8-bit grey frames, losslessly and without sound, to
    /// Matroska, each at its own time: see [`Encoder::grey_frame`].
    pub fn grey(output: &Path, width: u32, height: u32) -> Result<Encoder> {
        let mut c = ffmpeg();
        c.args(["-y", "-f", "matroska", "-i", "-", "-fps_mode", "passthrough"]);
        // Matroska counts in milliseconds. Left to itself, FFmpeg 6.1 rounds
        // the times to a frame rate it guesses, passthrough or not.
        c.args(["-enc_time_base", "1:1000"]);
        c.args(["-map_metadata", "-1", "-fflags", "+bitexact", "-flags:v", "+bitexact", "-c:v", "ffv1", "-level", "3", "-pix_fmt", "gray", "-f", "matroska"]);
        c.arg(output).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut e = Encoder::of(c, output, None)?;
        e.frame(&grey_head(width, height))?;
        Ok(e)
    }

    /// One grey frame, `at` seconds from the start. The file counts in
    /// milliseconds and no two frames may share one: of frames closer than
    /// that, which some streams have, the later is put a millisecond on.
    pub fn grey_frame(&mut self, at: f64, grey: &[u8]) -> Result<()> {
        // A cluster of its own, so its time is written in full.
        let ms = ((at * 1e3).round() as i64).max(self.last.map_or(0, |l| l + 1));
        self.last = Some(ms);
        let time = element(&[0xE7], &(ms as u64 * 1000).to_be_bytes());
        let block = 4 + grey.len();
        let mut head = vec![0x1F, 0x43, 0xB6, 0x75];
        head.extend(size(time.len() + 1 + 8 + block));
        head.extend(time);
        head.push(0xA3);
        head.extend(size(block));
        head.extend([0x81, 0, 0, 0x80]);
        self.frame(&head)?;
        self.frame(grey)
    }

    /// Give the encoder more. When it has ended, as on a full disk, this says why.
    pub fn frame(&mut self, bytes: &[u8]) -> Result<()> {
        self.waits(true);
        let taken = self.stdin.as_mut().map(|s| s.write_all(bytes));
        self.waits(false);
        match taken {
            Some(Ok(())) => Ok(()),
            _ => Err(self.ended().err().unwrap_or_else(|| err("encoding failed: the encoder stopped early"))),
        }
    }

    /// Wait for the encoder to end, and say what went wrong if anything did.
    fn ended(&mut self) -> Result<()> {
        drop(self.stdin.take());
        let mut stderr = String::new();
        let said = held(&self.child).stderr.take();
        self.waits(true);
        if let Some(mut said) = said {
            // To its end, which is the encoder's.
            let _ = said.read_to_string(&mut stderr);
        }
        let status = held(&self.child).wait().map_err(|e| err(format!("encoding: {e}")));
        self.waits(false);
        let status = status?;
        if !status.success() {
            return Err(encoding_error(&stderr, &status));
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<()> {
        self.ended()
    }
}

/// What FFmpeg said when it failed, as an error a caller can act on.
fn encoding_error(said: &str, status: &ExitStatus) -> Error {
    if said.contains("No space left") || said.contains("not enough space") {
        return Error::new(Code::NoSpace, "the disk is full: the file could not be finished and was removed. Free some space and try again");
    }
    failed("encoding", None, status, said.as_bytes())
}

/// The pictures `frame_0000.png` and on, as input: from the disk alone, as nothing but PNG, and none larger than any other picture may be.
fn numbered(c: &mut Command, folder: &Path) {
    c.args(["-max_pixels", "64000000", "-protocol_whitelist", "file", "-start_number", "0", "-f", "image2", "-pattern_type", "sequence", "-c:v", "png", "-i"]).arg(folder.join("frame_%04d.png"));
}

/// Make a film with a clear background of the pictures in `folder`: ProRes 4444, colours by BT.709, and the file says so.
pub(crate) fn clear_film(folder: &Path, frames: i64, frame_rate: Time, output: &Path, go_on: &dyn Fn() -> Result<()>) -> Result<()> {
    let mut c = ffmpeg();
    c.args(["-y", "-framerate", &format!("{}/{}", frame_rate.num(), frame_rate.den())]);
    numbered(&mut c, folder);
    c.args(["-frames:v", &frames.to_string(), "-vf", "scale=out_color_matrix=bt709:out_range=tv,format=yuva444p10le,setparams=range=tv:colorspace=bt709:color_primaries=bt709:color_trc=bt709"]);
    c.args(["-map_metadata", "-1", "-fflags", "+bitexact", "-flags:v", "+bitexact", "-c:v", "prores_ks", "-profile:v", "4444", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv", "-f", "mov"]);
    c.arg(output);
    watched(c, "making the shot's film", go_on)
}

/// `shown` of the pictures in `folder`, evenly over all of them, side by side on grey, four in a row.
pub(crate) fn sheet_of(folder: &Path, frames: i64, shown: i64, (width, height): (u32, u32), output: &Path, go_on: &dyn Fn() -> Result<()>) -> Result<()> {
    let step = (frames + shown - 1) / shown;
    let count = (frames + step - 1) / step;
    let (across, down) = (count.min(4), (count + 3) / 4);
    let mut c = ffmpeg();
    c.arg("-y");
    numbered(&mut c, folder);
    let graph = format!("color=0x808080:s={width}x{height}:r=25[grey];[grey][0:v]overlay=shortest=1:format=rgb,select='not(mod(n\\,{step}))',scale=480:-2,format=rgb24,tile={across}x{down}");
    c.args(["-filter_complex", &graph, "-frames:v", "1", "-update", "1", "-f", "image2", "-c:v", "png"]).arg(output);
    watched(c, "making the shot's sheet", go_on)
}

/// The length of a Matroska element, in the eight bytes it may always take.
fn size(n: usize) -> [u8; 8] {
    (n as u64 | 1 << 56).to_be_bytes()
}

fn element(id: &[u8], body: &[u8]) -> Vec<u8> {
    [id, &size(body.len()), body].concat()
}

/// The start of a Matroska stream of raw grey frames, times in microseconds.
/// Raw video on a pipe has no times of its own; this has.
fn grey_head(width: u32, height: u32) -> Vec<u8> {
    let video = [element(&[0xB0], &width.to_be_bytes()), element(&[0xBA], &height.to_be_bytes()), element(&[0x2E, 0xB5, 0x24], b"Y800")].concat();
    let track = [element(&[0xD7], &[1]), element(&[0x73, 0xC5], &[1]), element(&[0x83], &[1]), element(&[0x86], b"V_UNCOMPRESSED"), element(&[0xE0], &video)].concat();
    let info = [element(&[0x2A, 0xD7, 0xB1], &1000u32.to_be_bytes()), element(&[0x4D, 0x80], b"tomada"), element(&[0x57, 0x41], b"tomada")].concat();
    let doc = [element(&[0x42, 0x82], b"matroska"), element(&[0x42, 0x87], &[4]), element(&[0x42, 0x85], &[2])].concat();
    let mut out = element(&[0x1A, 0x45, 0xDF, 0xA3], &doc);
    // The segment goes on until the stream ends.
    out.extend([0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
    out.extend(element(&[0x15, 0x49, 0xA9, 0x66], &info));
    out.extend(element(&[0x16, 0x54, 0xAE, 0x6B], &element(&[0xAE], &track)));
    out
}

impl Drop for Encoder {
    /// Of one that has not finished, as after a cancel: it ends by itself, and nobody waits for that.
    fn drop(&mut self) {
        drop(self.stdin.take());
        drop(held(&self.child).stderr.take());
        crate::ending::gently(self.child.clone(), std::mem::take(&mut self.file));
    }
}

/// A hash of a file's size and its first, middle and last megabyte: the
/// whole file when it is no longer than three. A few milliseconds, against
/// seconds for a full SHA-256 of a long recording (decision 0044).
pub fn sampled_fingerprint(file: &Path, size: u64) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::{Read, Seek, SeekFrom};
    const MB: u64 = 1 << 20;
    let mut f = std::fs::File::open(file)?;
    let mut hasher = Sha256::new();
    hasher.update(b"tomada sampled fingerprint 1");
    hasher.update(size.to_le_bytes());
    let starts = if size <= 3 * MB { vec![(0, size)] } else { vec![(0, MB), (size / 2 - MB / 2, MB), (size - MB, MB)] };
    let mut buf = Vec::new();
    for (start, len) in starts {
        f.seek(SeekFrom::Start(start))?;
        buf.resize(len as usize, 0);
        f.read_exact(&mut buf)?;
        hasher.update(&buf);
    }
    Ok(crate::state::hex(&hasher.finalize()))
}

#[cfg(test)]
mod probe_tests {
    #[test]
    fn files_nobody_waits_for_are_not_asked() {
        let forms = Forms::default();
        let file = |n: usize| Askable { media: format!("{n}"), file: "none.mp4".into(), width: 16, height: 16, matrix: Some("bt709".into()) };
        let asking = forms.ask((0..200).map(file).collect());
        // Not there, so read as RGB8.
        assert!(forms.of("0", Duration::from_secs(60)).unwrap().is_none());
        drop(asking);
        let known = held(&forms.0 .0).files.len();
        assert!((1..200).contains(&known), "{known} were asked");
        let begun = std::time::Instant::now();
        let hangs = if cfg!(windows) { vec!["ping", "-n", "60", "127.0.0.1"] } else { vec!["sleep", "60"] };
        let program = || { let mut c = Command::new(hangs[0]); c.args(&hangs[1..]); c };
        assert!(output_within(program(), None, Duration::from_millis(100), &AtomicBool::new(false)).is_none());
        assert!(output_within(program(), None, ASKED, &AtomicBool::new(true)).is_none());
        assert!(begun.elapsed() < Duration::from_secs(5), "a program that hangs is ended");
        assert!(forms.of("199", Duration::ZERO).unwrap().is_none(), "nobody is at it");
        // They can be asked again.
        let asking = forms.ask((0..200).map(file).collect());
        // Nor does what the first left behind take any of them away.
        while held(&forms.0 .0).files.values().any(Option::is_none) {
            assert_eq!(held(&forms.0 .0).files.len(), 200);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(held(&forms.0 .0).files.len(), 200);
        drop(asking);
    }

    use super::*;

    /// As far as [`reach`] says for its pixels, however many bytes each takes.
    #[test]
    fn a_decoder_is_read_forward_as_far_with_transparency_as_without() {
        let far = reach(1920 * 1080);
        for clear in [None, Some("prores")] {
            let reader = FrameReader::open("none.mov".as_ref(), 1920, 1080, 0, 200, None, None, clear).unwrap();
            // It stands one before its first frame.
            assert!(reader.serves(far - 1, 200) && !reader.serves(far, 200), "{clear:?}");
        }
    }

    /// Every source file is opened by [`input`], with its limits. A new call
    /// that names one itself is found here: only the encoder, whose two inputs
    /// are the engine's own and of a format it states, may write `-i`.
    #[test]
    fn a_rate_rounded_to_the_clock_is_steady() {
        let at = |rate: f64, clock: f64| (0..900).map(|n| (n as f64 / rate * clock).round() as i64).collect::<Vec<_>>();
        for rate in [24000.0 / 1001.0, 25.0, 30000.0 / 1001.0, 30.0, 60.0, 120.0] {
            assert!(steady(&at(rate, 1000.0)), "{rate} in milliseconds");
            // One frame left out, or two milliseconds late, is not.
            let mut gap = at(rate, 1000.0);
            gap.remove(450);
            assert!(!steady(&gap), "{rate} with a gap");
            let mut late = at(rate, 1000.0);
            late[450] += 2;
            assert!(!steady(&late), "{rate} with a late frame");
        }
        assert!(steady(&[]) && steady(&[7]) && steady(&[0, 1, 2, 3]));
        assert!(!steady(&[0, 1, 2, 4, 5]), "a clock that counts frames: one is missing");
    }

    #[test]
    fn no_source_file_is_opened_without_limits() {
        // Every source file of the engine, its tests aside: each test module, wherever it stands, and what is after it is
        // looked at like the rest.
        let without_tests = |text: &str| {
            let (mut kept, mut lines) = (String::new(), text.lines().peekable());
            while let Some(line) = lines.next() {
                if line == "#[cfg(test)]" && lines.peek().is_some_and(|next| next.starts_with("mod ") && next.ends_with('{')) {
                    // A module at the top of a file ends with the first brace at the start of a line.
                    assert!(lines.any(|l| l == "}"), "a test module without an end");
                    continue;
                }
                kept.push_str(line);
                kept.push('\n');
            }
            kept
        };
        let spread = "fn a() {}\n#[cfg(test)]\nmod tests {\n    fn b() {}\n}\nfn c() {}\n#[cfg(test)]\nmod more {\n}\nfn d() {}\n";
        assert_eq!(without_tests(spread), "fn a() {}\nfn c() {}\nfn d() {}\n");
        let mut left = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        let mut code = std::collections::BTreeMap::new();
        while let Some(at) = left.pop() {
            for entry in std::fs::read_dir(&at).unwrap().map(|e| e.unwrap().path()) {
                if entry.is_dir() {
                    left.push(entry);
                } else if entry.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&entry).unwrap();
                    // By its path: more than one is called mod.rs.
                    let name = entry.strip_prefix(Path::new(env!("CARGO_MANIFEST_DIR")).join("src")).unwrap().to_string_lossy().replace('\\', "/");
                    code.insert(name, without_tests(&text));
                }
            }
        }
        assert!(code.len() > 20 && code["workspace.rs"].lines().count() > 3000, "{:?}", code.iter().map(|(n, t)| (n, t.lines().count())).collect::<Vec<_>>());
        let media = code.remove("media.rs").unwrap();
        // The one that starts the engine itself, to check an effect file apart. It is given no file.
        let apart = code.remove("effects/apart.rs").unwrap();
        assert!(apart.matches("Command::new").count() == 1 && apart.contains("Command::new(program)") && !apart.contains("\"-i\""));
        // The one that starts the engine itself to end what it started, with nothing but that argument.
        let together = code.remove("together.rs").unwrap();
        assert!(together.matches("Command::new").count() == 1 && together.contains("Command::new(program).arg(super::FLAG).stdin") && !together.contains("\"-i\""));
        // The one that starts the person's Tomada app, which opens films in its own way: the app itself, and a Mac's `open` on it.
        let watching = code.remove("watching.rs").unwrap();
        assert!(watching.matches("Command::new").count() == 2 && watching.contains("Command::new(exe)") && watching.contains("Command::new(\"/usr/bin/open\")"));
        assert!(["\"-i\"", "ffprobe\"", "TOMADA_FFMPEG\""].iter().all(|word| !watching.contains(word)));
        // And the one that unpacks the cutout models it downloaded and checked, with the system's `tar`.
        let models = code.remove("cutout/models.rs").unwrap();
        assert!(models.matches("Command::new").count() == 1 && models.contains("Command::new(tar)") && !models.contains("\"-i\""));
        // The one that speaks to Blender, whose program was downloaded and checked, and the one that starts
        // Blender's side: as itself on Linux, under `sandbox-exec` on a Mac, and with `icacls` before it on Windows.
        let shots = code.remove("shots/mod.rs").unwrap();
        assert!(shots.matches("Command::new").count() == 1 && shots.contains("Command::new(self.ba)") && !shots.contains("\"-i\""));
        let walls = code.remove("shots/walls.rs").unwrap();
        assert!(walls.matches("Command::new").count() == 3 && ["(order.program)", "(SANDBOX)", "(icacls)"].iter().all(|p| walls.contains(&format!("Command::new{p}"))) && !walls.contains("\"-i\""));
        assert_eq!((shots.matches("together::with_engine(").count(), walls.matches("together::with_engine(").count()), (1, 2), "on Windows it is in the engine's job");
        // A file of tests is left out when its module is one for tests alone.
        let tests: Vec<String> = code.keys().filter(|n| n.ends_with("/tests.rs")).cloned().collect();
        for name in tests {
            assert!(code[&name.replace("tests.rs", "mod.rs")].contains("#[cfg(test)]\nmod tests;"), "{name} is part of the engine");
            code.remove(&name);
        }
        for (name, text) in &code {
            for call in ["Command::new", "process::Command", "\"-i\"", "ffprobe\"", "TOMADA_FFMPEG\""] {
                assert!(!text.contains(call), "{name} has {call}: programs are started by media.rs");
            }
        }
        let encoder = media.find("impl Encoder").unwrap();
        assert_eq!(media[..encoder].matches("\"-i\"").count(), 5, "`input`, `long_input`, `still_input`, the trial frame the engine makes itself, on a pipe, and the test picture the card's encoder is tried with");
        // That one is made by FFmpeg and is no file: only its size and rate are the project's, and those are numbers.
        assert_eq!(media[..encoder].matches("\"-f\", \"lavfi\", \"-i\", &format!(\"testsrc2=size={width}x{height}:rate={}/{}\", frame_rate.num(), frame_rate.den()), ").count(), 1);
        assert_eq!(media[..encoder].matches("\"-f\", \"rawvideo\", \"-pix_fmt\", &says.pix_fmt, \"-s\", \"162x91\", \"-protocol_whitelist\", \"pipe,fd\", \"-i\", \"-\"").count(), 1);
        // The file the engine has opened itself, with the same formats, and nothing else that could be opened.
        assert_eq!(media[..encoder].matches("\"-format_whitelist\", FORMATS, \"-protocol_whitelist\", \"fd\", \"-fd\", \"0\", \"-i\", \"fd:\"]").count(), 1);
        // Both read from the disk and from nowhere else, and a picture as what was found in it.
        assert_eq!(media[..encoder].matches("\"-protocol_whitelist\", \"file\", \"-i\"]").count(), 2);
        assert_eq!(media[..encoder].matches("\"-max_pixels\", \"64000000\", \"-f\", demuxer, \"-protocol_whitelist\"").count(), 1);
        // Two of raw pictures and sound, one of a matte's frames on its pipe, and one of the pictures of a shot.
        assert_eq!(media[encoder..].matches("\"-i\"").count(), 4);
        assert_eq!(media[encoder..].matches("\"-max_pixels\", \"64000000\", \"-protocol_whitelist\", \"file\", \"-start_number\"").count(), 1);
        assert_eq!(media[encoder..].matches("\"-f\", \"matroska\", \"-i\", \"-\"").count(), 1);
        assert_eq!(media[encoder..].matches("\"-f\", \"rawvideo\"").count() + media[encoder..].matches("\"-f\", \"f32le\"").count(), 2);
        // Everything that is started ends with the engine.
        for (name, text) in [("media.rs", &media), ("effects/apart.rs", &apart), ("cutout/models.rs", &models)] {
            assert_eq!(text.matches("together::with_engine(").count(), 1, "{name}");
        }
        assert_eq!(media.matches(".spawn().map_err").count(), 1, "all in `spawn_at`");
        assert_eq!(media.matches("Command::new(").count(), 4, "ffmpeg, ffprobe twice and the decoder's version");
    }

    /// Its messages come before its sound here, and are more than a pipe holds.
    #[test]
    fn a_decoder_with_much_to_say_is_counted_to_its_end() {
        let mut c = Command::new(program("TOMADA_FFMPEG", "ffmpeg"));
        c.args(["-v", "trace", "-f", "lavfi", "-i", "sine=r=48000:d=20", "-af", "asetnsamples=64,ashowinfo", "-f", "f32le", "-"]);
        let (send, counted) = std::sync::mpsc::channel();
        std::thread::spawn(move || send.send(count_from(c, "sine".as_ref(), 1, &std::sync::atomic::AtomicBool::new(false))));
        assert_eq!(counted.recv_timeout(std::time::Duration::from_secs(60)).expect("it hangs").unwrap(), 960_000);
    }

    #[test]
    fn picked_frames_and_parts_are_those_of_the_whole() {
        let dir = std::env::temp_dir().join(format!("tomada-picked-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("film.mp4");
        let made = Command::new(program("TOMADA_FFMPEG", "ffmpeg")).args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=160x90:r=30:d=3", "-pix_fmt", "yuv420p", "-g", "30"]).arg(&file).status().unwrap();
        assert!(made.success());
        let (_, index) = probe(&file, "", "", "", 0).unwrap();
        let mut whole = FrameReader::open(&file, 160, 90, 0, 89, None, None, None).unwrap();
        let all: Vec<Vec<u8>> = (0..90).map(|i| whole.frame(i).unwrap().to_vec()).collect();
        for wanted in [vec![0, 6, 12, 89], vec![40, 41, 71], vec![88]] {
            let mut got = Vec::new();
            picked_frames(&file, 160, 90, &index, &wanted, |i, rgb| { got.push((i, rgb.to_vec())); true }).unwrap();
            assert_eq!(got.len(), wanted.len());
            for (i, rgb) in got {
                assert!(rgb == all[wanted[i] as usize], "{wanted:?}: the one at {i}");
            }
        }
        // Odd sides: to the very last row and column. In grey, as colour is not kept so exactly there. (testsrc2 itself makes even sides only.)
        let odd = dir.join("odd.mkv");
        let made = Command::new(program("TOMADA_FFMPEG", "ffmpeg")).args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=162x92:r=30:d=0.2,hue=s=0,format=yuv420p,crop=161:91:0:0:exact=1", "-pix_fmt", "yuv420p", "-c:v", "ffv1"]).arg(&odd).status().unwrap();
        assert!(made.success());
        let all_of = FrameReader::open(&odd, 161, 91, 0, 2, None, None, None).unwrap().frame(2).unwrap().to_vec();
        let mut part = FrameReader::open_part(&odd, (20, 10, 141, 81), 91, 0, 2, None, None).unwrap();
        let rgb = part.frame(2).unwrap();
        for row in 0..81 {
            assert!(rgb[row * 141 * 3..][..141 * 3] == all_of[((10 + row) * 161 + 20) * 3..][..141 * 3], "odd, row {row}");
        }
        // A transport stream has no list of its frames, and a seek in it may land late.
        let stream = dir.join("film.ts");
        let made = Command::new(program("TOMADA_FFMPEG", "ffmpeg")).args(["-v", "error", "-y", "-i"]).arg(&file).args(["-c:v", "libx264", "-g", "45", "-bf", "3"]).arg(&stream).status().unwrap();
        assert!(made.success());
        let (_, late) = probe(&stream, "", "", "", 0).unwrap();
        let mut whole = FrameReader::open(&stream, 160, 90, 0, 89, None, None, None).unwrap();
        let of: Vec<Vec<u8>> = (0..90).map(|i| whole.frame(i).unwrap().to_vec()).collect();
        // The last from before a key frame, 45, to after it: where a seek that lands on
        // that one would give the later two for the first two.
        for wanted in [[1, 4, 7], [7, 10, 13], [30, 33, 36], [60, 63, 66], [83, 86, 89], [40, 46, 52]] {
            let mut n = 0;
            picked_frames(&stream, 160, 90, &late, &wanted, |i, rgb| {
                assert!(rgb == of[wanted[i] as usize], "{wanted:?}: the one at {i}");
                n += 1;
                true
            }).unwrap_or_else(|e| panic!("{wanted:?}: {e}"));
            assert_eq!(n, 3, "{wanted:?}");
            // A reader for these alone gives them, passing one by, and no other.
            let mut some = FrameReader::open_among(&stream, 160, 90, &wanted, &late, None, None, None, None).unwrap();
            for f in [wanted[0], wanted[2]] {
                assert!(some.reaches(f) && some.frame(f).unwrap() == &of[f as usize][..], "{wanted:?}: {f}");
            }
            assert!(!some.reaches(wanted[1]) && some.frame(wanted[2] + 1).is_err());
            let mut some = FrameReader::open_among(&stream, 160, 90, &wanted, &late, None, None, None, None).unwrap();
            assert!(!some.reaches(wanted[0] + 1) && some.frame(wanted[0] + 1).is_err(), "{wanted:?}: one between them");
        }
        // However many there are, FFmpeg takes them.
        let many = any(&(0..400).map(|f| format!("eq(n,{f})")).collect::<Vec<_>>());
        let depth = many.chars().scan(0, |at, c| { *at += (c == '(') as i32 - (c == ')') as i32; Some(*at) }).max();
        assert!(depth <= Some(12) && many.matches("eq(").count() == 400, "{depth:?}");
        let mut n = 0;
        picked_frames(&file, 160, 90, &index, &[1, 2, 3], |_, _| { n += 1; n < 2 }).unwrap();
        assert_eq!(n, 2, "stops when told");
        let (x, y, w, h) = (20usize, 10usize, 60usize, 40usize);
        let mut part = FrameReader::open_part(&file, (20, 10, 60, 40), 90, 50, 52, index.seek(50, 52).as_ref(), None).unwrap();
        let rgb = part.frame(51).unwrap();
        // Beside the cut, colour is mixed from fewer neighbours; four pixels in it is the same.
        for row in 4..h - 4 {
            let of = &all[51][((y + row) * 160 + x + 4) * 3..][..(w - 8) * 3];
            assert!(&rgb[(row * w + 4) * 3..][..(w - 8) * 3] == of, "row {row}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_live_decoder_that_arrived_too_late_starts_further_back() {
        let dir = std::env::temp_dir().join(format!("tomada-late-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("film.mp4");
        let made = Command::new(program("TOMADA_FFMPEG", "ffmpeg")).args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=160x90:r=30:d=4", "-pix_fmt", "yuv420p", "-g", "30"]).arg(&file).status().unwrap();
        assert!(made.success());
        let (_, index) = probe(&file, "", "", "", 0).unwrap();
        let want = FrameReader::open(&file, 160, 90, 0, 119, None, None, None).unwrap().frame(40).unwrap().to_vec();
        // Sent to the key frame at 60, from where the 40th never comes.
        let late = Seek { at: index.seek(60, 119).unwrap().at, ..index.seek(40, 119).unwrap() };
        let mut reader = FrameReader::open_live(&file, 160, 90, 40, 119, Some(late), None, "hash", 4, None, None).unwrap();
        assert!(reader.frame(40).unwrap() == want);
        assert_eq!(reader.aside.as_ref().unwrap().again, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A driver that hangs holds nobody for ever: the encoder is ended, whether it takes no more or never finishes.
    #[cfg(unix)]
    #[test]
    fn an_encoder_that_hangs_is_ended() {
        let hangs = |script: &str| {
            let mut c = std::process::Command::new("sh");
            c.args(["-c", script]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
            Encoder::of(c, Path::new("hangs"), Some(Duration::from_millis(400))).unwrap()
        };
        let begun = Instant::now();
        let mut e = hangs("exec sleep 60");
        assert!((0..100).any(|_| e.frame(&[0; 1 << 20]).is_err()), "it takes no more");
        assert!(hangs("exec 0<&-; exec sleep 60").finish().is_err());
        assert!(begun.elapsed() < Duration::from_secs(20), "{:?}", begun.elapsed());
        // One that is slow to be asked, and quick to answer, goes on.
        let mut e = hangs("cat > /dev/null");
        for _ in 0..3 {
            e.frame(&[0; 100]).unwrap();
            std::thread::sleep(Duration::from_millis(500));
        }
        e.finish().unwrap();
    }

    /// An encoder that isn't wanted any more: nobody waits for it, it may end by itself, and is stopped when it doesn't.
    /// Its file is let go of before anything else is done with it.
    #[cfg(unix)]
    #[test]
    fn an_encoder_that_is_given_up_ends_by_itself() {
        let dir = std::env::temp_dir().join(format!("tomada-given-up-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let given_up = |script: &str, file: &Path| {
            let mut c = std::process::Command::new("sh");
            c.args(["-c", script, "sh"]).arg(file).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
            let mut e = Encoder::of(c, file, None).unwrap();
            e.frame(&[0; 1000]).unwrap();
            let (child, begun) = (e.child.clone(), Instant::now());
            drop(e);
            assert!(begun.elapsed() < Duration::from_millis(500), "nobody waits: {:?}", begun.elapsed());
            (child, begun)
        };
        let seen = |file: &Path| {
            let (file, (tell, told)) = (file.to_path_buf(), channel());
            crate::ending::then(&file.clone(), move || tell.send(std::fs::read_to_string(&file).unwrap_or_default()).unwrap());
            told
        };
        // Its input has ended, and it finishes what it was at.
        let file = dir.join("gently");
        let (child, _) = given_up("cat > /dev/null; sleep 0.3; echo whole > \"$1\"", &file);
        assert_eq!(seen(&file).recv_timeout(Duration::from_secs(10)).unwrap(), "whole\n");
        assert!(held(&child).try_wait().unwrap().unwrap().success());
        // One that doesn't end is stopped, and another for the same file waits for that.
        let file = dir.join("stopped");
        let (child, begun) = given_up("cat > /dev/null; echo part > \"$1\"; exec sleep 60", &file);
        let told = seen(&file);
        crate::ending::wait(&file);
        let took = begun.elapsed();
        assert!(took >= Duration::from_secs(2) && took < Duration::from_secs(10), "{took:?}");
        assert_eq!(told.try_recv().unwrap(), "part\n", "done before anybody goes on");
        assert!(!held(&child).try_wait().unwrap().unwrap().success());
        // Of a file that nobody holds it is done now.
        assert_eq!(seen(&file).try_recv().unwrap(), "part\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn grey_frames_keep_their_own_times_and_a_dead_encoder_is_noticed() {
        let dir = std::env::temp_dir().join(format!("tomada-grey-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A phone's: some late, two 8 ms apart, one long gap.
        // Steady at first, which some versions of FFmpeg take for the rate of all of it.
        let mut times: Vec<f64> = (0..60).map(|i| i as f64 / 30.0).collect();
        times.extend([0.0, 0.033, 0.070, 0.078, 0.133, 0.4, 0.433, 0.449].map(|t| 2.0 + t));
        let file = dir.join("grey.mkv");
        let mut e = Encoder::grey(&file, 32, 18).unwrap();
        for (i, t) in times.iter().enumerate() {
            e.grey_frame(*t, &[i as u8 * 3; 32 * 18]).unwrap();
        }
        e.finish().unwrap();
        let (info, index) = probe(&file, "", "", "", 0).unwrap();
        assert_eq!(info.video.unwrap().frames, times.len() as u64, "each frame once");
        for (i, t) in times.iter().enumerate() {
            assert!((index.time_of(i as i64).unwrap().as_f64() - t).abs() < 0.0011, "frame {i}: {:?}", index);
        }
        let mut read = FrameReader::open(&file, 32, 18, 0, times.len() as i64 - 1, None, None, None).unwrap();
        for i in 0..times.len() as i64 {
            assert_eq!(read.frame(i).unwrap()[0], i as u8 * 3, "brightness as given");
        }
        // Closer together than the file can say: still one after another.
        let close = dir.join("close.mkv");
        let mut e = Encoder::grey(&close, 32, 18).unwrap();
        for at in [0.0, 0.0001, 0.0002, 0.0333, 0.0335, 0.0667] {
            e.grey_frame(at, &[9; 32 * 18]).unwrap();
        }
        e.finish().unwrap();
        let (_, index) = probe(&close, "", "", "", 0).unwrap();
        let ms: Vec<i64> = (0..6).map(|i| (index.time_of(i).unwrap().as_f64() * 1e3).round() as i64).collect();
        assert_eq!(ms, [0, 1, 2, 33, 34, 67]);
        // Nowhere to write: said while frames are given, not at the end.
        let mut e = Encoder::grey(&dir.join("none").join("grey.mkv"), 320, 180).unwrap();
        let died = (0..2000).find_map(|i| e.grey_frame(i as f64 / 30.0, &[9; 320 * 180]).err()).expect("the encoder ended");
        assert!(died.message.contains("encoding failed"), "{died}");
        assert_eq!(encoding_error("av_interleaved_write_frame(): No space left on device", &ExitStatus::default()).code, Code::NoSpace);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn audio_fields_that_cannot_be_used_are_refused_before_anything_starts() {
        let ok = serde_json::json!({ "sample_rate": "48000", "channels": 2, "start_pts": 1024, "time_base": "1/48000" });
        assert_eq!(audio_fields(&ok).unwrap(), (48000, 2, Time::new(1024, 48000).unwrap()));
        let overflow = serde_json::json!({ "sample_rate": "48000", "channels": 2, "start_pts": i64::MAX, "time_base": "1000/1" });
        assert!(audio_fields(&overflow).unwrap_err().message.contains("start time"));
        for bad in [serde_json::json!({ "channels": 2 }), serde_json::json!({ "sample_rate": "0", "channels": 2 }), serde_json::json!({ "sample_rate": "48000" })] {
            assert!(audio_fields(&bad).is_err(), "{bad}");
        }
    }
}
