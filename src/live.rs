//! The live preview's channel: frames handed to the app's page as they are
//! drawn, with no file between. Here are the block a frame travels in, the
//! ring of them in memory shared with the page, and the lines the two sides
//! say to each other. The page's half is `desktop/src/live/frames.ts`; both
//! are described in `docs/live-preview.md`.

pub mod allot;
pub mod budget;
mod serve;

pub use serve::serve;

use std::path::PathBuf;
use std::sync::atomic::{fence, AtomicI32, Ordering};

use serde::{Deserialize, Serialize};

use crate::{Code, Error, Result, Time};

/// The first four bytes of the ring, and of every frame in a stream: "TMLV".
pub const MAGIC: i32 = i32::from_le_bytes(*b"TMLV");
pub const VERSION: i32 = 1;
/// Bytes before the first slot, and before the pixels of each.
pub const HEAD: usize = 64;
/// The most memory the frames that wait for the page may take: 64 MiB.
pub const MOST_BYTES: usize = 64 << 20;
const MOST_SLOTS: usize = 8;
/// One on the screen, one being written and one between.
const LEAST_SLOTS: usize = 3;
/// Where in the ring's head the page writes the frame its clock is at.
const AT: usize = 6;

/// How a ring is divided for frames of at most some size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub slots: usize,
    /// From one slot to the next: its head and the largest frame.
    pub slot_bytes: usize,
    /// The whole ring.
    pub bytes: usize,
}

/// The ring for frames up to `width` x `height`: as many slots as the limit
/// allows, eight at the most. None when not even three fit.
pub fn layout(width: u32, height: u32) -> Option<Layout> {
    let pixels = (width as usize).checked_mul(height as usize)?.checked_mul(4).filter(|n| *n > 0)?;
    let slot_bytes = pixels.checked_next_multiple_of(HEAD)?.checked_add(HEAD)?;
    let slots = ((MOST_BYTES - HEAD) / slot_bytes).min(MOST_SLOTS);
    (slots >= LEAST_SLOTS).then_some(Layout { slots, slot_bytes, bytes: HEAD + slots * slot_bytes })
}

/// What a frame says of itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Head {
    /// The number of the request it answers.
    pub request: i32,
    /// Its number in the film.
    pub frame: i32,
    /// The revision of the project it was drawn from.
    pub revision: i32,
    pub width: u32,
    pub height: u32,
    /// 1: sharp. More: a first look at the same frame, softer or smaller; the sharp one follows.
    pub part: i32,
    /// When it was ready, in milliseconds since 1970.
    pub ready: f64,
    /// When the engine heard of the request, likewise.
    pub heard: f64,
}

impl Head {
    fn pixels(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }

    /// The 64 bytes before its pixels. They start with its mark: in a ring
    /// the count that is odd while it is written, in a stream [`MAGIC`].
    pub fn bytes(&self, mark: i32) -> [u8; HEAD] {
        let mut out = [0; HEAD];
        for (i, v) in [mark, self.request, self.frame, self.revision, self.width as i32, self.height as i32, self.part].into_iter().enumerate() {
            out[i * 4..][..4].copy_from_slice(&v.to_le_bytes());
        }
        out[32..40].copy_from_slice(&self.ready.to_le_bytes());
        out[40..48].copy_from_slice(&self.heard.to_le_bytes());
        out
    }
}

/// The engine's end of a ring. The page only reads the slots; the one thing
/// it writes is the frame its clock is at.
pub struct Ring {
    base: *mut u8,
    layout: Layout,
    /// When each slot was last written, counted in frames. Zero: never.
    written: Vec<(u64, i32, i32)>,
    count: u64,
}

// SAFETY: the memory is reached through this one value, and by the page only as `docs/live-preview.md` says.
unsafe impl Send for Ring {}

impl Ring {
    /// Lay a ring for frames up to `width` x `height` into memory.
    ///
    /// # Safety
    /// `base` is aligned to 8 bytes, and `bytes` bytes from it can be read
    /// and written for as long as the ring lives.
    pub unsafe fn new(base: *mut u8, bytes: usize, width: u32, height: u32) -> Result<Ring> {
        let refuse = |why: String| Error::new(Code::InvalidRequest, why);
        let layout = layout(width, height).ok_or_else(|| refuse(format!("frames of {width}x{height} are too large for a live preview")))?;
        if base.is_null() || bytes < layout.bytes {
            return Err(refuse(format!("a live preview of {width}x{height} needs {} bytes of shared memory, and {bytes} were given", layout.bytes)));
        }
        let ring = Ring { base, written: vec![(0, 0, 0); layout.slots], layout, count: 0 };
        for slot in 0..layout.slots {
            ring.int(HEAD + slot * layout.slot_bytes).store(0, Ordering::SeqCst);
        }
        for (i, v) in [VERSION, layout.slots as i32, layout.slot_bytes as i32, width as i32, height as i32].into_iter().enumerate() {
            ring.int((i + 1) * 4).store(v, Ordering::SeqCst);
        }
        // Last: a page that sees it sees the rest.
        ring.int(0).store(MAGIC, Ordering::SeqCst);
        Ok(ring)
    }

    fn int(&self, at: usize) -> &AtomicI32 {
        debug_assert!(at % 4 == 0 && at + 4 <= self.layout.bytes);
        // SAFETY: inside the memory `new` was given, and aligned.
        unsafe { &*(self.base.add(at) as *const AtomicI32) }
    }

    /// The frame the page's clock is at. Frames before it are too late.
    pub fn at(&self) -> i32 {
        self.int(AT * 4).load(Ordering::SeqCst)
    }

    /// The clock went back: every frame written may be written over, for those still to come are others now.
    pub fn restart(&mut self) {
        self.written.iter_mut().for_each(|(count, ..)| *count = 0);
    }

    /// Write a frame where none is waiting to be shown: over one of another
    /// request, or one the clock has passed, the oldest first. False when
    /// every slot holds a frame still to come.
    pub fn put(&mut self, head: &Head, pixels: &[u8]) -> Result<bool> {
        if pixels.len() != head.pixels() || HEAD + pixels.len() > self.layout.slot_bytes {
            return Err(Error::new(Code::Render, format!("a live frame of {}x{} does not fit its place", head.width, head.height)));
        }
        let at = self.at();
        let free = |(count, request, frame): &(u64, i32, i32)| *count == 0 || *request != head.request || *frame < at;
        let Some(slot) = (0..self.layout.slots).filter(|s| free(&self.written[*s])).min_by_key(|s| self.written[*s].0) else {
            return Ok(false);
        };
        let from = HEAD + slot * self.layout.slot_bytes;
        let mark = self.int(from);
        let writing = mark.load(Ordering::SeqCst) | 1;
        mark.store(writing, Ordering::SeqCst);
        fence(Ordering::SeqCst);
        // SAFETY: the slot is inside the memory, and was measured above.
        unsafe {
            std::ptr::copy_nonoverlapping(head.bytes(0)[4..].as_ptr(), self.base.add(from + 4), HEAD - 4);
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), self.base.add(from + HEAD), pixels.len());
        }
        fence(Ordering::SeqCst);
        // Even again, and never zero, which says that nothing was written.
        mark.store(writing.checked_add(1).unwrap_or(2), Ordering::SeqCst);
        self.count += 1;
        self.written[slot] = (self.count, head.request, head.frame);
        Ok(true)
    }
}

/// What the app says to a live engine, one JSON object to a line. Ids go up;
/// only the newest `show`, `play` or `rest` counts.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Ask {
    /// Open a project, for frames up to a size. Answered with `opened`, or `failed`, unless a newer one came first. With `root`, in that folder from now on.
    /// With `sequence`, that scene of the film alone, by its own clock.
    Open { id: i32, project: String, #[serde(default)] sequence: Option<String>, width: u32, height: u32, #[serde(default)] shared: Option<Shared>, #[serde(default)] root: Option<PathBuf> },
    /// One frame, sharp as soon as it can be; a smaller one may come before. That one is drawn at `quality`, a part
    /// of the width and height from 0.1 to 1.
    Show { id: i32, frame: i32, revision: i64, width: u32, height: u32, #[serde(default = "whole")] quality: f64 },
    /// Frames from here on, each once, until something else is asked, all of them at `quality`.
    Play { id: i32, frame: i32, revision: i64, width: u32, height: u32, #[serde(default = "whole")] quality: f64 },
    /// Where the page's clock is. Only for a stream: a ring holds it itself.
    At { frame: i32 },
    /// Nothing is watched: let go of the clips and of the card's memory.
    Rest { id: i32 },
    /// The project is left: let go of everything that is its own. The card stays ready for the next.
    Close { id: i32 },
}

fn whole() -> f64 {
    1.0
}

/// Memory the app made and gave this process access to.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct Shared {
    /// The handle of its file mapping, as this process knows it.
    pub handle: u64,
    pub bytes: u64,
}

/// What a live engine answers, one JSON object to a line, each with the id it answers.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Say {
    Opened { frames: i64, frame_rate: Time, #[serde(skip_serializing_if = "Option::is_none")] stream: Option<String> },
    /// The film's last frame was handed over.
    Ended {},
    /// The project was left, and nothing of it is held any more.
    Closed {},
    /// This request gives no more frames. The last right picture stays.
    Failed { code: Code, message: String },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Answer {
    pub id: i32,
    #[serde(flatten)]
    pub say: Say,
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD_540: Head = Head { request: 7, frame: 120, revision: 41, width: 960, height: 540, part: 2, ready: 1.5, heard: 2.5 };

    /// The page's test reads these same bytes.
    #[test]
    fn a_frames_head_is_laid_out_as_the_page_reads_it() {
        let hex: String = HEAD_540.bytes(2).iter().map(|b| format!("{b:02x}")).collect();
        let said = "02000000070000007800000029000000c00300001c0200000200000000000000000000000000f83f";
        assert_eq!(hex, format!("{said}{}{}", "0000000000000440", "0".repeat(32)));
        assert_eq!(&HEAD_540.bytes(MAGIC)[..4], b"TMLV");
    }

    #[test]
    fn a_ring_takes_as_many_slots_as_its_limit_allows() {
        assert_eq!(layout(2560, 1440), Some(Layout { slots: 4, slot_bytes: 14_745_664, bytes: 58_982_720 }));
        assert_eq!(layout(1280, 720), Some(Layout { slots: 8, slot_bytes: 3_686_464, bytes: 29_491_776 }));
        assert_eq!(layout(5, 3), Some(Layout { slots: 8, slot_bytes: 128, bytes: 1088 }));
        for (w, h) in [(3840, 2160), (0, 100), (u32::MAX, u32::MAX)] {
            assert_eq!(layout(w, h), None, "{w}x{h}");
        }
        for w in (16..3000).step_by(37) {
            if let Some(l) = layout(w, w * 9 / 16) {
                assert!(l.bytes <= MOST_BYTES && l.slot_bytes % HEAD == 0 && (3..=8).contains(&l.slots), "{w}: {l:?}");
            }
        }
    }

    fn ring(memory: &mut [u64]) -> Ring {
        // SAFETY: the memory is aligned, and outlives the ring in each test.
        unsafe { Ring::new(memory.as_mut_ptr() as *mut u8, memory.len() * 8, 4, 4).unwrap() }
    }

    fn head(request: i32, frame: i32) -> Head {
        Head { request, frame, revision: 1, width: 4, height: 4, part: 1, ready: 0.0, heard: 0.0 }
    }

    /// The frames of a request in the ring, each checked to be whole.
    fn held(ring: &Ring, request: i32) -> Vec<i32> {
        let mut out = Vec::new();
        for slot in 0..ring.layout.slots {
            let from = HEAD + slot * ring.layout.slot_bytes;
            let int = |i: usize| ring.int(from + i * 4).load(Ordering::SeqCst);
            if int(0) != 0 && int(1) == request {
                assert_eq!(int(0) % 2, 0);
                // SAFETY: inside the ring, which nothing writes now.
                let pixels = unsafe { std::slice::from_raw_parts(ring.base.add(from + HEAD), 64) };
                assert!(pixels.iter().all(|p| *p == int(2) as u8), "frame {} has its own pixels", int(2));
                out.push(int(2));
            }
        }
        out.sort();
        out
    }

    #[test]
    fn a_frame_still_to_come_is_never_written_over() {
        let mut memory = vec![0u64; layout(4, 4).unwrap().bytes / 8];
        let mut ring = ring(&mut memory);
        for k in 0..8 {
            assert!(ring.put(&head(1, k), &[k as u8; 64]).unwrap());
        }
        assert!(!ring.put(&head(1, 8), &[8; 64]).unwrap(), "all eight are still to come");
        // The clock is at the third: the two before it are past, the third is on the screen.
        ring.int(AT * 4).store(2, Ordering::SeqCst);
        assert!(ring.put(&head(1, 8), &[8; 64]).unwrap() && ring.put(&head(1, 9), &[9; 64]).unwrap());
        assert!(!ring.put(&head(1, 10), &[10; 64]).unwrap());
        assert_eq!(held(&ring, 1), [2, 3, 4, 5, 6, 7, 8, 9]);
        // A new request takes the place of the old one's, oldest first.
        assert!(ring.put(&head(2, 50), &[50; 64]).unwrap());
        assert_eq!((held(&ring, 1), held(&ring, 2)), (vec![3, 4, 5, 6, 7, 8, 9], vec![50]));
        // The clock goes back: what was to come is no longer in the way.
        for k in 51..58 {
            assert!(ring.put(&head(2, k), &[k as u8; 64]).unwrap());
        }
        assert!(!ring.put(&head(2, 10), &[10; 64]).unwrap());
        ring.restart();
        assert!(ring.put(&head(2, 10), &[10; 64]).unwrap() && held(&ring, 2).contains(&10));
    }

    #[test]
    fn what_does_not_fit_is_refused() {
        let mut memory = vec![0u64; layout(4, 4).unwrap().bytes / 8];
        let (at, bytes) = (memory.as_mut_ptr() as *mut u8, memory.len() * 8);
        // SAFETY: refused before anything is written.
        assert!(unsafe { Ring::new(at, bytes - 1, 4, 4) }.is_err());
        assert!(unsafe { Ring::new(at, bytes, 3840, 2160) }.is_err());
        let mut ring = ring(&mut memory);
        assert!(ring.put(&head(1, 0), &[0; 60]).is_err(), "fewer pixels than its head says");
        assert!(ring.put(&Head { width: 8, height: 4, ..head(1, 0) }, &[0; 128]).is_err(), "larger than a slot");
        assert!(held(&ring, 1).is_empty());
    }

    #[test]
    fn the_two_sides_speak_in_lines() {
        let ask = |s: &str| serde_json::from_str::<Ask>(s).unwrap();
        assert_eq!(
            ask(r#"{"do":"open","id":1,"project":"film.toma","width":1280,"height":720,"shared":{"handle":812,"bytes":29491776}}"#),
            Ask::Open { id: 1, project: "film.toma".into(), sequence: None, width: 1280, height: 720, shared: Some(Shared { handle: 812, bytes: 29_491_776 }), root: None }
        );
        assert_eq!(ask(r#"{"do":"play","id":2,"frame":120,"revision":41,"width":960,"height":540}"#), Ask::Play { id: 2, frame: 120, revision: 41, width: 960, height: 540, quality: 1.0 });
        assert_eq!(ask(r#"{"do":"at","frame":130}"#), Ask::At { frame: 130 });
        assert_eq!(ask(r#"{"do":"rest","id":3}"#), Ask::Rest { id: 3 });
        assert_eq!(ask(r#"{"do":"close","id":4}"#), Ask::Close { id: 4 });
        let say = |id, say| serde_json::to_string(&Answer { id, say }).unwrap();
        assert_eq!(say(1, Say::Opened { frames: 2196, frame_rate: Time::int(30), stream: None }), r#"{"id":1,"opened":{"frames":2196,"frame_rate":"30"}}"#);
        assert_eq!(say(2, Say::Ended {}), r#"{"id":2,"ended":{}}"#);
        assert_eq!(say(2, Say::Failed { code: Code::GpuLost, message: "m".into() }), r#"{"id":2,"failed":{"code":"gpu_lost","message":"m"}}"#);
    }
}
