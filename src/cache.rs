//! The frame cache: composited frames on disk, named by a hash of everything
//! that decides their pixels, and decoded sound, named by a hash of
//! everything that decides its samples. It holds nothing a render cannot
//! make again.
//!
//! An entry is found by its key alone, so the same picture is reused whatever
//! revision, branch, range or output frame asks for it. A changed input gives
//! a different key; nothing is ever invalidated in place. Entries carry the
//! hash of their own packed bytes and are checked on every read: one that is
//! truncated, damaged or of the wrong size is deleted and drawn again.
//!
//! The directory never grows past its limit: the entries used longest ago go
//! first. Writes are a new file renamed into place, so a reader never sees
//! half an entry and two processes may share one directory.

use std::collections::{BinaryHeap, HashMap};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use sha2::{Digest, Sha256};

use crate::contract::{CacheCleared, CacheStatus};

/// Names one frame's picture. See `Workspace::frame_key` for what goes in.
pub type Key = [u8; 32];

/// Default limit of a cache directory.
pub const DEFAULT_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Name of the default cache directory inside a workspace root.
pub const DEFAULT_DIR: &str = ".tomada-cache";

/// The first kind, `TOMAFRM1`, had the hash of the pixels, several times as
/// many bytes. Another build's keys are never asked for, so those files stay
/// until room is needed; one that is met under a key all the same is taken
/// away and not read.
const MAGIC: &[u8; 8] = b"TOMAFRM2";
const HEADER: usize = 8 + 32 + 4 + 4 + 32;
const EXTENSION: &str = "frame";
/// Decoded sound: the same header with a count of floats where a frame has
/// its size, then the floats themselves, little-endian.
const SOUND_MAGIC: &[u8; 8] = b"TOMASND1";
const SOUND_EXTENSION: &str = "sound";
/// Waveform peaks of a media file's sound: the same header with a count of
/// 16-bit levels, then the levels, little-endian.
const PEAKS_MAGIC: &[u8; 8] = b"TOMAPKS1";
const PEAKS_EXTENSION: &str = "peaks";
/// Eviction stops this far below the limit, so a full cache does not evict on every write.
const LOW_WATER: (u64, u64) = (9, 10);
/// When the frames of one render fill the cache, one in so many is still made an entry of, to see how large they are now.
const TRY_ONE_IN: u32 = 16;
/// One goes in for the largest when it is smaller than this part of it.
const SMALLER: (u64, u64) = (4, 5);
/// And the directory is read again at most this often, and for no more than a fiftieth of the time.
const LOOK_AGAIN: Duration = Duration::from_secs(2);
/// A temporary file this old was left by a process that died.
const STALE_TMP: Duration = Duration::from_secs(600);

fn hex(key: &Key) -> String {
    key.iter().map(|b| format!("{b:02x}")).collect()
}

fn key_of(name: &str) -> Option<Key> {
    let stem = name.strip_suffix(".frame").or_else(|| name.strip_suffix(".sound")).or_else(|| name.strip_suffix(".peaks"))?;
    if stem.len() != 64 {
        return None;
    }
    let mut key = [0u8; 32];
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(stem.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(key)
}

fn unpack(bytes: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().ok()?;
    let info = reader.info();
    if (info.width, info.height, info.color_type, info.bit_depth) != (width, height, png::ColorType::Rgb, png::BitDepth::Eight) {
        return None;
    }
    let mut rgb = vec![0u8; width as usize * height as usize * 3];
    let frame = reader.next_frame(&mut rgb).ok()?;
    (frame.buffer_size() == rgb.len()).then_some(rgb)
}

/// Counts since this cache was opened.
#[derive(Default, Clone, Copy)]
struct Session {
    hits: u64,
    misses: u64,
    stored: u64,
    evicted: u64,
    rejected: u64,
}

pub struct FrameCache {
    dir: PathBuf,
    max_bytes: u64,
    /// Entries this process knows of, with their size on disk.
    known: HashMap<Key, u64>,
    bytes: u64,
    /// Entries the render in progress plans to read, or has stored. They are not evicted.
    claimed: HashMap<Key, u64>,
    /// The bytes of those.
    own: u64,
    /// Those it has stored, the largest first.
    drawn: BinaryHeap<(u64, Key)>,
    /// Set while its frames fill the cache: how many have been passed by since one was tried.
    full: Option<u32>,
    /// When the directory was last read because they do. Another engine may have made room.
    looked: Option<(Instant, Duration)>,
    /// How many of the entries, and of the bytes, are decoded sound.
    sound: (u64, u64),
    /// Whether the directory has been read, so `bytes` is its whole size.
    read: bool,
    session: Session,
    /// The frame stored last: its key, the hash of its PNG and that PNG.
    last: Option<(Key, [u8; 32], Vec<u8>)>,
    /// Frames handed over by [`FrameCache::put_later`] and not in place yet.
    later: Option<Later>,
}

/// Threads that make entries of frames while a render draws the next ones.
/// They pack, hash and write; putting an entry in place and keeping the
/// directory under its limit stays with the cache itself.
struct Later {
    jobs: Option<SyncSender<Job>>,
    made: Receiver<(Key, Option<(PathBuf, u64)>)>,
    /// The pixels of each frame on its way, so that it is there meanwhile.
    pending: HashMap<Key, Arc<Vec<u8>>>,
    threads: Vec<JoinHandle<()>>,
}

/// A frame to make an entry of: its key, its pixels and size, and where the
/// entry will be.
struct Job {
    key: Key,
    width: u32,
    height: u32,
    rgb: Arc<Vec<u8>>,
    path: PathBuf,
}

impl Later {
    fn start() -> Later {
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get() / 4).clamp(1, 4);
        // As many wait as are being made; a render that gets further ahead waits here.
        let (jobs, take) = sync_channel::<Job>(threads);
        let (give, made) = channel();
        let take = Arc::new(Mutex::new(take));
        let threads = (0..threads)
            .map(|_| {
                let (take, give) = (take.clone(), give.clone());
                std::thread::spawn(move || loop {
                    let job = take.lock().unwrap_or_else(|e| e.into_inner()).recv();
                    let Ok(job) = job else { break };
                    // Whatever happens to one frame, its key is answered for: `settle` waits for each.
                    let make = || entry(&job.key, job.width, job.height, &job.rgb).and_then(|(head, _, png)| written(&job.path, &head, &png).map(|tmp| (tmp, (head.len() + png.len()) as u64)));
                    let entry = std::panic::catch_unwind(std::panic::AssertUnwindSafe(make)).unwrap_or(None);
                    if give.send((job.key, entry)).is_err() {
                        break;
                    }
                })
            })
            .collect();
        Later { jobs: Some(jobs), made, pending: HashMap::new(), threads }
    }
}

impl Drop for Later {
    fn drop(&mut self) {
        self.jobs = None;
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
        // Entries nobody put in place are only temporary files.
        while let Ok((_, entry)) = self.made.try_recv() {
            if let Some((tmp, _)) = entry {
                let _ = fs::remove_file(tmp);
            }
        }
    }
}

/// The head of a frame's entry, the hash of its body and that body, the PNG
/// `render_png` writes for this frame.
fn entry(key: &Key, width: u32, height: u32, rgb: &[u8]) -> Option<(Vec<u8>, [u8; 32], Vec<u8>)> {
    let clock = crate::timing::start();
    let png = crate::image::encode_png(width, height, rgb, true).ok()?;
    let clock = crate::timing::add("cache: pack a frame", clock);
    let sum: [u8; 32] = Sha256::digest(&png).into();
    crate::timing::add("cache: hash a frame", clock);
    let mut head = Vec::with_capacity(HEADER);
    head.extend(MAGIC);
    head.extend(key);
    head.extend(width.to_le_bytes());
    head.extend(height.to_le_bytes());
    head.extend(sum);
    Some((head, sum, png))
}

/// An entry written whole beside `path`, where it is to be renamed to.
/// Refused through a link, before anything is made.
fn written(path: &Path, head: &[u8], body: &[u8]) -> Option<PathBuf> {
    unlinked(path).ok()?;
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let tmp = path.with_extension(format!("{}-{}.tmp", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
    let write = || -> std::io::Result<()> {
        fs::create_dir_all(path.parent().unwrap())?;
        let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        file.write_all(head)?;
        file.write_all(body)
    };
    match write() {
        Ok(()) => Some(tmp),
        Err(_) => {
            let _ = fs::remove_file(&tmp);
            None
        }
    }
}

/// `path`, unless its folder or it is a link. The cache makes no links, and
/// its folder may have come with a project from somebody else: one in it could
/// lead anywhere, also to another computer. The folder is judged first, since
/// asking about a file in a linked folder already goes there.
pub fn unlinked(path: &Path) -> std::io::Result<&Path> {
    let link = |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| m.is_symlink());
    if path.parent().is_some_and(link) || link(path) {
        return Err(std::io::Error::other("a link in the cache is not followed"));
    }
    Ok(path)
}

/// Delete an entry, and nothing through a link.
fn remove(path: &Path) {
    let _ = unlinked(path).and_then(fs::remove_file);
}

/// Being used moves an entry to the back of the queue.
fn used(path: &Path) {
    if let Ok(file) = unlinked(path).and_then(|p| fs::File::options().append(true).open(p)) {
        let _ = file.set_modified(SystemTime::now());
    }
}

impl FrameCache {
    /// Open or create a cache directory.
    pub fn open(dir: &Path, max_bytes: u64) -> std::io::Result<FrameCache> {
        fs::create_dir_all(dir)?;
        let dir = fs::canonicalize(dir)?;
        let tag = dir.join("CACHEDIR.TAG");
        if fs::symlink_metadata(&tag).is_err() {
            fs::write(&tag, "Signature: 8a477f597d28d172789f06886806bc55\n# Frames drawn by Tomada. Safe to delete; they are drawn again when needed.\n")?;
        }
        // The directory is not read here: opening costs the same however full
        // it is. It is read, and brought under its limit, before the first
        // entry is stored and whenever its size is asked for.
        Ok(FrameCache { dir, max_bytes, known: HashMap::new(), bytes: 0, claimed: HashMap::new(), own: 0, looked: None, drawn: BinaryHeap::new(), full: None, sound: (0, 0), read: false, session: Session::default(), last: None, later: None })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, key: &Key) -> PathBuf {
        self.file(key, EXTENSION)
    }

    fn file(&self, key: &Key, extension: &str) -> PathBuf {
        let name = hex(key);
        self.dir.join(&name[..2]).join(format!("{name}.{extension}"))
    }

    /// Every entry on disk with its size and when it was last used, and the
    /// temporary files dead processes left behind removed.
    fn scan(&self) -> Vec<(Key, PathBuf, u64, SystemTime)> {
        let mut found = Vec::new();
        let Ok(shards) = fs::read_dir(&self.dir) else { return found };
        for shard in shards.flatten().filter(|s| s.file_type().is_ok_and(|t| t.is_dir())) {
            let Ok(files) = fs::read_dir(shard.path()) else { continue };
            for file in files.flatten() {
                let (name, Ok(meta)) = (file.file_name().to_string_lossy().into_owned(), file.metadata()) else { continue };
                let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                if let Some(key) = key_of(&name) {
                    found.push((key, file.path(), meta.len(), modified));
                } else if name.ends_with(".tmp") && modified.elapsed().is_ok_and(|age| age > STALE_TMP) {
                    let _ = fs::remove_file(file.path());
                }
            }
        }
        found
    }

    /// Read the directory again and, when it is over the limit, delete the
    /// entries used longest ago. Claimed entries stay. So does `new`, the
    /// entry just written, unless the claimed ones leave no room for it: the
    /// limit comes first.
    fn evict(&mut self, new: Option<&Key>) {
        let mut found = self.scan();
        let mut total: u64 = found.iter().map(|f| f.2).sum();
        if total > self.max_bytes {
            found.sort_by(|a, b| (a.3, &a.0).cmp(&(b.3, &b.0)));
            let floor = self.max_bytes / LOW_WATER.1 * LOW_WATER.0;
            let mut remove = |total: &mut u64, path: &Path, size: u64| {
                if fs::remove_file(path).is_ok() {
                    *total -= size;
                    self.session.evicted += 1;
                }
                false
            };
            found.retain(|(key, path, size, _)| total <= floor || new == Some(key) || self.claimed.contains_key(key) || remove(&mut total, path, *size));
            found.retain(|(key, path, size, _)| total <= self.max_bytes || new != Some(key) || remove(&mut total, path, *size));
        }
        self.read = true;
        self.known = found.iter().map(|f| (f.0, f.2)).collect();
        self.bytes = found.iter().map(|f| f.2).sum();
        let sound = || found.iter().filter(|f| f.1.extension().is_some_and(|e| e == SOUND_EXTENSION));
        self.sound = (sound().count() as u64, sound().map(|f| f.2).sum());
        // What another engine took away is no longer this render's.
        self.claimed.retain(|key, _| self.known.contains_key(key));
        self.own = self.claimed.values().sum();
        self.drawn.retain(|(_, key)| self.claimed.contains_key(key));
    }

    fn on_its_way(&self, key: &Key) -> Option<&Arc<Vec<u8>>> {
        self.later.as_ref()?.pending.get(key)
    }

    /// Whether an entry is there to be read. A cheap look that does not
    /// count as a use; `get` is what verifies it.
    pub fn has(&mut self, key: &Key) -> bool {
        if self.known.contains_key(key) || self.on_its_way(key).is_some() {
            return true;
        }
        let path = self.path(key);
        match unlinked(&path).and_then(fs::metadata) {
            Ok(meta) => {
                // Another process wrote it.
                self.known.insert(*key, meta.len());
                self.bytes += meta.len();
                true
            }
            Err(_) => false,
        }
    }

    /// Whether an entry is there, holding it until `release` if so: a render
    /// that plans to read an entry later must not push it out with what it
    /// stores on the way there.
    pub fn claim(&mut self, key: &Key) -> bool {
        let found = self.has(key);
        if found {
            self.touch(key);
            let size = self.known.get(key).copied().unwrap_or(0);
            self.own += size;
            self.own -= self.claimed.insert(*key, size).unwrap_or(0);
            // One it has stored itself and will read, as after a new start of the render, is not given up.
            self.drawn.retain(|(_, k)| k != key);
        }
        found
    }

    /// Let go of every claimed entry: the render is over.
    pub fn release(&mut self) {
        self.claimed.clear();
        self.drawn.clear();
        (self.own, self.full, self.looked) = (0, None, None);
    }

    /// Whether the render in progress may keep `size` bytes more. What it has kept is not given up
    /// for more of the same: it would only be drawn again the next time instead of these. For
    /// clearly smaller frames the largest go, so that more are kept.
    fn room(&mut self, size: u64) -> bool {
        while self.own + size > self.max_bytes {
            let smaller = |largest: u64| size * SMALLER.1 < largest * SMALLER.0;
            match self.drawn.peek().copied() {
                Some((largest, key)) if smaller(largest) => {
                    self.forget(&key);
                    self.session.evicted += 1;
                }
                _ if self.looked.is_none_or(|(at, took)| at.elapsed() >= LOOK_AGAIN.max(took * 50)) => {
                    let begun = Instant::now();
                    self.evict(None);
                    self.looked = Some((Instant::now(), begun.elapsed()));
                }
                _ => return false,
            }
        }
        true
    }

    fn touch(&self, key: &Key) {
        used(&self.path(key));
    }

    fn forget(&mut self, key: &Key) {
        remove(&self.path(key));
        let size = self.known.remove(key).unwrap_or(0);
        self.bytes -= size.min(self.bytes);
        if let Some(size) = self.claimed.remove(key) {
            self.own -= size;
            self.drawn.retain(|(_, k)| k != key);
        }
    }

    /// Delete an entry that turned out to be wrong.
    pub fn purge(&mut self, key: &Key) {
        self.settle();
        self.forget(key);
        self.session.rejected += 1;
    }

    /// The pixels stored under `key`, as packed RGB8 of exactly this size, or
    /// `None` when there is no entry. An entry that fails any check is deleted.
    pub fn get(&mut self, key: &Key, width: u32, height: u32) -> Option<Vec<u8>> {
        if let Some(rgb) = self.on_its_way(key).filter(|rgb| rgb.len() == width as usize * height as usize * 3).map(|rgb| rgb.to_vec()) {
            self.session.hits += 1;
            return Some(rgb);
        }
        let path = self.path(key);
        let mut bytes = Vec::new();
        let clock = crate::timing::start();
        if unlinked(&path).and_then(fs::File::open).and_then(|mut f| f.read_to_end(&mut bytes)).is_err() {
            self.forget(key);
            self.session.misses += 1;
            return None;
        }
        let clock = crate::timing::add("cache: read a frame", clock);
        let sound = || -> Option<Vec<u8>> {
            let head = bytes.get(..HEADER)?;
            let size = |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().unwrap());
            if &head[..8] != MAGIC || head[8..40] != key[..] || (size(40), size(44)) != (width, height) {
                return None;
            }
            if Sha256::digest(&bytes[HEADER..])[..] != head[48..80] {
                return None;
            }
            let clock = crate::timing::add("cache: check a frame", clock);
            let rgb = unpack(&bytes[HEADER..], width, height)?;
            crate::timing::add("cache: unpack a frame", clock);
            Some(rgb)
        };
        match sound() {
            Some(rgb) => {
                self.touch(key);
                self.session.hits += 1;
                Some(rgb)
            }
            None => {
                self.purge(key);
                self.session.misses += 1;
                None
            }
        }
    }

    /// Store a frame. Failing to store is never an error: the frame was drawn
    /// and the next render draws it again.
    pub fn put(&mut self, key: &Key, width: u32, height: u32, rgb: &[u8]) {
        if rgb.len() != width as usize * height as usize * 3 {
            return;
        }
        let Some((head, sum, png)) = entry(key, width, height, rgb) else { return };
        if (HEADER + png.len()) as u64 > self.max_bytes {
            return;
        }
        let clock = crate::timing::start();
        self.store(key, self.path(key), &head, &png);
        self.last = Some((*key, sum, png));
        crate::timing::add("cache: write a frame", clock);
    }

    /// Store a frame of a render while the caller goes on: it is there from now on, and
    /// on disk by the time [`FrameCache::settle`] returns. Not when the frames of this render,
    /// until [`FrameCache::release`], fill the cache already.
    pub fn put_later(&mut self, key: &Key, width: u32, height: u32, rgb: &Arc<Vec<u8>>) {
        if rgb.len() != width as usize * height as usize * 3 {
            return;
        }
        if let Some(passed) = self.full.as_mut().filter(|passed| **passed + 1 < TRY_ONE_IN) {
            *passed += 1;
            return;
        }
        self.full = self.full.map(|_| 0);
        let job = Job { key: *key, width, height, rgb: rgb.clone(), path: self.path(key) };
        let later = self.later.get_or_insert_with(Later::start);
        if later.pending.insert(*key, rgb.clone()).is_some() {
            return;
        }
        let clock = crate::timing::start();
        if later.jobs.as_ref().is_none_or(|jobs| jobs.send(job).is_err()) {
            later.pending.remove(key);
        }
        crate::timing::add("cache: hand a frame over", clock);
        while let Some(made) = self.later.as_ref().and_then(|l| l.made.try_recv().ok()) {
            self.place(made);
        }
    }

    /// Wait until every frame handed over is stored.
    pub fn settle(&mut self) {
        while self.later.as_ref().is_some_and(|l| !l.pending.is_empty()) {
            match self.later.as_ref().map(|l| l.made.recv()) {
                Some(Ok(made)) => self.place(made),
                _ => self.later = None,
            }
        }
    }

    /// Put an entry the threads made in its place, and make room for it.
    fn place(&mut self, (key, entry): (Key, Option<(PathBuf, u64)>)) {
        if let Some((tmp, size)) = entry {
            // One that is there already is replaced.
            if self.claimed.contains_key(&key) {
                self.forget(&key);
            }
            let room = size <= self.max_bytes && self.room(size);
            self.full = if room { None } else { self.full.or(Some(0)) };
            if !room || fs::rename(&tmp, self.path(&key)).is_err() {
                let _ = fs::remove_file(&tmp);
            } else {
                self.stored(&key, size);
                if self.known.contains_key(&key) {
                    self.claimed.insert(key, size);
                    self.drawn.push((size, key));
                    self.own += size;
                }
            }
        }
        if let Some(later) = self.later.as_mut() {
            later.pending.remove(&key);
        }
    }

    /// The PNG of the frame stored last and the hash of it, if that
    /// was this one: a preview need not make them again.
    pub fn take_last(&mut self, key: &Key) -> Option<([u8; 32], Vec<u8>)> {
        self.last.take().filter(|(of, ..)| of == key).map(|(_, sum, png)| (sum, png))
    }

    /// Write an entry as a new file renamed into place, and make room for it.
    fn store(&mut self, key: &Key, path: PathBuf, head: &[u8], body: &[u8]) {
        let Some(tmp) = written(&path, head, body) else { return };
        if fs::rename(&tmp, &path).is_err() {
            let _ = fs::remove_file(&tmp);
            return;
        }
        self.stored(key, (head.len() + body.len()) as u64);
    }

    /// Count an entry just put in place, and make room for it.
    fn stored(&mut self, key: &Key, size: u64) {
        if let Some(old) = self.known.insert(*key, size) {
            self.bytes -= old.min(self.bytes);
        }
        self.bytes += size;
        self.session.stored += 1;
        if !self.read || self.bytes > self.max_bytes {
            self.evict(Some(key));
        }
    }

    /// The decoded sound stored under `key`, exactly `floats` samples long,
    /// or `None` when there is no entry. An entry that fails any check is
    /// deleted, as a frame is.
    pub fn get_sound(&mut self, key: &Key, floats: usize) -> Option<Vec<f32>> {
        let path = self.file(key, SOUND_EXTENSION);
        let mut bytes = Vec::new();
        let read = unlinked(&path).and_then(fs::File::open).and_then(|mut f| f.read_to_end(&mut bytes)).is_ok();
        let sound = || -> Option<Vec<f32>> {
            let (head, data) = (bytes.get(..HEADER)?, &bytes[HEADER..]);
            if &head[..8] != SOUND_MAGIC || head[8..40] != key[..] || u64::from_le_bytes(head[40..48].try_into().unwrap()) != floats as u64 || data.len() != floats * 4 {
                return None;
            }
            (Sha256::digest(data)[..] == head[48..80]).then(|| data.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect())
        };
        let found = if read { sound() } else { None };
        match &found {
            Some(_) => {
                used(&path);
                self.session.hits += 1;
            }
            None => {
                remove(&path);
                if let Some(size) = self.known.remove(key) {
                    self.bytes -= size.min(self.bytes);
                }
                self.session.rejected += read as u64;
                self.session.misses += 1;
            }
        }
        found
    }

    /// Store decoded sound. Failing to store is never an error.
    pub fn put_sound(&mut self, key: &Key, pcm: &[f32]) {
        if (HEADER + pcm.len() * 4) as u64 > self.max_bytes {
            return;
        }
        let body: Vec<u8> = pcm.iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut head = Vec::with_capacity(HEADER);
        head.extend(SOUND_MAGIC);
        head.extend(key);
        head.extend((pcm.len() as u64).to_le_bytes());
        head.extend(Sha256::digest(&body));
        self.store(key, self.file(key, SOUND_EXTENSION), &head, &body);
    }

    /// The peak levels stored under `key`, or `None` when there is no entry.
    /// An entry that fails its check is deleted.
    pub fn get_peaks(&mut self, key: &Key) -> Option<Vec<i16>> {
        let path = self.file(key, PEAKS_EXTENSION);
        let mut bytes = Vec::new();
        let read = unlinked(&path).and_then(fs::File::open).and_then(|mut f| f.read_to_end(&mut bytes)).is_ok();
        let peaks = || -> Option<Vec<i16>> {
            let (head, data) = (bytes.get(..HEADER)?, &bytes[HEADER..]);
            if &head[..8] != PEAKS_MAGIC || head[8..40] != key[..] || u64::from_le_bytes(head[40..48].try_into().unwrap()) != (data.len() / 2) as u64 || data.len() % 2 != 0 {
                return None;
            }
            (Sha256::digest(data)[..] == head[48..80]).then(|| data.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect())
        };
        let found = if read { peaks() } else { None };
        match &found {
            Some(_) => {
                used(&path);
                self.session.hits += 1;
            }
            None => {
                remove(&path);
                if let Some(size) = self.known.remove(key) {
                    self.bytes -= size.min(self.bytes);
                }
                self.session.rejected += read as u64;
                self.session.misses += 1;
            }
        }
        found
    }

    /// Store peak levels. Failing to store is never an error.
    pub fn put_peaks(&mut self, key: &Key, peaks: &[i16]) {
        if (HEADER + peaks.len() * 2) as u64 > self.max_bytes {
            return;
        }
        let body: Vec<u8> = peaks.iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut head = Vec::with_capacity(HEADER);
        head.extend(PEAKS_MAGIC);
        head.extend(key);
        head.extend((peaks.len() as u64).to_le_bytes());
        head.extend(Sha256::digest(&body));
        self.store(key, self.file(key, PEAKS_EXTENSION), &head, &body);
    }

    /// Delete every entry.
    pub fn clear(&mut self) -> CacheCleared {
        self.settle();
        let found = self.scan();
        let mut cleared = CacheCleared { entries: 0, bytes: 0 };
        for (_, path, size, _) in &found {
            if fs::remove_file(path).is_ok() {
                cleared.entries += 1;
                cleared.bytes += size;
            }
        }
        self.evict(None);
        cleared
    }

    pub fn status(&mut self) -> CacheStatus {
        self.settle();
        self.evict(None);
        let s = self.session;
        CacheStatus {
            enabled: true,
            path: Some(self.dir.to_string_lossy().into_owned()),
            max_bytes: self.max_bytes,
            bytes: self.bytes,
            entries: self.known.len() as u64,
            hits: s.hits,
            misses: s.misses,
            stored: s.stored,
            evicted: s.evicted,
            rejected: s.rejected,
            audio_entries: self.sound.0,
            audio_bytes: self.sound.1,
            note: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tomada-cache-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn frame(seed: u8) -> Vec<u8> {
        // Noise, so an entry is about as large as its pixels.
        let mut state = seed as u32 + 1;
        (0..32 * 16 * 3)
            .map(|_| {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                (state >> 24) as u8
            })
            .collect()
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_the_cache_is_not_followed() {
        let (dir, far) = (dir("links"), dir("links-far"));
        let mut cache = FrameCache::open(&dir, 1 << 20).unwrap();
        fs::create_dir_all(&far).unwrap();
        let (key, rgb) = ([5u8; 32], vec![9u8; 8 * 4 * 3]);
        cache.put(&key, 8, 4, &rgb);
        let path = cache.path(&key);
        assert!(cache.get(&key, 8, 4).is_some());
        // The entry itself a link to a good entry, then the folder it is in, where a file has its very name.
        let kept = far.join(path.file_name().unwrap());
        fs::rename(&path, &kept).unwrap();
        std::os::unix::fs::symlink(&kept, &path).unwrap();
        let whole = fs::read(&kept).unwrap();
        let old = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        fs::File::options().append(true).open(&kept).unwrap().set_modified(old).unwrap();
        for (extension, name) in [(SOUND_EXTENSION, "sound"), (PEAKS_EXTENSION, "peaks")] {
            fs::write(kept.with_extension(extension), name).unwrap();
        }
        let untouched = |when: &str| {
            assert!(fs::read(&kept).unwrap() == whole && fs::metadata(&kept).unwrap().modified().unwrap() == old, "{when}");
            assert_eq!(fs::read_dir(&far).unwrap().count(), 3, "{when}: nothing made there and nothing deleted");
        };
        let shard = path.parent().unwrap();
        for folder in [false, true] {
            if folder {
                fs::remove_dir_all(shard).unwrap();
                std::os::unix::fs::symlink(&far, shard).unwrap();
            }
            // One that knows of the entry already, and one that does not.
            for known in [false, true] {
                let mut cache = FrameCache::open(&dir, 1 << 20).unwrap();
                if known {
                    cache.known.insert(key, 100);
                }
                assert!(cache.get(&key, 8, 4).is_none());
                assert!(!cache.has(&key) && !cache.claim(&key));
                assert!(cache.get_sound(&key, 4).is_none() && cache.get_peaks(&key).is_none());
                cache.put(&key, 8, 4, &rgb);
                cache.put_sound(&key, &[0.0; 4]);
                cache.put_peaks(&key, &[0; 4]);
                cache.purge(&key);
                untouched(if folder { "a linked folder" } else { "a linked entry" });
                cache.clear();
                untouched("after a clear");
            }
        }
        fs::remove_dir_all(&dir).unwrap();
        fs::remove_dir_all(&far).unwrap();
    }

    #[test]
    fn stored_peaks_read_back_and_damaged_ones_are_dropped() {
        let dir = dir("peaks");
        let mut cache = FrameCache::open(&dir, 1 << 20).unwrap();
        let (key, peaks) = ([9u8; 32], (0..3000).map(|i| (i * 11 % 32768) as i16).collect::<Vec<i16>>());
        assert!(cache.get_peaks(&key).is_none());
        cache.put_peaks(&key, &peaks);
        assert_eq!(cache.get_peaks(&key), Some(peaks.clone()));
        let path = cache.file(&key, PEAKS_EXTENSION);
        for at in [0, 12, 44, 60, HEADER + 7] {
            cache.put_peaks(&key, &peaks);
            let mut bytes = fs::read(&path).unwrap();
            bytes[at] ^= 0x10;
            fs::write(&path, &bytes).unwrap();
            assert!(cache.get_peaks(&key).is_none(), "byte {at}");
            assert!(!path.exists(), "byte {at}: the entry is deleted");
        }
        cache.put_peaks(&key, &peaks);
        assert_eq!(cache.clear().entries, 1);
        assert!(cache.get_peaks(&key).is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stored_frame_reads_back_and_a_damaged_one_is_dropped() {
        let dir = dir("round-trip");
        let mut cache = FrameCache::open(&dir, 1 << 20).unwrap();
        let (key, rgb) = ([7u8; 32], frame(7));
        assert!(!cache.has(&key) && cache.get(&key, 32, 16).is_none());
        cache.put(&key, 32, 16, &rgb);
        assert!(cache.has(&key));
        assert_eq!(cache.get(&key, 32, 16).as_deref(), Some(&rgb[..]));
        // A second process sees the same entry.
        let mut other = FrameCache::open(&dir, 1 << 20).unwrap();
        assert_eq!(other.get(&key, 32, 16).as_deref(), Some(&rgb[..]));
        // The wrong size is a miss and the entry is gone.
        assert!(cache.get(&key, 16, 32).is_none() && !cache.has(&key));

        // Damage is a miss, never different pixels.
        let path = cache.path(&key);
        for damage in 0..4 {
            cache.put(&key, 32, 16, &rgb);
            let mut bytes = fs::read(&path).unwrap();
            let middle = HEADER + (bytes.len() - HEADER) / 2;
            match damage {
                0 => bytes.truncate(middle),
                1 => bytes[12] ^= 1, // the recorded key
                2 => bytes[middle] ^= 0x40,
                _ => bytes[50] ^= 1, // the recorded hash
            }
            fs::write(&path, &bytes).unwrap();
            assert!(cache.get(&key, 32, 16).is_none(), "damage {damage}");
            assert!(!path.exists(), "damage {damage}: the entry is deleted");
        }
        // Whatever byte is changed, what comes back is the frame or nothing:
        // what is packed is checked against its hash before anything reads it.
        cache.put(&key, 32, 16, &rgb);
        let sound = fs::read(&path).unwrap();
        for at in (0..sound.len()).step_by(7).chain([sound.len() - 1]) {
            let mut bytes = sound.clone();
            bytes[at] ^= 0x04;
            fs::write(&path, &bytes).unwrap();
            cache.known.insert(key, bytes.len() as u64);
            if let Some(read) = cache.get(&key, 32, 16) {
                assert_eq!(read, rgb, "byte {at}");
            }
        }
        // One as earlier versions made them, with the hash of the pixels, is taken away and not read.
        let mut old = sound.clone();
        old[..8].copy_from_slice(b"TOMAFRM1");
        old[48..80].copy_from_slice(&Sha256::digest(&rgb));
        fs::write(&path, &old).unwrap();
        cache.known.insert(key, old.len() as u64);
        assert!(cache.get(&key, 32, 16).is_none() && !path.exists());
        cache.session.rejected = 5;
        // An entry copied under another name is not that frame.
        cache.put(&key, 32, 16, &rgb);
        let stolen = [8u8; 32];
        fs::create_dir_all(cache.path(&stolen).parent().unwrap()).unwrap();
        fs::copy(&path, cache.path(&stolen)).unwrap();
        assert!(cache.get(&stolen, 32, 16).is_none());
        assert_eq!(cache.status().rejected, 6);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_directory_stays_under_its_limit_and_keeps_what_was_used_last() {
        let dir = dir("limit");
        let one = (HEADER + crate::image::encode_png(32, 16, &frame(0), true).unwrap().len()) as u64;
        let limit = one * 5 + one / 2;
        let mut cache = FrameCache::open(&dir, limit).unwrap();
        for i in 0..5u8 {
            cache.put(&[i; 32], 32, 16, &frame(i));
            std::thread::sleep(Duration::from_millis(15));
        }
        assert_eq!(cache.status().entries, 5);
        // Use the oldest, then store past the limit: the oldest unused goes.
        assert!(cache.get(&[0; 32], 32, 16).is_some());
        std::thread::sleep(Duration::from_millis(15));
        cache.put(&[5; 32], 32, 16, &frame(5));
        let status = cache.status();
        assert!(status.bytes <= limit && status.evicted >= 1, "{status:?}");
        assert!(cache.has(&[0; 32]) && cache.has(&[5; 32]) && !cache.has(&[1; 32]));
        // What a render has claimed is not evicted, and the limit still holds:
        // when the claimed entries leave no room, the new frame is not kept.
        let held: Vec<[u8; 32]> = [0u8, 3, 4, 5].iter().map(|i| [*i; 32]).collect();
        assert!(held.iter().all(|key| cache.claim(key)) && !cache.claim(&[1; 32]));
        for i in 6..9u8 {
            cache.put(&[i; 32], 32, 16, &frame(i));
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(held.iter().all(|key| cache.has(key)) && cache.status().bytes <= limit);
        assert!(cache.has(&[8; 32]) && !cache.has(&[6; 32]), "the newest unclaimed frame is the one kept");
        assert!(cache.claim(&[8; 32]));
        cache.put(&[9; 32], 32, 16, &frame(9));
        assert!(!cache.has(&[9; 32]) && held.iter().all(|key| cache.has(key)) && cache.status().bytes <= limit);
        cache.release();
        cache.put(&[9; 32], 32, 16, &frame(9));
        assert!(cache.has(&[9; 32]) && cache.status().bytes <= limit);
        // Opening with a smaller limit trims at once; an entry larger than the limit is not stored.
        drop(cache);
        let mut small = FrameCache::open(&dir, one * 2).unwrap();
        assert!(small.status().bytes <= one * 2);
        let mut tiny = FrameCache::open(&dir, one / 2).unwrap();
        tiny.put(&[9; 32], 32, 16, &frame(9));
        assert_eq!((tiny.status().entries, tiny.status().bytes), (0, 0));
        let cleared = FrameCache::open(&dir, limit).unwrap().clear();
        assert_eq!((cleared.entries, cleared.bytes), (0, 0));
        let _ = fs::remove_dir_all(&dir);
    }

    /// What a render stores is not pushed out by what it stores later, unless that is much smaller.
    #[test]
    fn a_render_keeps_its_first_frames_and_small_ones_before_large_ones() {
        let root = std::env::temp_dir().join(format!("tomada-cache-full-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (key, noise) = (|n: u8| [n; 32], |n: u8| Arc::new(frame(n)));
        let plain = |n: u8| Arc::new(vec![n; 32 * 16 * 3]);
        let size = |rgb: &[u8]| (HEADER + crate::image::encode_png(32, 16, rgb, true).unwrap().len()) as u64;
        let (one, small) = (size(&noise(0)), size(&plain(200)));
        assert!(small * 3 < one, "{small} {one}");
        let limit = one * 20 + one / 2;
        // As a range does it: one after another, each in place before the next.
        let store = |cache: &mut FrameCache, n: u8, rgb: &Arc<Vec<u8>>| {
            cache.put_later(&key(n), 32, 16, rgb);
            cache.settle();
        };
        let mut cache = FrameCache::open(&root.join("a"), limit).unwrap();
        // Of an earlier film: those go first.
        (240..250u8).for_each(|n| store(&mut cache, n, &noise(n)));
        cache.release();
        std::thread::sleep(Duration::from_millis(15));
        (0..100u8).for_each(|n| store(&mut cache, n, &noise(n)));
        assert!((0..20u8).all(|n| cache.has(&key(n))) && !(20..100u8).chain(240..250).any(|n| cache.has(&key(n))), "the first are kept");
        let packed = cache.session.stored;
        assert_eq!((packed, cache.status().bytes <= limit), (30, true));
        cache.release();
        // The same again: what is there is read, and nothing is pushed out by the rest.
        let there = (0..100u8).filter(|n| cache.claim(&key(*n))).count();
        assert_eq!(there, 20);
        (20..100u8).for_each(|n| store(&mut cache, n, &noise(n)));
        assert!((0..20u8).all(|n| cache.get(&key(n), 32, 16).is_some()));
        assert_eq!(cache.session.stored, packed);
        // Another film: large frames, and then many small ones. The small ones go in for some of the large.
        cache.release();
        std::thread::sleep(Duration::from_millis(15));
        (100..130u8).for_each(|n| store(&mut cache, n, &noise(n)));
        (130..230u8).for_each(|n| store(&mut cache, n, &plain(n)));
        let kept = |cache: &mut FrameCache, of: std::ops::Range<u8>| of.filter(|n| cache.has(&key(*n))).count() as u64;
        let (large, plain_ones) = (kept(&mut cache, 100..130), kept(&mut cache, 130..230));
        assert!(plain_ones >= 100 - TRY_ONE_IN as u64 || large == 0, "{large} large and {plain_ones} small ones");
        assert!(large + plain_ones > limit / one, "{large} large and {plain_ones} small ones");
        assert!(cache.status().bytes <= limit);
        // One that is damaged gives its room back.
        let own = cache.own;
        let one_of = (130..230u8).find(|n| cache.has(&key(*n))).unwrap();
        cache.purge(&key(one_of));
        let adds_up = |cache: &FrameCache| cache.own == cache.claimed.values().sum::<u64>() && cache.own == cache.drawn.iter().map(|d| d.0).sum::<u64>();
        assert!(cache.own < own && adds_up(&cache));
        // Another engine empties the folder: there is room again, and it is used.
        cache.release();
        (0..40u8).for_each(|n| store(&mut cache, n, &noise(n)));
        FrameCache::open(&root.join("a"), limit).unwrap().clear();
        cache.looked = None;
        (40..100u8).for_each(|n| store(&mut cache, n, &noise(n)));
        assert_eq!(kept(&mut cache, 40..100), 20);
        assert!(adds_up(&cache) && cache.status().bytes <= limit);
        // Many on their way at once come to the same.
        cache.clear();
        cache.release();
        (0..200u8).for_each(|n| cache.put_later(&key(n), 32, 16, &noise(n)));
        cache.settle();
        assert_eq!(kept(&mut cache, 0..200), 20);
        assert!(kept(&mut cache, 0..20) == 20 && adds_up(&cache));
        let _ = fs::remove_dir_all(&root);
    }

    /// Handed over, a frame is there at once, is the entry a direct store
    /// makes once settled, and leaves no other file behind.
    #[test]
    fn a_frame_stored_later_is_the_frame_stored_now() {
        let root = std::env::temp_dir().join(format!("tomada-cache-later-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let key = |n: u8| [n; 32];
        let mut now = FrameCache::open(&root.join("now"), DEFAULT_MAX_BYTES).unwrap();
        let mut later = FrameCache::open(&root.join("later"), DEFAULT_MAX_BYTES).unwrap();
        for n in 0..40u8 {
            now.put(&key(n), 32, 16, &frame(n));
            later.put_later(&key(n), 32, 16, &Arc::new(frame(n)));
            assert!(later.has(&key(n)) && later.get(&key(n), 32, 16).unwrap() == frame(n), "{n} is there meanwhile");
        }
        later.settle();
        assert_eq!((later.status().entries, later.status().bytes), (40, now.status().bytes));
        for n in 0..40u8 {
            assert!(fs::read(now.path(&key(n))).unwrap() == fs::read(later.path(&key(n))).unwrap(), "{n}");
        }
        let files = |dir: &Path| fs::read_dir(dir).unwrap().flatten().filter(|s| s.path().is_dir()).flat_map(|s| fs::read_dir(s.path()).unwrap().flatten()).count();
        assert_eq!(files(&later.dir), 40);

        // Under a limit, and cleared or let go with frames still on their way.
        let one = (HEADER + crate::image::encode_png(32, 16, &frame(0), true).unwrap().len()) as u64;
        let mut small = FrameCache::open(&root.join("small"), one * 6).unwrap();
        (0..40u8).for_each(|n| small.put_later(&key(n), 32, 16, &Arc::new(frame(n))));
        small.settle();
        assert!(small.status().bytes <= one * 6 && small.status().entries > 0);
        (0..8u8).for_each(|n| small.put_later(&key(n), 32, 16, &Arc::new(frame(n))));
        small.clear();
        assert!(small.status().entries == 0 && !small.has(&key(1)));
        (0..8u8).for_each(|n| small.put_later(&key(n), 32, 16, &Arc::new(frame(n))));
        let dir = small.dir.clone();
        drop(small);
        assert!(FrameCache::open(&dir, one * 6).unwrap().scan().len() == files(&dir), "only whole entries are left");
        let _ = fs::remove_dir_all(&root);
    }
}
