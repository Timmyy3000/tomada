//! Every path a caller names is confined to the workspace root.

use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use crate::contract::{Code, Error, Result};

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

fn refuse(msg: impl Into<String>) -> Error {
    Error::new(Code::UnsafePath, msg)
}

pub struct Root(PathBuf);

impl Root {
    pub fn new(dir: &Path) -> Result<Root> {
        let root = fs::canonicalize(dir).map_err(|e| Error::new(Code::NotFound, format!("workspace root {}: {e}", dir.display())))?;
        if !root.is_dir() {
            return Err(Error::new(Code::NotFound, "workspace root is not a directory"));
        }
        Ok(Root(root))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Resolve a caller path to `<real directory inside the root>/<file name>`.
    /// The directory must exist; the file need not. Symlinks in the directory
    /// part are followed first, so a link that leaves the root is refused.
    fn locate(&self, path: &str, extension: &str) -> Result<PathBuf> {
        let p = Path::new(path);
        if path.is_empty() || path.contains('\0') {
            return Err(refuse("path is empty or contains a NUL byte"));
        }
        let name = match p.components().next_back() {
            Some(Component::Normal(n)) => n,
            _ => return Err(refuse(format!("{path:?} does not name a file"))),
        };
        if p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() != Some(extension) {
            return Err(refuse(format!("{path:?} must end in .{extension}")));
        }
        let joined = self.0.join(p); // an absolute `p` replaces the root and is checked below
        let parent = joined.parent().unwrap_or(&self.0);
        let dir = fs::canonicalize(parent).map_err(|_| refuse(format!("the directory of {path:?} does not exist")))?;
        if !dir.starts_with(&self.0) {
            return Err(refuse(format!("{path:?} is outside the workspace root")));
        }
        Ok(dir.join(name))
    }

    /// An existing regular file inside the root, following symlinks.
    pub fn existing(&self, path: &str, extension: &str) -> Result<PathBuf> {
        let located = self.locate(path, extension)?;
        let real = fs::canonicalize(&located).map_err(|_| Error::new(Code::NotFound, format!("{path:?} does not exist")))?;
        if !real.starts_with(&self.0) {
            return Err(refuse(format!("{path:?} points outside the workspace root")));
        }
        if !real.is_file() {
            return Err(refuse(format!("{path:?} is not a regular file")));
        }
        Ok(real)
    }

    /// A path for a new file. Refuses anything already there, including a dangling symlink.
    pub fn new_file(&self, path: &str, extension: &str) -> Result<PathBuf> {
        let located = self.locate(path, extension)?;
        if fs::symlink_metadata(&located).is_ok() {
            return Err(refuse(format!("{path:?} already exists")));
        }
        Ok(located)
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
        static COUNTER: AtomicU32 = AtomicU32::new(0);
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

#[cfg(unix)]
fn hard_links(m: &fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::nlink(m)
}
#[cfg(not(unix))]
fn hard_links(_: &fs::Metadata) -> u64 {
    1
}
