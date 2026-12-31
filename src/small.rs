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
/// Frames that are kept and let go of together. Pieces start at multiples of this. Two seconds of most
/// footage: with little room each clip that plays still has the one it is at.
pub const PIECE: i64 = 60;
/// Pieces copied in one go where they follow one another: a file with few key frames is read from
/// far before each place it is opened at.
const RUN: usize = 4;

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
    /// The size and time of the file when it was found to be this media.
    pub stamp: Option<(u64, SystemTime)>,
    /// The film that plays comes to it soon, and shows its clip from it. Any other gives way to the rest of the computer.
    pub soon: bool,
    /// One picture by itself, for a clip to hold until its piece is there.
    pub alone: bool,
}

impl Piece {
    /// What it is known by. A picture by itself is not the piece that begins with it.
    pub fn key(&self) -> (String, i64) {
        (self.media.clone(), if self.alone { -1 - self.first } else { self.first })
    }

    /// Whether the file is still the one it was.
    fn same(&self) -> bool {
        let now = std::fs::metadata(&self.file).and_then(|about| Ok((about.len(), about.modified()?)));
        self.stamp.is_some() && now.ok() == self.stamp
    }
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
    /// The pieces copied right now, in one go: the one under way first.
    making: VecDeque<(String, i64)>,
    /// How far each piece the film shows is from the playhead, in frames of the film.
    near: HashMap<(String, i64), i64>,
    /// Counts the times that what is wanted ended, with a piece half done.
    halts: u64,
    /// Pieces that were on disk.
    read: usize,
    /// Whether what is not on disk is made. Until then only what is there is read.
    make: bool,
    /// Somebody waits for a sharp picture: what is being made stands still, and goes on where it was.
    held: bool,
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

    /// Wait for as long as making stands still. An FFmpeg that nobody reads from does nothing either.
    fn wait(&self, halts: u64) {
        let mut kept = self.look();
        while kept.held && !kept.closed && kept.halts == halts {
            kept = self.rung.wait(kept).unwrap_or_else(|e| e.into_inner());
        }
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
    /// `near`: how far every piece the film shows is from the playhead. Without `make` only those that are on disk.
    pub fn want(&mut self, pieces: impl IntoIterator<Item = Piece>, near: HashMap<(String, i64), i64>, make: bool) {
        if !make && self.shelf.is_none() {
            return;
        }
        {
            let mut kept = self.desk.look();
            (kept.near, kept.make) = (near, make);
            let todo = pieces.into_iter().filter(|p| !kept.begun.contains(&p.key())).collect();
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

    /// Whether making stands still. What is on disk is read all the same.
    pub fn hold(&mut self, on: bool) {
        self.desk.look().held = on;
        self.desk.rung.notify_all();
    }

    /// Stop making copies. Those made stay.
    pub fn halt(&mut self) {
        self.halt_but(|_| false);
    }

    /// Stop making copies but for those of pieces that `go_on`.
    pub fn halt_but(&mut self, go_on: impl Fn(&(String, i64)) -> bool) {
        let mut kept = self.desk.look();
        kept.todo.retain(|p| go_on(&p.key()));
        if !kept.making.front().is_some_and(go_on) {
            kept.halts += 1;
            drop(kept);
            self.desk.rung.notify_all();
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
        drop(kept);
        self.desk.rung.notify_all();
    }

    /// The copy of a source frame, if it is there.
    pub fn get(&self, media: &str, frame: i64) -> Option<Rgba> {
        let jpeg = self.desk.look().frames.get(&(media.to_string(), frame))?.clone();
        picture(&jpeg)
    }

    /// The copy that a clip of the source frames `shot` holds while that of `frame` is still to come.
    pub fn nearest(&self, media: &str, frame: i64, shot: (i64, i64)) -> Option<Rgba> {
        self.get(media, self.place(media, frame, shot)?)
    }

    /// Among the source frames `first ..= last` the last one before `frame` that is copied, or the first after it.
    pub fn place(&self, media: &str, frame: i64, (first, last): (i64, i64)) -> Option<i64> {
        let kept = self.desk.look();
        let of = kept.frames.keys().filter(|(m, f)| m == media && (first..=last).contains(f)).map(|(_, f)| *f);
        of.min_by_key(|f| (*f > frame, f.abs_diff(frame)))
    }

    /// Whether every frame from `first` to `last` is copied.
    pub fn whole(&self, media: &str, first: i64, last: i64) -> bool {
        let kept = self.desk.look();
        (first..=last).all(|frame| kept.frames.contains_key(&(media.to_string(), frame)))
    }

    /// Whether the copy of a source frame is being made, or can be: not where that failed.
    pub fn coming(&self, media: &str, frame: i64) -> bool {
        let first = frame.div_euclid(PIECE) * PIECE;
        let kept = self.desk.look();
        let piece = (media.to_string(), first);
        self.started && (kept.making.contains(&piece) || !kept.begun.contains(&piece))
    }

    /// [`Small::get`], waiting up to `long` for one that is being made.
    pub fn get_soon(&self, media: &str, frame: i64, long: Duration) -> Option<Rgba> {
        let piece = (media.to_string(), frame.div_euclid(PIECE) * PIECE);
        let until = Instant::now() + long;
        loop {
            // Asked before it is looked for, as the last one comes just before the piece is done.
            let coming = self.desk.look().making.contains(&piece) && Instant::now() < until;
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
        let (run, halts) = {
            let mut kept = desk.look();
            kept.making.clear();
            loop {
                if kept.closed {
                    return;
                }
                match kept.todo.pop_front() {
                    Some(piece) => {
                        if !kept.room_for(&piece.key()) {
                            // Those after it are further away still.
                            kept.todo.clear();
                            continue;
                        }
                        let mut run = vec![piece];
                        while run.len() < RUN && !run[0].alone {
                            let next = (run[0].media.clone(), run[0].first + run.len() as i64 * PIECE);
                            let Some(i) = kept.todo.iter().position(|p| p.key() == next) else { break };
                            run.extend(kept.todo.remove(i));
                        }
                        kept.begun.extend(run.iter().map(Piece::key));
                        kept.making = run.iter().map(Piece::key).collect();
                        break (run, kept.halts);
                    }
                    None => kept = desk.rung.wait(kept).unwrap_or_else(|e| e.into_inner()),
                }
            }
        };
        let mut jpegs: Option<Jpegs> = None;
        for (i, piece) in run.iter().enumerate() {
            let there = shelf.filter(|_| !piece.alone).and_then(|shelf| shelf.read(piece));
            let found = there.is_some();
            let from: Box<dyn Iterator<Item = Vec<u8>> + '_> = match there {
                Some(there) => {
                    // What is read from the file for this one is not what comes next.
                    jpegs = None;
                    desk.look().read += 1;
                    Box::new(there.into_iter())
                }
                None => {
                    {
                        // Asked now, not when it was taken up: by now it may be wanted all the same.
                        let mut kept = desk.look();
                        if !kept.make && !piece.alone {
                            kept.begun.remove(&piece.key());
                            kept.making.pop_front();
                            continue;
                        }
                    }
                    desk.wait(halts);
                    if jpegs.is_none() {
                        let last = run.last().expect("one at least");
                        let seek = piece.seek.as_ref().map(|seek| seek.until(last.seek.as_ref()));
                        jpegs = Jpegs::open(&piece.file, size(piece.width, piece.height), piece.height, piece.first, last.last, seek.as_ref(), piece.matrix.as_deref(), !piece.soon).ok();
                    }
                    Box::new(jpegs.iter_mut().flatten())
                }
            };
            let mut made: Vec<Arc<[u8]>> = Vec::new();
            for (frame, jpeg) in (piece.first..=piece.last).zip(from) {
                let mut kept = desk.look();
                if kept.closed {
                    return;
                }
                if kept.halts != halts || !kept.room_for(&piece.key()) {
                    // Stopped half-way: this one from the start again when it is wanted again.
                    for p in &run[i..] {
                        kept.begun.remove(&p.key());
                    }
                    kept.making.clear();
                    break;
                }
                kept.bytes += jpeg.len();
                let jpeg: Arc<[u8]> = jpeg.into();
                made.push(jpeg.clone());
                if let Some(old) = kept.frames.insert((piece.media.clone(), frame), jpeg) {
                    kept.bytes -= old.len();
                }
                drop(kept);
                if !found {
                    desk.wait(halts);
                }
            }
            let whole = made.len() as i64 == piece.last - piece.first + 1;
            {
                let mut kept = desk.look();
                if kept.making.is_empty() {
                    break;
                }
                // What failed is not coming: its clip goes back to its original.
                kept.making.pop_front();
            }
            if let Some(shelf) = shelf.filter(|_| !found && whole && !piece.alone && piece.same()) {
                let _ = shelf.write(piece, &made);
            }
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
        let piece = |media: &str, first: i64| Piece { media: media.into(), first, last: first + 2, file: "x.mp4".into(), width: 1920, height: 1080, seek: None, matrix: None, stamp: None, soon: false, alone: false };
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

    fn piece(media: &str, first: i64) -> Piece {
        Piece { media: media.into(), first, last: first + PIECE - 1, file: "not there.mp4".into(), width: 1920, height: 1080, seek: None, matrix: None, stamp: None, soon: false, alone: false }
    }

    fn until(done: impl Fn() -> bool) {
        let began = Instant::now();
        while !done() {
            assert!(began.elapsed().as_secs() < 30);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_clip_holds_a_picture_of_its_own_shot() {
        let small = Small::default();
        for frame in [10, 11, 200] {
            small.desk.look().frames.insert(("a".into(), frame), vec![0].into());
        }
        let near = |frame: i64, shot: (i64, i64)| small.place("a", frame, shot);
        assert_eq!((near(40, (0, 100)), near(150, (150, 300)), near(5, (5, 10))), (Some(11), Some(200), Some(10)));
        assert_eq!((near(40, (12, 100)), near(250, (201, 300)), small.place("b", 10, (0, 100))), (None, None, None));
    }

    #[test]
    fn a_picture_by_itself_is_not_the_piece_it_is_in() {
        let mut small = Small::default();
        let one = Piece { last: 0, alone: true, ..piece("a", 0) };
        assert!(one.key() != piece("a", 0).key());
        small.want([one], HashMap::new(), true);
        until(|| small.desk.look().begun.len() == 1 && small.desk.look().making.is_empty());
        assert!(small.coming("a", 0), "the piece is still to come");
    }

    #[test]
    fn a_piece_that_fails_is_not_waited_for() {
        let mut small = Small::default();
        assert!(!small.coming("a", 7), "nobody makes any");
        small.want([piece("a", 0), piece("a", PIECE)], HashMap::new(), true);
        until(|| !small.coming("a", 7) && !small.coming("a", PIECE + 7));
        assert!(small.get("a", 7).is_none() && small.coming("a", 2 * PIECE), "only what was tried");
    }

    /// Before the first picture nothing is made: what is on disk is read, and what is not stays to be made.
    #[test]
    fn until_they_are_to_be_made_only_those_on_disk_are_read() {
        let dir = std::env::temp_dir().join(format!("tomada-there-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut small = Small::default();
        small.want([piece("a", 0)], HashMap::new(), false);
        assert!(!small.started && !small.begun("a", 0), "without a folder there is nothing to read");
        small.keep_in(&dir);
        let shelf = small.shelf.clone().unwrap();
        for n in [0, 2] {
            shelf.write(&piece("a", n * PIECE), &vec![vec![1u8; 100].into(); PIECE as usize]).unwrap();
        }
        let idle = |small: &Small| small.desk.look().making.is_empty() && small.desk.look().todo.is_empty();
        small.want([0, 1, 2].map(|n| piece("a", n * PIECE)), HashMap::new(), false);
        until(|| small.whole("a", 2 * PIECE, 3 * PIECE - 1) && idle(&small));
        assert!(small.whole("a", 0, PIECE - 1) && small.held().0 == 2 * PIECE as usize);
        assert!(!small.begun("a", PIECE) && small.coming("a", PIECE), "that one is still to be made");
        // Its file is not there: that it was tried is all there is to see.
        small.want([piece("a", PIECE)], HashMap::new(), true);
        until(|| small.begun("a", PIECE) && idle(&small));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Held, nothing is begun; let go, it is tried. What is on disk comes all the same, and a halt ends the wait.
    #[test]
    fn making_stands_still_while_somebody_waits() {
        let dir = std::env::temp_dir().join(format!("tomada-held-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut small = Small::default();
        small.keep_in(&dir);
        small.shelf.clone().unwrap().write(&piece("a", 0), &vec![vec![1u8; 100].into(); PIECE as usize]).unwrap();
        small.hold(true);
        small.want([piece("a", 0), piece("a", 4 * PIECE)], HashMap::new(), true);
        until(|| small.whole("a", 0, PIECE - 1) && small.begun("a", 4 * PIECE));
        std::thread::sleep(Duration::from_millis(50));
        let making = |small: &Small| small.desk.look().making.len();
        assert_eq!(making(&small), 1, "it waits");
        small.hold(false);
        until(|| making(&small) == 0);
        small.hold(true);
        small.want([piece("b", 0)], HashMap::new(), true);
        until(|| making(&small) == 1);
        small.halt();
        until(|| making(&small) == 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// With room for two and a half: the nearest are whole, and nothing is made again and again.
    #[test]
    fn with_little_room_the_nearest_pieces_are_whole() {
        let dir = std::env::temp_dir().join(format!("tomada-room-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let shelf = Shelf { dir: dir.join("copies"), most: 1 << 20 };
        let all: Vec<i64> = (0..8).map(|n| n * PIECE).collect();
        for first in &all {
            shelf.write(&piece("a", *first), &vec![vec![1u8; 100].into(); PIECE as usize]).unwrap();
        }
        let mut small = Small::default();
        small.keep_in(&shelf.dir);
        small.limit(250 * PIECE as usize);
        let near = |at: i64| all.iter().map(|first| (("a".to_string(), *first), (first - at).abs())).collect::<HashMap<_, _>>();
        let mut want = |at: i64| {
            let mut next: Vec<i64> = all.iter().copied().filter(|first| !small.begun("a", *first)).collect();
            next.sort_by_key(|first| (first - at).abs());
            small.want(next.into_iter().map(|first| piece("a", first)), near(at), true);
            let whole = |n: i64| small.whole("a", n * PIECE, (n + 1) * PIECE - 1);
            until(|| whole(at / PIECE) && small.desk.look().making.is_empty() && small.desk.look().todo.is_empty());
            assert!(small.held().1 <= 251 * PIECE as usize);
            (0..8).filter(|n| whole(*n)).collect::<Vec<_>>()
        };
        assert_eq!(want(0), [0, 1]);
        assert_eq!(want(0), [0, 1]);
        let further = want(5 * PIECE);
        assert!(further.contains(&5) && further.len() == 2, "{further:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_that_was_replaced_is_not_the_same() {
        let file = std::env::temp_dir().join(format!("tomada-same-{}.mp4", std::process::id()));
        std::fs::write(&file, "one").unwrap();
        let about = std::fs::metadata(&file).unwrap();
        let mut piece = Piece { file: file.clone(), stamp: Some((about.len(), about.modified().unwrap())), ..piece("a", 0) };
        assert!(piece.same());
        std::fs::write(&file, "another").unwrap();
        assert!(!piece.same());
        std::fs::remove_file(&file).unwrap();
        assert!(!piece.same());
        piece.stamp = None;
        assert!(!piece.same());
    }

    #[test]
    fn what_is_no_jpeg_is_no_picture() {
        assert!(picture(b"").is_none() && picture(&[0xff, 0xd8, 0xff, 0xd9]).is_none());
    }
}
