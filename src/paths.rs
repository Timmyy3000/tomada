//! Every path a caller names is confined to the workspace's roots: the one
//! it was opened with, any added to it, and, when it follows the desktop
//! app, the folders of the projects that app has open. Single files outside
//! them can be allowed for reading alone.
//!
//! A path is judged as text before the disk is asked about it, and so is
//! every link on the way: see [`crate::spelling`].

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use crate::contract::{Code, Error, Result};
use crate::leftovers::{self, Noted};
use crate::spelling::{self, Base, Refused, Spelled};

/// Numbers the temporary names of this process.
/// For temporary names, beside the number of the process. In a container each
/// engine can have the same one, so this does not begin at the same number.
pub(crate) fn number() -> u64 {
    static FIRST: OnceLock<u64> = OnceLock::new();
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let first = FIRST.get_or_init(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_millis() as u64 % 100_000_000));
    first + NEXT.fetch_add(1, Ordering::Relaxed)
}

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

fn refuse(msg: impl Into<String>) -> Error {
    Error::new(Code::UnsafePath, msg)
}

/// A folder paths may be in: where it really is, and what it may be called.
#[derive(Clone)]
struct Folder {
    real: PathBuf,
    /// Its real path and the one it was given by, read as text. The two differ
    /// where a link leads to it.
    names: Vec<Spelled>,
}

impl Folder {
    /// Refused when its real path cannot be read as text: files in it would
    /// be named by that path, and then not be found in it.
    fn new(real: PathBuf, given: &Path) -> Result<Folder> {
        // Made whole by text alone.
        let given = std::path::absolute(given).unwrap_or_else(|_| real.clone());
        let read = |p: &Path| spelling::read(&p.to_string_lossy());
        let own = read(&real).map_err(|_| Error::new(Code::InvalidRequest, format!("the engine cannot use the folder {} (its full path is {}): files in it could not be told from files elsewhere. Name it by a drive or by its share", given.display(), real.display())))?;
        // One given by another kind of path works by its real one alone.
        let mut names = vec![own];
        names.extend(read(&given).ok().filter(|name| *name != names[0]));
        Ok(Folder { real, names })
    }

    /// [`Folder::new`] for a root somebody named, who is told when the name will not do.
    fn given(real: PathBuf, given: &Path) -> Result<Folder> {
        let folder = Folder::new(real, given)?;
        let whole = std::path::absolute(given).unwrap_or_default();
        if !spelling::read(&whole.to_string_lossy()).is_ok_and(|name| folder.names.contains(&name)) {
            note(format!("paths in the root {} work only when written from {}", given.display(), folder.real.display()));
        }
        Ok(folder)
    }
}

/// Tell who reads the error stream, once.
fn note(what: String) {
    static SAID: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.contains(&what) {
        eprintln!("[tomada] {what}");
        said.push(what);
    }
}

/// Most links followed on the way to one file.
const MAX_LINKS: usize = 40;

pub struct Root {
    /// The first root: relative paths start here.
    main: PathBuf,
    /// Every folder a path may be in, the first root first, but for those of a followed app.
    folders: Vec<Folder>,
    /// Single files that may be read: their real paths, and the ones they were given by.
    files: Vec<(PathBuf, PathBuf)>,
    /// A list of more such files, read again at each use.
    list: Option<PathBuf>,
    /// The per-user Tomada folder, when the app's open projects are followed.
    app: Option<PathBuf>,
    /// What the call being served may reach. See [`Root::allowed`].
    now: Mutex<Option<Arc<Allowed>>>,
    cleared: Arc<Mutex<Cleared>>,
}

/// What may be reached at one moment: folders, and single files for reading.
struct Allowed {
    folders: Vec<Folder>,
    /// The files, by their real paths.
    files: HashSet<PathBuf>,
    /// The same files by what they may be called, read as text.
    named: HashMap<String, PathBuf>,
}

impl Allowed {
    fn holds(&self, real: &Path) -> bool {
        self.folders.iter().any(|f| real.starts_with(&f.real))
    }

    /// Where a whole path is allowed, by its text: the folder it is in and the
    /// names from there. With `reading`, a single file counts, from its own folder.
    fn placed(&self, path: &Spelled, reading: bool) -> Option<(PathBuf, Vec<String>)> {
        let folder = self.folders.iter().find_map(|f| f.names.iter().find_map(|name| Some((f.real.clone(), path.inside(name)?.to_vec()))));
        folder.or_else(|| {
            let file = self.named.get(&path.key()).filter(|_| reading)?;
            Some((file.parent()?.to_path_buf(), vec![file.file_name()?.to_string_lossy().into_owned()]))
        })
    }

    /// Follow `names` down from the allowed folder `from`. A link on the way
    /// is read, not followed: where it leads is judged as text like any path,
    /// so none makes the system look anywhere that is not allowed.
    fn follow_links(&self, from: PathBuf, names: Vec<String>, path: &str, reading: bool) -> Result<PathBuf> {
        let outside = || refuse(format!("{path:?} points outside the workspace root"));
        let (mut at, mut left, mut links) = (from, VecDeque::from(names), 0);
        while let Some(name) = left.pop_front() {
            let next = at.join(&name);
            if !fs::symlink_metadata(&next).is_ok_and(|m| m.is_symlink()) {
                at = next;
                continue;
            }
            links += 1;
            let target = fs::read_link(&next).ok().filter(|_| links <= MAX_LINKS).ok_or_else(outside)?;
            let target = spelling::read(&target.to_string_lossy()).map_err(|_| outside())?;
            let whole = if target.base == Base::Here { spelling::read(&at.to_string_lossy()).ok().and_then(|here| target.onto(&here)) } else { Some(target) };
            let (folder, inner) = whole.and_then(|w| self.placed(&w, reading)).ok_or_else(outside)?;
            at = folder;
            inner.into_iter().rev().for_each(|n| left.push_front(n));
        }
        Ok(at)
    }
}

/// Outputs this process wrote and had checked against the files no output may
/// replace, so that writing one again, as a preview does over and over, need
/// not look at every source file again.
#[derive(Default)]
struct Cleared {
    /// The files they were checked against.
    kept: Vec<Kept>,
    /// Each output as it was left, by its path.
    outputs: HashMap<PathBuf, Identity>,
}

/// Outputs remembered as cleared: more than the frames of a long sequence of
/// stills written over and over, in a few megabytes.
const MOST_CLEARED: usize = 16_384;

impl Cleared {
    /// Whether `target` is still the very file this process wrote there, under
    /// no other name, and the files to keep are those it was checked against.
    fn holds(&self, target: &Path, now: &Identity, kept: &[Kept]) -> bool {
        now.links == 1 && self.outputs.get(target) == Some(now) && self.kept == kept
    }

    fn remember(&mut self, target: &Path, kept: &[Kept]) {
        if self.kept != kept {
            self.outputs.clear();
            self.kept = kept.to_vec();
        }
        if self.outputs.len() >= MOST_CLEARED {
            self.outputs.clear();
        }
        match Identity::of(target) {
            Some(now) if now.links == 1 => self.outputs.insert(target.to_path_buf(), now),
            _ => self.outputs.remove(target),
        };
    }
}

fn real_dir(dir: &Path) -> Result<PathBuf> {
    let root = fs::canonicalize(dir).map_err(|e| Error::new(Code::NotFound, format!("workspace root {}: {e}", dir.display())))?;
    if !root.is_dir() {
        return Err(Error::new(Code::NotFound, format!("workspace root {} is not a directory", dir.display())));
    }
    Ok(root)
}

fn has_extension(file: &Path, extension: &str) -> bool {
    file.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() == Some(extension)
}

impl Root {
    pub fn new(dir: &Path) -> Result<Root> {
        let main = real_dir(dir)?;
        Ok(Root { folders: vec![Folder::given(main.clone(), dir)?], main, files: Vec::new(), list: None, app: None, now: Mutex::new(None), cleared: Arc::default() })
    }

    pub fn path(&self) -> &Path {
        &self.main
    }

    /// How a real path inside the roots is written down: from the first root
    /// with forward slashes when it is inside it, and in full, untouched,
    /// when it is in another. Either form is one `locate` takes back.
    pub fn short(&self, real: &Path) -> String {
        short(&self.main, real)
    }

    /// Allow paths inside another folder as well.
    pub fn add(&mut self, dir: &Path) -> Result<()> {
        let folder = Folder::given(real_dir(dir)?, dir)?;
        // The same folder by another name adds the name.
        match self.folders.iter_mut().find(|f| f.real == folder.real) {
            Some(held) => held.names.extend(folder.names),
            None => self.folders.push(folder),
        }
        Ok(())
    }

    /// Allow paths inside the folder of any project the desktop app has
    /// open, as its session files in `home` say at the time of each call.
    pub fn follow(&mut self, home: PathBuf) {
        self.app = Some(home);
    }

    pub fn app(&self) -> Option<&Path> {
        self.app.as_deref()
    }

    /// Whether the file really at `real` is in a folder this engine was given for good. What is allowed by itself, or
    /// because an app has a project open, can be read now and perhaps not later.
    pub fn lasts(&self, real: &Path) -> bool {
        self.folders.iter().any(|f| real.starts_with(&f.real))
    }

    /// Every folder a path may be in, now: the first root, those added, and
    /// the folders of the projects a followed app has open.
    pub fn all(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for folder in self.folders_now() {
            if !out.contains(&folder.real) {
                out.push(folder.real);
            }
        }
        out
    }

    fn folders_now(&self) -> Vec<Folder> {
        let open = self.app.iter().flat_map(|home| crate::session::open_folders(home));
        self.folders.iter().cloned().chain(open.filter_map(|(real, given)| Folder::new(real, &given).map_err(|e| note(e.message)).ok())).collect()
    }

    /// Allow one file to be read, wherever it is: the file `file` leads to
    /// now. Nothing beside it is reachable, and it is never written.
    pub fn add_file(&mut self, file: &Path) -> Result<()> {
        let real = fs::canonicalize(file).map_err(|e| Error::new(Code::NotFound, format!("allowed file {}: {e}", file.display())))?;
        if !real.is_file() {
            return Err(Error::new(Code::NotFound, format!("allowed file {} is not a regular file", file.display())));
        }
        let given = std::path::absolute(file).unwrap_or_else(|_| real.clone());
        if !self.files.contains(&(real.clone(), given.clone())) {
            self.files.push((real, given));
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
        let mut out: Vec<PathBuf> = self.files_named().into_iter().map(|(real, _)| real).collect();
        out.sort();
        out.dedup();
        out
    }

    fn files_named(&self) -> Vec<(PathBuf, PathBuf)> {
        let listed = self.list.iter().flat_map(|l| crate::session::listed_files(l));
        self.files.iter().cloned().chain(listed).chain(self.app.iter().flat_map(|home| crate::session::open_files(home))).collect()
    }

    /// Look again at what may be reached: the app's records and the list of
    /// files are read. Every path that names a project or an output does this,
    /// so each call that works on a project starts with it.
    fn look(&self) -> Arc<Allowed> {
        let files = self.files_named();
        let named = files.iter().flat_map(|(real, given)| [real, given]).filter_map(|p| Some((spelling::read(&p.to_string_lossy()).ok()?.key(), p.clone()))).collect();
        let found = Arc::new(Allowed { folders: self.folders_now(), files: files.into_iter().map(|(real, _)| real).collect(), named });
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
        let allowed = self.allowed();
        let led = self.judge(&allowed, path, true).and_then(|(from, names)| allowed.follow_links(from, names, path, true));
        led.is_ok_and(|at| {
            let real = fs::canonicalize(&at).unwrap_or(at);
            allowed.holds(&real) || allowed.files.contains(&real)
        })
    }

    /// Which allowed folder a path is in by its text alone, and the names from
    /// there. Nothing is asked of the disk.
    fn judge(&self, allowed: &Allowed, path: &str, reading: bool) -> Result<(PathBuf, Vec<String>)> {
        let outside = || refuse(format!("{path:?} is outside the workspace root"));
        let spelled = spelling::read(path).map_err(|why| self.unplain(path, why))?;
        if spelled.base == Base::Here {
            // It stays in the first root, or goes nowhere.
            return if spelled.up == 0 { Ok((self.main.clone(), spelled.parts)) } else { Err(outside()) };
        }
        allowed.placed(&spelled, reading).ok_or_else(|| match &spelled.base {
            Base::Share(server, _) => self.unplain(path, Refused { server: Some(server.clone()) }),
            _ => outside(),
        })
    }

    /// The refusal of a path that is not plainly a file in a known place.
    fn unplain(&self, path: &str, why: Refused) -> Error {
        match why.server {
            Some(server) => refuse(format!(
                "{path:?} names {server:?}, which looks like a computer on the network, and is outside the workspace root. The engine did not contact it: a project can come from somebody else. If the file is yours, copy it beside the project and import it from there, or start the engine with that folder as a --root or that one file as a --file"
            )),
            None => refuse(format!("{path:?} is outside the workspace root: a path is relative to it, or a whole path from a drive or the top of the disk")),
        }
    }

    /// Whether a path is refused by its text for what it is, and not for
    /// where: a place on the network, or a spelling the engine does not take.
    pub fn unplaced(&self, path: &str) -> bool {
        match spelling::read(path) {
            Ok(spelled) => matches!(spelled.base, Base::Share(..)) && self.allowed().placed(&spelled, true).is_none(),
            Err(_) => true,
        }
    }

    /// Whether `name` in the first root is there and stays in the roots, a
    /// link judged by where it leads. For folders the engine opens by itself.
    pub fn folder(&self, name: &str) -> Option<PathBuf> {
        self.folder_in(&self.main, name)
    }

    /// [`Root::folder`] for `name` in the real folder `from`, which is allowed.
    pub fn folder_in(&self, from: &Path, name: &str) -> Option<PathBuf> {
        let allowed = self.look();
        let at = allowed.follow_links(from.to_path_buf(), vec![name.to_string()], name, false).ok()?;
        fs::canonicalize(at).ok().filter(|real| real.is_dir() && allowed.holds(real))
    }

    /// Resolve a caller path to `<real directory inside the root>/<file name>`.
    /// The directory must exist; the file need not. Symlinks in the directory
    /// part are followed first, so a link that leaves the root is refused.
    fn locate(&self, path: &str, extension: &str) -> Result<PathBuf> {
        self.locate_in(&self.look(), path, extension)
    }

    fn locate_in(&self, allowed: &Allowed, path: &str, extension: &str) -> Result<PathBuf> {
        let located = self.locate_named(allowed, path)?;
        if !has_extension(&located, extension) {
            return Err(refuse(format!("{path:?} must end in .{extension}")));
        }
        Ok(located)
    }

    /// [`Root::locate`] for a name of any type.
    fn locate_named(&self, allowed: &Allowed, path: &str) -> Result<PathBuf> {
        if path.is_empty() || path.contains('\0') {
            return Err(refuse("path is empty or contains a NUL byte"));
        }
        let (from, mut names) = self.judge(allowed, path, false)?;
        let last = path.chars().next_back().is_some_and(|c| c == '/' || (cfg!(windows) && c == '\\'));
        let name = names.pop().filter(|_| !last && !path.ends_with("/.") && !path.ends_with("/..")).ok_or_else(|| refuse(format!("{path:?} does not name a file")))?;
        let parent = allowed.follow_links(from, names, path, false)?;
        let dir = fs::canonicalize(parent).map_err(|_| missing_folder(path))?;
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
        // The file itself may be a link: judged as those on the way were.
        let (dir, name) = (located.parent().unwrap_or(&self.main).to_path_buf(), located.file_name().unwrap_or_default().to_string_lossy().into_owned());
        let led = allowed.follow_links(dir, vec![name], path, false)?;
        let real = fs::canonicalize(&led).map_err(|_| Error::new(Code::NotFound, format!("{path:?} does not exist")))?;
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
        if !Path::new(path).extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case(extension)) {
            return inside;
        }
        let led = self.judge(&allowed, path, true).and_then(|(from, names)| allowed.follow_links(from, names, path, true));
        // `canonicalize` gives the one real path of a file; the allowed ones are kept by theirs.
        match led.ok().and_then(|at| fs::canonicalize(at).ok()) {
            Some(real) if real.is_file() && allowed.files.contains(&real) => Ok(real),
            _ => inside,
        }
    }

    /// [`Root::readable`] with what the system says of the file, for many files
    /// looked up at one time: `folders` holds where each folder met so far
    /// really is, by its path, so that it is judged and asked about once.
    pub fn readable_in(&self, path: &str, extension: &str, folders: &mut HashMap<PathBuf, PathBuf>) -> Result<(PathBuf, fs::Metadata)> {
        let whole = |real: PathBuf| fs::metadata(&real).ok().filter(|m| m.is_file()).map(|meta| (real, meta)).ok_or_else(|| refuse(format!("{path:?} is not a regular file")));
        let allowed = self.allowed();
        let Ok((from, mut names)) = self.judge(&allowed, path, true) else { return self.readable(path, extension).and_then(whole) };
        let named = names.pop().filter(|name| path.ends_with(name.as_str()) && has_extension(Path::new(name), extension));
        let folder = names.iter().fold(from.clone(), |at, name| at.join(name));
        if let (Some(name), Some(real)) = (&named, folders.get(&folder)) {
            // Judged with the file before it from this folder; only the name is new.
            let led = allowed.follow_links(real.clone(), vec![name.clone()], path, true)?;
            let real = fs::canonicalize(led).map_err(|_| Error::new(Code::NotFound, format!("{path:?} does not exist")))?;
            if !allowed.holds(&real) && !allowed.files.contains(&real) {
                return Err(refuse(format!("{path:?} points outside the workspace root")));
            }
            return whole(real);
        }
        let found = self.readable(path, extension)?;
        if let Some(real) = allowed.follow_links(from, names, path, true).ok().and_then(|at| fs::canonicalize(at).ok()).filter(|real| allowed.holds(real)) {
            folders.insert(folder, real);
        }
        whole(found)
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
        // A bare name first, as text: Windows would read some as another place.
        if !path.is_empty() && !path.contains(['/', '\\']) && !path.starts_with("..") && portable_name(path) != path {
            return Err(Error::new(Code::InvalidRequest, format!("a folder named {path:?} cannot be opened on every system; {:?} can", portable_name(path))));
        }
        let target = self.locate_named(&self.look(), path)?;
        let name = target.file_name().unwrap().to_string_lossy();
        if portable_name(&name) != name {
            return Err(Error::new(Code::InvalidRequest, format!("a folder named {name:?} cannot be opened on every system; {:?} can", portable_name(&name))));
        }
        PendingFolder::vacant(&target, path)?;
        sweep(target.parent().unwrap_or(&self.main));
        let stem = format!(".{name}.{}-{}", std::process::id(), number());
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
        pending.commit(kept)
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
        // A link is never replaced. One that leads out of the roots is not even looked through.
        if fs::symlink_metadata(&target).is_ok_and(|m| m.is_symlink()) && self.existing(path, extension).is_err() {
            return Err(refuse(format!("{path:?} exists and is not a regular file (symlinks and directories are never replaced)")));
        }
        let stem = format!(".{name}.{}-{}", std::process::id(), number());
        let mut pending = Pending { tmp: target.with_file_name(format!("{stem}.tmp")), side: target.with_file_name(format!("{stem}.side.tmp")), target, path: path.to_string(), extension: extension.to_string(), overwrite, kept: Vec::new(), main: self.main.clone(), allowed: self.look(), cleared: self.cleared.clone(), noted: None };
        pending.kept = kept.to_vec();
        pending.check()?;
        pending.noted = leftovers::note(&[&pending.tmp, &pending.side]);
        Ok(pending)
    }
}

/// Judged as allowed already: nothing is wrong with the path but what is there.
fn missing_folder(path: &str) -> Error {
    let folder = path.trim_end_matches(|c| c != '/' && !(cfg!(windows) && c == '\\'));
    let folder = if folder.len() > 1 { &folder[..folder.len() - 1] } else { folder };
    Error::new(Code::NotFound, format!("the folder {folder:?} does not exist, so {path:?} cannot be in it. Make the folder first, or give a path in one that exists"))
}

/// True when the first bytes of a file look like the type its extension claims.
fn looks_like(extension: &str, head: &[u8]) -> bool {
    match extension {
        "png" => head.starts_with(PNG_SIGNATURE),
        "mkv" => head.starts_with(b"\x1a\x45\xdf\xa3"),
        "mp4" | "mov" => head.len() >= 8 && &head[4..8] == b"ftyp",
        "otio" => head.starts_with(b"{"),
        "wav" => head.starts_with(b"RIFF"),
        "srt" => head.strip_prefix("\u{feff}".as_bytes()).unwrap_or(head).first().is_some_and(u8::is_ascii_digit),
        "vtt" => head.strip_prefix("\u{feff}".as_bytes()).unwrap_or(head).starts_with(b"WEBVTT"),
        _ => false,
    }
}

/// A file no output may replace, whatever the caller asks: where it is, from
/// the first root or in full, and what to call it in the refusal.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub file: PathBuf,
    pub what: String,
}

/// What the system says a file is, links followed. Two names of one file have
/// one identity.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Identity {
    volume: u64,
    /// The file's number on its volume. Zero: the volume gives none.
    number: u64,
    size: u64,
    links: u64,
}

impl Identity {
    #[cfg(unix)]
    fn of(path: &Path) -> Option<Identity> {
        use std::os::unix::fs::MetadataExt;
        fs::metadata(path).ok().map(|m| Identity { volume: m.dev(), number: m.ino(), size: m.len(), links: m.nlink() })
    }

    #[cfg(windows)]
    fn of(path: &Path) -> Option<Identity> {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
        // No access asked for: enough to be told about the file, and no program that has it open minds.
        let file = fs::OpenOptions::new().access_mode(0).open(path).ok()?;
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut info) } == 0 {
            return None;
        }
        let whole = |high: u32, low: u32| (high as u64) << 32 | low as u64;
        Some(Identity { volume: info.dwVolumeSerialNumber as u64, number: whole(info.nFileIndexHigh, info.nFileIndexLow), size: whole(info.nFileSizeHigh, info.nFileSizeLow), links: info.nNumberOfLinks as u64 })
    }

    #[cfg(not(any(unix, windows)))]
    fn of(_: &Path) -> Option<Identity> {
        None
    }

    /// Whether both are one file, where that is certain: a volume that
    /// numbers its files gives each a number of its own. Size says nothing: a
    /// file that is being written has another one a moment later.
    fn same(&self, other: &Identity) -> Option<bool> {
        (self.volume == other.volume && self.number != 0 && other.number != 0).then_some(self.number == other.number)
    }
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
    /// Where paths of kept files start.
    main: PathBuf,
    allowed: Arc<Allowed>,
    cleared: Arc<Mutex<Cleared>>,
    /// Let go of after both files are removed, which is what it is about.
    noted: Option<Noted>,
}

impl Pending {
    /// Where a kept file is, when its path may be looked at: a project from
    /// somebody else can link a file on any server. One that may not cannot be
    /// where an output goes either. `folders` holds what is known of each folder.
    fn reach(&self, kept: &Kept, folders: &mut HashMap<Vec<String>, Option<PathBuf>>) -> Option<PathBuf> {
        let spelled = spelling::read(&kept.file.to_string_lossy()).ok()?;
        let (from, mut names) = match spelled.base {
            Base::Here if spelled.up == 0 => (self.main.clone(), spelled.parts),
            Base::Here => return None,
            _ => self.allowed.placed(&spelled, true)?,
        };
        let name = names.pop()?;
        let whole = std::iter::once(from.to_string_lossy().into_owned()).chain(names.iter().cloned()).collect();
        let folder = folders.entry(whole).or_insert_with(|| self.allowed.follow_links(from, names, "", true).ok()).clone()?;
        self.allowed.follow_links(folder, vec![name], "", true).ok()
    }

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
        if let Some(kept) = self.replaces() {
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

    /// The kept file that is there under the target's name, if one is.
    fn replaces(&self) -> Option<&Kept> {
        let now = Identity::of(&self.target);
        if now.is_some_and(|now| self.cleared.lock().unwrap_or_else(|e| e.into_inner()).holds(&self.target, &now, &self.kept)) {
            return None;
        }
        let mut folders = HashMap::new();
        self.kept.iter().find(|kept| {
            let Some(file) = self.reach(kept, &mut folders) else { return false };
            let certain = now.zip(Identity::of(&file)).and_then(|(target, kept)| target.same(&kept));
            self.target == file || certain.unwrap_or_else(|| same_file(&self.target, &file))
        })
    }

    /// Rename the finished temporary file onto the target. `kept` is read
    /// again for this: a render takes a while, and what is there by now may
    /// have become a source meanwhile.
    pub fn commit(mut self, kept: &[Kept]) -> Result<PathBuf> {
        self.kept = kept.to_vec();
        self.check()?;
        let checked = self.overwrite && fs::symlink_metadata(&self.target).is_ok();
        fs::rename(&self.tmp, &self.target).map_err(|e| Error::new(Code::Io, format!("writing {:?}: {e}", self.path)))?;
        if checked {
            self.cleared.lock().unwrap_or_else(|e| e.into_inner()).remember(&self.target, &self.kept);
        }
        Ok(self.target.clone())
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        let (tmp, files, noted) = (self.tmp.clone(), [self.tmp.clone(), self.side.clone()], self.noted.take());
        // An encoder that was cancelled may still be letting go of them.
        crate::ending::then(&tmp, move || {
            for file in files {
                // Windows may hold a file for a moment after the program that
                // wrote it was stopped.
                for _ in 0..20 {
                    match fs::remove_file(&file) {
                        Err(e) if e.kind() != std::io::ErrorKind::NotFound => std::thread::sleep(std::time::Duration::from_millis(25)),
                        _ => break,
                    }
                }
            }
            drop(noted);
        });
    }
}

/// Held by a process while it writes into a folder it shares with others:
/// see [`making`]. The lock ends with the process, however that ends.
pub struct Making {
    path: PathBuf,
    lock: Option<fs::File>,
}

impl Drop for Making {
    fn drop(&mut self) {
        self.lock = None;
        let _ = fs::remove_file(&self.path);
    }
}

/// Say that this process is writing temporary files in `dir`, and remove
/// those of processes that ended without tidying up: the ones whose lock
/// nobody holds, and, of engines that hold none, the ones an hour old.
pub fn making(dir: &Path) -> Result<Making> {
    // The folder may have come with a project from somebody else: a link in it is not opened.
    let own = |e: &fs::DirEntry| e.file_type().is_ok_and(|t| t.is_file());
    let entries = || fs::read_dir(dir).into_iter().flatten().flatten().filter(own).map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()));
    // By process: whether any lock of it is still held.
    let mut held: std::collections::HashMap<String, bool> = Default::default();
    for (name, path) in entries() {
        let Some(process) = name.strip_prefix(MAKING).and_then(|n| n.strip_suffix(LOCK)).and_then(|n| n.split('-').next()) else { continue };
        let ended = fs::OpenOptions::new().write(true).open(&path).is_ok_and(|f| f.try_lock().is_ok());
        *held.entry(process.to_string()).or_default() |= !ended;
        if ended {
            let _ = fs::remove_file(&path);
        }
    }
    for (name, path) in entries() {
        // `.name.<process>-<number>.tmp`, or with `.side` before the end.
        let Some(stem) = name.strip_prefix('.').and_then(|n| n.strip_suffix(".tmp")) else { continue };
        let process = stem.strip_suffix(".side").unwrap_or(stem).rsplit('.').next().and_then(|n| n.split('-').next()).unwrap_or("");
        let old = || fs::metadata(&path).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() > 3600));
        if held.get(process).map_or_else(old, |held| !held) {
            let _ = fs::remove_file(&path);
        }
    }
    let path = dir.join(format!("{MAKING}{}-{}{LOCK}", std::process::id(), number()));
    let io = |e: std::io::Error| Error::new(Code::Io, format!("making {}: {e}", path.display()));
    let lock = fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(io)?;
    lock.try_lock().map_err(|e| Error::new(Code::Io, format!("locking {}: {e}", path.display())))?;
    Ok(Making { path, lock: Some(lock) })
}

const MAKING: &str = ".making-";
const LOCK: &str = ".lock";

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

/// [`Root::short`], for whoever holds only the first root's real path.
fn short(main: &Path, real: &Path) -> String {
    below(main, real).unwrap_or_else(|| real.to_string_lossy().into_owned())
}

fn below(folder: &Path, real: &Path) -> Option<String> {
    let inside = real.strip_prefix(folder).ok()?;
    Some(inside.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"))
}

/// How a project in `folder` stores the path of the file really at `real`
/// when it is in that folder or below it: `./…`, which [`beside`] takes
/// back. `None` for a file elsewhere, and for a name `beside` refuses.
pub fn from_beside(folder: &Path, real: &Path) -> Option<String> {
    let stored = format!("./{}", below(folder, real)?);
    (beside(folder, &stored).as_deref() == Some(real)).then_some(stored)
}

/// A media path as a project in `folder` stores it, the way every reply
/// gives it: from the first root `main`, or in full. One written `./…` that
/// [`beside`] refuses stays as it is.
pub fn placed(main: &Path, folder: Option<&Path>, stored: &mut String) {
    if let Some(file) = folder.and_then(|dir| beside(dir, stored)) {
        *stored = short(main, &file);
    }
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

/// How many bytes can be written to the disk of `dir`, by [`room_for`]. `None`: the system doesn't say.
pub fn room_in(dir: &Path) -> Option<u64> {
    free_disk(dir).map(|free| free.saturating_sub(SPARE))
}

/// Make `to` the same file as `from` without writing its bytes a second time, where the disk can do that: APFS, Btrfs,
/// XFS. False: it can't, and nothing is at `to`.
#[cfg(target_os = "macos")]
pub fn clone_file(from: &Path, to: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let name = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).ok();
    let (Some(from), Some(to)) = (name(from), name(to)) else { return false };
    // SAFETY: both are NUL-terminated strings.
    let done = unsafe { libc::clonefile(from.as_ptr(), to.as_ptr(), 0) } == 0;
    if done {
        // A locked file gives a locked copy, which could be neither renamed nor removed.
        unsafe { libc::chflags(to.as_ptr(), 0) };
    }
    done
}

#[cfg(target_os = "linux")]
pub fn clone_file(from: &Path, to: &Path) -> bool {
    use std::os::fd::AsRawFd;
    let Ok(source) = fs::File::open(from) else { return false };
    let Ok(target) = fs::OpenOptions::new().write(true).create_new(true).open(to) else { return false };
    // SAFETY: both files are open for the whole call.
    let done = unsafe { libc::ioctl(target.as_raw_fd(), libc::FICLONE as _, source.as_raw_fd()) } == 0;
    if done {
        if let Ok(modified) = source.metadata().and_then(|m| m.modified()) {
            let _ = target.set_modified(modified);
        }
    } else {
        drop(target);
        let _ = fs::remove_file(to);
    }
    done
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn clone_file(_: &Path, _: &Path) -> bool {
    false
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
    fn only_what_nobody_is_making_any_more_is_removed() {
        let dir = std::env::temp_dir().join(format!("tomada-making-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
        let file = |name: &str, old: bool| {
            let path = dir.join(name);
            fs::write(&path, "half").unwrap();
            if old {
                fs::File::options().write(true).open(&path).unwrap().set_modified(long_ago).unwrap();
            }
            path
        };
        let me = std::process::id();
        let first = making(&dir).unwrap();
        // Mine, slow, and still being made; and side files the same.
        let (slow, side) = (file(&format!(".a.b.mkv.{me}-7.tmp"), true), file(&format!(".a.mkv.{me}-7.side.tmp"), true));
        // Of a process that ended, a moment ago; of an engine without locks, old and new; and a matte.
        fs::write(dir.join(".making-1-0.lock"), "").unwrap();
        let (ended, old, new) = (file(".x.mkv.1-3.tmp", false), file(".y.mkv.2-0.tmp", true), file(".z.mkv.2-1.tmp", false));
        let matte = file("raw.mkv", true);
        let second = making(&dir).unwrap();
        assert!(slow.exists() && side.exists() && new.exists() && matte.exists());
        assert!(!ended.exists() && !old.exists() && !dir.join(".making-1-0.lock").exists());
        drop((first, second));
        let left = fs::read_dir(&dir).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".lock")).count();
        assert_eq!(left, 0);
        let _ = fs::remove_dir_all(&dir);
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

#[cfg(test)]
mod kept_files {
    use super::*;

    struct Dir(PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A folder with two sources of one size, `a.png` and `b.png`.
    fn folder(name: &str) -> (Dir, Root) {
        let dir = Dir(std::env::temp_dir().join(format!("tomada-paths-{name}-{}", std::process::id())));
        let _ = fs::remove_dir_all(&dir.0);
        fs::create_dir_all(dir.0.join("sub")).unwrap();
        for file in ["a.png", "b.png"] {
            fs::write(dir.0.join(file), png(file.as_bytes()[0])).unwrap();
        }
        let root = Root::new(&dir.0).unwrap();
        (dir, root)
    }

    fn png(fill: u8) -> Vec<u8> {
        [PNG_SIGNATURE, &[fill; 24]].concat()
    }

    fn kept(files: &[&str]) -> Vec<Kept> {
        files.iter().map(|f| Kept { file: f.into(), what: format!("{f:?}, a source") }).collect()
    }

    fn refused(root: &Root, path: &str, kept: &[Kept]) -> bool {
        match root.write_png(path, &png(0), true, kept) {
            Ok(_) => false,
            Err(e) => {
                assert!(e.code == Code::UnsafePath && e.message.contains("never replaces it"), "{path}: {e:?}");
                true
            }
        }
    }

    #[test]
    fn no_name_of_a_source_is_written_over() {
        let (dir, root) = folder("names");
        let list = kept(&["a.png", "b.png", "gone.png"]);
        fs::hard_link(dir.0.join("b.png"), dir.0.join("sub/other.png")).unwrap();
        for name in ["a.png", "sub/../b.png", "sub/other.png"] {
            assert!(refused(&root, name, &list), "{name}");
            assert!(refused(&root, name, &list), "{name}, asked again");
        }
        assert!(fs::read(dir.0.join("a.png")).unwrap() == png(b'a') && fs::read(dir.0.join("b.png")).unwrap() == png(b'b'));
    }

    #[test]
    fn an_output_written_again_and_again_is_still_checked_when_something_changed() {
        let (dir, root) = folder("again");
        let list = kept(&["a.png", "b.png"]);
        let at = |name: &str| dir.0.join(name);
        for _ in 0..3 {
            assert!(!refused(&root, "out.png", &list));
        }
        let known = |root: &Root| root.cleared.lock().unwrap().outputs.len();
        assert_eq!(known(&root), 1, "remembered after it was checked and replaced");
        // It becomes a source itself.
        assert!(refused(&root, "out.png", &kept(&["a.png", "b.png", "out.png"])));
        assert!(!refused(&root, "out.png", &list));
        // It gets a second name, which a source then goes by.
        fs::hard_link(at("out.png"), at("c.png")).unwrap();
        assert!(refused(&root, "out.png", &kept(&["a.png", "b.png", "c.png"])));
        fs::remove_file(at("c.png")).unwrap();
        // Something else is put in its place: a second name of a source.
        assert!(!refused(&root, "out.png", &list));
        fs::remove_file(at("out.png")).unwrap();
        fs::hard_link(at("a.png"), at("out.png")).unwrap();
        assert!(refused(&root, "out.png", &list));
        assert!(fs::read(at("a.png")).unwrap() == png(b'a'));
    }

    #[test]
    fn a_source_put_where_an_output_was_begun_is_not_replaced() {
        let (dir, root) = folder("meanwhile");
        let list = kept(&["a.png", "b.png"]);
        let pending = root.begin("out.png", "png", true, &list).unwrap();
        fs::write(pending.tmp(), png(0)).unwrap();
        fs::hard_link(dir.0.join("b.png"), dir.0.join("out.png")).unwrap();
        assert_eq!(pending.commit(&list).unwrap_err().code, Code::UnsafePath);
        assert!(fs::read(dir.0.join("b.png")).unwrap() == png(b'b'));
    }

    #[test]
    fn an_output_that_became_a_source_while_it_was_made_again_is_not_replaced() {
        let (dir, root) = folder("became");
        fs::write(dir.0.join("out.png"), png(b'o')).unwrap();
        let pending = root.begin("out.png", "png", true, &kept(&["a.png"])).unwrap();
        fs::write(pending.tmp(), png(0)).unwrap();
        assert_eq!(pending.commit(&kept(&["a.png", "out.png"])).unwrap_err().code, Code::UnsafePath);
        assert!(fs::read(dir.0.join("out.png")).unwrap() == png(b'o'));
    }

    #[test]
    fn a_source_of_another_size_a_moment_later_is_the_same_source() {
        let (dir, _root) = folder("sizes");
        let was = Identity::of(&dir.0.join("a.png")).unwrap();
        fs::OpenOptions::new().append(true).open(dir.0.join("a.png")).unwrap().write_all(b"more").unwrap();
        let now = Identity::of(&dir.0.join("a.png")).unwrap();
        assert!(was.size != now.size && was.same(&now) == Some(true), "{was:?} {now:?}");
        assert_eq!(was.same(&Identity::of(&dir.0.join("b.png")).unwrap()), Some(false));
        // Without numbers, or on two volumes, nothing is certain and the files themselves decide.
        assert_eq!(was.same(&Identity { number: 0, ..now }), None);
        assert_eq!(was.same(&Identity { volume: now.volume ^ 1, ..now }), None);
    }

    /// A recorder, a copy or another export may be writing a source all the while.
    #[test]
    fn a_source_that_is_being_written_is_never_replaced() {
        let (dir, root) = folder("growing");
        fs::hard_link(dir.0.join("a.png"), dir.0.join("other.png")).unwrap();
        let list = kept(&["a.png", "b.png"]);
        let done = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut file = fs::OpenOptions::new().append(true).open(dir.0.join("a.png")).unwrap();
                while !done.load(Ordering::Relaxed) {
                    file.write_all(&[7; 512]).unwrap();
                }
            });
            let safe = (0..300).all(|_| refused(&root, "a.png", &list) && refused(&root, "sub/../a.png", &list) && refused(&root, "other.png", &list));
            done.store(true, Ordering::Relaxed);
            assert!(safe);
        });
        assert!(fs::read(dir.0.join("a.png")).unwrap().starts_with(&png(b'a')));
    }
}

#[cfg(test)]
mod judging {
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!("tomada-paths-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("in")).unwrap();
            Dir(fs::canonicalize(dir).unwrap())
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// The sources an output may not replace come from the project: one is looked at only where its path
    /// may be, as when it is read.
    #[cfg(unix)]
    #[test]
    fn a_kept_file_elsewhere_is_not_looked_at() {
        let (dir, far) = (Dir::new("kept"), Dir::new("kept-far"));
        for file in [dir.0.join("in/a.png"), far.0.join("a.png")] {
            fs::write(file, "x").unwrap();
        }
        std::os::unix::fs::symlink(&far.0, dir.0.join("door")).unwrap();
        std::os::unix::fs::symlink("a.png", dir.0.join("in/b.png")).unwrap();
        let mut root = Root::new(&dir.0).unwrap();
        let reach = |root: &Root, file: &str| root.begin("out.png", "png", true, &[]).unwrap().reach(&Kept { file: file.into(), what: String::new() }, &mut HashMap::new());
        let outside = far.0.join("a.png").to_string_lossy().into_owned();
        for file in [outside.as_str(), "door/a.png", "../x.png", ""] {
            assert_eq!(reach(&root, file), None, "{file}");
        }
        for file in ["in/a.png", "in/b.png", dir.0.join("in/a.png").to_str().unwrap()] {
            assert_eq!(reach(&root, file), Some(dir.0.join("in/a.png")), "{file}");
        }
        root.add_file(&far.0.join("a.png")).unwrap();
        assert_eq!(reach(&root, &outside), Some(far.0.join("a.png")));
    }

    /// Judged by text, a path outside is refused in the same words whether
    /// anything is there or not: the disk was not asked.
    /// On a share, a single file allows itself, for reading, and nothing beside it.
    #[test]
    fn a_file_allowed_on_a_share_allows_only_itself() {
        let win = |p: &str| spelling::read_as(p, true).unwrap();
        let real = PathBuf::from("/kept/x.mp4");
        let named = HashMap::from([(win(r"\\?\UNC\nas\films\x.mp4").key(), real.clone())]);
        let allowed = Allowed { folders: Vec::new(), files: HashSet::from([real]), named };
        let own = Some((PathBuf::from("/kept"), vec!["x.mp4".to_string()]));
        for path in [r"\\nas\films\x.mp4", "//NAS/films/a/../x.mp4"] {
            assert_eq!(allowed.placed(&win(path), true), own, "{path}");
            assert_eq!(allowed.placed(&win(path), false), None, "never for writing: {path}");
        }
        for path in [r"\\nas\films\y.mp4", r"\\nas\films\x.mp4\y.mp4", r"\\nas\films", r"\\nas\other\x.mp4", r"\\nas2\films\x.mp4", r"C:\films\x.mp4", "x.mp4"] {
            assert_eq!(allowed.placed(&win(path), true), None, "{path}");
        }
    }

    #[test]
    fn a_path_outside_is_refused_without_looking() {
        let (dir, far) = (Dir::new("text"), Dir::new("text-far"));
        fs::write(far.0.join("x.mp4"), "x").unwrap();
        let root = Root::new(&dir.0).unwrap();
        for path in [far.0.join("x.mp4"), far.0.join("none.mp4"), far.0.join("no/such/folder/x.mp4")] {
            let path = path.to_string_lossy().into_owned();
            assert!(root.judge(&root.look(), &path, true).is_err());
            let e = root.existing(&path, "mp4").unwrap_err();
            assert!(e.code == Code::UnsafePath && e.message.contains("is outside the workspace root"), "{e:?}");
        }
        for path in ["../x.mp4", "in/../../x.mp4"] {
            assert_eq!(root.existing(path, "mp4").unwrap_err().code, Code::UnsafePath, "{path}");
        }
        // Inside, whole or not, there or not.
        fs::write(dir.0.join("in/x.mp4"), "x").unwrap();
        for path in ["in/x.mp4".to_string(), "in/./no/../x.mp4".to_string(), dir.0.join("in/x.mp4").to_string_lossy().into_owned()] {
            assert_eq!(root.existing(&path, "mp4").unwrap(), dir.0.join("in/x.mp4"), "{path}");
        }
        assert_eq!(root.existing("in/none.mp4", "mp4").unwrap_err().code, Code::NotFound);
        for path in ["in/", "in/.", ".", ""] {
            assert_eq!(root.new_file(path, "mp4").unwrap_err().code, Code::UnsafePath, "{path:?}");
        }
    }

    /// The refusal of a path on another computer says which, that it was not contacted, and what to do.
    #[test]
    fn a_network_path_is_refused_by_name() {
        let root = Root { main: PathBuf::from("/films"), folders: Vec::new(), files: Vec::new(), list: None, app: None, now: Mutex::new(None), cleared: Arc::default() };
        for path in ["\\\\nas\\films\\x.mp4", "//nas/films/x.mp4", "\\\\?\\unc\\nas\\films\\x.mp4", "\\\\?\\GLOBALROOT\\Device\\Mup\\nas\\films\\x.mp4"] {
            let why = match spelling::read_as(path, true) {
                Ok(Spelled { base: Base::Share(server, _), .. }) => Refused { server: Some(server) },
                Ok(other) => panic!("{path}: {other:?}"),
                Err(why) => why,
            };
            let e = root.unplain(path, why);
            assert!(e.code == Code::UnsafePath && e.message.contains("\"nas\"") && e.message.contains("did not contact it") && e.message.contains("--root"), "{e:?}");
        }
    }

    /// Links are judged by where they lead, each before it is followed.
    #[cfg(unix)]
    #[test]
    fn links_are_read_and_judged_before_they_are_followed() {
        use std::os::unix::fs::symlink;
        let (dir, far) = (Dir::new("links"), Dir::new("links-far"));
        let at = |p: &str| dir.0.join(p);
        fs::write(at("in/x.mp4"), "x").unwrap();
        fs::write(far.0.join("x.mp4"), "far").unwrap();
        // Relative, whole, up and over, and through a folder: all stay inside.
        symlink("x.mp4", at("in/near.mp4")).unwrap();
        symlink(at("in/x.mp4"), at("whole.mp4")).unwrap();
        fs::create_dir(at("other")).unwrap();
        symlink("../in/near.mp4", at("other/twice.mp4")).unwrap();
        symlink("in", at("folder")).unwrap();
        // Out, also for a moment, and round in a circle.
        symlink(far.0.join("x.mp4"), at("out.mp4")).unwrap();
        symlink(&far.0, at("door")).unwrap();
        symlink(at("in"), far.0.join("back")).unwrap();
        symlink("round-b.mp4", at("round-a.mp4")).unwrap();
        symlink("round-a.mp4", at("round-b.mp4")).unwrap();
        let mut root = Root::new(&dir.0).unwrap();
        for path in ["in/near.mp4", "whole.mp4", "other/twice.mp4", "folder/x.mp4", "folder/near.mp4"] {
            assert_eq!(root.existing(path, "mp4").unwrap(), at("in/x.mp4"), "{path}");
        }
        for path in ["out.mp4", "door/x.mp4", "door/none.mp4", "door/back/x.mp4", "round-a.mp4"] {
            let e = root.existing(path, "mp4").unwrap_err();
            assert!(e.code == Code::UnsafePath && e.message.contains("points outside the workspace root"), "{path}: {e:?}");
        }
        // With the other folder allowed as well, the links to it are good.
        root.add(&far.0).unwrap();
        assert_eq!(root.existing("door/x.mp4", "mp4").unwrap(), far.0.join("x.mp4"));
        assert_eq!(root.existing("door/back/x.mp4", "mp4").unwrap(), at("in/x.mp4"));

        // A root given by a link answers to both names.
        let door = far.0.join("root");
        symlink(&dir.0, &door).unwrap();
        let root = Root::new(&door).unwrap();
        for name in [door.join("in/x.mp4"), at("in/x.mp4")] {
            assert_eq!(root.existing(&name.to_string_lossy(), "mp4").unwrap(), at("in/x.mp4"));
        }
        assert!(root.folder("in").is_some() && root.folder("door").is_none() && root.folder("none").is_none());
    }
}
