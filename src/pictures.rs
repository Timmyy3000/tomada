//! The pictures of clips that hold still, kept in memory at the sizes they
//! are drawn at, with room of their own: footage does not push them out. For a
//! live preview those that come next are read ahead, on a thread beside it.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use crate::contract::{Result, VideoInfo};
use crate::frames::Frames;
use crate::image::Rgba;
use crate::still;

/// The most they take together, but for one that is larger than that by itself.
pub const MOST_BYTES: usize = 128 << 20;

/// A picture at the size a frame needs it.
#[derive(Clone, Debug)]
pub struct Wanted {
    pub media: String,
    pub file: PathBuf,
    pub video: VideoInfo,
    pub size: (u32, u32),
}

impl Wanted {
    /// Each size is a picture of its own.
    fn name(&self) -> String {
        format!("{} {}x{}", self.media, self.size.0, self.size.1)
    }

    fn bytes(&self) -> usize {
        self.size.0 as usize * self.size.1 as usize * 4
    }
}

struct Kept {
    frames: Frames,
    most: usize,
    /// To be read ahead, the soonest first.
    todo: VecDeque<Wanted>,
    /// What is being read ahead now.
    reading: Option<String>,
    /// Its file was found changed meanwhile: what comes of it is not kept.
    void: bool,
    /// The thread that reads ahead is there.
    running: bool,
    /// How many files were read. For tests.
    read: usize,
}

type Shared = Arc<(Mutex<Kept>, Condvar)>;

pub struct Pictures(Shared);

impl Default for Pictures {
    fn default() -> Pictures {
        let frames = Frames::new(MOST_BYTES).with_one();
        Pictures(Arc::new((Mutex::new(Kept { frames, most: MOST_BYTES, todo: VecDeque::new(), reading: None, void: false, running: false, read: 0 }), Condvar::new())))
    }
}

fn held(shared: &Shared) -> MutexGuard<'_, Kept> {
    shared.0.lock().unwrap_or_else(|e| e.into_inner())
}

impl Pictures {
    pub fn limit(&self, most: usize) {
        let mut kept = held(&self.0);
        kept.most = most;
        kept.frames.limit(most);
    }

    pub fn has(&self, wanted: &Wanted) -> bool {
        held(&self.0).frames.get(&wanted.name(), 0).is_some()
    }

    /// The picture: kept, or read now. One that is being read ahead is waited for.
    pub fn get(&self, wanted: &Wanted) -> Result<Arc<Rgba>> {
        let name = wanted.name();
        let mut kept = held(&self.0);
        loop {
            if let Some(made) = kept.frames.get(&name, 0) {
                return Ok(made);
            }
            if kept.reading.as_ref() != Some(&name) {
                break;
            }
            kept = self.0 .1.wait(kept).unwrap_or_else(|e| e.into_inner());
        }
        kept.read += 1;
        drop(kept);
        let made = Arc::new(still::read(&wanted.file, &wanted.video, wanted.size)?);
        held(&self.0).frames.put(&name, 0, &made);
        Ok(made)
    }

    /// Read these ahead, in this order and no others, as far as there is room
    /// for all of them. One that cannot be read is left for the frame that needs it to report.
    pub fn want(&self, wanted: Vec<Wanted>) {
        let mut kept = held(&self.0);
        let mut room = kept.most;
        kept.todo = wanted
            .into_iter()
            .take_while(|w| {
                let fits = w.bytes() <= room;
                room = room.saturating_sub(w.bytes());
                fits
            })
            .collect();
        if kept.running || kept.todo.is_empty() {
            return;
        }
        kept.running = true;
        drop(kept);
        let shared = self.0.clone();
        std::thread::spawn(move || loop {
            let next = {
                let mut kept = held(&shared);
                // Those kept already are used again, so that none of them makes room for another.
                let next = std::iter::from_fn(|| kept.todo.pop_front().map(|w| (kept.frames.get(&w.name(), 0).is_some(), w))).find(|(there, _)| !there);
                kept.reading = next.as_ref().map(|(_, w)| w.name());
                kept.running = next.is_some();
                kept.read += next.is_some() as usize;
                next
            };
            let Some((_, wanted)) = next else { return };
            let made = still::read(&wanted.file, &wanted.video, wanted.size);
            let mut kept = held(&shared);
            let void = std::mem::take(&mut kept.void);
            if let (Ok(made), false) = (made, void) {
                kept.frames.put(&wanted.name(), 0, &Arc::new(made));
            }
            kept.reading = None;
            drop(kept);
            shared.1.notify_all();
        });
    }

    /// Let go of this media at every size, also of what is being read of it.
    pub fn forget(&self, media: &str) {
        let mut kept = held(&self.0);
        kept.todo.retain(|w| w.media != media);
        kept.void |= kept.reading.as_ref().is_some_and(|name| name.starts_with(media));
        kept.frames.forget(media);
    }

    /// Let go of all of them, and read none ahead.
    pub fn clear(&self) {
        let mut kept = held(&self.0);
        kept.todo.clear();
        kept.frames.clear();
    }

    /// Bytes and pictures held now, and how many files were read. For tests.
    pub fn held(&self) -> (usize, usize, usize) {
        let kept = held(&self.0);
        let (bytes, count) = kept.frames.held();
        (bytes, count, kept.read)
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        held(&self.0).todo.clear();
    }
}
