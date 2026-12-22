//! Frames for the live preview: drawn as a preview is, at the viewer's size,
//! and handed over as pixels. Nothing of them reaches the disk.

use super::*;

/// How far ahead of the playhead clips are opened, in seconds.
const AHEAD_SECONDS: i64 = 2;

/// A revision of a project, read for one request of a live preview.
pub struct Film {
    conn: Connection,
    state: State,
    library: Library,
    pub frames: i64,
    pub frame_rate: Time,
}

impl Workspace {
    /// Keep the decoders of a live preview until it rests, and more of them
    /// than between single calls.
    pub fn watch_live(&mut self) {
        self.warm.live = true;
    }

    /// Read a revision of a project, the head without one.
    pub fn live_film(&mut self, project: &str, revision: Option<i64>) -> Result<Film> {
        let conn = self.open(project)?;
        let (_, state, _) = store::replay(&conn, revision)?;
        let frame_rate = timeline::of(&state)?.frame_rate;
        let frames = timeline::frames(&state)?;
        let library = self.library(&conn)?;
        Ok(Film { conn, state, library, frames, frame_rate })
    }

    /// One frame as RGBA, `view` pixels large: what [`Workspace::render_frame_pixels`] draws, made smaller on the card.
    pub fn live_frame(&mut self, film: &Film, frame: i64, view: (u32, u32)) -> Result<Arc<Vec<u8>>> {
        if !(0..film.frames).contains(&frame) {
            return Err(Error::new(Code::InvalidRequest, format!("frame {frame} is outside the timeline, which has frames 0 .. {}", film.frames)));
        }
        let mut out = None;
        self.view = Some(view);
        let done = self.frames(&film.conn, &film.state, &film.library, frame, frame + 1, false, |_, pixels| {
            out = Some(pixels.clone());
            Ok(())
        });
        self.view = None;
        done?;
        out.ok_or_else(|| Error::new(Code::Render, "the frame was not rendered"))
    }

    /// Every clip that shows in frames `first .. end`, and the matte it reads,
    /// with the source frame it shows first there: the soonest first.
    fn live_shown(&mut self, film: &Film, first: i64, end: i64) -> Result<Vec<(Source, i64)>> {
        let tl = timeline::of(&film.state)?;
        let (mut seen, mut folders, mut shown) = (HashSet::new(), HashMap::new(), Vec::new());
        if first >= end {
            return Ok(shown);
        }
        for (clip, source) in timeline::stacks(tl, &film.library, film.state.canvas, first, end)?.iter().flatten() {
            if !seen.insert(*clip) {
                continue;
            }
            let c = &tl.clips[*clip];
            let matte = mask::matte_frame(c, &film.library, *source)?.map(|(_, frame)| frame).zip(c.mask.as_ref().and_then(|m| m.matte.as_ref()));
            for (frame, hash) in std::iter::once((*source, &c.media)).chain(matte) {
                let Some(media) = film.library.get(hash) else { continue };
                let Some(video) = media.info.video.as_ref() else { continue };
                let Ok(file) = self.locate_in(&media.info, &mut folders) else { continue };
                shown.push((Source { media: hash.clone(), file, width: video.width, height: video.height }, frame));
            }
        }
        Ok(shown)
    }

    /// The end of what is opened ahead of `frame`.
    fn live_until(film: &Film, frame: i64) -> Result<i64> {
        Ok((frame + 1 + Time::int(AHEAD_SECONDS).times(film.frame_rate)?.ceil()).min(film.frames))
    }

    /// The playhead has come to `frame`: let go of the decoders of where it was,
    /// so that they do not take the processor from the ones needed here.
    pub fn live_arrive(&mut self, film: &Film, frame: i64) -> Result<()> {
        if self.warm.len().0 > 0 && (0..film.frames).contains(&frame) {
            let now = self.live_shown(film, frame, (frame + 1).min(film.frames))?;
            let soon = self.live_shown(film, frame + 1, Self::live_until(film, frame)?)?;
            self.warm.only(&now, &soon);
        }
        Ok(())
    }

    /// Open the clips that come in within two seconds after `frame`, so that
    /// playing on does not wait for them. Stops when `stop` says so. A clip
    /// that cannot be opened is left for the frame that needs it to report.
    pub fn live_ahead(&mut self, film: &Film, frame: i64, stop: impl Fn() -> bool) -> Result<()> {
        let soon = self.live_shown(film, frame + 1, Self::live_until(film, frame)?)?;
        self.warm.only(&[], &soon);
        for (of, frame) in &soon {
            if self.warm.ready(of, *frame) {
                continue;
            }
            if stop() || self.warm.full(of) {
                break;
            }
            if self.ask_matrices(&film.library, [of].into_iter()).is_err() {
                continue;
            }
            if let Ok(reader) = self.new_reader(of, &film.library[&of.media], *frame, *frame, true) {
                self.warm.keep(of.clone(), reader);
            }
        }
        Ok(())
    }

    /// Compile the effect files of the whole film, so that none is compiled while it plays.
    pub fn live_effects(&mut self, film: &Film) -> Result<()> {
        let stacks = timeline::stacks(timeline::of(&film.state)?, &film.library, film.state.canvas, 0, film.frames)?;
        let files: Vec<_> = self.effect_files(&film.conn, &film.state, &stacks, Some((0, film.frames)))?.into_values().collect();
        if files.is_empty() {
            return Ok(());
        }
        self.compiled(&files)
    }

    /// Nobody is watching: let go of the open clips, the frames kept in
    /// memory and the card's memory. The card itself stays ready.
    pub fn live_rest(&mut self) {
        self.warm.clear();
        self.sources.clear();
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.release();
        }
    }

    /// Clips held open, and bytes of source frames held in memory. For tests.
    #[doc(hidden)]
    pub fn live_held(&self) -> (usize, usize) {
        (self.warm.len().0, self.sources.held().0)
    }
}
