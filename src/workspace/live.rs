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

    /// Open the clips that come in within two seconds after `frame`, so that
    /// playing on does not wait for them. Stops when `stop` says so. A clip
    /// that cannot be opened is left for the frame that needs it to report.
    pub fn live_ahead(&mut self, film: &Film, frame: i64, stop: impl Fn() -> bool) -> Result<()> {
        let tl = timeline::of(&film.state)?;
        let until = Time::int(AHEAD_SECONDS).times(film.frame_rate)?.ceil();
        let end = (frame + 1 + until).min(film.frames);
        if frame + 1 >= end {
            return Ok(());
        }
        let stacks = timeline::stacks(tl, &film.library, film.state.canvas, frame, end)?;
        let mut seen: HashSet<usize> = stacks.first().into_iter().flatten().map(|(clip, _)| *clip).collect();
        let mut folders = HashMap::new();
        for (clip, source) in stacks.iter().skip(1).flatten() {
            if !seen.insert(*clip) {
                continue;
            }
            if stop() || self.warm.len().0 >= LIVE_DECODERS {
                break;
            }
            let media = &film.library[&tl.clips[*clip].media];
            let Some(video) = media.info.video.as_ref() else { continue };
            let Ok(file) = self.locate_in(&media.info, &mut folders) else { continue };
            let of = Source { media: tl.clips[*clip].media.clone(), file, width: video.width, height: video.height };
            if self.sources.get(&of.media, *source).is_some() || self.warm.serves(&of, *source) || self.ask_matrices(&film.library, [&of].into_iter()).is_err() {
                continue;
            }
            if let Ok(reader) = self.reader(&of, media, *source, *source, true) {
                self.warm.keep(of, reader);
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
