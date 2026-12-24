//! Small copies of footage, kept in memory for a live preview. To show a new
//! place in a large file a decoder has to be started and the frame found,
//! which takes FFmpeg over a tenth of a second. A small copy of that very
//! frame is there at once, and the sharp one follows.
//!
//! They are made beside everything else, below normal priority, the ones
//! nearest the playhead first. A live preview draws its first look at a new
//! place from them, and clips that play where there is no decoder for them.
//!
//! The app has them kept on disk as well, in its own folder and never beside a
//! project, by the hash of the footage: a film opened again has them at once.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use sha2::{Digest, Sha256};

use crate::image::Rgba;
use crate::media::{Jpegs, Seek};

/// The most they take together, as JPEG: some 100 seconds of film.
pub const MOST_BYTES: usize = 96 << 20;
/// A picture has at most as many pixels as 480x270.
const PIXELS: f64 = 480.0 * 270.0;
/// Frames copied in one go. Pieces start at multiples of this.
pub const PIECE: i64 = 240;

/// Frames `first ..= last` of a media file, to be copied.
pub struct Piece {
    pub media: String,
    pub first: i64,
    pub last: i64,
    pub file: PathBuf,
    pub width: u32,
    pub height: u32,
    pub seek: Option<Seek>,
    /// What the file says of its colours; see [`crate::media::Index::matrix`].
    pub matrix: Option<String>,
}

/// The most bytes of copies kept on disk, those used longest ago going first.
const SHELF_BYTES: u64 = 512 << 20;
const MAGIC: &[u8; 8] = b"TOMACPY1";
/// A file half written this long ago was left by a program that ended.
const STALE: Duration = Duration::from_secs(600);

/// A folder of copies, a file for each piece: the mark, the hash of what follows, how
/// many there are, how long each is, and the JPEGs. What does not check is made again.
#[derive(Clone)]
struct Shelf {
    dir: PathBuf,
    most: u64,
}

impl Shelf {
    /// The name says all that decides what is in it.
    fn file(&self, piece: &Piece) -> PathBuf {
        let of = format!("{} {} {} {:?} {:?}", piece.media, piece.first, piece.last, size(piece.width, piece.height), piece.matrix);
        self.dir.join(crate::state::sha256_hex(of.as_bytes())).with_extension("copies")
    }

    fn read(&self, piece: &Piece) -> Option<Vec<Vec<u8>>> {
        let file = self.file(piece);
        let bytes = std::fs::read(&file).ok()?;
        let made = Self::parts(&bytes, (piece.last - piece.first + 1) as usize);
        match &made {
            // Used now.
            Some(_) => drop(std::fs::File::options().append(true).open(&file).and_then(|f| f.set_modified(SystemTime::now()))),
            None => drop(std::fs::remove_file(&file)),
        }
        made
    }

    fn parts(bytes: &[u8], count: usize) -> Option<Vec<Vec<u8>>> {
        let (hash, body) = bytes.strip_prefix(MAGIC)?.split_at_checked(32)?;
        if Sha256::digest(body)[..] != *hash {
            return None;
        }
        let (n, body) = body.split_at_checked(4)?;
        let (lengths, mut rest) = body.split_at_checked(count.checked_mul(4)?)?;
        if n != (count as u32).to_le_bytes() {
            return None;
        }
        let mut out = Vec::with_capacity(count);
        for length in lengths.chunks_exact(4) {
            let (one, after) = rest.split_at_checked(u32::from_le_bytes(length.try_into().ok()?) as usize)?;
            out.push(one.to_vec());
            rest = after;
        }
        rest.is_empty().then_some(out)
    }

    /// What cannot be kept is made again another time.
    fn write(&self, piece: &Piece, jpegs: &[Arc<[u8]>]) -> std::io::Result<()> {
        std::fs::create_dir_all(crate::cache::unlinked(&self.dir)?)?;
        let mut body = (jpegs.len() as u32).to_le_bytes().to_vec();
        jpegs.iter().for_each(|jpeg| body.extend((jpeg.len() as u32).to_le_bytes()));
        jpegs.iter().for_each(|jpeg| body.extend_from_slice(jpeg));
        let file = self.file(piece);
        // Two programs may write the same one.
        let half = file.with_extension(format!("{}.tmp", std::process::id()));
        let done = std::fs::write(&half, [&MAGIC[..], &Sha256::digest(&body), &body].concat()).and_then(|()| std::fs::rename(&half, &file));
        if done.is_err() {
            let _ = std::fs::remove_file(&half);
        }
        self.tidy();
        done
    }

    fn tidy(&self) {
        let Ok(all) = std::fs::read_dir(&self.dir) else { return };
        let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
        for entry in all.flatten() {
            let (path, Ok(about)) = (entry.path(), entry.metadata()) else { continue };
            let Ok(used) = about.modified() else { continue };
            match path.extension().and_then(|e| e.to_str()) {
                Some("copies") if about.is_file() => files.push((used, about.len(), path)),
                Some("tmp") if about.is_file() && used.elapsed().is_ok_and(|age| age > STALE) => drop(std::fs::remove_file(path)),
                _ => {}
            }
        }
        files.sort();
        let mut bytes: u64 = files.iter().map(|(_, n, _)| n).sum();
        for (_, n, path) in files {
            if bytes <= self.most {
                break;
            }
            if std::fs::remove_file(path).is_ok() {
                bytes -= n;
            }
        }
    }
}

#[derive(Default)]
struct Kept {
    /// By media and source frame.
    frames: HashMap<(String, i64), Arc<[u8]>>,
    bytes: usize,
    todo: VecDeque<Piece>,
    /// Pieces begun, by media and first frame. One that failed is not tried again.
    begun: HashSet<(String, i64)>,
    /// The piece copied right now.
    making: Option<(String, i64)>,
    /// How far each piece the film shows is from the playhead, in frames of the film.
    near: HashMap<(String, i64), i64>,
    /// Counts the times that what is wanted ended, with a piece half done.
    halts: u64,
    /// Pieces that were on disk.
    read: usize,
    /// The most bytes they may take, where that is not [`MOST_BYTES`].
    most: Option<usize>,
    closed: bool,
}

impl Kept {
    /// How far a piece is from the playhead. One the film does not show is further than any other.
    fn away(&self, piece: &(String, i64)) -> i64 {
        self.near.get(piece).copied().unwrap_or(i64::MAX)
    }

    /// Make room for more of `piece`: let go of the copies that are furthest away, if
    /// they are further than it is. False when all that is kept is nearer.
    fn room_for(&mut self, piece: &(String, i64)) -> bool {
        while self.bytes >= self.most.unwrap_or(MOST_BYTES) {
            let of = |(media, frame): &(String, i64)| (media.clone(), frame.div_euclid(PIECE) * PIECE);
            let pieces: HashSet<(String, i64)> = self.frames.keys().map(of).collect();
            let Some(furthest) = pieces.into_iter().max_by_key(|p| self.away(p)) else { return false };
            if self.away(&furthest) <= self.away(piece) {
                return false;
            }
            self.frames.retain(|frame, _| of(frame) != furthest);
            self.begun.remove(&furthest);
            self.bytes = self.frames.values().map(|jpeg| jpeg.len()).sum();
        }
        true
    }
}

#[derive(Default)]
struct Desk {
    kept: Mutex<Kept>,
    rung: Condvar,
}

impl Desk {
    fn look(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The copies, and the thread that makes them.
#[derive(Default)]
pub struct Small {
    desk: Arc<Desk>,
    started: bool,
    shelf: Option<Shelf>,
}

/// The size of the copies of a picture: its shape, even sides, never larger than it is.
pub fn size(width: u32, height: u32) -> (u32, u32) {
    let scale = (PIXELS / (f64::from(width) * f64::from(height)).max(1.0)).sqrt().min(1.0);
    let side = |n: u32| ((f64::from(n) * scale / 2.0).round() as u32 * 2).max(2);
    (side(width), side(height))
}

impl Small {
    /// Copy these pieces next, in this order, in place of what was wanted before.
    /// `near`: how far every piece the film shows is from the playhead.
    pub fn want(&mut self, pieces: impl IntoIterator<Item = Piece>, near: HashMap<(String, i64), i64>) {
        {
            let mut kept = self.desk.look();
            kept.near = near;
            let todo = pieces.into_iter().filter(|p| !kept.begun.contains(&(p.media.clone(), p.first))).collect();
            kept.todo = todo;
            if kept.todo.is_empty() {
                return;
            }
        }
        self.desk.rung.notify_all();
        if !self.started {
            let (desk, shelf) = (self.desk.clone(), self.shelf.clone());
            // Without a thread there are no copies, and every place is waited for as before.
            self.started = std::thread::Builder::new().name("tomada-small-copies".into()).spawn(move || work(&desk, shelf.as_ref())).is_ok();
        }
    }

    /// Keep them in the folder `dir` too, from before the first is wanted.
    pub fn keep_in(&mut self, dir: &Path) {
        self.shelf = Some(Shelf { dir: dir.to_path_buf(), most: SHELF_BYTES });
    }

    /// Where they are kept, and how many pieces were found there.
    pub fn shelf(&self) -> Option<(&Path, usize)> {
        self.shelf.as_ref().map(|shelf| (&*shelf.dir, self.desk.look().read))
    }

    /// Whether a piece was begun, now or before.
    pub fn begun(&self, media: &str, first: i64) -> bool {
        self.desk.look().begun.contains(&(media.to_string(), first))
    }

    /// Stop making copies. Those made stay.
    pub fn halt(&mut self) {
        self.halt_but(|_| false);
    }

    /// Stop making copies but for those of pieces that `go_on`.
    pub fn halt_but(&mut self, go_on: impl Fn(&(String, i64)) -> bool) {
        let mut kept = self.desk.look();
        kept.todo.retain(|p| go_on(&(p.media.clone(), p.first)));
        if !kept.making.as_ref().is_some_and(go_on) {
            kept.halts += 1;
        }
    }

    /// The most bytes they may take from now on.
    pub fn limit(&mut self, most: usize) {
        self.desk.look().most = Some(most);
    }

    /// Let go of every copy, and make no more until some are wanted again.
    pub fn clear(&mut self) {
        let mut kept = self.desk.look();
        let halts = kept.halts + 1;
        *kept = Kept { halts, most: kept.most, ..Kept::default() };
    }

    /// The copy of a source frame, if it is there.
    pub fn get(&self, media: &str, frame: i64) -> Option<Rgba> {
        let jpeg = self.desk.look().frames.get(&(media.to_string(), frame))?.clone();
        picture(&jpeg)
    }

    /// The copy of a source frame, or where that is still to come of the last one before it, or
    /// of the first after it.
    pub fn nearest(&self, media: &str, frame: i64) -> Option<Rgba> {
        if let Some(copy) = self.get(media, frame) {
            return Some(copy);
        }
        let jpeg = {
            let kept = self.desk.look();
            let of = kept.frames.keys().filter(|(m, _)| m == media).map(|(_, f)| *f);
            let nearest = of.min_by_key(|f| (*f > frame, f.abs_diff(frame)))?;
            let jpeg = kept.frames.get(&(media.to_string(), nearest))?.clone();
            jpeg
        };
        picture(&jpeg)
    }

    /// Whether every frame from `first` to `last` is copied.
    pub fn whole(&self, media: &str, first: i64, last: i64) -> bool {
        let kept = self.desk.look();
        (first..=last).all(|frame| kept.frames.contains_key(&(media.to_string(), frame)))
    }

    /// Whether the copy of a source frame is being made, or will be.
    pub fn coming(&self, media: &str, frame: i64) -> bool {
        let first = frame.div_euclid(PIECE) * PIECE;
        let kept = self.desk.look();
        self.started && (kept.making.as_ref().is_some_and(|(m, f)| m == media && *f == first) || kept.todo.iter().any(|p| p.media == media && p.first == first))
    }

    /// [`Small::get`], waiting up to `long` for one that is being made.
    pub fn get_soon(&self, media: &str, frame: i64, long: Duration) -> Option<Rgba> {
        let piece = (media.to_string(), frame.div_euclid(PIECE) * PIECE);
        let until = Instant::now() + long;
        loop {
            // Asked before it is looked for, as the last one comes just before the piece is done.
            let coming = self.desk.look().making.as_ref() == Some(&piece) && Instant::now() < until;
            match self.get(media, frame) {
                None if coming => std::thread::sleep(Duration::from_millis(4)),
                found => return found,
            }
        }
    }

    /// Frames copied, and the bytes they take.
    pub fn held(&self) -> (usize, usize) {
        let kept = self.desk.look();
        (kept.frames.len(), kept.bytes)
    }
}

impl Drop for Small {
    fn drop(&mut self) {
        self.desk.look().closed = true;
        self.desk.rung.notify_all();
    }
}

fn picture(jpeg: &[u8]) -> Option<Rgba> {
    use zune_jpeg::zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(jpeg), DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA));
    let data = decoder.decode().ok()?;
    let info = decoder.info()?;
    let (width, height) = (u32::from(info.width), u32::from(info.height));
    (data.len() == width as usize * height as usize * 4).then_some(Rgba { width, height, data: std::sync::Arc::new(data) })
}

fn work(desk: &Desk, shelf: Option<&Shelf>) {
    loop {
        let (piece, key, halts) = {
            let mut kept = desk.look();
            kept.making = None;
            loop {
                if kept.closed {
                    return;
                }
                match kept.todo.pop_front() {
                    Some(piece) => {
                        let key = (piece.media.clone(), piece.first);
                        if !kept.room_for(&key) {
                            // Those after it are further away still.
                            kept.todo.clear();
                            continue;
                        }
                        kept.begun.insert(key.clone());
                        kept.making = Some(key.clone());
                        break (piece, key, kept.halts);
                    }
                    None => kept = desk.rung.wait(kept).unwrap_or_else(|e| e.into_inner()),
                }
            }
        };
        let there = shelf.and_then(|shelf| shelf.read(&piece));
        let found = there.is_some();
        desk.look().read += usize::from(found);
        let jpegs: Box<dyn Iterator<Item = Vec<u8>>> = match there {
            Some(jpegs) => Box::new(jpegs.into_iter()),
            None => match Jpegs::open(&piece.file, size(piece.width, piece.height), piece.height, piece.first, piece.last, piece.seek.as_ref(), piece.matrix.as_deref()) {
                Ok(jpegs) => Box::new(jpegs),
                Err(_) => continue,
            },
        };
        let mut made: Vec<Arc<[u8]>> = Vec::new();
        for (frame, jpeg) in (piece.first..=piece.last).zip(jpegs) {
            let mut kept = desk.look();
            if kept.closed {
                break;
            }
            if kept.halts != halts || !kept.room_for(&key) {
                // Stopped half-way: from the start again when it is wanted again.
                kept.begun.remove(&key);
                break;
            }
            kept.bytes += jpeg.len();
            let jpeg: Arc<[u8]> = jpeg.into();
            made.push(jpeg.clone());
            if let Some(old) = kept.frames.insert((piece.media.clone(), frame), jpeg) {
                kept.bytes -= old.len();
            }
        }
        if let Some(shelf) = shelf.filter(|_| !found && made.len() as i64 == piece.last - piece.first + 1) {
            let _ = shelf.write(&piece, &made);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_keep_the_shape_and_are_never_larger() {
        assert_eq!((size(1920, 1080), size(3840, 2160), size(1080, 1920)), ((480, 270), (480, 270), (270, 480)));
        assert_eq!((size(320, 180), size(720, 404), size(1, 1)), ((320, 180), (480, 270), (2, 2)));
    }

    #[test]
    fn the_copies_furthest_away_make_room_for_nearer_ones() {
        let quarter: Arc<[u8]> = vec![0; MOST_BYTES / 4].into();
        let piece = |media: &str, n: i64| (media.to_string(), n * PIECE);
        let mut kept = Kept::default();
        for of in [piece("closed", 0), piece("a", 0), piece("a", 1), piece("a", 2)] {
            kept.bytes += quarter.len();
            kept.begun.insert(of.clone());
            kept.frames.insert((of.0, of.1 + 7), quarter.clone());
        }
        kept.near = [(piece("a", 0), 500), (piece("a", 1), 100), (piece("a", 2), 0), (piece("a", 3), 300), (piece("a", 4), 900)].into();
        // First what the film does not show, then the furthest, and never for one that is further.
        assert!(kept.room_for(&piece("a", 4)));
        assert!(!kept.frames.contains_key(&("closed".to_string(), 7)) && kept.bytes == 3 * quarter.len());
        kept.bytes += quarter.len();
        kept.frames.insert((piece("a", 4).0, piece("a", 4).1), quarter.clone());
        assert!(!kept.room_for(&piece("a", 4)));
        assert!(kept.room_for(&piece("a", 3)));
        assert!(!kept.frames.keys().any(|(_, frame)| *frame == 4 * PIECE) && kept.frames.len() == 3);
        kept.bytes = MOST_BYTES;
        assert!(kept.room_for(&piece("a", 3)) && !kept.begun.contains(&piece("a", 0)) && kept.begun.contains(&piece("a", 2)));
    }

    #[test]
    fn copies_on_disk_are_whole_or_made_again_and_stay_within_their_limit() {
        let dir = std::env::temp_dir().join(format!("tomada-shelf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let shelf = Shelf { dir: dir.join("copies"), most: 800 };
        let piece = |media: &str, first: i64| Piece { media: media.into(), first, last: first + 2, file: "x.mp4".into(), width: 1920, height: 1080, seek: None, matrix: None };
        let jpegs = |n: u8| -> Vec<Arc<[u8]>> { [1, 90, 40].iter().map(|length| vec![n; *length].into()).collect() };
        assert!(shelf.read(&piece("a", 0)).is_none());
        shelf.write(&piece("a", 0), &jpegs(1)).unwrap();
        assert!(shelf.read(&piece("a", 0)).unwrap().iter().zip(jpegs(1)).all(|(a, b)| a[..] == b[..]));
        assert!(shelf.read(&piece("a", 240)).is_none() && shelf.read(&piece("b", 0)).is_none());
        // Cut short or changed anywhere, it is gone.
        let file = shelf.file(&piece("a", 0));
        let whole = std::fs::read(&file).unwrap();
        for i in (0..whole.len()).step_by(7) {
            let mut wrong = whole.clone();
            wrong[i] ^= 1;
            assert!(Shelf::parts(&wrong, 3).is_none() && Shelf::parts(&whole[..i], 3).is_none(), "byte {i}");
        }
        std::fs::write(&file, &whole[..50]).unwrap();
        assert!(shelf.read(&piece("a", 0)).is_none() && !file.exists());
        // Four fit; the one used longest ago goes, and nothing that is not theirs.
        std::fs::write(shelf.dir.join("other.txt"), "stays").unwrap();
        let old = |file: &Path, seconds: u64| std::fs::File::options().append(true).open(file).unwrap().set_modified(SystemTime::now() - Duration::from_secs(seconds)).unwrap();
        for n in 0..4 {
            shelf.write(&piece("c", n * 240), &jpegs(2)).unwrap();
            old(&shelf.file(&piece("c", n * 240)), 100 - n as u64);
        }
        assert!(shelf.read(&piece("c", 0)).is_some(), "used again");
        shelf.write(&piece("d", 0), &jpegs(3)).unwrap();
        assert_eq!([0, 1, 2, 3].map(|n| shelf.file(&piece("c", n * 240)).exists()), [true, false, true, true]);
        assert!(shelf.file(&piece("d", 0)).exists() && shelf.dir.join("other.txt").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_is_no_jpeg_is_no_picture() {
        assert!(picture(b"").is_none() && picture(&[0xff, 0xd8, 0xff, 0xd9]).is_none());
    }
}
