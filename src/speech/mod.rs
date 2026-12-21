//! Local speech recognition: the models folder, downloading and removing
//! models, and running them. Nothing here reaches the network unless a call
//! asks for a download.

pub mod parakeet;
pub mod sources;
pub mod vad;
pub mod words;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use sha2::{Digest, Sha256};

use crate::contract::{Code, Error, Result, SpeechModel, SpeechModels};
use sources::Source;

/// Speech is recognised at this rate, mono.
pub const RATE: u32 = 16_000;

/// Free memory Parakeet needs on the CPU, in bytes (decision 0051: about
/// 5.8 GB resident, with room to spare).
pub const PARAKEET_CPU_MEMORY: u64 = 8_000_000_000;

pub const PARAKEET: &str = "parakeet-tdt-0.6b-v3";

/// The 25 languages Parakeet TDT 0.6B v3 transcribes.
pub const PARAKEET_LANGUAGES: &[&str] = &["bg", "cs", "da", "de", "el", "en", "es", "et", "fi", "fr", "hr", "hu", "it", "lt", "lv", "mt", "nl", "pl", "pt", "ro", "ru", "sk", "sl", "sv", "uk"];

/// A model `speech_models` lists.
struct Entry {
    id: &'static str,
    languages: &'static [&'static str],
    files: &'static [Source],
    memory_bytes: u64,
    licence: &'static str,
    attribution: &'static str,
}

const MODELS: &[Entry] = &[Entry {
    id: PARAKEET,
    languages: PARAKEET_LANGUAGES,
    files: sources::PARAKEET_TDT_V3,
    memory_bytes: 6_000_000_000,
    licence: "CC-BY-4.0",
    attribution: "Speech recognition by NVIDIA Parakeet TDT 0.6B v3, licensed under CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/).",
}];

fn entry(id: &str) -> Result<&'static Entry> {
    MODELS.iter().find(|m| m.id == id).ok_or_else(|| {
        let known: Vec<&str> = MODELS.iter().map(|m| m.id).collect();
        Error::new(Code::NotFound, format!("there is no speech model {id:?}; the models are {}", known.join(", ")))
    })
}

/// The models folder: `TOMADA_MODELS`, `models` in `TOMADA_HOME`, or the
/// per-user local data folder.
pub fn folder() -> Result<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let found = if let Some(dir) = var("TOMADA_MODELS") {
        Some(dir)
    } else if let Some(home) = var("TOMADA_HOME") {
        Some(home.join("models"))
    } else if cfg!(windows) {
        var("LOCALAPPDATA").map(|d| d.join("Tomada").join("models"))
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|d| d.join("Library/Application Support/Tomada/models"))
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|d| d.join(".local/share"))).map(|d| d.join("tomada").join("models"))
    };
    found.ok_or_else(|| Error::new(Code::NotFound, "no models folder: set TOMADA_MODELS to a folder for speech models"))
}

fn at(folder: &Path, path: &str) -> PathBuf {
    path.split('/').fold(folder.to_path_buf(), |p, part| p.join(part))
}

/// What a model needs besides its own files: the voice detector and the
/// runtime for this machine.
fn shared() -> Vec<&'static Source> {
    let mut out: Vec<&Source> = sources::SILERO_VAD.iter().collect();
    if let Some(r) = &sources::RUNTIME_CPU {
        out.push(&r.archive);
    }
    out
}

/// A file is in place: present at its size. It is only put there after its
/// checksum passed. A runtime archive is in place once unpacked.
fn in_place(folder: &Path, s: &Source) -> bool {
    if let Some(r) = sources::RUNTIME_CPU.as_ref().filter(|r| std::ptr::eq(&r.archive, s)) {
        return at(folder, r.library).is_file();
    }
    std::fs::metadata(at(folder, s.path)).is_ok_and(|m| m.is_file() && m.len() == s.bytes)
}

fn installed(folder: &Path, e: &Entry) -> bool {
    e.files.iter().chain(shared()).all(|s| in_place(folder, s))
}

// ------------------------------------------------------------------ the machine

/// Free bytes on the disk that holds `dir`, or the nearest folder above it
/// that exists.
pub fn free_disk(dir: &Path) -> Option<u64> {
    let mut probe = dir.to_path_buf();
    while !probe.exists() {
        probe = probe.parent()?.to_path_buf();
    }
    disk_free(&probe)
}

#[cfg(unix)]
fn disk_free(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `path` is a NUL-terminated string and `stat` a writable statvfs.
    (unsafe { libc::statvfs(path.as_ptr(), &mut stat) } == 0).then(|| stat.f_bavail as u64 * stat.f_frsize as u64)
}

#[cfg(windows)]
fn disk_free(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut free = 0u64;
    // SAFETY: `wide` is NUL-terminated; the out pointers are valid or null.
    let ok = unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(free)
}

/// Memory free for a new program, in bytes.
pub fn free_memory() -> Option<u64> {
    memory_free()
}

#[cfg(target_os = "linux")]
fn memory_free() -> Option<u64> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = info.lines().find(|l| l.starts_with("MemAvailable:"))?;
    line.split_whitespace().nth(1)?.parse::<u64>().ok().map(|kb| kb * 1024)
}

#[cfg(windows)]
fn memory_free() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: `status` is a MEMORYSTATUSEX with its length set.
    (unsafe { GlobalMemoryStatusEx(&mut status) } != 0).then_some(status.ullAvailPhys)
}

/// macOS keeps most memory in caches it gives back: half of it counts as free.
#[cfg(target_os = "macos")]
fn memory_free() -> Option<u64> {
    let mut total = 0u64;
    let mut size = std::mem::size_of::<u64>();
    let name = c"hw.memsize";
    // SAFETY: `name` is NUL-terminated and `total` holds a u64.
    let ok = unsafe { libc::sysctlbyname(name.as_ptr(), (&mut total as *mut u64).cast(), &mut size, std::ptr::null_mut(), 0) } == 0;
    ok.then_some(total / 2)
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
fn memory_free() -> Option<u64> {
    None
}

/// Where a model runs on this machine.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Device {
    Cpu,
}

impl Device {
    pub fn name(self) -> &'static str {
        match self {
            Device::Cpu => "cpu",
        }
    }
}

/// The model and device the rules pick when a call names none, for this
/// machine and `language`; `None` when none can run here. The GPU comes
/// first, then Parakeet on the CPU with 8 GB free.
pub fn default_model(language: Option<&str>) -> Option<(&'static str, Device)> {
    if language.is_some_and(|l| !PARAKEET_LANGUAGES.contains(&l)) {
        return None;
    }
    free_memory().is_some_and(|m| m >= PARAKEET_CPU_MEMORY).then_some((PARAKEET, Device::Cpu))
}

// ------------------------------------------------------------------ use

/// Models in use by a running call, with how many calls use each.
static IN_USE: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();

fn in_use() -> std::sync::MutexGuard<'static, HashMap<String, usize>> {
    IN_USE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Holds a model in use until dropped: while held it cannot be removed or
/// installed again.
pub struct Using(String);

impl Using {
    pub fn take(id: &str) -> Using {
        *in_use().entry(id.to_string()).or_default() += 1;
        Using(id.to_string())
    }
}

impl Drop for Using {
    fn drop(&mut self) {
        let mut map = in_use();
        if let Some(n) = map.get_mut(&self.0) {
            *n -= 1;
            if *n == 0 {
                map.remove(&self.0);
            }
        }
    }
}

fn busy(id: &str) -> bool {
    in_use().get(id).is_some_and(|n| *n > 0)
}

// ------------------------------------------------------------------ listing

pub fn list() -> Result<SpeechModels> {
    let dir = folder()?;
    let default = default_model(None).map(|(id, _)| id);
    let models = MODELS
        .iter()
        .map(|e| SpeechModel {
            id: e.id.into(),
            languages: e.languages.iter().map(|l| l.to_string()).collect(),
            bytes: e.files.iter().map(|s| s.bytes).sum(),
            installed: installed(&dir, e),
            default: default == Some(e.id),
            runs_on: vec!["cpu".into()],
            memory_bytes: e.memory_bytes,
            licence: e.licence.into(),
            attribution: e.attribution.into(),
        })
        .collect();
    Ok(SpeechModels { folder: dir.to_string_lossy().into_owned(), models, free_memory_bytes: free_memory(), free_disk_bytes: free_disk(&dir) })
}

/// The files of an installed model, or `not_found` naming the install.
pub fn files(id: &str) -> Result<(PathBuf, &'static [Source])> {
    let e = entry(id)?;
    let dir = folder()?;
    if !installed(&dir, e) {
        return Err(Error::new(Code::NotFound, format!("the speech model {id} is not installed in {}; install it with speech_model_install", dir.display())));
    }
    Ok((dir, e.files))
}

/// Path of a file of an installed model or component.
pub fn path(dir: &Path, s: &Source) -> PathBuf {
    at(dir, s.path)
}

// ------------------------------------------------------------------ install

/// What an install did.
#[derive(Debug)]
pub struct Installed {
    pub folder: PathBuf,
    pub downloaded_bytes: u64,
}

/// Download what `id` needs and is not in place. Each file goes to a
/// staging folder under a temporary name, and every file is put in place
/// only after every checksum passed: a failure or a cancel keeps nothing.
pub fn install(id: &str, progress: &dyn Fn(f64, &str), cancelled: &dyn Fn() -> bool) -> Result<Installed> {
    let e = entry(id)?;
    if busy(id) {
        return Err(Error::new(Code::Busy, format!("the speech model {id} is in use by a running call; try again when it is done")));
    }
    let _held = Using::take(id);
    let dir = folder()?;
    let todo: Vec<&Source> = e.files.iter().chain(shared()).filter(|s| !in_place(&dir, s)).collect();
    fetch(&dir, &todo, id, progress, cancelled)
}

/// Download `todo` into `dir` through a staging folder: each file is
/// checked by size and SHA-256, and all are put in place only when every
/// one passed.
fn fetch(dir: &Path, todo: &[&Source], id: &str, progress: &dyn Fn(f64, &str), cancelled: &dyn Fn() -> bool) -> Result<Installed> {
    let dir = dir.to_path_buf();
    let need: u64 = todo.iter().map(|s| s.bytes).sum();
    if todo.is_empty() {
        progress(1.0, "installed");
        return Ok(Installed { folder: dir, downloaded_bytes: 0 });
    }
    std::fs::create_dir_all(&dir).map_err(|e| Error::new(Code::Io, format!("making the models folder {}: {e}", dir.display())))?;
    let room = need + need / 10;
    if let Some(free) = free_disk(&dir).filter(|free| *free < room) {
        return Err(Error::new(Code::NoSpace, format!("installing {id} needs {} MB free in {} ({} MB to download and 10% to spare); {} MB are free", room / 1_000_000, dir.display(), need / 1_000_000, free / 1_000_000)));
    }
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let staging = dir.join(".partial").join(format!("{}-{}", std::process::id(), COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let result = (|| -> Result<()> {
        let mut done = 0u64;
        for s in todo {
            let target = at(&staging, s.path);
            std::fs::create_dir_all(target.parent().expect("a file has a folder")).map_err(|e| Error::new(Code::Io, format!("making {}: {e}", staging.display())))?;
            download(s, &target, &mut |got| progress((done + got) as f64 / need as f64 * 0.98, "downloading"), cancelled)?;
            done += s.bytes;
        }
        progress(0.98, "unpacking");
        for s in todo {
            if let Some(r) = sources::RUNTIME_CPU.as_ref().filter(|r| std::ptr::eq(&r.archive, *s)) {
                unpack(&at(&staging, s.path), r)?;
            }
        }
        // Every file checked: put them in place.
        for s in todo {
            let staged = at(&staging, s.path);
            let into = |from: &Path, to: &Path| -> Result<()> {
                std::fs::create_dir_all(to.parent().expect("a file has a folder")).map_err(|e| Error::new(Code::Io, format!("making {}: {e}", to.display())))?;
                std::fs::rename(from, to).map_err(|e| Error::new(Code::Io, format!("moving {} into place: {e}", to.display())))
            };
            match sources::RUNTIME_CPU.as_ref().filter(|r| std::ptr::eq(&r.archive, *s)) {
                // The unpacked folder goes in place; the archive is not kept.
                Some(r) => {
                    let top = r.library.split('/').take(2).collect::<Vec<_>>().join("/");
                    let to = at(&dir, &top);
                    let _ = std::fs::remove_dir_all(&to);
                    into(&at(&staging, &top), &to)?;
                }
                None => into(&staged, &at(&dir, s.path))?,
            }
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&staging);
    // The staging folder goes too once no install is using it.
    let _ = std::fs::remove_dir(dir.join(".partial"));
    result?;
    progress(1.0, "installed");
    Ok(Installed { folder: dir, downloaded_bytes: need })
}

fn download(s: &Source, to: &Path, progress: &mut dyn FnMut(u64), cancelled: &dyn Fn() -> bool) -> Result<()> {
    let failed = |e: String| Error::new(Code::Io, format!("downloading {}: {e}", s.url));
    let response = ureq::get(s.url).call().map_err(|e| failed(e.to_string()))?;
    let mut body = response.into_body().into_reader();
    let mut file = std::fs::File::create(to).map_err(|e| Error::new(Code::Io, format!("writing {}: {e}", to.display())))?;
    let mut hash = Sha256::new();
    let mut got = 0u64;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if cancelled() {
            return Err(Error::new(Code::Cancelled, "cancelled: the download was stopped and nothing was kept"));
        }
        let n = body.read(&mut buf).map_err(|e| failed(e.to_string()))?;
        if n == 0 {
            break;
        }
        got += n as u64;
        if got > s.bytes {
            return Err(failed(format!("the file is larger than the {} bytes expected", s.bytes)));
        }
        hash.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(|e| Error::new(Code::Io, format!("writing {}: {e}", to.display())))?;
        progress(got);
    }
    file.sync_all().map_err(|e| Error::new(Code::Io, format!("writing {}: {e}", to.display())))?;
    let sum = crate::state::hex(&hash.finalize());
    if got != s.bytes || sum != s.sha256 {
        return Err(failed(format!("got {got} bytes with SHA-256 {sum}; expected {} bytes with {}. Nothing was kept", s.bytes, s.sha256)));
    }
    Ok(())
}

/// Unpack a runtime archive next to itself with the system's `tar`, which
/// reads both `.tgz` and, on Windows, `.zip`.
fn unpack(archive: &Path, r: &sources::Runtime) -> Result<()> {
    let into = archive.parent().expect("an archive has a folder");
    let out = std::process::Command::new("tar").arg("-xf").arg(archive).arg("-C").arg(into).output().map_err(|e| Error::new(Code::Io, format!("running tar to unpack {}: {e}", archive.display())))?;
    if !out.status.success() {
        return Err(Error::new(Code::Io, format!("tar could not unpack {}: {}", archive.display(), String::from_utf8_lossy(&out.stderr).trim())));
    }
    let name = r.library.rsplit('/').next().expect("a library has a name");
    let staged_root = into.parent().expect("staged under the models layout");
    if !at(staged_root, r.library).is_file() {
        return Err(Error::new(Code::Io, format!("the runtime archive {} has no {name}", archive.display())));
    }
    std::fs::remove_file(archive).map_err(|e| Error::new(Code::Io, format!("removing {}: {e}", archive.display())))
}

/// Delete a model's own files. The voice detector and the runtime stay for
/// the other models.
pub fn remove(id: &str) -> Result<PathBuf> {
    let e = entry(id)?;
    if busy(id) {
        return Err(Error::new(Code::Busy, format!("the speech model {id} is in use by a running call; remove it when that is done")));
    }
    let dir = folder()?;
    if !e.files.iter().any(|s| at(&dir, s.path).exists()) {
        return Err(Error::new(Code::NotFound, format!("the speech model {id} is not installed in {}", dir.display())));
    }
    let top = e.files[0].path.split('/').next().expect("a model has a folder");
    std::fs::remove_dir_all(at(&dir, top)).map_err(|e| Error::new(Code::Io, format!("removing {top} from {}: {e}", dir.display())))?;
    Ok(dir)
}

// ------------------------------------------------------------------ runtime

static RUNTIME: OnceLock<std::result::Result<(), String>> = OnceLock::new();

/// Load ONNX Runtime from the models folder, once per process.
pub fn runtime(dir: &Path) -> Result<()> {
    let Some(r) = &sources::RUNTIME_CPU else {
        return Err(Error::new(Code::Unsupported, "speech recognition has no runtime for this platform"));
    };
    let lib = at(dir, r.library);
    RUNTIME
        .get_or_init(|| match ort::init_from(&lib) {
            Ok(builder) => {
                builder.with_name("tomada").commit();
                Ok(())
            }
            Err(e) => Err(format!("loading ONNX Runtime from {}: {e}", lib.display())),
        })
        .clone()
        .map_err(|e| Error::new(Code::Io, e))
}

/// A session on the CPU, for one call: it is dropped, and its memory freed,
/// when the call ends.
pub fn session(file: &Path) -> Result<ort::session::Session> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    ort::session::Session::builder()
        .and_then(|b| b.with_intra_threads(threads))
        .and_then(|b| b.commit_from_file(file))
        .map_err(|e| Error::new(Code::Io, format!("loading {}: {e}", file.display())))
}

/// An ONNX Runtime failure as an engine error.
pub fn failed(what: &str, e: impl std::fmt::Display) -> Error {
    Error::new(Code::Io, format!("{what}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    /// Serve `files` (path, body) over HTTP on a local port until dropped.
    fn serve(files: Vec<(&'static str, Vec<u8>)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
                loop {
                    let mut h = String::new();
                    if reader.read_line(&mut h).unwrap() <= 2 {
                        break;
                    }
                }
                let mut stream = stream;
                match files.iter().find(|(p, _)| *p == path) {
                    Some((_, body)) => {
                        let _ = write!(stream, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                        let _ = stream.write_all(body);
                    }
                    None => {
                        let _ = write!(stream, "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
                    }
                }
            }
        });
        base
    }

    fn leak(s: String) -> &'static str {
        Box::leak(s.into_boxed_str())
    }

    fn source(base: &str, path: &'static str, body: &[u8]) -> Source {
        Source { path, url: leak(format!("{base}/{path}")), sha256: leak(crate::state::hex(&Sha256::digest(body))), bytes: body.len() as u64 }
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tomada-speech-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn files_go_in_place_only_when_every_checksum_passes() {
        let (a, b) = (b"first file".to_vec(), vec![7u8; 300_000]);
        let base = serve(vec![("/m/a.bin", a.clone()), ("/m/b.bin", b.clone())]);
        let dir = temp("fetch");
        let good = [source(&base, "m/a.bin", &a), source(&base, "m/b.bin", &b)];
        let done = fetch(&dir, &good.iter().collect::<Vec<_>>(), "m", &|_, _| {}, &|| false).unwrap();
        assert_eq!(done.downloaded_bytes, a.len() as u64 + b.len() as u64);
        assert_eq!(std::fs::read(dir.join("m/b.bin")).unwrap(), b);
        assert!(!dir.join(".partial").exists(), "staging is cleaned up");

        // A wrong checksum on the second file: the first is not kept either.
        let dir = temp("bad");
        let mut bad = source(&base, "m/b.bin", &b);
        bad.sha256 = "0000000000000000000000000000000000000000000000000000000000000000";
        let e = fetch(&dir, &[&good[0], &bad], "m", &|_, _| {}, &|| false).unwrap_err();
        assert_eq!(e.code, Code::Io);
        assert!(e.message.contains("Nothing was kept"), "{}", e.message);
        assert!(!dir.join("m").exists());

        // A missing file and a cancel keep nothing.
        let dir = temp("missing");
        let gone = Source { path: "m/c.bin", url: leak(format!("{base}/m/c.bin")), sha256: good[0].sha256, bytes: 3 };
        assert_eq!(fetch(&dir, &[&good[0], &gone], "m", &|_, _| {}, &|| false).unwrap_err().code, Code::Io);
        assert!(!dir.join("m").exists());
        let dir = temp("cancel");
        assert_eq!(fetch(&dir, &[&good[1]], "m", &|_, _| {}, &|| true).unwrap_err().code, Code::Cancelled);
        assert!(!dir.join("m").exists());
        for name in ["fetch", "bad", "missing", "cancel"] {
            let _ = std::fs::remove_dir_all(temp(name));
        }
    }

    #[test]
    fn a_model_in_use_is_not_removed_or_installed_again() {
        let held = Using::take(PARAKEET);
        assert_eq!(remove(PARAKEET).unwrap_err().code, Code::Busy);
        assert_eq!(install(PARAKEET, &|_, _| {}, &|| false).unwrap_err().code, Code::Busy);
        drop(held);
        assert!(!busy(PARAKEET));
        assert_eq!(remove("nothing-by-this-name").unwrap_err().code, Code::NotFound);
    }
}
