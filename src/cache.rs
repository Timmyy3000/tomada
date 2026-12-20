//! The frame cache: composited frames on disk, named by a hash of everything
//! that decides their pixels. It holds nothing a render cannot make again.
//!
//! An entry is found by its key alone, so the same picture is reused whatever
//! revision, branch, range or output frame asks for it. A changed input gives
//! a different key; nothing is ever invalidated in place. Entries carry the
//! hash of their own pixels and are checked on every read: one that is
//! truncated, damaged or of the wrong size is deleted and drawn again.
//!
//! The directory never grows past its limit: the entries used longest ago go
//! first. Writes are a new file renamed into place, so a reader never sees
//! half an entry and two processes may share one directory.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

use crate::contract::{CacheCleared, CacheStatus};

/// Names one frame's picture. See `Workspace::frame_key` for what goes in.
pub type Key = [u8; 32];

/// Default limit of a cache directory.
pub const DEFAULT_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Name of the default cache directory inside a workspace root.
pub const DEFAULT_DIR: &str = ".tomada-cache";

const MAGIC: &[u8; 8] = b"TOMAFRM1";
const HEADER: usize = 8 + 32 + 4 + 4 + 32;
const EXTENSION: &str = "frame";
/// Eviction stops this far below the limit, so a full cache does not evict on every write.
const LOW_WATER: (u64, u64) = (9, 10);
/// A temporary file this old was left by a process that died.
const STALE_TMP: Duration = Duration::from_secs(600);

fn hex(key: &Key) -> String {
    key.iter().map(|b| format!("{b:02x}")).collect()
}

fn key_of(name: &str) -> Option<Key> {
    let stem = name.strip_suffix(".frame")?;
    if stem.len() != 64 {
        return None;
    }
    let mut key = [0u8; 32];
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(stem.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(key)
}

/// Lossless and quick: PNG with fast compression. Decoding checks the
/// stream's own checksums before the pixel hash is compared.
fn pack(width: u32, height: u32, rgb: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(rgb.len() / 3);
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(rgb).ok()?;
    writer.finish().ok()?;
    Some(out)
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
    /// Entries the render in progress plans to read. They are not evicted.
    claimed: HashSet<Key>,
    session: Session,
}

impl FrameCache {
    /// Open or create a cache directory and bring it under its limit.
    pub fn open(dir: &Path, max_bytes: u64) -> std::io::Result<FrameCache> {
        fs::create_dir_all(dir)?;
        let dir = fs::canonicalize(dir)?;
        let tag = dir.join("CACHEDIR.TAG");
        if !tag.exists() {
            fs::write(&tag, "Signature: 8a477f597d28d172789f06886806bc55\n# Frames drawn by Tomada. Safe to delete; they are drawn again when needed.\n")?;
        }
        let mut cache = FrameCache { dir, max_bytes, known: HashMap::new(), bytes: 0, claimed: HashSet::new(), session: Session::default() };
        cache.evict(None);
        Ok(cache)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, key: &Key) -> PathBuf {
        let name = hex(key);
        self.dir.join(&name[..2]).join(format!("{name}.{EXTENSION}"))
    }

    /// Every entry on disk with its size and when it was last used, and the
    /// temporary files dead processes left behind removed.
    fn scan(&self) -> Vec<(Key, PathBuf, u64, SystemTime)> {
        let mut found = Vec::new();
        let Ok(shards) = fs::read_dir(&self.dir) else { return found };
        for shard in shards.flatten().filter(|s| s.path().is_dir()) {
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
            found.retain(|(key, path, size, _)| total <= floor || new == Some(key) || self.claimed.contains(key) || remove(&mut total, path, *size));
            found.retain(|(key, path, size, _)| total <= self.max_bytes || new != Some(key) || remove(&mut total, path, *size));
        }
        self.known = found.iter().map(|f| (f.0, f.2)).collect();
        self.bytes = found.iter().map(|f| f.2).sum();
    }

    /// Whether an entry is there to be read. A cheap look that does not
    /// count as a use; `get` is what verifies it.
    pub fn has(&mut self, key: &Key) -> bool {
        if self.known.contains_key(key) {
            return true;
        }
        match fs::metadata(self.path(key)) {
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
            self.claimed.insert(*key);
        }
        found
    }

    /// Let go of every claimed entry.
    pub fn release(&mut self) {
        self.claimed.clear();
    }

    /// Being used moves an entry to the back of the queue.
    fn touch(&self, key: &Key) {
        if let Ok(file) = fs::File::options().append(true).open(self.path(key)) {
            let _ = file.set_modified(SystemTime::now());
        }
    }

    fn forget(&mut self, key: &Key) {
        let _ = fs::remove_file(self.path(key));
        if let Some(size) = self.known.remove(key) {
            self.bytes -= size.min(self.bytes);
        }
    }

    /// Delete an entry that turned out to be wrong.
    pub fn purge(&mut self, key: &Key) {
        self.forget(key);
        self.session.rejected += 1;
    }

    /// The pixels stored under `key`, as packed RGB8 of exactly this size, or
    /// `None` when there is no entry. An entry that fails any check is deleted.
    pub fn get(&mut self, key: &Key, width: u32, height: u32) -> Option<Vec<u8>> {
        let path = self.path(key);
        let mut bytes = Vec::new();
        if fs::File::open(&path).and_then(|mut f| f.read_to_end(&mut bytes)).is_err() {
            self.forget(key);
            self.session.misses += 1;
            return None;
        }
        let sound = || -> Option<Vec<u8>> {
            let head = bytes.get(..HEADER)?;
            let size = |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().unwrap());
            if &head[..8] != MAGIC || head[8..40] != key[..] || (size(40), size(44)) != (width, height) {
                return None;
            }
            let rgb = unpack(&bytes[HEADER..], width, height)?;
            (Sha256::digest(&rgb)[..] == head[48..80]).then_some(rgb)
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
        let Some(packed) = pack(width, height, rgb) else { return };
        let size = (HEADER + packed.len()) as u64;
        if size > self.max_bytes {
            return;
        }
        let path = self.path(key);
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let tmp = path.with_extension(format!("{}-{}.tmp", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
        let write = || -> std::io::Result<()> {
            fs::create_dir_all(path.parent().unwrap())?;
            let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
            file.write_all(MAGIC)?;
            file.write_all(key)?;
            file.write_all(&width.to_le_bytes())?;
            file.write_all(&height.to_le_bytes())?;
            file.write_all(&Sha256::digest(rgb))?;
            file.write_all(&packed)?;
            drop(file);
            fs::rename(&tmp, &path)
        };
        if write().is_err() {
            let _ = fs::remove_file(&tmp);
            return;
        }
        if let Some(old) = self.known.insert(*key, size) {
            self.bytes -= old.min(self.bytes);
        }
        self.bytes += size;
        self.session.stored += 1;
        if self.bytes > self.max_bytes {
            self.evict(Some(key));
        }
    }

    /// Delete every entry.
    pub fn clear(&mut self) -> CacheCleared {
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
                _ => bytes[50] ^= 1, // the recorded pixel hash
            }
            fs::write(&path, &bytes).unwrap();
            assert!(cache.get(&key, 32, 16).is_none(), "damage {damage}");
            assert!(!path.exists(), "damage {damage}: the entry is deleted");
        }
        // Whatever byte is changed, what comes back is the frame or nothing:
        // the pixels are checked against their own hash, whatever the container says.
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
        let one = (HEADER + pack(32, 16, &frame(0)).unwrap().len()) as u64;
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
}
