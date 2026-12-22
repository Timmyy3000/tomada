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
    /// Counts the times that what is wanted ended, with a piece half done.
    halts: u64,
    closed: bool,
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
    pub fn want(&mut self, pieces: impl IntoIterator<Item = Piece>) {
        {
            let mut kept = self.desk.look();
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
        let mut kept = self.desk.look();
        kept.todo.clear();
        kept.halts += 1;
    }

    /// The copy of a source frame, if it is there.
    pub fn get(&self, media: &str, frame: i64) -> Option<Rgba> {
        let jpeg = self.desk.look().frames.get(&(media.to_string(), frame))?.clone();
        picture(&jpeg)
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
    (data.len() == width as usize * height as usize * 4).then_some(Rgba { width, height, data })
}

fn work(desk: &Desk) {
    loop {
        let (piece, halts) = {
            let mut kept = desk.look();
            loop {
                if kept.closed {
                    return;
                }
                if kept.bytes >= MOST_BYTES {
                    kept.todo.clear();
                }
                match kept.todo.pop_front() {
                    Some(piece) => {
                        kept.begun.insert((piece.media.clone(), piece.first));
                        break (piece, kept.halts);
                    }
                    None => kept = desk.rung.wait(kept).unwrap_or_else(|e| e.into_inner()),
                }
            }
        };
        let Ok(jpegs) = Jpegs::open(&piece.file, size(piece.width, piece.height), piece.height, piece.first, piece.last, piece.seek.as_ref(), piece.matrix.as_deref()) else { continue };
        for (frame, jpeg) in (piece.first..=piece.last).zip(jpegs) {
            let mut kept = desk.look();
            if kept.closed || kept.bytes >= MOST_BYTES {
                break;
            }
            if kept.halts != halts {
                // Stopped half-way: from the start again when it is wanted again.
                kept.begun.remove(&(piece.media.clone(), piece.first));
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
    fn what_is_no_jpeg_is_no_picture() {
        assert!(picture(b"").is_none() && picture(&[0xff, 0xd8, 0xff, 0xd9]).is_none());
    }
}
