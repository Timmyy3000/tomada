//! What the models made of the frames, kept for the next question about the
//! same ones: a cutout is often corrected at once.

use std::collections::{HashMap, VecDeque};

use super::grid::Rect;
use crate::contract::{Code, Error, Result};

/// The part of the picture edges are drawn in, and at what size.
type Drawn = (Rect, (usize, usize));

/// Answers by source frame, of one video at a time. `S` is what the person
/// model made of a frame.
pub struct Kept<S> {
    /// Key frames kept, and frames of edges.
    most: (usize, usize),
    video: String,
    seen: HashMap<i64, (S, Vec<f32>)>,
    /// Key frames to go on to, and whether each has yet to be answered.
    coming: VecDeque<(i64, bool)>,
    now: i64,
    drawn: Option<Drawn>,
    /// To 255, as they are used.
    outlines: HashMap<i64, Vec<u8>>,
}

impl<S> Kept<S> {
    pub fn new(seen: usize, outlines: usize) -> Kept<S> {
        Kept {
            most: (seen, outlines),
            video: String::new(),
            seen: HashMap::new(),
            coming: VecDeque::new(),
            now: 0,
            drawn: None,
            outlines: HashMap::new(),
        }
    }

    /// Frames `first ..= last` of `video` come next: let go of all others.
    pub fn begin(&mut self, video: &str, first: i64, last: i64) {
        if self.video != video {
            self.seen.clear();
            self.outlines.clear();
            self.drawn = None;
            self.video = video.to_string();
        }
        self.seen.retain(|at, _| (first..=last).contains(at));
        self.outlines.retain(|at, _| (first..=last).contains(at));
    }

    /// Key frame `at` will be gone on to. True when it has to be looked at.
    pub fn next(&mut self, at: i64) -> bool {
        let new = !self.seen.contains_key(&at);
        self.coming.push_back((at, new));
        new
    }

    /// Go on to the next key frame: its small picture's answer. `answer`
    /// waits for both when it was looked at anew.
    pub fn go_on(&mut self, answer: impl FnOnce() -> Result<(S, Vec<f32>)>) -> Result<Vec<f32>> {
        let gone = || Error::new(Code::Render, "finding people: no frame was given");
        let (at, new) = self.coming.pop_front().ok_or_else(gone)?;
        if new {
            // The one before is let go of unless there is room to keep it.
            if self.seen.len() > self.most.0 && !self.coming.iter().any(|c| c.0 == self.now) {
                self.seen.remove(&self.now);
            }
            self.seen.insert(at, answer()?);
        }
        self.now = at;
        Ok(self.seen.get(&at).ok_or_else(gone)?.1.clone())
    }

    /// What the person model made of the key frame gone on to last.
    pub fn now(&self) -> Option<&S> {
        self.seen.get(&self.now).map(|s| &s.0)
    }

    /// The edges of frame `at`, when they were drawn in this part and size.
    pub fn outline(&mut self, at: i64, drawn: Drawn) -> Option<Vec<f32>> {
        if self.drawn != Some(drawn) {
            self.outlines.clear();
            self.drawn = Some(drawn);
        }
        self.outlines.get(&at).map(|o| o.iter().map(|v| *v as f32 / 255.0).collect())
    }

    /// Keep the edges of frame `at`, and give them as they are kept: the
    /// first matte and a later one are made of the same numbers.
    pub fn keep_outline(&mut self, at: i64, edges: &[f32]) -> Vec<f32> {
        let kept: Vec<u8> = edges.iter().map(|v| (v * 255.0 + 0.5) as u8).collect();
        let given = kept.iter().map(|v| *v as f32 / 255.0).collect();
        if self.outlines.len() < self.most.1 {
            self.outlines.insert(at, kept);
        }
        given
    }

    /// Where edges were last drawn, when any of them are kept.
    pub fn drawn(&self) -> Option<Drawn> {
        self.drawn.filter(|_| !self.outlines.is_empty())
    }
}
