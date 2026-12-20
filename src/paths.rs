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

    /// Write a PNG without ever opening or truncating an existing file: the
    /// bytes go to a new temporary file beside the target, which is then
    /// renamed into place. An existing target is replaced only when
    /// `overwrite` is set and it is itself a plain, singly linked PNG file.
    pub fn write_png(&self, path: &str, bytes: &[u8], overwrite: bool) -> Result<PathBuf> {
        let target = self.locate(path, "png")?;
        let check = || -> Result<()> {
            let Ok(meta) = fs::symlink_metadata(&target) else { return Ok(()) };
            if !meta.is_file() {
                return Err(refuse(format!("{path:?} exists and is not a regular file (symlinks and directories are never replaced)")));
            }
            if !overwrite {
                return Err(refuse(format!("{path:?} already exists; pass overwrite: true to replace a PNG, or choose a new name")));
            }
            if hard_links(&meta) > 1 {
                return Err(refuse(format!("{path:?} has more than one hard link")));
            }
            let mut head = [0u8; 8];
            let is_png = fs::File::open(&target).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head)).is_ok() && head == PNG_SIGNATURE;
            if !is_png {
                return Err(refuse(format!("{path:?} exists and is not a PNG; it will not be replaced")));
            }
            Ok(())
        };
        check()?;
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let name = target.file_name().unwrap().to_string_lossy();
        let tmp = target.with_file_name(format!(".{name}.{}-{}.tmp", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
        let io = |e: std::io::Error| Error::new(Code::Io, format!("writing {path:?}: {e}"));
        let written = (|| -> Result<()> {
            let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&tmp).map_err(io)?;
            f.write_all(bytes).map_err(io)?;
            f.sync_all().map_err(io)?;
            check()?;
            fs::rename(&tmp, &target).map_err(io)
        })();
        if written.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        written.map(|()| target)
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
