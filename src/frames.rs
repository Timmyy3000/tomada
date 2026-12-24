//! Source frames kept in memory once decoded, so that drawing a frame again
//! after an edit decodes nothing. They are found by the content hash of
//! their media and their index, which is all that decides their pixels: an
//! edit, a move or another project never makes one wrong.

use std::collections::HashMap;
use std::sync::Arc;

use crate::image::Rgba;

/// The most the kept frames take together: some 15 frames of 1080p, or
/// hundreds of small pictures.
pub const MOST_BYTES: usize = 128 << 20;

pub struct Frames {
    most: usize,
    /// One is kept however large it is.
    one: bool,
    bytes: usize,
    /// Counts uses, to tell the frame used longest ago.
    clock: u64,
    kept: HashMap<(String, i64), (Arc<Rgba>, u64)>,
}

impl Default for Frames {
    fn default() -> Frames {
        Frames::new(MOST_BYTES)
    }
}

impl Frames {
    pub fn new(most: usize) -> Frames {
        Frames { most, one: false, bytes: 0, clock: 0, kept: HashMap::new() }
    }

    /// The one put last stays, also when it is larger than the limit by itself.
    pub fn with_one(mut self) -> Frames {
        self.one = true;
        self
    }

    /// The most bytes it keeps.
    pub fn most(&self) -> usize {
        self.most
    }

    /// Keep at most so many bytes from the next frame on.
    pub fn limit(&mut self, most: usize) {
        self.most = most;
    }

    pub fn get(&mut self, media: &str, frame: i64) -> Option<Arc<Rgba>> {
        self.clock += 1;
        let (picture, used) = self.kept.get_mut(&(media.to_string(), frame))?;
        *used = self.clock;
        Some(picture.clone())
    }

    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    /// The last one kept of `media` that is not after `frame`, or the first after it: of its frames `first ..= last`.
    pub fn nearest(&self, media: &str, frame: i64, (first, last): (i64, i64)) -> Option<Arc<Rgba>> {
        let of = self.kept.iter().filter(|((m, f), _)| m == media && (first..=last).contains(f));
        of.min_by_key(|((_, f), _)| (*f > frame, f.abs_diff(frame))).map(|(_, (picture, _))| picture.clone())
    }

    /// Keep a frame, letting go of those used longest ago to stay within the
    /// limit. One larger than the limit is not kept.
    pub fn put(&mut self, media: &str, frame: i64, picture: &Arc<Rgba>) {
        let size = picture.data.len();
        if size > self.most && !self.one {
            return;
        }
        self.clock += 1;
        if let Some((old, _)) = self.kept.insert((media.to_string(), frame), (picture.clone(), self.clock)) {
            self.bytes -= old.data.len();
        }
        self.bytes += size;
        while self.bytes > self.most && !(self.one && self.kept.len() == 1) {
            let Some(oldest) = self.kept.iter().min_by_key(|(_, (_, used))| *used).map(|(key, _)| key.clone()) else { break };
            self.bytes -= self.kept.remove(&oldest).map_or(0, |(p, _)| p.data.len());
        }
    }

    /// Let go of every frame of this media, whatever is said of it after its hash.
    pub fn forget(&mut self, media: &str) {
        self.kept.retain(|(m, _), _| !m.starts_with(media));
        self.bytes = self.kept.values().map(|(picture, _)| picture.data.len()).sum();
    }

    /// Let go of every frame.
    pub fn clear(&mut self) {
        (self.bytes, self.kept) = (0, HashMap::new());
    }

    /// Turn every frame into its negative. For tests.
    pub(crate) fn spoil(&mut self) {
        for (picture, _) in self.kept.values_mut() {
            Arc::make_mut(&mut Arc::make_mut(picture).data).iter_mut().for_each(|v| *v = !*v);
        }
    }

    /// Bytes and frames held now.
    pub fn held(&self) -> (usize, usize) {
        (self.bytes, self.kept.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_used_longest_ago_goes_first() {
        let picture = |side: u32| Arc::new(Rgba { width: side, height: side, data: Arc::new(vec![0; (side * side * 4) as usize]) });
        let mut frames = Frames::new(3 * 400);
        for frame in 0..3 {
            frames.put("a", frame, &picture(10));
        }
        assert_eq!(frames.held(), (1200, 3));
        assert!(frames.get("a", 0).is_some());
        frames.put("b", 0, &picture(10));
        assert!(frames.get("a", 1).is_none() && frames.get("a", 0).is_some() && frames.get("b", 0).is_some());
        frames.put("b", 0, &picture(10));
        assert_eq!(frames.held(), (1200, 3), "the same frame again is one frame");
        frames.put("large", 0, &picture(40));
        assert!(frames.get("large", 0).is_none());
        assert_eq!(frames.held(), (1200, 3), "one too large for the memory pushes nothing out");
    }
}
