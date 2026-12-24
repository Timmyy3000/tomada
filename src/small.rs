//! Small copies of footage, kept in memory for a live preview. To show a new
//! place in a large file a decoder has to be started and the frame found,
//! which takes FFmpeg over a tenth of a second. A small copy of that very
//! frame is there at once, and the sharp one follows.
//!
//! They are made beside everything else, below normal priority, the ones
//! nearest the playhead first. Nothing of them reaches the disk, and nothing
//! but the first look at a new place of a live preview is drawn from them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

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
            let desk = self.desk.clone();
            // Without a thread there are no copies, and every place is waited for as before.
            self.started = std::thread::Builder::new().name("tomada-small-copies".into()).spawn(move || work(&desk)).is_ok();
        }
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

fn work(desk: &Desk) {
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
        let Ok(jpegs) = Jpegs::open(&piece.file, size(piece.width, piece.height), piece.height, piece.first, piece.last, piece.seek.as_ref(), piece.matrix.as_deref()) else { continue };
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
            if let Some(old) = kept.frames.insert((piece.media.clone(), frame), jpeg.into()) {
                kept.bytes -= old.len();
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
    fn what_is_no_jpeg_is_no_picture() {
        assert!(picture(b"").is_none() && picture(&[0xff, 0xd8, 0xff, 0xd9]).is_none());
    }
}
