//! Shots made by Blender. An agent writes a script, and what it draws comes
//! into the film as a video with a clear background.
//!
//! Blender comes as Baku, which gives it a language that is not Python. It is
//! fetched when the person agreed to it, runs as a program of its own between
//! [`walls`], and ends with each shot. The engine speaks to it through its
//! command line program, which stays outside; that never starts another.

mod walls;

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use crate::contract::{Agreed, Code, Error, Result};
use crate::cutout::models::{self, Need, Runtime, Source};
use walls::Walled;

/// What makes the pictures. Part of what a shot is known by: another version may draw another.
pub(crate) const TOOL: &str = "baku 0.7.5";
/// Counts up when the engine's own part of a scene changes.
pub(crate) const VERSION: u32 = 1;
pub(crate) const MAX_SECONDS: i64 = 60;
/// The most frames of one shot: a minute at 30 a second.
pub(crate) const MAX_FRAMES: i64 = 1800;
pub(crate) const MAX_SCRIPT: usize = 200_000;

macro_rules! baku {
    ($file:literal) => {
        concat!("https://github.com/anomalyco/baku/releases/download/v0.7.5/", $file)
    };
}

#[cfg(all(windows, target_arch = "x86_64"))]
const BAKU: Option<Runtime> = Some(Runtime {
    archive: Source { path: "baku-0.7.5/baku.zip", url: baku!("baku-0.7.5-windows-x64.zip"), sha256: "5ba52a8a5041d400f8104ee8016b9dfbb62ca7b00f9590cdb21ac80a3394b6b0", bytes: 316_909_299 },
    library: "baku-0.7.5/bin/ba.exe",
});
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const BAKU: Option<Runtime> = Some(Runtime {
    archive: Source { path: "baku-0.7.5/baku.tar.xz", url: baku!("baku-0.7.5-darwin-arm64.tar.xz"), sha256: "6d278515793cb5ca39c594d6fa61fb11cb85b132c10b142ef58158d70b4552af", bytes: 203_099_300 },
    library: "baku-0.7.5/baku-0.7.5-darwin-arm64/bin/ba",
});
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const BAKU: Option<Runtime> = Some(Runtime {
    archive: Source { path: "baku-0.7.5/baku.tar.zst", url: baku!("baku-0.7.5-linux-x64.tar.zst"), sha256: "6fb277ebde27c2454645a63e68ce93a7a7e7de82766e4c98cf35bc5a19a32ac5", bytes: 342_579_648 },
    library: "baku-0.7.5/baku-0.7.5-linux-x64/bin/ba",
});
#[cfg(not(any(all(windows, target_arch = "x86_64"), all(target_os = "macos", target_arch = "aarch64"), all(target_os = "linux", target_arch = "x86_64"))))]
const BAKU: Option<Runtime> = None;

static BLENDER: Need = Need {
    tool: "shot_make",
    files: &[],
    nowhere: "shot_make cannot run Blender on this kind of computer. A shot made elsewhere works here: import its video with media_import",
    offer: "Blender is not here yet. To make 3D shots Tomada needs Baku 0.7.5, which is Blender for agents: a {size} download from github.com/anomalyco/baku, free, under the GPL 3, with its source at the same place. It takes about 1 GB of disk. Tomada runs it as a program of its own, shut in: it cannot open the person's files or use the internet. It draws on the processor, not on the graphics card, so a finished shot takes minutes and a long or large one hours; tell them that too. It is",
    said: AtomicBool::new(false),
};

/// Whether shots can be made on this computer. Off on macOS until its walls are proven on a real card and the
/// imported system profile is read; the rest of 0.9 ships with it on elsewhere, and a later version turns it on here.
pub(crate) const MACOS: bool = false;

pub(crate) fn available() -> bool {
    !cfg!(target_os = "macos") || MACOS
}

/// Have Blender in place: as it is, or fetched when `download` says the person agreed. Gives the program to speak to.
pub(crate) fn ready(download: &Agreed, progress: &dyn Fn(f64), cancelled: &dyn Fn() -> bool) -> Result<PathBuf> {
    if !available() {
        return Err(Error::new(Code::Unsupported, "shot_make is not available on macOS yet; it works on Windows and Linux. A shot made on another computer plays here: import its video with media_import"));
    }
    static HERE: Option<Runtime> = BAKU;
    let runtime = HERE.as_ref().ok_or_else(|| Error::new(Code::Unsupported, BLENDER.nowhere))?;
    let dir = models::have_with(&BLENDER, runtime, download, progress, cancelled)?;
    Ok(dir.join(runtime.library))
}

/// All that decides what is drawn.
pub(crate) struct Recipe<'a> {
    pub script: &'a str,
    pub settings: &'a Map<String, Value>,
    pub width: u32,
    pub height: u32,
    pub frames: i64,
    /// Frames a second, and seconds, as the script is told them.
    pub fps: f64,
    pub seconds: f64,
    pub samples: u32,
}

/// What was drawn, in a folder that goes when this is dropped.
pub(crate) struct Drawn {
    folder: Folder,
    frames: PathBuf,
}

impl Drawn {
    /// The folder with `frame_0000.png` and on.
    pub fn frames(&self) -> &Path {
        &self.frames
    }

    /// Another place in the same folder.
    pub fn beside(&self, name: &str) -> PathBuf {
        self.folder.0.join("out").join(name)
    }
}

/// The scene before the script: empty, and set up for a shot. The script may change any of it.
const BEFORE: &str = "for (const o of Array.from(C.scene.objects)) D.objects.remove(o, {do_unlink: true});\n\
const s = C.scene, r = s.render;\n\
s.world = D.worlds.new('world');\n\
r.film_transparent = true;\n\
s.view_settings.view_transform = 'Standard';\n\
s.frame_start = 0; s.frame_end = params.frames - 1;";

/// After it: what the shot depends on. No nodes that write files, whatever the script made.
const AFTER: &str = "const s = C.scene, r = s.render;\n\
if (!s.camera) throw new Error('there is no camera: make one and set C.scene.camera');\n\
r.engine = 'CYCLES';\n\
r.resolution_x = params.width; r.resolution_y = params.height; r.resolution_percentage = 100;\n\
r.pixel_aspect_x = 1; r.pixel_aspect_y = 1; r.use_border = false;\n\
r.use_compositing = false; r.use_sequencer = false; r.use_stamp = false;\n\
r.image_settings.file_format = 'PNG'; r.image_settings.color_mode = 'RGBA'; r.image_settings.color_depth = '8';\n\
s.cycles.samples = params.samples; s.cycles.use_denoising = params.samples > 4; s.cycles.seed = 0;\n\
s.frame_start = 0; s.frame_end = params.frames - 1;";

/// The most Blender may leave on the disk while it works.
const MOST_DISK: u64 = 6_000_000_000;
/// How long it may take to begin.
const BEGIN: Duration = Duration::from_secs(90);

/// How long a shot may take, and what to say when that is not enough.
pub(crate) struct Limit<'a> {
    pub minutes: u32,
    pub began: Instant,
    pub cancelled: &'a dyn Fn() -> bool,
}

impl Limit<'_> {
    /// Whether there is time left, and nobody stopped it.
    pub fn check(&self) -> Result<()> {
        if (self.cancelled)() {
            return Err(Error::new(Code::Cancelled, "cancelled: the shot was stopped, and nothing of it was kept"));
        }
        if self.began.elapsed() > self.time() {
            return Err(self.over());
        }
        Ok(())
    }

    fn time(&self) -> Duration {
        Duration::from_secs(self.minutes as u64 * 60)
    }

    fn over(&self) -> Error {
        Error::new(Code::Render, format!("it was stopped after {} minutes, as many as it was given, and nothing was kept. Make the scene simpler, the shot shorter or its quality lower, or give more minutes", self.minutes))
    }
}

/// Draw every frame of a shot. `progress` is told the share that is done and what is being done.
pub(crate) fn draw(ba: &Path, recipe: &Recipe, limit: &Limit, progress: &dyn Fn(f64, &str)) -> Result<Drawn> {
    let folder = Folder::new()?;
    // Blender's side sees `in` and nothing of `out`.
    let (own, out) = (folder.0.join("in"), folder.0.join("out"));
    let io = |e: std::io::Error| Error::new(Code::Io, format!("{}: {e}", folder.0.display()));
    for f in ["home", "run", "cache", "work"] {
        fs::create_dir_all(own.join(f)).map_err(io)?;
        fs::create_dir_all(out.join(f)).map_err(io)?;
    }
    let mut talk = Talk { inside: start(ba, &own, &out, &folder.1, limit)?, ba, own: &own, out: &out, word: &folder.1, limit, nth: 0 };
    talk.wait_for_it()?;
    progress(0.0, "setting up the scene");
    let mut params = recipe.settings.clone();
    let ours = json!({ "frames": recipe.frames, "fps": recipe.fps, "seconds": recipe.seconds, "width": recipe.width, "height": recipe.height, "samples": recipe.samples });
    params.extend(ours.as_object().expect("an object").clone());
    talk.say("session.reset", json!({ "width": recipe.width, "height": recipe.height, "fps": recipe.fps.round().max(1.0) as i64 }), &|| ())?;
    talk.say("script.run", json!({ "code": BEFORE, "params": ours }), &|| ())?;
    talk.say("script.run", json!({ "code": recipe.script, "params": params, "timeout_ms": limit.time().as_millis() as u64 }), &|| ()).map_err(|e| match e.code {
        Code::Render => Error::new(Code::Render, format!("the script failed: {}", e.message)),
        _ => e,
    })?;
    talk.say("script.run", json!({ "code": AFTER, "params": ours }), &|| ())?;

    let frames = own.join("frames");
    let mut span = |first: i64, last: i64, doing: &str| {
        let there = || progress(count(&frames) as f64 / recipe.frames as f64, doing);
        talk.say("render.sequence", json!({ "out_dir": frames, "frame_start": first, "frame_end": last, "device": "CPU" }), &there)
    };
    // The one in the middle first: how long it takes says how long all will, before anybody waits for them.
    let middle = recipe.frames / 2;
    let one = Instant::now();
    span(middle, middle, "drawing the first frame")?;
    let whole = limit.began.elapsed() + one.elapsed().mul_f64((recipe.frames - 1) as f64);
    let minutes = whole.as_secs().div_ceil(60);
    if whole > limit.time() {
        return Err(Error::new(
            Code::Render,
            format!(
                "all {} frames would take about {minutes} minutes on this computer, going by the first, and it was given {}. Nothing was kept. Tell the person how long it takes, and when they want that call again with minutes: {}. Or make it shorter, or its quality lower",
                recipe.frames,
                limit.minutes,
                minutes + minutes.div_ceil(2)
            ),
        ));
    }
    span(0, recipe.frames - 1, &format!("drawing, about {minutes} min in all"))?;
    // Whatever is in the folder from here on stays as it is.
    talk.inside.end();
    drop(talk);
    let frames = taken_out(&frames, &out.join("frames"), recipe)?;
    Ok(Drawn { folder, frames })
}

/// Move the pictures to where only the engine writes, and look at each there, where nobody changes it any more: what
/// was made between the walls may be anything, also a link to a file that is not for it, or a picture that fills the disk.
fn taken_out(from: &Path, to: &Path, recipe: &Recipe) -> Result<PathBuf> {
    let frames = recipe.frames;
    let io = |e: std::io::Error| Error::new(Code::Io, format!("{}: {e}", to.display()));
    let plain = |p: &Path, folder: bool| fs::symlink_metadata(p).is_ok_and(|m| if folder { m.is_dir() } else { m.is_file() });
    if !plain(from, true) {
        return Err(Error::new(Code::Render, "Blender ended without drawing anything"));
    }
    fs::create_dir(to).map_err(io)?;
    for n in 0..frames {
        let name = format!("frame_{n:04}.png");
        let place = to.join(&name);
        let there = fs::rename(from.join(&name), &place).is_ok() && plain(&place, false);
        if !there || head(&place) != Some(png_head(recipe.width, recipe.height)) {
            return Err(Error::new(Code::Render, format!("Blender drew no frame {n} of {frames}, or not one of {} by {} pixels", recipe.width, recipe.height)));
        }
    }
    Ok(to.to_path_buf())
}

/// How a PNG of this size begins: its signature, and a first part that says size, 8 bits, red, green, blue and alpha.
fn png_head(width: u32, height: u32) -> [u8; 26] {
    let mut out = [0; 26];
    out[..16].copy_from_slice(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR");
    out[16..20].copy_from_slice(&width.to_be_bytes());
    out[20..24].copy_from_slice(&height.to_be_bytes());
    out[24..].copy_from_slice(&[8, 6]);
    out
}

fn head(file: &Path) -> Option<[u8; 26]> {
    let mut out = [0; 26];
    File::open(file).and_then(|mut f| f.read_exact(&mut out)).ok().map(|()| out)
}

fn count(folder: &Path) -> usize {
    fs::read_dir(folder).into_iter().flatten().flatten().count()
}

/// The size of all in a folder. Links are not followed, and it does not look for ever.
fn size(folder: &Path) -> u64 {
    let (mut left, mut sum, mut seen) = (vec![folder.to_path_buf()], 0, 0);
    while let Some(next) = left.pop() {
        for e in fs::read_dir(next).into_iter().flatten().flatten() {
            seen += 1;
            if seen > 100_000 {
                return u64::MAX;
            }
            match e.metadata() {
                Ok(m) if m.is_dir() => left.push(e.path()),
                Ok(m) => sum += m.len(),
                Err(_) => {}
            }
        }
    }
    sum
}

/// A folder of our own for one shot, gone when dropped, and the word that whoever speaks to
/// Blender has to know. The file held locked in it says that it is in use.
struct Folder(PathBuf, String, Option<File>);

const NAME: &str = "tomada-shot-";
const IN_USE: &str = "in-use";

impl Folder {
    fn new() -> Result<Folder> {
        let temp = std::env::temp_dir();
        sweep(&temp);
        let word = word()?;
        // Short: the name of a socket may have about a hundred signs.
        let path = temp.join(format!("{NAME}{}", &word[..12]));
        let io = |e: std::io::Error| Error::new(Code::Io, format!("{}: {e}", path.display()));
        #[allow(unused_mut)]
        let mut make = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        // Refused when anything is there already.
        make.create(&path).map_err(io)?;
        let mut own = Folder(path.clone(), word, None);
        let lock = File::create(path.join(IN_USE)).map_err(io)?;
        lock.try_lock().map_err(|e| Error::new(Code::Io, format!("{}: {e}", path.display())))?;
        own.2 = Some(lock);
        // Without links in it: the walls go by where things really are.
        #[cfg(unix)]
        {
            own.0 = fs::canonicalize(&path).map_err(io)?;
        }
        Ok(own)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // Windows removes no folder with an open file in it.
        self.2.take();
        for _ in 0..20 {
            if cleared(&self.0) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Remove a folder with all in it, and say whether it is gone.
fn cleared(folder: &Path) -> bool {
    if fs::remove_dir_all(folder).is_ok() || fs::symlink_metadata(folder).is_err() {
        return true;
    }
    // A folder in it may have been made so that nobody looks into it.
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let mut left = vec![folder.to_path_buf()];
        while let Some(next) = left.pop() {
            // Of the folder itself, never of what a link in its place leads to.
            if let Ok(name) = std::ffi::CString::new(next.as_os_str().as_bytes()) {
                // SAFETY: the name ends in a zero and lives until the call is over.
                unsafe { libc::fchmodat(libc::AT_FDCWD, name.as_ptr(), 0o700, libc::AT_SYMLINK_NOFOLLOW) };
            }
            left.extend(fs::read_dir(&next).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()));
        }
        return fs::remove_dir_all(folder).is_ok();
    }
    #[cfg(not(unix))]
    false
}

/// Clear away what engines that were stopped by force left of their shots.
pub(crate) fn tidy() {
    sweep(&std::env::temp_dir());
}

/// Remove what engines that were stopped by force left.
fn sweep(temp: &Path) {
    for e in fs::read_dir(temp).into_iter().flatten().flatten() {
        if !e.file_name().to_string_lossy().starts_with(NAME) || !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        // The folder for such things may be everybody's: another person's is none of ours.
        // SAFETY: asks who this is.
        #[cfg(unix)]
        {
            if !e.metadata().is_ok_and(|m| std::os::unix::fs::MetadataExt::uid(&m) == unsafe { libc::geteuid() }) {
                continue;
            }
        }
        let lock = e.path().join(IN_USE);
        let free = fs::symlink_metadata(&lock).is_ok_and(|m| m.is_file()) && fs::OpenOptions::new().write(true).open(&lock).is_ok_and(|f| f.try_lock().is_ok());
        if free {
            walls::forget(&e.path().join("in"));
            cleared(&e.path());
        }
    }
}

/// A word nobody can guess.
fn word() -> Result<String> {
    use std::hash::{BuildHasher, Hasher};
    #[cfg(unix)]
    let sure = {
        let mut bytes = [0u8; 32];
        File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).map_err(|e| Error::new(Code::Io, format!("/dev/urandom: {e}")))?;
        bytes.to_vec()
    };
    #[cfg(not(unix))]
    let sure: Vec<u8> = Vec::new();
    // The keys of a hash map come from the system's own source of chance, for each thread anew.
    let chance = || std::thread::spawn(|| std::collections::hash_map::RandomState::new().build_hasher().finish()).join().unwrap_or_default().to_le_bytes();
    let all: Vec<u8> = sure.into_iter().chain((0..4).flat_map(|_| chance())).collect();
    Ok(crate::state::sha256_hex(&all))
}

/// What a program of Baku is told: folders of ours, and to keep to itself. The one outside the walls
/// has its own of everything, also the settings: a script may write whatever is between them.
fn surroundings(at: &Path, word: &str) -> Vec<(&'static str, OsString)> {
    let folder = |name: &str| at.join(name).into_os_string();
    let mut env: Vec<(&'static str, OsString)> = vec![
        ("HOME", folder("home")),
        ("TMPDIR", folder("work")),
        ("BAKU_RUNTIME_DIR", folder("run")),
        ("BAKU_STATE_DIR", folder("run")),
        ("BAKU_CACHE_DIR", folder("cache")),
        ("BAKU_CONFIG", folder("config.json")),
        ("BAKU_TOKEN", word.into()),
        ("BAKU_GPU", "0".into()),
        ("BAKU_NO_DEFAULT_EXTENSIONS", "1".into()),
        ("BA_OFFLINE", "1".into()),
    ];
    if cfg!(windows) {
        env.extend([("USERPROFILE", folder("home")), ("APPDATA", folder("home")), ("LOCALAPPDATA", folder("home")), ("TEMP", folder("work")), ("TMP", folder("work"))]);
        // Without these no program begins there.
        env.extend(["SystemRoot", "SystemDrive", "windir", "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE"].into_iter().filter_map(|k| Some((k, std::env::var_os(k)?))));
    }
    env
}

const SESSION: &str = "shot";

fn socket(own: &Path) -> PathBuf {
    own.join("run").join("s")
}

/// Start Blender's side between the walls. `word` is what whoever speaks to it has to know.
fn start(ba: &Path, own: &Path, out: &Path, word: &str, limit: &Limit) -> Result<Walled> {
    for config in [own.join("config.json"), out.join("config.json")] {
        fs::write(&config, json!({ "farm": false, "tasks": false }).to_string()).map_err(|e| Error::new(Code::Io, format!("{}: {e}", config.display())))?;
    }
    let bin = ba.parent().expect("it is in a folder");
    // A quarter of the memory stays for everything else, and a small scene always has a chance.
    let memory = crate::memory::free().map_or(6_000_000_000, |f| f.total / 4 * 3).max(2_000_000_000);
    // Whoever wants it to have less.
    let memory = std::env::var("TOMADA_SHOT_MEMORY").ok().and_then(|m| m.parse().ok()).map_or(memory, |less: u64| less.min(memory));
    let args = ["--session", SESSION, "--socket"].into_iter().map(OsString::from).chain([socket(own).into_os_string()]);
    let args = args.chain(["--no-idle", "--no-default-extensions", "--no-gpu"].into_iter().map(OsString::from)).collect();
    Walled::start(&walls::Order {
        program: &bin.join(if cfg!(windows) { "ba-daemon.exe" } else { "ba-daemon" }),
        args,
        env: surroundings(own, word),
        tool: bin.parent().expect("it is in a folder"),
        own,
        log: &out.join("blender.log"),
        memory,
        time: limit.time(),
    })
}

/// Speaking to Blender's side.
struct Talk<'a> {
    inside: Walled,
    ba: &'a Path,
    own: &'a Path,
    out: &'a Path,
    word: &'a str,
    limit: &'a Limit<'a>,
    nth: u32,
}

impl Talk<'_> {
    /// Whether it may go on: nobody stopped it, and it keeps to its limits.
    fn check(&mut self) -> Result<()> {
        self.limit.check()?;
        if self.inside.too_large() {
            return Err(self.too_large());
        }
        if self.inside.ended() {
            let said = tail(&self.out.join("blender.log"));
            if ["bad_alloc", "ut of memory", "alloc failed", "allocation of"].iter().any(|w| said.contains(w)) {
                return Err(self.too_large());
            }
            return Err(Error::new(Code::Render, format!("Blender ended before the shot was done. It said last: {said}")));
        }
        Ok(())
    }

    fn too_large(&self) -> Error {
        Error::new(Code::OutOfMemory, "Blender needed more memory than it may have on this computer, and nothing was kept. Make the scene simpler, or close other programs")
    }

    fn wait_for_it(&mut self) -> Result<()> {
        let began = Instant::now();
        // Asked without looking through it: to Windows a socket is a link of its own kind.
        while fs::symlink_metadata(socket(self.own)).is_err() {
            self.check()?;
            if began.elapsed() > BEGIN {
                return Err(Error::new(Code::Render, format!("Blender did not begin. It said last: {}", tail(&self.out.join("blender.log")))));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    /// One command, waited for. `meanwhile` is called now and then.
    fn say(&mut self, command: &str, params: Value, meanwhile: &dyn Fn()) -> Result<()> {
        self.nth += 1;
        let io = |e: std::io::Error| Error::new(Code::Io, format!("speaking to Blender: {e}"));
        let (asked, answer) = (self.out.join(format!("{}.json", self.nth)), self.out.join(format!("{}.txt", self.nth)));
        File::create(&asked).and_then(|mut f| f.write_all(params.to_string().as_bytes())).map_err(io)?;
        let into = File::create(&answer).map_err(io)?;
        let mut c = Command::new(self.ba);
        // Never to start a Blender of its own, which would have no walls.
        c.args(["--session", SESSION, "--no-start", "--socket"]).arg(socket(self.own)).args([command, "--json", "-"]);
        c.env_clear().envs(surroundings(self.out, self.word)).current_dir(self.out);
        c.stdin(File::open(&asked).map_err(io)?).stderr(into.try_clone().map_err(io)?).stdout(into);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
        crate::together::with_engine(&mut c);
        let mut child = Spoken(c.spawn().map_err(io)?);
        let mut looked = Instant::now();
        let status = loop {
            if let Some(status) = child.0.try_wait().map_err(io)? {
                break status;
            }
            self.check()?;
            if looked.elapsed() > Duration::from_secs(3) {
                looked = Instant::now();
                // Not all that takes room can be seen: a file that is open still, and gone from its folder.
                crate::paths::room_for(self.out, 500_000_000)?;
                // What it prints counts too, and what it leaves where the system lets it.
                let more = self.inside.writes_too().map_or(0, size) + fs::metadata(self.out.join("blender.log")).map_or(0, |m| m.len());
                if size(self.own).saturating_add(more) > MOST_DISK {
                    return Err(Error::new(Code::NoSpace, format!("the shot was stopped: it had written more than {} GB, and nothing was kept", MOST_DISK / 1_000_000_000)));
                }
            }
            meanwhile();
            std::thread::sleep(Duration::from_millis(40));
        };
        if status.success() {
            return Ok(());
        }
        // Its end is a better reason than that nobody answered.
        std::thread::sleep(Duration::from_millis(100));
        self.check()?;
        let said = told(&tail(&answer));
        // Refused memory, the script's part says so and lives on.
        if said.contains("exceeded its memory limit") {
            return Err(self.too_large());
        }
        Err(Error::new(Code::Render, said))
    }
}

/// A command that is waited for, ended when nobody waits any more.
struct Spoken(std::process::Child);

impl Drop for Spoken {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The end of a file, as much of it as an error should hold.
fn tail(file: &Path) -> String {
    let mut bytes = Vec::new();
    let _ = File::open(file).and_then(|mut f| {
        let long = f.metadata()?.len();
        std::io::Seek::seek(&mut f, std::io::SeekFrom::Start(long.saturating_sub(64 << 10)))?;
        f.take(64 << 10).read_to_end(&mut bytes)
    });
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim();
    let from = text.char_indices().rev().nth(3_999).map_or(0, |(i, _)| i);
    text[from..].to_string()
}

/// What went wrong in the words of Baku's answer: the fault, and how to mend it.
fn told(answer: &str) -> String {
    let short = |s: &str| s.chars().take(1_500).collect::<String>();
    let said: Option<Value> = answer.lines().rev().find_map(|l| serde_json::from_str(l.trim()).ok());
    let Some(error) = said.as_ref().map(|v| &v["error"]) else { return short(answer) };
    let part = |name: &str| error[name].as_str().filter(|s| !s.is_empty()).map(short);
    [part("message"), part("fix_hint")].into_iter().flatten().collect::<Vec<_>>().join(". ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_told_in_its_own_words() {
        assert_eq!(told(r#"{"error":{"code":"X","message":"no such thing","fix_hint":"make it"},"ok":false}"#), "no such thing. make it");
        assert_eq!(told("it fell over"), "it fell over");
    }

    #[test]
    fn a_folder_goes_and_one_left_behind_too() {
        let own = Folder::new().unwrap();
        let path = own.0.clone();
        assert!(path.join(IN_USE).is_file());
        // In use: nobody clears it away.
        sweep(path.parent().unwrap());
        assert!(path.is_dir());
        drop(own);
        assert!(!path.exists());
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join(IN_USE), "").unwrap();
        sweep(path.parent().unwrap());
        assert!(!path.exists());
    }

    #[test]
    fn only_a_picture_of_the_size_asked_for_is_taken() {
        let own = Folder::new().unwrap();
        let settings = Map::new();
        let recipe = Recipe { script: "", settings: &settings, width: 64, height: 36, frames: 2, fps: 24.0, seconds: 1.0, samples: 4 };
        let good = [&png_head(64, 36)[..], b"and so on"].concat();
        let taken = |n: &str, make: &dyn Fn(&Path)| {
            let (from, to) = (own.0.join(format!("{n}-from")), own.0.join(format!("{n}-to")));
            std::fs::create_dir(&from).unwrap();
            std::fs::write(from.join("frame_0000.png"), &good).unwrap();
            make(&from.join("frame_0001.png"));
            taken_out(&from, &to, &recipe).map_err(|e| e.message)
        };
        assert!(taken("good", &|p| std::fs::write(p, &good).unwrap()).is_ok());
        let refused = |r: std::result::Result<PathBuf, String>| assert!(r.unwrap_err().contains("no frame 1 of 2"));
        refused(taken("none", &|_| ()));
        refused(taken("folder", &|p| std::fs::create_dir(p).unwrap()));
        refused(taken("large", &|p| std::fs::write(p, [&png_head(8000, 8000)[..], b"x"].concat()).unwrap()));
        refused(taken("text", &|p| std::fs::write(p, "a picture").unwrap()));
        #[cfg(unix)]
        refused(taken("link", &|p| std::os::unix::fs::symlink(own.0.join("good-to/frame_0000.png"), p).unwrap()));
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_nobody_may_look_into_goes_too() {
        use std::os::unix::fs::PermissionsExt;
        let own = Folder::new().unwrap();
        let path = own.0.clone();
        std::fs::create_dir_all(path.join("a/b")).unwrap();
        std::fs::write(path.join("a/b/c"), "").unwrap();
        std::fs::set_permissions(path.join("a/b"), std::fs::Permissions::from_mode(0o000)).unwrap();
        std::fs::set_permissions(path.join("a"), std::fs::Permissions::from_mode(0o000)).unwrap();
        drop(own);
        assert!(!path.exists());
    }
}
