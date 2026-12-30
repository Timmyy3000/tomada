//! The two models a cutout is made with, where they come from, and running
//! them. Nothing here reaches the network unless a call asks for a download.
//!
//! SAM 2.1 tiny tells one person from another; MODNet draws the soft edge.
//! Both are Apache-2.0, code and weights.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, OnceLock, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ort::session::builder::GraphOptimizationLevel;
use ort::session::{Session, SessionOutputs};
use ort::value::Tensor;
use sha2::{Digest, Sha256};

use super::grid::G;
use super::kept::Kept;
use super::{Candidate, Models, Prompt, Rect, SEE};
use crate::contract::{Agreed, Code, Error, Result};
use crate::memory;

/// One file to download: where it is kept in the models folder, where it
/// comes from, pinned, and what it must be.
pub(crate) struct Source {
    pub path: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub bytes: u64,
}

macro_rules! sam {
    ($file:literal) => {
        concat!(
            "https://huggingface.co/onnx-community/sam2.1-hiera-tiny-ONNX/resolve/b9034919d2d898944252ac8984061e0efa48ed21/onnx/",
            $file
        )
    };
}

const SEER: &str = "sam2.1-tiny/vision_encoder_fp16.onnx";
const PICKER: &str = "sam2.1-tiny/prompt_encoder_mask_decoder.onnx";
const EDGES: &str = "modnet/model.onnx";

const FILES: &[Source] = &[
    Source {
        path: SEER,
        url: sam!("vision_encoder_fp16.onnx"),
        sha256: "7773e79d589dada8e1e630cc7eb18b17b2c5b4faeb1eaab5ebf9df618ecbd50a",
        bytes: 314_925,
    },
    Source {
        path: "sam2.1-tiny/vision_encoder_fp16.onnx_data",
        url: sam!("vision_encoder_fp16.onnx_data"),
        sha256: "a4dd3759e9b6a476d991fb3493787992e78777e51462695e1bede71ae258103e",
        bytes: 67_005_504,
    },
    Source {
        path: PICKER,
        url: sam!("prompt_encoder_mask_decoder.onnx"),
        sha256: "874414704c5d686db7d206a35f6e15d26563d50c8c4468fccc6739bd7e491dcf",
        bytes: 213_114,
    },
    Source {
        path: "sam2.1-tiny/prompt_encoder_mask_decoder.onnx_data",
        url: sam!("prompt_encoder_mask_decoder.onnx_data"),
        sha256: "e9874d900dd4134ed60eab1e97910327c2419e0b2954485d8fd6e7f1a1470f47",
        bytes: 20_958_208,
    },
    Source {
        path: EDGES,
        url: "https://huggingface.co/Xenova/modnet/resolve/fa2fa546052fba4c08921230a26cc69a333fca12/onnx/model.onnx",
        sha256: "07c308cf0fc7e6e8b2065a12ed7fc07e1de8febb7dc7839d7b7f15dd66584df9",
        bytes: 25_888_640,
    },
];

/// ONNX Runtime as its makers publish it for this platform: an archive,
/// unpacked beside itself, and where the library is in it.
pub(crate) struct Runtime {
    pub archive: Source,
    pub library: &'static str,
}

/// The build with DirectML, which runs on any maker's graphics card.
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
const RUNTIME: Option<Runtime> = Some(Runtime {
    archive: Source { path: "onnxruntime-1.24.4-directml/onnxruntime.whl", url: "https://files.pythonhosted.org/packages/88/ea/33814eb0ec96775eda4c1d30b0d86e91d7d2cd0d84c66d3915aef0e06fa3/onnxruntime_directml-1.24.4-cp312-cp312-win_amd64.whl", sha256: "f2ecb68b7b7b259d2ef3112ae760149f9b5a1e7c0fbb73d539da6250a648a614", bytes: 25_111_930 },
    library: "onnxruntime-1.24.4-directml/onnxruntime/capi/onnxruntime.dll",
});
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const RUNTIME: Option<Runtime> = Some(Runtime {
    archive: Source {
        path: "onnxruntime-1.23.2-cpu/onnxruntime.tgz",
        url: "https://github.com/microsoft/onnxruntime/releases/download/v1.23.2/onnxruntime-linux-x64-1.23.2.tgz",
        sha256: "1fa4dcaef22f6f7d5cd81b28c2800414350c10116f5fdd46a2160082551c5f9b",
        bytes: 8_309_231,
    },
    library: "onnxruntime-1.23.2-cpu/onnxruntime-linux-x64-1.23.2/lib/libonnxruntime.so.1.23.2",
});
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const RUNTIME: Option<Runtime> = Some(Runtime {
    archive: Source {
        path: "onnxruntime-1.23.2-cpu/onnxruntime.tgz",
        url: "https://github.com/microsoft/onnxruntime/releases/download/v1.23.2/onnxruntime-osx-arm64-1.23.2.tgz",
        sha256: "b4d513ab2b26f088c66891dbbc1408166708773d7cc4163de7bdca0e9bbb7856",
        bytes: 9_999_931,
    },
    library: "onnxruntime-1.23.2-cpu/onnxruntime-osx-arm64-1.23.2/lib/libonnxruntime.1.23.2.dylib",
});
#[cfg(not(any(
    all(target_os = "windows", target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
)))]
const RUNTIME: Option<Runtime> = None;

/// The models folder: `TOMADA_MODELS`, `models` in `TOMADA_HOME`, or the
/// per-user local data folder.
fn folder() -> Result<PathBuf> {
    let own = std::env::var_os("TOMADA_MODELS").filter(|v| !v.is_empty()).map(PathBuf::from);
    let found = own.or_else(|| crate::session::local().map(|d| d.join("models")));
    found.ok_or_else(|| Error::new(Code::NotFound, "no models folder: set TOMADA_MODELS to a folder for the cutout models"))
}

fn io(what: &str, path: &Path, e: std::io::Error) -> Error {
    let code = if e.kind() == std::io::ErrorKind::StorageFull {
        Code::NoSpace
    } else {
        Code::Io
    };
    Error::new(code, format!("{what} {}: {e}", path.display()))
}

/// The files still to download. One is in place when it is there at its
/// size: it is only put there after its checksum passed.
fn missing(dir: &Path, files: &'static [Source], runtime: &'static Runtime) -> Vec<&'static Source> {
    let mut out: Vec<&Source> = files
        .iter()
        .filter(|s| !std::fs::metadata(dir.join(s.path)).is_ok_and(|m| m.is_file() && m.len() == s.bytes))
        .collect();
    if !dir.join(runtime.library).is_file() {
        out.push(&runtime.archive);
    }
    out
}

/// The models of one tool, and what is said of them. Every tool shares the
/// models folder and the runtime in it, which a process loads once.
pub(crate) struct Need {
    pub tool: &'static str,
    pub files: &'static [Source],
    /// Why there is nothing to run them, and what to do instead.
    pub nowhere: &'static str,
    /// What is missing, what it is for, and the size as `{size}`.
    pub offer: &'static str,
    /// Whether this engine has said what the download is.
    pub said: AtomicBool,
}

static CUTOUTS: Need = Need {
    tool: "matte_make",
    files: FILES,
    nowhere: "matte_make cannot run its models on this kind of machine. A matte made elsewhere works here: import the video with media_import and give it to set_mask as matte",
    offer: "The cutout models are not on this machine. To cut people out of a video Tomada needs a {size} download from huggingface.co and the makers of ONNX Runtime",
    said: AtomicBool::new(false),
};

/// Have the cutout models in place: as they are, or downloaded when
/// `download` says the user agreed. Gives their folder.
pub fn ready(download: &Agreed, progress: &dyn Fn(f64), cancelled: &dyn Fn() -> bool) -> Result<PathBuf> {
    have(&CUTOUTS, download, progress, cancelled)
}

/// [`ready`] for the models of any tool.
pub(crate) fn have(need: &'static Need, download: &Agreed, progress: &dyn Fn(f64), cancelled: &dyn Fn() -> bool) -> Result<PathBuf> {
    static RUNTIME_HERE: Option<Runtime> = RUNTIME;
    let runtime = RUNTIME_HERE.as_ref().ok_or_else(|| Error::new(Code::Unsupported, need.nowhere))?;
    have_with(need, runtime, download, progress, cancelled)
}

/// [`have`] for a tool with an archive of its own instead of the runtime of the models.
pub(crate) fn have_with(need: &'static Need, runtime: &'static Runtime, download: &Agreed, progress: &dyn Fn(f64), cancelled: &dyn Fn() -> bool) -> Result<PathBuf> {
    let dir = folder()?;
    let todo = missing(&dir, need.files, runtime);
    if todo.is_empty() {
        return Ok(dir);
    }
    let size = format!("{} MB", todo.iter().map(|s| s.bytes).sum::<u64>().div_ceil(1_000_000));
    let phrase = phrase(&size, &todo);
    let all: Vec<&Source> = need.files.iter().chain([&runtime.archive]).collect();
    // Who agreed to more, of which a part has arrived since, need not be asked again.
    let went_on = matches!(download, Agreed::To(what) if agreed_to_more(what, &todo, &all));
    if !went_on && !agreed(&need.said, download, &phrase) {
        let early = match download {
            Agreed::Said(false) => "",
            Agreed::Said(true) => "download: true counts only once the user has been told the size. ",
            Agreed::To(_) => "download is not what stands for the files missing now. ",
        };
        let offer = need.offer.replace("{size}", &size);
        return Err(Error::new(Code::NotFound, format!("{early}{offer}, kept in {}. After that it works without a connection, and the footage never leaves the machine. Ask the user, and when they agree call {} again with download: {phrase:?}. That holds in any session. A call that is cut off is no loss: the same call again goes on where it stopped", dir.display(), need.tool)));
    }
    fetch(&dir, &all, Some(runtime), progress, cancelled)?;
    Ok(dir)
}

/// What stands for a yes to these files: their size, and a code made from
/// their checksums. The size alone is in our documents, and whoever read it
/// there could agree without asking anyone.
fn phrase(size: &str, files: &[&Source]) -> String {
    let sums: String = files.iter().map(|s| s.sha256).collect();
    format!("{size} {}", &crate::state::sha256_hex(sums.as_bytes())[..6])
}

/// Whether `what` was the phrase when `todo` was missing and more of `all`.
fn agreed_to_more(what: &str, todo: &[&Source], all: &[&Source]) -> bool {
    let missing = |s: &Source| todo.iter().any(|t| t.path == s.path);
    let here: Vec<&Source> = all.iter().filter(|s| !missing(s)).copied().collect();
    // A handful of files: every choice of those that may have been missing too.
    (1u32..1 << here.len().min(12)).any(|bits| {
        let was: Vec<&Source> = all.iter().filter(|s| missing(s) || here.iter().position(|h| h.path == s.path).is_some_and(|i| i < 12 && bits >> i & 1 == 1)).copied().collect();
        what == phrase(&format!("{} MB", was.iter().map(|s| s.bytes).sum::<u64>().div_ceil(1_000_000)), &was)
    })
}

/// Whether the user can have agreed: only after what they agree to was said,
/// by this engine, or by an earlier one when they repeat the phrase it gave.
fn agreed(said: &AtomicBool, download: &Agreed, phrase: &str) -> bool {
    let said = said.swap(true, Ordering::Relaxed);
    match download {
        Agreed::Said(yes) => said && *yes,
        Agreed::To(what) => what == phrase,
    }
}

/// How long a server may send nothing before a download gives up.
const STALLED: Duration = Duration::from_secs(30);

/// Hold the models folder for one download, waiting for another engine's to end.
fn hold(dir: &Path, cancelled: &dyn Fn() -> bool) -> Result<std::fs::File> {
    let path = dir.join(".lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| io("opening", &path, e))?;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::WouldBlock) if cancelled() => {
                return Err(Error::new(Code::Cancelled, "cancelled while another Tomada was downloading the models"))
            }
            Err(std::fs::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(200)),
            Err(std::fs::TryLockError::Error(e)) => return Err(io("locking", &path, e)),
        }
    }
}

/// Download those of `files` that are not in `dir`. Each is put in place as
/// soon as its size and SHA-256 are right, and what has come of one that is
/// cut off stays in `.partial`, so that the next call goes on from there.
/// One download at a time: two engines may ask at once, and what the first
/// put in place the second finds there and leaves alone.
fn fetch(dir: &Path, files: &[&Source], runtime: Option<&Runtime>, progress: &dyn Fn(f64), cancelled: &dyn Fn() -> bool) -> Result<()> {
    std::fs::create_dir_all(dir).map_err(|e| io("making", dir, e))?;
    let _held = hold(dir, cancelled)?;
    // What engines before this one left behind cannot be gone on from.
    for left in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if left.file_name().to_string_lossy().starts_with(".partial-") {
            let _ = std::fs::remove_dir_all(left.path());
        }
    }
    let there = |s: &Source| match runtime.filter(|r| r.archive.path == s.path) {
        Some(r) => dir.join(r.library).is_file(),
        None => std::fs::metadata(dir.join(s.path)).is_ok_and(|m| m.is_file() && m.len() == s.bytes),
    };
    let todo: Vec<&Source> = files.iter().filter(|s| !there(s)).copied().collect();
    let need: u64 = todo.iter().map(|s| s.bytes).sum();
    // An archive is unpacked beside itself, to about four times its size.
    let unpacked = if files.len() == 1 { need * 4 } else { need / 2 };
    crate::paths::room_for(dir, need + unpacked)?;
    let staging = dir.join(".partial");
    std::fs::create_dir_all(&staging).map_err(|e| io("making", &staging, e))?;
    let place = |from: &Path, to: &Path| -> Result<()> {
        let parent = to.parent().expect("a file has a folder");
        std::fs::create_dir_all(parent).map_err(|e| io("making", parent, e))?;
        std::fs::rename(from, to).map_err(|e| io("putting in place", to, e))
    };
    let mut done = 0;
    for s in &todo {
        // By what it is to be: another version of a file never goes on from this one.
        let part = staging.join(s.sha256);
        download(s, &part, &|got| progress((done + got) as f64 / need as f64), cancelled, STALLED)?;
        done += s.bytes;
        let Some(r) = runtime.filter(|r| r.archive.path == s.path) else {
            place(&part, &dir.join(s.path))?;
            continue;
        };
        let top = Path::new(r.library).components().next().expect("a library has a folder");
        let _ = std::fs::remove_dir_all(staging.join(top));
        place(&part, &staging.join(s.path))?;
        unpack(&staging.join(s.path), &staging.join(r.library))?;
        // Only ever a folder without its library in it: see `there`.
        let _ = std::fs::remove_dir_all(dir.join(top));
        place(&staging.join(top), &dir.join(top))?;
    }
    let _ = std::fs::remove_dir_all(&staging);
    Ok(())
}

/// The hash so far of all there is to read, and how much that is.
fn hashed(mut from: impl Read) -> std::io::Result<(Sha256, u64)> {
    let mut hash = Sha256::new();
    let got = std::io::copy(&mut from, &mut hash)?;
    Ok((hash, got))
}

/// Downloads into `to`, on from what is in it already.
fn download(s: &Source, to: &Path, progress: &dyn Fn(u64), cancelled: &dyn Fn() -> bool, patience: Duration) -> Result<()> {
    let failed = |e: String| Error::new(Code::Io, format!("downloading {}: {e}", s.url));
    // The network is waited for on another thread, so a cancel is heard and a
    // stall noticed whatever the server does. That thread ends by its own
    // timeouts, and keeps nothing.
    let (mut hash, mut got) = (Sha256::new(), 0u64);
    // What can't be read to its end is not gone on from: the rest would land behind bytes that were never checked.
    if let Some(before) = std::fs::File::open(to).ok().and_then(|f| hashed(f).ok()).filter(|b| b.1 <= s.bytes) {
        (hash, got) = before;
    }
    let from = got;
    let (send, pieces) = sync_channel::<std::result::Result<Vec<u8>, String>>(8);
    let url = s.url;
    std::thread::spawn(move || {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_resolve(Some(patience))
            .timeout_connect(Some(patience))
            .timeout_recv_response(Some(patience))
            .timeout_per_read(Some(patience))
            .build()
            .into();
        let asked = match from {
            0 => agent.get(url).call(),
            _ => agent.get(url).header("range", format!("bytes={from}-")).call(),
        };
        let mut body: Box<dyn Read> = match asked {
            // The rest, or from a server that knows no ranges all of it again.
            Ok(r) if from > 0 && r.status() != 206 => {
                let mut whole = r.into_body().into_reader();
                if let Err(e) = std::io::copy(&mut (&mut whole).take(from), &mut std::io::sink()) {
                    return drop(send.send(Err(e.to_string())));
                }
                Box::new(whole)
            }
            Ok(r) => Box::new(r.into_body().into_reader()),
            Err(e) => return drop(send.send(Err(e.to_string()))),
        };
        loop {
            let mut piece = vec![0u8; 1 << 18];
            let read = body.read(&mut piece).map_err(|e| e.to_string());
            let over = !matches!(read, Ok(1..));
            let piece = read.map(|n| {
                piece.truncate(n);
                piece
            });
            if send.send(piece).is_err() || over {
                return;
            }
        }
    });
    // Not opened for appending: Windows gives such a handle no right to cut the file to nothing.
    let mut file = std::fs::OpenOptions::new().create(true).write(true).truncate(from == 0).open(to).map_err(|e| io("writing", to, e))?;
    std::io::Seek::seek(&mut file, std::io::SeekFrom::End(0)).map_err(|e| io("writing", to, e))?;
    let mut heard = Instant::now();
    while got < s.bytes {
        if cancelled() {
            return Err(Error::new(Code::Cancelled, "cancelled: the download was stopped. What has come is kept, and the same call again goes on from there"));
        }
        let piece = match pieces.recv_timeout(Duration::from_millis(100)) {
            Ok(piece) => piece.map_err(failed)?,
            Err(RecvTimeoutError::Timeout) if heard.elapsed() < patience => continue,
            Err(_) => {
                return Err(failed(format!(
                    "the server stopped sending for {} seconds. What has come is kept: call again to go on from there, or check the connection",
                    patience.as_secs()
                )))
            }
        };
        heard = Instant::now();
        if piece.is_empty() {
            return Err(failed(format!("it ended after {got} of {} bytes. What has come is kept: call again to go on from there", s.bytes)));
        }
        hash.update(&piece);
        file.write_all(&piece).map_err(|e| io("writing", to, e))?;
        got += piece.len() as u64;
        progress(got);
    }
    file.sync_all().map_err(|e| io("writing", to, e))?;
    let sum = crate::state::hex(&hash.finalize());
    if got != s.bytes || sum != s.sha256 {
        drop(file);
        let _ = std::fs::remove_file(to);
        return Err(failed(format!(
            "it is not the file expected ({got} bytes, SHA-256 {sum}; expected {} bytes, {}). It was not kept",
            s.bytes, s.sha256
        )));
    }
    Ok(())
}

/// Unpack beside the archive with the system's `tar`, which reads `.tgz`
/// and, on Windows, zip files.
fn unpack(archive: &Path, library: &Path) -> Result<()> {
    // Windows' own, not another tar on PATH that cannot read a zip.
    let tar = std::env::var_os("SystemRoot")
        .filter(|_| cfg!(windows))
        .map_or("tar".into(), |r| Path::new(&r).join("System32").join("tar.exe"));
    let mut c = std::process::Command::new(tar);
    // Files of the person, also where root unpacks them.
    c.arg("--no-same-owner").arg("-xf").arg(archive).arg("-C").arg(archive.parent().expect("an archive has a folder"));
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
    crate::together::with_engine(&mut c);
    let out = c.output().map_err(|e| io("running tar on", archive, e))?;
    if !out.status.success() || !library.is_file() {
        let said = String::from_utf8_lossy(&out.stderr);
        let code = if said.contains("No space left") { Code::NoSpace } else { Code::Io };
        return Err(Error::new(code, format!("unpacking {}: {}", archive.display(), said.trim())));
    }
    std::fs::remove_file(archive).map_err(|e| io("removing", archive, e))
}

/// Load ONNX Runtime, once per process.
pub(crate) fn load(dir: &Path) -> Result<()> {
    static LOADED: OnceLock<std::result::Result<(), String>> = OnceLock::new();
    let library = dir.join(RUNTIME.expect("checked by ready").library);
    LOADED
        .get_or_init(|| {
            ort::init_from(&library)
                .map_err(|e| {
                    format!(
                        "the model runtime {} does not load: {e}. Delete the folder {}, restart Tomada, and try again: it offers the download anew{}",
                        library.display(),
                        dir.display(),
                        if cfg!(windows) { ". It also needs Microsoft's Visual C++ Redistributable (x64), installed in Windows itself" } else { "" }
                    )
                })?
                .with_name("tomada")
                .commit();
            Ok(())
        })
        .clone()
        .map_err(|e| Error::new(Code::Io, e))
}

/// Memory of its own a graphics card needs to be used, in bytes. The models
/// take under 2 GB of it. An integrated chip has less and also draws the
/// screen, which a long run on it would freeze.
#[cfg(windows)]
const CARD_MEMORY: usize = 3_000_000_000;

/// The graphics card with the most memory of its own: its number and name.
#[cfg(windows)]
fn card() -> Option<(i32, String)> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    // SAFETY: plain DXGI queries; every interface is released when dropped.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let mut best: Option<(usize, i32, String)> = None;
        for i in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(i) else { break };
            let Ok(d) = adapter.GetDesc1() else { continue };
            if d.DedicatedVideoMemory >= CARD_MEMORY && best.as_ref().is_none_or(|b| d.DedicatedVideoMemory > b.0) {
                let name = String::from_utf16_lossy(&d.Description);
                best = Some((d.DedicatedVideoMemory, i as i32, name.trim_end_matches('\0').to_string()));
            }
        }
        best.map(|(_, i, name)| (i, name))
    }
}
#[cfg(not(windows))]
fn card() -> Option<(i32, String)> {
    None
}

fn failed(what: &str, e: impl std::fmt::Display) -> Error {
    let said = e.to_string();
    if memory::told(&said) {
        return Error::new(Code::OutOfMemory, "the memory ran out while finding people, and no matte was written. Close other programs, a browser first, and call matte_make again");
    }
    Error::new(Code::Render, format!("{what}: {said}"))
}

/// What they take on the processor. On a graphics card it is another amount, which was not measured.
pub(crate) const MEMORY: memory::Need = memory::Need { takes: 2_300_000_000, at_once: 1_600_000_000, to: "cut people out", tool: "matte_make" };

/// A model that is loaded, or being loaded on another thread.
struct Slot {
    coming: Option<JoinHandle<Result<Session>>>,
    here: Option<Session>,
}

impl Slot {
    fn get(&mut self) -> Result<&mut Session> {
        if let Some(thread) = self.coming.take() {
            self.here = Some(thread.join().map_err(|_| failed("loading the models", "it stopped"))??);
        }
        self.here.as_mut().ok_or_else(|| failed("loading the models", "an earlier try failed"))
    }
}

/// Unloading is waited for, and done alone on the card like a run: whoever
/// loads the models anew must not find the old ones still at work.
impl Drop for Slot {
    fn drop(&mut self) {
        let coming = self.coming.take().map(|thread| thread.join());
        let _alone = on_the_card();
        drop(coming);
        self.here = None;
    }
}

/// A thread that answers one kind of picture after another, until dropped.
struct Asked<A> {
    send: Option<Sender<Vec<f32>>>,
    receive: Receiver<Result<A>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl<A> Asked<A> {
    fn ask(&self, picture: Vec<f32>) -> Result<()> {
        self.send.as_ref().ok_or_else(gone)?.send(picture).map_err(|_| gone())
    }

    fn answer(&self) -> Result<A> {
        self.receive.recv().map_err(|_| gone())?
    }
}

impl<A> Drop for Asked<A> {
    fn drop(&mut self) {
        // Pictures still waiting are not looked at any more.
        self.stop.store(true, Ordering::Relaxed);
        self.send = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What SAM makes of a picture.
type Seen = Vec<Tensor<f32>>;

/// Key frames SAM's answers are kept for, at 11 MB each, and frames of edges
/// at a third of a megabyte: a cutout is often corrected at once, and asks
/// about the same frames again.
const SEEN_KEPT: usize = 40;
const EDGES_KEPT: usize = 900;

/// The models. Loading them takes about as long as a second of video, so
/// they are loaded side by side, and as early as can be.
pub struct Real {
    dir: PathBuf,
    card: Option<(i32, String)>,
    seer: Asked<Seen>,
    /// The edge model for small pictures, beside the seer.
    glance: Asked<Vec<f32>>,
    picker: Slot,
    /// The picker for a question of any other shape: about someone new, or
    /// with many points. On the processor, where the shape costs nothing.
    unboxed: Slot,
    /// One per picture size: a graphics card runs a fixed size much faster.
    edges: Vec<((usize, usize), Slot)>,
    kept: Kept<Seen>,
}

impl Real {
    /// Models from `dir`, on the graphics card if `card` allows and one will do.
    pub fn open(dir: &Path, on_card: bool) -> Result<Real> {
        let card = card().filter(|_| on_card);
        if card.is_none() {
            memory::wait_for_room(&MEMORY)?;
        }
        load(dir)?;
        let load = |file, sizes, on_card| load_model(dir, card.as_ref().filter(|_| on_card).map(|c| c.0), file, sizes);
        // The largest first: it takes longest.
        let seer = answering(load(SEER, vec![("batch_size", 1)], true), look);
        let (w, h) = super::LOW;
        let glance = answering(load(EDGES, vec![("batch_size", 1), ("height", h), ("width", w)], true), move |s, p| {
            outline(s, p, w, h)
        });
        let picker = load(
            PICKER,
            vec![("batch_size", 1), ("num_points_per_image", POINTS), ("num_boxes_per_image", 1)],
            true,
        );
        let unboxed = load(PICKER, vec![("batch_size", 1)], false);
        let usual = load(EDGES, vec![("batch_size", 1), ("height", USUAL.1), ("width", USUAL.0)], true);
        let real = Real {
            dir: dir.to_path_buf(),
            card,
            seer,
            glance,
            picker,
            unboxed,
            edges: vec![(USUAL, usual)],
            kept: Kept::new(SEEN_KEPT, EDGES_KEPT),
        };
        Ok(real)
    }

    pub fn on_card(&self) -> bool {
        self.card.is_some()
    }
}

/// Held while a model runs on a graphics card, by it alone, and shared while
/// models are put on it. DirectML fails, and at times takes the process with
/// it, when one runs beside another that runs or loads, even as sessions of
/// their own. Loading side by side is safe.
static CARD: RwLock<()> = RwLock::new(());

fn on_the_card() -> std::sync::RwLockWriteGuard<'static, ()> {
    CARD.write().unwrap_or_else(|e| e.into_inner())
}

/// Start loading a model, for inputs of these sizes.
fn load_model(dir: &Path, card: Option<i32>, file: &'static str, sizes: Vec<(&'static str, usize)>) -> Slot {
    let path = dir.join(file);
    let make = move || -> ort::Result<Session> {
        let mut b = Session::builder()?;
        for (name, size) in sizes {
            b = b.with_dimension_override(name, size as i64)?;
        }
        if card.is_none() {
            // Without a pool that keeps the most it ever took: a gigabyte less, the same answers, and no slower.
            b = b.with_memory_pattern(false)?.with_execution_providers([ort::ep::CPU::default().with_arena_allocator(false).build()])?;
        }
        if let Some(id) = card {
            // Not the last level, which is for the processor: it takes longer to load and runs no faster on a card.
            // One thread: a pool per model would spin beside the card, taking time from reading and drawing.
            b = b
                .with_optimization_level(GraphOptimizationLevel::Level2)?
                .with_intra_threads(1)?
                .with_memory_pattern(false)?
                .with_parallel_execution(false)?
                .with_execution_providers([ort::ep::DirectML::default().with_device_id(id).build().error_on_failure()])?;
        }
        let _beside = card.map(|_| CARD.read().unwrap_or_else(|e| e.into_inner()));
        b.commit_from_file(path)
    };
    let dir = dir.to_path_buf();
    let coming = std::thread::spawn(move || {
        let clock = crate::timing::start();
        // A file that was damaged since it was downloaded is not the card's fault.
        let made = make().map_err(|e| damaged(&dir, FILES, CUTOUTS.tool, file).unwrap_or_else(|| failed(&format!("loading {file}"), e)));
        crate::timing::add(file, clock);
        made
    });
    Slot {
        coming: Some(coming),
        here: None,
    }
}

/// Whether a file is not the one with this checksum. One that is gone is
/// not; of one that cannot be read, as when there is no memory left, nothing
/// is known, and it is not to be deleted for that.
fn wrong(file: &Path, sha256: &str) -> bool {
    let sum = || -> std::io::Result<String> {
        let (mut file, mut hash) = (std::fs::File::open(file)?, Sha256::new());
        std::io::copy(&mut file, &mut hash)?;
        Ok(crate::state::hex(&hash.finalize()))
    };
    sum().map_or_else(|e| e.kind() == std::io::ErrorKind::NotFound, |is| is != sha256)
}

/// Whether the files of model `file` are no longer what was downloaded. Then
/// they are deleted, so that the next call offers the download again.
pub(crate) fn damaged(dir: &Path, files: &[Source], tool: &str, file: &str) -> Option<Error> {
    let own = |s: &&Source| s.path.strip_prefix(file).is_some_and(|rest| rest.is_empty() || rest == "_data");
    let bad: Vec<PathBuf> = files
        .iter()
        .filter(own)
        .filter(|s| wrong(&dir.join(s.path), s.sha256))
        .map(|s| dir.join(s.path))
        .collect();
    if bad.is_empty() {
        return None;
    }
    let left = bad.iter().filter(|p| std::fs::remove_file(p).is_err() && p.exists()).count();
    let next = if left == 0 {
        format!("It was deleted. Call {tool} again: it offers the download anew")
    } else {
        format!("Delete the folder {}, restart Tomada, and call {tool} again: it offers the download anew", dir.display())
    };
    Some(Error::new(Code::NotFound, format!("the model file {} is damaged. {next}", bad[0].display())))
}

fn gone() -> Error {
    failed("finding people", "the models were let go of")
}

fn tensor(shape: Vec<usize>, data: Vec<f32>) -> Result<Tensor<f32>> {
    Tensor::from_array((shape, data)).map_err(|e| failed("model input", e))
}

fn floats<'a>(out: &'a SessionOutputs, name: &str) -> Result<(Vec<usize>, &'a [f32])> {
    let (shape, data) = out[name].try_extract_tensor::<f32>().map_err(|e| failed("model output", e))?;
    Ok((shape.iter().map(|d| *d as usize).collect(), data))
}

/// A thread that looks at pictures as they come, ahead of the questions
/// about them, so the card is not left waiting: it slows down when it is.
fn answering<A: Send + 'static>(mut model: Slot, ask: impl Fn(&mut Slot, Vec<f32>) -> Result<A> + Send + 'static) -> Asked<A> {
    let ((send, pictures), (give, receive)) = (channel::<Vec<f32>>(), channel());
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let thread = std::thread::spawn(move || {
        for picture in pictures {
            if stopped.load(Ordering::Relaxed) || give.send(ask(&mut model, picture)).is_err() {
                break;
            }
        }
    });
    Asked {
        send: Some(send),
        receive,
        stop,
        thread: Some(thread),
    }
}

fn outline(edges: &mut Slot, mut picture: Vec<f32>, w: usize, h: usize) -> Result<Vec<f32>> {
    picture.iter_mut().for_each(|v| *v = *v / 127.5 - 1.0);
    let (model, input) = (edges.get()?, tensor(vec![1, 3, h, w], picture)?);
    let alone = on_the_card();
    let out = model.run(ort::inputs!["input" => input]).map_err(|e| failed("drawing edges", e))?;
    drop(alone);
    Ok(floats(&out, "output")?.1.to_vec())
}

fn look(seer: &mut Slot, mut picture: Vec<f32>) -> Result<Vec<Tensor<f32>>> {
    for (c, (mean, std)) in [(0.485, 0.229), (0.456, 0.224), (0.406, 0.225)].into_iter().enumerate() {
        picture[c * SEE * SEE..(c + 1) * SEE * SEE]
            .iter_mut()
            .for_each(|v| *v = (*v / 255.0 - mean) / std);
    }
    let (model, input) = (seer.get()?, tensor(vec![1, 3, SEE, SEE], picture)?);
    let alone = on_the_card();
    let out = model.run(ort::inputs!["pixel_values" => input]).map_err(|e| failed("finding people", e))?;
    drop(alone);
    ["image_embeddings.0", "image_embeddings.1", "image_embeddings.2"]
        .iter()
        .map(|name| {
            let (shape, data) = floats(&out, name)?;
            tensor(shape, data.to_vec())
        })
        .collect()
}

/// The size edges are most often drawn at, for someone who sits or stands in
/// view: loaded with the rest, because loading holds up what runs.
const USUAL: (usize, usize) = (608, 512);

/// Points in the usual question: six on a person, two on another. A fixed
/// number is much faster on a graphics card.
const POINTS: usize = 8;

impl Models for Real {
    fn device(&self) -> String {
        self.card.as_ref().map_or("processor".into(), |c| c.1.clone())
    }

    fn begin(&mut self, video: &str, first: i64, last: i64) {
        self.kept.begin(video, first, last);
    }

    fn ahead(&mut self, at: i64, picture: Vec<f32>, low: Vec<f32>) -> Result<()> {
        if self.kept.next(at) {
            self.seer.ask(picture)?;
            self.glance.ask(low)?;
        }
        Ok(())
    }

    fn see(&mut self) -> Result<Vec<f32>> {
        let (seer, glance) = (&self.seer, &self.glance);
        self.kept.go_on(|| {
            let low = glance.answer()?;
            Ok((seer.answer()?, low))
        })
    }

    fn pick(&mut self, prompt: &Prompt) -> Result<Vec<Candidate>> {
        let scale = SEE as f32 / G as f32;
        let mut all: Vec<(f32, f32, i64)> = prompt
            .yes
            .iter()
            .map(|p| (p.0, p.1, 1))
            .chain(prompt.no.iter().map(|p| (p.0, p.1, 0)))
            .collect();
        let usual = prompt.within.is_some() && all.len() <= POINTS;
        if usual {
            // Up to the number by saying a few again. Saying many again, or
            // the model's own padding, changes the answer for the worse.
            all = all.iter().copied().cycle().take(POINTS).collect();
        }
        let points = tensor(vec![1, 1, all.len(), 2], all.iter().flat_map(|p| [p.0 * scale, p.1 * scale]).collect())?;
        let labels = Tensor::from_array((vec![1usize, 1, all.len()], all.iter().map(|p| p.2).collect::<Vec<i64>>())).map_err(|e| failed("model input", e))?;
        let boxes: Vec<f32> = prompt.within.iter().flat_map(|b| [b.0, b.1, b.2, b.3]).map(|v| v * scale).collect();
        let boxes = if boxes.is_empty() {
            Tensor::<f32>::new(&ort::memory::Allocator::default(), [1usize, 0, 4]).map_err(|e| failed("model input", e))?
        } else {
            tensor(vec![1, 1, 4], boxes)?
        };
        let picker = if usual { &mut self.picker } else { &mut self.unboxed };
        let seen = self.kept.now().ok_or_else(gone)?;
        let picker = picker.get()?;
        let alone = usual.then(on_the_card);
        let out = picker
            .run(ort::inputs!["input_points" => points, "input_labels" => labels, "input_boxes" => boxes, "image_embeddings.0" => &seen[0], "image_embeddings.1" => &seen[1], "image_embeddings.2" => &seen[2]])
            .map_err(|e| failed("telling people apart", e))?;
        drop(alone);
        let (_, scores) = floats(&out, "iou_scores")?;
        let (shape, masks) = floats(&out, "pred_masks")?;
        if shape[3..] != [G, G] {
            return Err(failed("telling people apart", format!("masks of an unexpected size {shape:?}")));
        }
        Ok(scores
            .iter()
            .zip(masks.chunks_exact(G * G))
            .map(|(score, m)| Candidate {
                score: *score,
                mask: m.to_vec(),
            })
            .collect())
    }

    fn edges(&mut self, at: i64, part: Rect, picture: Vec<f32>, w: usize, h: usize) -> Result<Vec<f32>> {
        if let Some(kept) = self.kept.outline(at, (part, (w, h))) {
            return Ok(kept);
        }
        self.edges_soon(w, h);
        let model = &mut self.edges.iter_mut().find(|e| e.0 == (w, h)).ok_or_else(gone)?.1;
        let made = outline(model, picture, w, h)?;
        Ok(self.kept.keep_outline(at, &made))
    }

    fn sizes(&self) -> Vec<(usize, usize)> {
        self.edges.iter().rev().map(|e| e.0).collect()
    }

    fn drawn(&self) -> Option<(Rect, (usize, usize))> {
        self.kept.drawn()
    }

    fn edges_soon(&mut self, w: usize, h: usize) {
        if !self.edges.iter().any(|e| e.0 == (w, h)) {
            // A few are kept for the next cutouts.
            if self.edges.len() > 2 {
                self.edges.remove(0);
            }
            let slot = load_model(
                &self.dir,
                self.card.as_ref().map(|c| c.0),
                EDGES,
                vec![("batch_size", 1), ("height", h), ("width", w)],
            );
            self.edges.push(((w, h), slot));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};

    /// Serve files (path, body) over HTTP on a local port.
    fn serve(files: Vec<(&'static str, Vec<u8>)>) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
                let mut h = String::new();
                while reader.read_line(&mut h).unwrap() > 2 {
                    h.clear();
                }
                let mut stream = stream;
                let (status, body) = files.iter().find(|f| f.0 == path).map_or(("404 Not Found", &[][..]), |f| ("200 OK", &f.1[..]));
                let _ = write!(stream, "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(body);
            }
        });
        base
    }

    fn leak(s: String) -> &'static str {
        Box::leak(s.into_boxed_str())
    }

    #[test]
    fn a_download_is_kept_only_when_every_file_is_the_one_expected() {
        let (a, b) = (b"first".to_vec(), vec![7u8; 600_000]);
        let base = serve(vec![("/m/a", a.clone()), ("/m/b", b.clone())]);
        let source = |path: &'static str, body: &[u8]| Source {
            path,
            url: leak(format!("{base}/{path}")),
            sha256: leak(crate::state::hex(&Sha256::digest(body))),
            bytes: body.len() as u64,
        };
        let (first, second) = (source("m/a", &a), source("m/b", &b));
        let dir = std::env::temp_dir().join(format!("tomada-cutout-fetch-{}", std::process::id()));
        let fresh = || {
            let _ = std::fs::remove_dir_all(&dir);
        };
        let left = || std::fs::read_dir(&dir).unwrap().count();
        let get = |todo: &[&Source], stop: bool| fetch(&dir, todo, None, &|_| {}, &|| stop);

        fresh();
        get(&[&first, &second], false).unwrap();
        assert_eq!(std::fs::read(dir.join("m/b")).unwrap(), b);
        assert_eq!(left(), 2, "only the finished folder and the lock stay");

        fresh();
        let wrong = Source {
            sha256: first.sha256,
            ..source("m/b", &b)
        };
        let e = get(&[&first, &wrong], false).unwrap_err();
        assert!(e.code == Code::Io && e.message.contains("It was not kept"), "{e}");
        assert!(dir.join("m/a").is_file() && !dir.join("m/b").exists(), "the good one stays");
        assert_eq!(std::fs::read_dir(dir.join(".partial")).unwrap().count(), 0);
        assert_eq!(get(&[&first, &source("m/none", b"x")], false).unwrap_err().code, Code::Io);
        assert_eq!(get(&[&second], true).unwrap_err().code, Code::Cancelled);
        assert!(!dir.join("m/b").exists());
        // What had come is gone on from; what is wrong in it is found at the end, and goes.
        std::fs::write(dir.join(".partial").join(second.sha256), &b[..400_000]).unwrap();
        get(&[&second], false).unwrap();
        assert_eq!(std::fs::read(dir.join("m/b")).unwrap(), b);
        assert!(!dir.join(".partial").exists());
        fresh();
        std::fs::create_dir_all(dir.join(".partial")).unwrap();
        std::fs::write(dir.join(".partial").join(second.sha256), vec![8u8; 400_000]).unwrap();
        assert!(get(&[&second], false).unwrap_err().message.contains("It was not kept"));
        get(&[&second], false).unwrap();
        fresh();
    }

    #[test]
    fn a_part_that_cannot_be_read_to_its_end_is_not_gone_on_from() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("bad sector"))
            }
        }
        assert!(hashed((&b"first"[..]).chain(Broken)).is_err());
        let (hash, got) = hashed(&b"first"[..]).unwrap();
        assert_eq!((hash.finalize(), got), (Sha256::digest(b"first"), 5));
    }

    /// A server that hangs up after 300,000 bytes, and one that knows ranges:
    /// call by call the file comes, and nothing is sent twice.
    #[test]
    fn a_download_that_is_cut_off_is_gone_on_from() {
        let body: Vec<u8> = (0..1_000_000u32).map(|n| (n % 251) as u8).collect();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = leak(format!("http://{}/a", listener.local_addr().unwrap()));
        let (all, sent) = (body.clone(), Arc::new(std::sync::atomic::AtomicUsize::new(0)));
        let counted = sent.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut said = Vec::new();
                for line in BufReader::new(stream.try_clone().unwrap()).lines().map_while(std::result::Result::ok).take_while(|l| !l.is_empty()) {
                    said.push(line.to_lowercase());
                }
                let from = said.iter().find_map(|l| l.strip_prefix("range: bytes=")?.strip_suffix('-')?.parse::<usize>().ok()).unwrap_or(0);
                let status = if from > 0 { "206 Partial Content" } else { "200 OK" };
                let _ = write!(stream, "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", all.len() - from);
                let piece = &all[from..(from + 300_000).min(all.len())];
                counted.fetch_add(piece.len(), Ordering::Relaxed);
                let _ = stream.write_all(piece);
            }
        });
        let dir = std::env::temp_dir().join(format!("tomada-cutout-goes-on-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Source { path: "m/a", url, sha256: leak(crate::state::hex(&Sha256::digest(&body))), bytes: body.len() as u64 };
        let calls = (1..10).find(|_| match fetch(&dir, &[&s], None, &|_| {}, &|| false) {
            Ok(()) => true,
            Err(e) => {
                assert!(e.message.contains("What has come is kept") || e.code == Code::Io, "{e}");
                false
            }
        });
        assert_eq!(calls, Some(4));
        assert_eq!(std::fs::read(dir.join("m/a")).unwrap(), body);
        assert_eq!(sent.load(Ordering::Relaxed), body.len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The phrase the user agreed to holds until all of it is there, and for nothing more.
    #[test]
    fn a_yes_holds_while_the_files_arrive() {
        let all: Vec<&Source> = FILES.iter().collect();
        let said = |files: &[&Source]| phrase(&format!("{} MB", files.iter().map(|s| s.bytes).sum::<u64>().div_ceil(1_000_000)), files);
        assert!((1..all.len()).all(|n| agreed_to_more(&said(&all), &all[n..], &all)));
        assert!(agreed_to_more(&said(&all[1..]), &all[3..], &all));
        assert!(!agreed_to_more(&said(&all[2..]), &all[1..], &all), "to less");
        assert!(!agreed_to_more("141 MB", &all[1..], &all) && !agreed_to_more(&said(&all), &all, &all));
    }

    /// A server that sends half of what it said and then nothing.
    #[test]
    fn a_stalled_download_can_be_cancelled_and_gives_up_by_itself() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = leak(format!("http://{}/a", listener.local_addr().unwrap()));
        std::thread::spawn(move || {
            let mut open = Vec::new();
            for mut stream in listener.incoming().flatten() {
                let _ = stream.read(&mut [0u8; 1024]);
                let _ = write!(stream, "HTTP/1.1 200 OK\r\ncontent-length: 1000\r\n\r\nhalf");
                open.push(stream);
            }
        });
        let dir = std::env::temp_dir().join(format!("tomada-cutout-stall-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let s = Source {
            path: "a",
            url,
            sha256: "",
            bytes: 1000,
        };
        let start = Instant::now();
        let cancelled = || start.elapsed().as_millis() > 300;
        assert_eq!(
            download(&s, &dir.join("a"), &|_| {}, &cancelled, Duration::from_secs(60)).unwrap_err().code,
            Code::Cancelled
        );
        assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
        let e = download(&s, &dir.join("a"), &|_| {}, &|| false, Duration::from_secs(1)).unwrap_err();
        assert!(
            e.code == Code::Io && (e.message.contains("stopped sending") || e.message.contains("timeout")),
            "{e}"
        );
        assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_download_is_only_agreed_to_after_it_was_explained() {
        let said = AtomicBool::new(false);
        let yes = Agreed::Said(true);
        assert!(!agreed(&said, &yes, "141 MB"), "nobody can have asked the user yet");
        assert!(agreed(&said, &yes, "141 MB"));
        assert!(!agreed(&said, &Agreed::default(), "141 MB"));
        // A new session, which has said nothing: the size is what shows it was said before.
        let to = |size: &str| agreed(&AtomicBool::new(false), &Agreed::To(size.into()), "141 MB");
        assert!(to("141 MB"));
        assert!(!to("140 MB") && !to("true") && !to(""), "a guess, or another download");
        // The size alone, which documents tell, is no yes; and other files are another phrase.
        let all: Vec<&Source> = FILES.iter().collect();
        let (one, other) = (phrase("141 MB", &all), phrase("141 MB", &all[1..]));
        assert!(one != other && one.starts_with("141 MB ") && one.len() == 13);
        assert!(!agreed(&AtomicBool::new(false), &Agreed::To("141 MB".into()), &one) && agreed(&AtomicBool::new(false), &Agreed::To(one.clone()), &one));
    }

    #[test]
    fn two_engines_downloading_at_once_download_once() {
        let body = vec![3u8; 2_000_000];
        let base = serve(vec![("/m/a", body.clone())]);
        let s = Source {
            path: "m/a",
            url: leak(format!("{base}/m/a")),
            sha256: leak(crate::state::hex(&Sha256::digest(&body))),
            bytes: body.len() as u64,
        };
        let dir = std::env::temp_dir().join(format!("tomada-cutout-two-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // Left half done by an engine that crashed.
        std::fs::create_dir_all(dir.join(".partial-1").join("m")).unwrap();
        let asked = std::sync::atomic::AtomicU32::new(0);
        let seen = |f: f64| {
            if f >= 1.0 {
                asked.fetch_add(1, Ordering::Relaxed);
            }
        };
        std::thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| fetch(&dir, &[&s], None, &seen, &|| false).unwrap());
            }
        });
        assert_eq!(asked.load(Ordering::Relaxed), 1, "downloaded once");
        assert_eq!(std::fs::read(dir.join("m/a")).unwrap(), body);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "the file's folder and the lock");
        // While another holds the folder, a cancel is heard.
        let held = hold(&dir, &|| false).unwrap();
        assert_eq!(fetch(&dir, &[&s], None, &|_| {}, &|| true).unwrap_err().code, Code::Cancelled);
        drop(held);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_model_is_told_from_a_failing_card_and_offered_again() {
        let dir = std::env::temp_dir().join(format!("tomada-cutout-damaged-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("m")).unwrap();
        let of = |path: &'static str, body: &[u8]| Source {
            path,
            url: "",
            sha256: leak(crate::state::hex(&Sha256::digest(body))),
            bytes: body.len() as u64,
        };
        let files = [of("m/a.onnx", b"model"), of("m/a.onnx_data", b"weights"), of("m/b.onnx", b"other")];
        for (path, body) in [("m/a.onnx", "model"), ("m/a.onnx_data", "weights"), ("m/b.onnx", "0ther")] {
            std::fs::write(dir.join(path), body).unwrap();
        }
        assert!(damaged(&dir, &files, "matte_make", "m/a.onnx").is_none(), "sound files: the card's fault");
        // The same size, but not the same.
        std::fs::write(dir.join("m/a.onnx_data"), "weighty").unwrap();
        assert!(wrong(&dir.join("m/none"), "") && !wrong(&dir.join("m"), ""), "what cannot be read is not known to be wrong");
        let e = damaged(&dir, &files, "matte_make", "m/a.onnx").unwrap();
        assert!(e.code == Code::NotFound && e.message.contains("a.onnx_data") && e.message.contains("download"), "{e}");
        assert!(!dir.join("m/a.onnx_data").exists() && dir.join("m/a.onnx").exists() && dir.join("m/b.onnx").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn letting_go_of_a_model_waits_until_it_is_at_rest() {
        use std::sync::atomic::AtomicU32;
        let at_work = Arc::new(AtomicU32::new(0));
        let work = at_work.clone();
        let asked = answering(
            Slot {
                coming: None,
                here: None,
            },
            move |_, picture| {
                work.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(100));
                work.fetch_sub(1, Ordering::SeqCst);
                Ok(picture.len())
            },
        );
        for n in 1..=20 {
            asked.ask(vec![0.0; n]).unwrap();
        }
        assert_eq!(asked.answer().unwrap(), 1);
        let start = Instant::now();
        drop(asked);
        assert_eq!(at_work.load(Ordering::SeqCst), 0);
        assert!(start.elapsed() < Duration::from_millis(1000), "what still waited was not looked at: {:?}", start.elapsed());
    }
}
