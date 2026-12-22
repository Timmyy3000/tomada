//! Every path a caller names is confined to the workspace's roots: the one
//! it was opened with, any added to it, and, when it follows the desktop
//! app, the folders of the projects that app has open. Single files outside
//! them can be allowed for reading alone.

use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use crate::contract::{Code, Error, Result};

/// Numbers the temporary names of this process.
static COUNTER: AtomicU32 = AtomicU32::new(0);

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

fn refuse(msg: impl Into<String>) -> Error {
    Error::new(Code::UnsafePath, msg)
}

pub struct Root {
    /// The first root: relative paths start here.
    main: PathBuf,
    /// Other folders a path may be in.
    extra: Vec<PathBuf>,
    /// Single files that may be read, by their real paths.
    files: Vec<PathBuf>,
    /// A list of more such files, read again at each use.
    list: Option<PathBuf>,
    /// The per-user Tomada folder, when the app's open projects are followed.
    app: Option<PathBuf>,
    /// What the call being served may reach. See [`Root::allowed`].
    now: Mutex<Option<Arc<Allowed>>>,
}

/// What may be reached at one moment: folders, and single files for reading.
struct Allowed {
    folders: Vec<PathBuf>,
    files: HashSet<PathBuf>,
}

impl Allowed {
    fn holds(&self, real: &Path) -> bool {
        self.folders.iter().any(|r| real.starts_with(r))
    }
}

fn real_dir(dir: &Path) -> Result<PathBuf> {
    let root = fs::canonicalize(dir).map_err(|e| Error::new(Code::NotFound, format!("workspace root {}: {e}", dir.display())))?;
    if !root.is_dir() {
        return Err(Error::new(Code::NotFound, format!("workspace root {} is not a directory", dir.display())));
    }
    Ok(root)
}

impl Root {
    pub fn new(dir: &Path) -> Result<Root> {
        Ok(Root { main: real_dir(dir)?, extra: Vec::new(), files: Vec::new(), list: None, app: None, now: Mutex::new(None) })
    }

    pub fn path(&self) -> &Path {
        &self.main
    }

    /// How a real path inside the roots is written down: from the first root
    /// with forward slashes when it is inside it, and in full, untouched,
    /// when it is in another. Either form is one `locate` takes back.
    pub fn short(&self, real: &Path) -> String {
        match real.strip_prefix(&self.main) {
            Ok(inside) => inside.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"),
            Err(_) => real.to_string_lossy().into_owned(),
        }
    }

    /// Allow paths inside another folder as well.
    pub fn add(&mut self, dir: &Path) -> Result<()> {
        let dir = real_dir(dir)?;
        if dir != self.main && !self.extra.contains(&dir) {
            self.extra.push(dir);
        }
        Ok(())
    }

    /// Allow one file to be read, wherever it is: the file `file` leads to
    /// now. Nothing beside it is reachable, and it is never written.
    pub fn add_file(&mut self, file: &Path) -> Result<()> {
        let real = fs::canonicalize(file).map_err(|e| Error::new(Code::NotFound, format!("allowed file {}: {e}", file.display())))?;
        if !real.is_file() {
            return Err(Error::new(Code::NotFound, format!("allowed file {} is not a regular file", file.display())));
        }
        if !self.files.contains(&real) {
            self.files.push(real);
        }
        Ok(())
    }

    /// Allow the files a list names, as it says at the time of each call.
    /// See [`crate::session::listed_files`].
    pub fn follow_list(&mut self, list: PathBuf) {
        self.list = Some(list);
    }

    /// Every single file that may be read, now, besides what the roots hold.
    pub fn files(&self) -> Vec<PathBuf> {
        let listed = self.list.iter().flat_map(|l| crate::session::listed_files(l));
        let mut out: Vec<PathBuf> = self.files.iter().cloned().chain(listed).chain(self.app.iter().flat_map(|home| crate::session::open_files(home))).collect();
        out.sort();
        out.dedup();
        out
    }

    /// Allow paths inside the folder of any project the desktop app has
    /// open, as its session files in `home` say at the time of each call.
    pub fn follow(&mut self, home: PathBuf) {
        self.app = Some(home);
    }

    pub fn app(&self) -> Option<&Path> {
        self.app.as_deref()
    }

    /// Every folder a path may be in, now: the first root, those added, and
    /// the folders of the projects a followed app has open.
    pub fn all(&self) -> Vec<PathBuf> {
        let mut out = vec![self.main.clone()];
        out.extend(self.extra.iter().cloned());
        if let Some(home) = &self.app {
            for dir in crate::session::open_folders(home) {
                if !out.contains(&dir) {
                    out.push(dir);
                }
            }
        }
        out
    }

    /// Look again at what may be reached: the app's records and the list of
    /// files are read. Every path that names a project or an output does this,
    /// so each call that works on a project starts with it.
    fn look(&self) -> Arc<Allowed> {
        let found = Arc::new(Allowed { folders: self.all(), files: self.files().into_iter().collect() });
        *self.now.lock().unwrap_or_else(|e| e.into_inner()) = Some(found.clone());
        found
    }

    /// What the last look found. A project may link hundreds of files; they
    /// are all judged by one reading of the records.
    fn allowed(&self) -> Arc<Allowed> {
        let held = self.now.lock().unwrap_or_else(|e| e.into_inner()).clone();
        held.unwrap_or_else(|| self.look())
    }

    /// Whether a source file a project links by `path` may be read, there or
    /// not: what is kept of a file that may no longer be read is not used
    /// either. A file that is gone is judged by its path as written.
    pub fn may_read(&self, path: &str) -> bool {
        let named = self.main.join(path);
        let real = fs::canonicalize(&named).unwrap_or(named);
        let plain = !real.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir));
        let allowed = self.allowed();
        plain && (allowed.holds(&real) || allowed.files.contains(&real))
    }

    /// Resolve a caller path to `<real directory inside the root>/<file name>`.
    /// The directory must exist; the file need not. Symlinks in the directory
    /// part are followed first, so a link that leaves the root is refused.
    fn locate(&self, path: &str, extension: &str) -> Result<PathBuf> {
        self.locate_in(&self.look(), path, extension)
    }

    fn locate_in(&self, allowed: &Allowed, path: &str, extension: &str) -> Result<PathBuf> {
        let located = self.locate_named(allowed, path)?;
        if located.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() != Some(extension) {
            return Err(refuse(format!("{path:?} must end in .{extension}")));
        }
        Ok(located)
    }

    /// [`Root::locate`] for a name of any type.
    fn locate_named(&self, allowed: &Allowed, path: &str) -> Result<PathBuf> {
        let p = Path::new(path);
        if path.is_empty() || path.contains('\0') {
            return Err(refuse("path is empty or contains a NUL byte"));
        }
        let name = match p.components().next_back() {
            Some(Component::Normal(n)) => n,
            _ => return Err(refuse(format!("{path:?} does not name a file"))),
        };
        let joined = self.main.join(p); // an absolute `p` replaces the root and is checked below
        let parent = joined.parent().unwrap_or(&self.main);
        let dir = fs::canonicalize(parent).map_err(|_| refuse(format!("the directory of {path:?} does not exist")))?;
        if !allowed.holds(&dir) {
            return Err(refuse(format!("{path:?} is outside the workspace root")));
        }
        Ok(dir.join(name))
    }

    /// An existing regular file inside the root, following symlinks.
    pub fn existing(&self, path: &str, extension: &str) -> Result<PathBuf> {
        self.existing_in(&self.look(), path, extension)
    }

    fn existing_in(&self, allowed: &Allowed, path: &str, extension: &str) -> Result<PathBuf> {
        let located = self.locate_in(allowed, path, extension)?;
        let real = fs::canonicalize(&located).map_err(|_| Error::new(Code::NotFound, format!("{path:?} does not exist")))?;
        if !allowed.holds(&real) {
            return Err(refuse(format!("{path:?} points outside the workspace root")));
        }
        if !real.is_file() {
            return Err(refuse(format!("{path:?} is not a regular file")));
        }
        Ok(real)
    }

    /// An existing regular file that will only be read: one inside the roots,
    /// or one allowed by itself. Where the path leads decides, not its name.
    pub fn readable(&self, path: &str, extension: &str) -> Result<PathBuf> {
        let allowed = self.allowed();
        let inside = self.existing_in(&allowed, path, extension);
        let Err(Error { code: Code::UnsafePath, .. }) = &inside else { return inside };
        let named = Path::new(path).extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case(extension));
        // `canonicalize` gives the one real path of a file; the allowed ones are kept by theirs.
        match fs::canonicalize(self.main.join(path)) {
            Ok(real) if named && real.is_file() && allowed.files.contains(&real) => Ok(real),
            _ => inside,
        }
    }

    /// A path for a new file. Refuses anything already there, including a dangling symlink.
    pub fn new_file(&self, path: &str, extension: &str) -> Result<PathBuf> {
        let located = self.locate(path, extension)?;
        if fs::symlink_metadata(&located).is_ok() {
            return Err(refuse(format!("{path:?} already exists")));
        }
        Ok(located)
    }

    /// Start a new folder: the caller fills a temporary one beside it, and
    /// [`PendingFolder::commit`] renames it into place. Anything already at
    /// `path` is refused.
    pub fn begin_folder(&self, path: &str) -> Result<PendingFolder> {
        let target = self.locate_named(&self.look(), path)?;
        let name = target.file_name().unwrap().to_string_lossy();
        if portable_name(&name) != name {
            return Err(Error::new(Code::InvalidRequest, format!("a folder named {name:?} cannot be opened on every system; {:?} can", portable_name(&name))));
        }
        PendingFolder::vacant(&target, path)?;
        sweep(target.parent().unwrap_or(&self.main));
        let stem = format!(".{name}.{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed));
        let io = |e: std::io::Error| Error::new(Code::Io, format!("making {path:?}: {e}"));
        let held = target.with_file_name(format!("{stem}{HELD}"));
        let lock = fs::OpenOptions::new().write(true).create_new(true).open(&held).map_err(io)?;
        let pending = PendingFolder { tmp: target.with_file_name(format!("{stem}{FILLING}")), held, lock: Some(lock), target, path: path.to_string() };
        pending.lock.as_ref().unwrap().try_lock().map_err(|e| Error::new(Code::Io, format!("making {path:?}: {e}")))?;
        fs::create_dir(&pending.tmp).map_err(io)?;
        Ok(pending)
    }

    /// Write a PNG. See [`Root::begin`] for what may be replaced.
    pub fn write_png(&self, path: &str, bytes: &[u8], overwrite: bool, kept: &[Kept]) -> Result<PathBuf> {
        self.write(path, "png", bytes, overwrite, kept)
    }

    /// Write a whole output file of the given type.
    pub fn write(&self, path: &str, extension: &str, bytes: &[u8], overwrite: bool, kept: &[Kept]) -> Result<PathBuf> {
        let pending = self.begin(path, extension, overwrite, kept)?;
        let io = |e: std::io::Error| Error::new(Code::Io, format!("writing {path:?}: {e}"));
        let mut f = fs::OpenOptions::new().write(true).create_new(true).open(pending.tmp()).map_err(io)?;
        f.write_all(bytes).map_err(io)?;
        f.sync_all().map_err(io)?;
        pending.commit()
    }

    /// Start an output file without ever opening or truncating an existing
    /// one: the caller fills a new temporary file beside the target, and
    /// [`Pending::commit`] renames it into place. An existing target is
    /// replaced only when `overwrite` is set and it is itself a plain, singly
    /// linked file of the same type, and never when it is one of `kept`: the
    /// project and the source files it links, under any name that reaches them.
    pub fn begin(&self, path: &str, extension: &str, overwrite: bool, kept: &[Kept]) -> Result<Pending> {
        let target = self.locate(path, extension)?;
        let name = target.file_name().unwrap().to_string_lossy();
        let stem = format!(".{name}.{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed));
        let pending = Pending { tmp: target.with_file_name(format!("{stem}.tmp")), side: target.with_file_name(format!("{stem}.side.tmp")), target, path: path.to_string(), extension: extension.to_string(), overwrite, kept: kept.to_vec() };
        pending.check()?;
        Ok(pending)
    }
}

/// True when the first bytes of a file look like the type its extension claims.
fn looks_like(extension: &str, head: &[u8]) -> bool {
    match extension {
        "png" => head.starts_with(PNG_SIGNATURE),
        "mkv" => head.starts_with(b"\x1a\x45\xdf\xa3"),
        "mp4" => head.len() >= 8 && &head[4..8] == b"ftyp",
        "otio" => head.starts_with(b"{"),
        "wav" => head.starts_with(b"RIFF"),
        "srt" => head.strip_prefix("\u{feff}".as_bytes()).unwrap_or(head).first().is_some_and(u8::is_ascii_digit),
        "vtt" => head.strip_prefix("\u{feff}".as_bytes()).unwrap_or(head).starts_with(b"WEBVTT"),
        _ => false,
    }
}

/// A file no output may replace, whatever the caller asks: where it is and
/// what to call it in the refusal.
#[derive(Clone, Debug)]
pub struct Kept {
    pub file: PathBuf,
    pub what: String,
}

/// True when two paths reach the same file: the same path once links are
/// followed, or two names (hard links) for one file.
fn same_file(a: &Path, b: &Path) -> bool {
    let (Ok(real_a), Ok(real_b)) = (fs::canonicalize(a), fs::canonicalize(b)) else { return false };
    real_a == real_b || same_inode(&real_a, &real_b)
}

#[cfg(unix)]
fn same_inode(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    matches!((fs::metadata(a), fs::metadata(b)), (Ok(a), Ok(b)) if a.dev() == b.dev() && a.ino() == b.ino())
}
/// Without inode numbers, two names for one file are told by their content.
#[cfg(not(unix))]
fn same_inode(a: &Path, b: &Path) -> bool {
    let same_size = matches!((fs::metadata(a), fs::metadata(b)), (Ok(a), Ok(b)) if a.len() == b.len());
    same_size && matches!((fs::read(a), fs::read(b)), (Ok(a), Ok(b)) if a == b)
}

/// An output file being written. Dropping it without `commit` leaves nothing behind.
pub struct Pending {
    target: PathBuf,
    tmp: PathBuf,
    side: PathBuf,
    path: String,
    extension: String,
    overwrite: bool,
    kept: Vec<Kept>,
}

impl Pending {
    /// Where to write the output. Does not exist yet.
    pub fn tmp(&self) -> &Path {
        &self.tmp
    }

    /// A second scratch file beside the target, removed with the first.
    pub fn side(&self) -> &Path {
        &self.side
    }

    fn check(&self) -> Result<()> {
        let (path, kind) = (&self.path, self.extension.to_ascii_uppercase());
        let Ok(meta) = fs::symlink_metadata(&self.target) else { return Ok(()) };
        // Before anything else, and whatever `overwrite` says. A link to a kept file counts.
        if let Some(kept) = self.kept.iter().find(|kept| same_file(&self.target, &kept.file)) {
            return Err(refuse(format!("{path:?} is {}; an output never replaces it. Choose another name", kept.what)));
        }
        if !meta.is_file() {
            return Err(refuse(format!("{path:?} exists and is not a regular file (symlinks and directories are never replaced)")));
        }
        if !self.overwrite {
            return Err(refuse(format!("{path:?} already exists; pass overwrite: true to replace a {kind}, or choose a new name")));
        }
        if hard_links(&meta) > 1 {
            return Err(refuse(format!("{path:?} has more than one hard link")));
        }
        let mut head = [0u8; 8];
        let read = fs::File::open(&self.target).and_then(|mut f| std::io::Read::read(&mut f, &mut head)).unwrap_or(0);
        if !looks_like(&self.extension, &head[..read]) {
            return Err(refuse(format!("{path:?} exists and is not a {kind}; it will not be replaced")));
        }
        Ok(())
    }

    /// Rename the finished temporary file onto the target.
    pub fn commit(self) -> Result<PathBuf> {
        self.check()?;
        fs::rename(&self.tmp, &self.target).map_err(|e| Error::new(Code::Io, format!("writing {:?}: {e}", self.path)))?;
        Ok(self.target.clone())
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.tmp);
        let _ = fs::remove_file(&self.side);
    }
}

/// What the temporary names of a folder being filled end in: the folder, and
/// the file its process holds locked beside it. A lock ends with its process,
/// however that ends, so a folder whose file is not locked is abandoned.
const FILLING: &str = ".copy.tmp";
const HELD: &str = ".copy.lock";

/// Remove what a crashed or killed process left of a folder it was filling in `dir`.
fn sweep(dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(stem) = name.strip_suffix(HELD).filter(|s| s.starts_with('.')) else { continue };
        if !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let Ok(file) = fs::OpenOptions::new().write(true).open(entry.path()) else { continue };
        if file.try_lock().is_ok() {
            let _ = fs::remove_dir_all(dir.join(format!("{stem}{FILLING}")));
            drop(file);
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// A file or folder name every system can hold, as near to `name` as can be:
/// no character or ending Windows refuses, no name it reserves, and short
/// enough to number.
pub fn portable_name(name: &str) -> String {
    let safe: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    let safe = safe.trim_end_matches(['.', ' ']);
    let (stem, extension) = match safe.rsplit_once('.') {
        Some((stem, extension)) if extension.len() <= 16 => (stem, format!(".{extension}")),
        _ => (safe, String::new()),
    };
    let mut end = stem.len().min(200);
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    // Windows reads a device in the part before the first dot, whatever follows.
    let device = stem.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let numbered = |d: &str| device.strip_prefix(d).is_some_and(|n| matches!(n, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"));
    let reserved = matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || numbered("COM") || numbered("LPT");
    let out = format!("{}{}{extension}", if reserved || stem.is_empty() { "_" } else { "" }, &stem[..end]);
    // A name cut short may end in a dot or a space again.
    out.trim_end_matches(['.', ' ']).to_string()
}

/// A path stored as `./…`, from the folder of the project that holds it.
/// The project may come from anyone, so only plain names are taken: no `..`,
/// no path from a root, no drive, no other machine. `None` for anything else.
pub fn beside(folder: &Path, stored: &str) -> Option<PathBuf> {
    let mut at = folder.to_path_buf();
    for part in stored.strip_prefix("./")?.split('/') {
        if matches!(part, "" | "." | "..") || part.contains(['\\', ':', '\0']) {
            return None;
        }
        // One part at a time: a Windows verbatim path takes no forward slashes.
        at.push(part);
    }
    Some(at)
}

/// Room left over after an output, for everything else on the disk.
const SPARE: u64 = 64 << 20;

/// Refuse to write `need` bytes to a disk without room for them.
pub fn room_for(dir: &Path, need: u64) -> Result<()> {
    room(free_disk(dir), need)
}

fn room(free: Option<u64>, need: u64) -> Result<()> {
    match free {
        Some(free) if free < need.saturating_add(SPARE) => Err(Error::new(Code::NoSpace, format!("this needs {} MB free on the disk and it has {} MB", need.saturating_add(SPARE).div_ceil(1_000_000), free / 1_000_000))),
        _ => Ok(()),
    }
}

/// Free bytes on the disk that holds `dir`, when the system says.
#[cfg(unix)]
fn free_disk(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `path` is a NUL-terminated string and `stat` a writable statvfs.
    (unsafe { libc::statvfs(path.as_ptr(), &mut stat) } == 0).then(|| stat.f_bavail as u64 * stat.f_frsize as u64)
}

#[cfg(windows)]
fn free_disk(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut free = 0u64;
    // SAFETY: `wide` is NUL-terminated; the out pointers are valid or null.
    let ok = unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(free)
}

/// A folder being filled. Dropping it without `commit` leaves nothing behind.
pub struct PendingFolder {
    target: PathBuf,
    tmp: PathBuf,
    held: PathBuf,
    lock: Option<fs::File>,
    path: String,
}

impl PendingFolder {
    /// The folder to fill. It exists and is empty at first.
    pub fn tmp(&self) -> &Path {
        &self.tmp
    }

    /// Where the folder will be.
    pub fn target(&self) -> &Path {
        &self.target
    }

    fn vacant(target: &Path, path: &str) -> Result<()> {
        if fs::symlink_metadata(target).is_ok() {
            return Err(refuse(format!("{path:?} already exists; choose a new name")));
        }
        Ok(())
    }

    /// Rename the finished folder into place. No file in it may be open.
    pub fn commit(self) -> Result<PathBuf> {
        PendingFolder::vacant(&self.target, &self.path)?;
        // Windows refuses while a virus scanner still reads one of the new files.
        let mut tries = if cfg!(windows) { 50 } else { 0 };
        loop {
            match fs::rename(&self.tmp, &self.target) {
                Ok(()) => return Ok(self.target.clone()),
                Err(e) if tries > 0 && e.kind() == std::io::ErrorKind::PermissionDenied => {
                    tries -= 1;
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                Err(e) => return Err(Error::new(Code::Io, format!("writing {:?}: {e}", self.path))),
            }
        }
    }
}

impl Drop for PendingFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.tmp);
        self.lock = None;
        let _ = fs::remove_file(&self.held);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_made_portable() {
        for (name, want) in [
            ("shot.mp4", "shot.mp4"),
            ("Ωμέγα 1.v2.mov", "Ωμέγα 1.v2.mov"),
            ("a:b?c.mp4", "a_b_c.mp4"),
            ("..", "_"),
            ("take. . ", "take"),
            ("con.mp4", "_con.mp4"),
            ("Aux.final.wav", "_Aux.final.wav"),
            ("COM7", "_COM7"),
            ("lpt¹.mov", "_lpt¹.mov"),
            ("com10.mp4", "com10.mp4"),
            ("console.mp4", "console.mp4"),
            (".mp4", "_.mp4"),
            ("a/../b.mp4", "a_.._b.mp4"),
        ] {
            assert_eq!(portable_name(name), want, "{name:?}");
            assert_eq!(portable_name(want), want, "{want:?} is portable already");
        }
        let long = portable_name(&format!("{}.mp4", "é".repeat(300)));
        assert!(long.len() <= 204 && long.ends_with("é.mp4"));
    }

    #[test]
    fn a_stored_path_stays_beside_its_project() {
        let folder = Path::new("root").join("film");
        assert_eq!(beside(&folder, "./media/a b.mp4"), Some(folder.join("media").join("a b.mp4")));
        for bad in ["./../a.mp4", "./media/../../a.mp4", ".//etc/a.mp4", "./C:/a.mp4", "./C:a.mp4", "./\\\\server\\share\\a.mp4", "./media\\..\\a.mp4", ".//server/share/a.mp4", "./", "./.", "./a\0.mp4", "media/a.mp4", "/a.mp4", "../a.mp4"] {
            assert_eq!(beside(&folder, bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_full_disk_is_refused_before_anything_is_written() {
        assert!(room(Some(SPARE + 10), 10).is_ok() && room(None, u64::MAX).is_ok());
        let e = room(Some(SPARE + 9), 10).unwrap_err();
        assert_eq!(e.code, Code::NoSpace);
        assert_eq!(room(Some(u64::MAX - 1), u64::MAX).unwrap_err().code, Code::NoSpace);
        assert!(free_disk(&std::env::temp_dir()).is_some_and(|n| n > 0));
    }
}

#[cfg(unix)]
fn hard_links(m: &fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::nlink(m)
}
#[cfg(not(unix))]
fn hard_links(_: &fs::Metadata) -> u64 {
    1
}
