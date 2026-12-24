//! Frames for the live preview: drawn as a preview is, at the viewer's size,
//! and handed over as pixels. Nothing of them reaches the disk.

use super::*;
use crate::live::allot::{self, Need};
use crate::small::{Piece, PIECE};

/// How far ahead of the playhead clips are opened, in seconds.
const AHEAD_SECONDS: i64 = 2;

/// Pieces of footage a film shows, by media and first source frame, with the first and last of its frames that show them,
/// and whether a clip that goes backwards does.
pub(super) type Plan = HashMap<(String, i64), (i64, i64, bool)>;

/// A revision of a project, read for one request of a live preview.
pub struct Film {
    project: String,
    revision: i64,
    conn: Connection,
    state: State,
    library: Library,
    pub frames: i64,
    pub frame_rate: Time,
}

impl Film {
    pub fn revision(&self) -> i64 {
        self.revision
    }
}

impl Workspace {
    /// Keep the decoders of a live preview until it rests, and more of them
    /// than between single calls.
    pub fn watch_live(&mut self) {
        self.warm.live = true;
        self.live_limit(budget::limit(budget::memory()));
    }

    /// The most bytes the live preview holds: its decoders, frames, small copies and ring together.
    pub fn live_limit(&mut self, limit: u64) {
        let shares = budget::shares(limit);
        (self.warm.most, self.warm.threads) = (shares.decoders, budget::THREADS[0]);
        self.live_shares = (shares.decoders, shares.pictures, shares.copies);
        self.pictures.limit(shares.pictures);
        self.sources.limit(shares.frames);
        self.painted.limit(shares.copies / 2);
        self.small.limit(shares.copies - self.painted.bytes());
    }

    /// How many threads each decoder of the film gets, by the clips that play while it is open: from two
    /// seconds before its own shows until that ends.
    fn live_plan(&self, state: &State, library: &Library) -> Result<Vec<(String, i64, i64, u32)>> {
        let tl = timeline::of(state)?;
        let hidden = |c: &Clip| tl.video_tracks.iter().any(|t| t.track == c.track && t.hidden);
        let mut reads: Vec<(&str, i64, i64)> = Vec::new();
        let mut needs: Vec<Need> = Vec::new();
        // Which of them ends where: a clip that goes on in the same file there is read by the same decoder.
        let mut ends: HashMap<(&str, Time, i64), usize> = HashMap::new();
        let mut clips: Vec<&Clip> = tl.clips.iter().filter(|c| c.stream == Stream::Video && !hidden(c)).collect();
        clips.sort_by_key(|c| c.start);
        for c in clips {
            let (from, until) = (c.start.minus(Time::int(AHEAD_SECONDS))?, c.start.plus(c.duration)?);
            // A picture that holds still takes no decoder.
            for (hash, matte) in Some((&c.media, false)).filter(|_| !c.still).into_iter().chain(c.mask.as_ref().and_then(|m| m.matte.as_ref()).map(|hash| (hash, true))) {
                let Some((media, video)) = library.get(hash).and_then(|media| Some((media, media.info.video.as_ref()?))) else { continue };
                let last = media.index.pts.len() as i64 - 1;
                let (first, last) = match matte {
                    true => (0, last),
                    false => {
                        let one = Time::int(1).over(tl.frame_rate)?;
                        let (a, b) = (c.frame_at(&media.index, Time::ZERO)?, c.frame_at(&media.index, c.duration.minus(one)?.max(Time::ZERO))?);
                        (a.min(b), a.max(b))
                    }
                };
                let need = Need { from, until, pixels: budget::weight(u64::from(video.width) * u64::from(video.height), c.clear && !matte), load: media.info.bytes as f64 / (video.end.minus(video.start)?.as_f64()).max(0.01) };
                let goes_on = (!matte).then(|| (first - 1..=first).find_map(|end| ends.remove(&(hash.as_str(), c.start, end)))).flatten();
                let i = match goes_on {
                    Some(i) => {
                        needs[i].until = until;
                        reads[i].2 = last;
                        i
                    }
                    None => {
                        needs.push(need);
                        reads.push((hash.as_str(), first, last));
                        needs.len() - 1
                    }
                };
                ends.insert((hash, until, last), i);
            }
        }
        let threads = allot::threads(&needs, self.warm.most);
        Ok(reads.into_iter().zip(threads).map(|((media, first, last), n)| (media.to_string(), first, last, n)).collect())
    }

    /// Whether the film plays from now on. Then the decoders read on further before
    /// others are started, every clip gets one that stays, and no small copies are made but
    /// for clips that go backwards.
    pub fn live_playing(&mut self, playing: bool) {
        (self.warm.playing, self.warm.arriving) = (playing, playing);
        // The copies of a clip that goes backwards are what it will be shown from: those in the making go on.
        let back = self.small_plan.as_ref().is_some_and(|(_, _, plan)| plan.values().any(|(.., back)| *back));
        if playing && !back {
            self.small.halt();
        }
    }

    /// The project that was watched is closed: let go of the small copies of its footage.
    pub fn live_closed(&mut self) {
        self.small.clear();
        self.small_plan = None;
    }

    /// Work in the folder `root` from now on, with nothing kept of the one before but the graphics
    /// card: starting that is most of the wait for a first picture. False when it is this folder already.
    pub fn live_move(&mut self, root: &Path) -> Result<bool> {
        let mut next = Workspace::without_cache(root)?;
        if next.root.path() == self.root.path() {
            return Ok(false);
        }
        self.live_rest();
        next.renderer = self.renderer.take();
        next.gpu_starting = self.gpu_starting.take();
        next.gpu_fault = self.gpu_fault.take();
        next.watch_live();
        *self = next;
        Ok(true)
    }

    /// Read a revision of a project, the head without one.
    pub fn live_film(&mut self, project: &str, revision: Option<i64>) -> Result<Film> {
        let conn = self.open(project)?;
        let (revision, state, _) = store::replay(&conn, revision)?;
        let state = crate::footage::shown(state);
        let frame_rate = timeline::of(&state)?.frame_rate;
        let frames = timeline::frames(&state)?;
        let library = self.library(&conn)?;
        // A film with pictures in it keeps room for them, taken from the decoders.
        let (decoders, pictures, _) = self.live_shares;
        if self.warm.live {
            let some = timeline::of(&state)?.clips.iter().any(|c| c.still);
            self.warm.most = decoders - if some { pictures as u64 } else { 0 };
        }
        self.warm.plan = self.live_plan(&state, &library)?;
        self.warm.threads = self.warm.plan.iter().map(|(.., n)| *n).min().unwrap_or(budget::THREADS[0]);
        Ok(Film { project: project.to_string(), revision, conn, state, library, frames, frame_rate })
    }

    /// One frame as RGBA, `view` pixels large: what [`Workspace::render_frame_pixels`] draws, made smaller on the card.
    pub fn live_frame(&mut self, film: &Film, frame: i64, view: (u32, u32)) -> Result<Arc<Vec<u8>>> {
        if !(0..film.frames).contains(&frame) {
            return Err(Error::new(Code::InvalidRequest, format!("frame {frame} is outside the timeline, which has frames 0 .. {}", film.frames)));
        }
        let mut out = None;
        let soft = self.soft.is_some();
        self.view = Some(view);
        let done = self.frames(&film.conn, &film.state, &film.library, frame, frame + 1, false, |_, pixels| {
            out = Some(pixels.clone());
            Ok(())
        });
        self.view = None;
        // Painted masks take their room from the small copies.
        if self.warm.live {
            self.small.limit(self.live_shares.2 - self.painted.bytes());
        }
        done?;
        // From the first sharp frame on.
        self.warm.arriving &= soft;
        out.ok_or_else(|| Error::new(Code::Render, "the frame was not rendered"))
    }

    /// Every clip that shows in frames `first .. end`, and the matte it reads,
    /// with the source frame it shows first there, and the frame of the film that
    /// does: the soonest first. Without `all`, only those a decoder reads on through, which
    /// is none that goes backwards.
    fn live_shown(&mut self, film: &Film, first: i64, end: i64, all: bool) -> Result<Vec<(Source, i64, i64)>> {
        let tl = timeline::of(&film.state)?;
        let (mut seen, mut folders, mut shown) = (HashSet::new(), HashMap::new(), Vec::new());
        if first >= end {
            return Ok(shown);
        }
        let stacks = timeline::stacks(tl, &film.library, film.state.canvas, first, end)?;
        for (at, (clip, source)) in (first..).zip(&stacks).flat_map(|(at, stack)| stack.iter().map(move |shown| (at, shown))) {
            if !seen.insert(*clip) {
                continue;
            }
            let c = &tl.clips[*clip];
            if c.backwards() && !all {
                continue;
            }
            let matte = mask::matte_frame(tl, *clip, &film.library, *source, at)?.map(|(_, frame)| frame).zip(c.mask.as_ref().and_then(|m| m.matte.as_ref()));
            for (frame, hash, own) in Some((*source, &c.media, true)).filter(|_| !c.still).into_iter().chain(matte.map(|(frame, hash)| (frame, hash, false))) {
                let Some(media) = film.library.get(hash) else { continue };
                let Some(video) = media.info.video.as_ref() else { continue };
                let Ok(file) = self.locate_in(&media.info, &mut folders) else { continue };
                let clear = clear_of(c, video).filter(|_| own);
                shown.push((Source { media: hash.clone(), file, width: video.width, height: video.height, clear }, frame, at));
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
        self.warm.arriving = self.warm.playing;
        if self.warm.len().0 > 0 && (0..film.frames).contains(&frame) {
            let now = self.live_shown(film, frame, (frame + 1).min(film.frames), false)?;
            let soon = self.live_shown(film, frame + 1, Self::live_until(film, frame)?, false)?;
            let now = self.live_wants(&now, frame);
            let soon = self.live_wants(&soon, frame + 1);
            self.warm.only(&now, &soon);
        }
        Ok(())
    }

    /// What the decoders kept for these are to give. One of a clip in the picture `at` a
    /// frame is read on to it; one opened ahead stands at its place already.
    fn live_wants<'a>(&self, shown: &'a [(Source, i64, i64)], at: i64) -> Vec<Want<'a>> {
        shown.iter().map(|(of, frame, first)| Want { of, frame: *frame, within: if *first <= at { self.warm.reach(of) } else { READY } }).collect()
    }

    /// Open the clips in the picture at `frame`, to go on from there once the clock has come
    /// to it, beside the decoders that are behind. False, and none is opened, when there is
    /// no room for all that are missing.
    pub fn live_leap(&mut self, film: &Film, frame: i64) -> Result<bool> {
        let shown = self.live_shown(film, frame, frame + 1, false)?;
        let mut missing: Vec<(&Source, i64)> = Vec::new();
        for (of, source, _) in &shown {
            // The same frame twice is read once.
            if !self.warm.ready(of, *source) && !missing.contains(&(of, *source)) {
                missing.push((of, *source));
            }
        }
        if missing.is_empty() || !self.warm.room_for(&missing) {
            return Ok(false);
        }
        for (of, source) in missing {
            let reader = self.new_reader(of, &film.library[&of.media], source, source, true)?;
            self.warm.keep(of.clone(), reader);
        }
        Ok(true)
    }

    /// Whether the decoders [`Workspace::live_leap`] opened for `frame` have their first picture ready.
    pub fn live_there(&mut self, film: &Film, frame: i64) -> bool {
        let Ok(shown) = self.live_shown(film, frame, frame + 1, false) else { return true };
        let wants: Vec<Want> = shown.iter().map(|(of, source, _)| Want { of, frame: *source, within: READY }).collect();
        self.warm.there(&wants)
    }

    /// Open the clips that come in within two seconds after `frame`, so that
    /// playing on does not wait for them. Stops when `stop` says so. A clip
    /// that cannot be opened is left for the frame that needs it to report.
    pub fn live_ahead(&mut self, film: &Film, frame: i64, stop: impl Fn() -> bool) -> Result<()> {
        let soon = self.live_shown(film, frame + 1, Self::live_until(film, frame)?, false)?;
        let wants = self.live_wants(&soon, frame + 1);
        self.warm.only(&[], &wants);
        let have = self.warm.have(&wants);
        // Whether the clip that comes in next is open.
        let mut next = soon.iter().zip(&have).any(|((.., first), have)| *have && *first > frame + 1);
        for (i, ((of, source, first), have)) in soon.iter().zip(have).enumerate() {
            // The same frame twice is read once.
            if have || soon[..i].iter().any(|(o, s, _)| (o, s) == (of, source)) {
                continue;
            }
            let ahead = *first > frame + 1;
            if stop() || self.warm.full(of, *source, ahead && next) {
                break;
            }
            next |= ahead;
            if self.ask_matrices(&film.library, [of].into_iter()).is_err() {
                continue;
            }
            if let Ok(reader) = self.new_reader(of, &film.library[&of.media], *source, *source, true) {
                self.warm.keep(of.clone(), reader);
            }
        }
        Ok(())
    }

    /// Compile the effect files of the whole film, so that none is compiled while it plays.
    /// Those that are compiled already take no time. False when `stop` ended it.
    pub fn live_effects(&mut self, film: &Film, stop: impl Fn() -> bool) -> Result<bool> {
        let stacks = timeline::stacks(timeline::of(&film.state)?, &film.library, film.state.canvas, 0, film.frames)?;
        self.compile_each(&film.conn, &film.state, &stacks, Some((0, film.frames)), stop)
    }

    /// Lay the film's words and graphics out and read its effect files, before a
    /// frame is asked for. What fails is told by the frame that needs it.
    pub fn live_prepare(&mut self, film: &Film) {
        let _ = self.scene(&film.conn, &film.state);
        if let Ok(stacks) = timeline::of(&film.state).and_then(|tl| timeline::stacks(tl, &film.library, film.state.canvas, 0, film.frames)) {
            let _ = self.effect_files(&film.conn, &film.state, &stacks, Some((0, film.frames)), None);
        }
    }

    /// Have small copies made of the footage the film shows, what is nearest to `frame` first.
    /// While it plays, only of what clips that go backwards come to: they are shown from those.
    pub fn live_copies(&mut self, film: &Film, frame: i64) -> Result<()> {
        let tl = timeline::of(&film.state)?;
        let playing = self.warm.playing;
        if playing && !tl.clips.iter().any(|c| c.stream == Stream::Video && c.backwards()) {
            return Ok(());
        }
        if !self.small_plan.as_ref().is_some_and(|(p, r, _)| (p, *r) == (&film.project, film.revision)) {
            let mut plan = Plan::new();
            for (k, stack) in (0..).zip(timeline::stacks(tl, &film.library, film.state.canvas, 0, film.frames)?) {
                for (clip, source) in stack {
                    let c = &tl.clips[clip];
                    // A small copy has no transparency: a video with some is waited for.
                    for (hash, source) in Some((c.media.clone(), source)).filter(|_| !c.still && !c.clear).into_iter().chain(mask::matte_frame(tl, clip, &film.library, source, k)?) {
                        let at = plan.entry((hash, source.div_euclid(PIECE) * PIECE)).or_insert((k, k, false));
                        (at.1, at.2) = (k, at.2 || c.backwards());
                    }
                }
            }
            self.small_plan = Some((film.project.clone(), film.revision, plan));
        }
        if !playing {
            self.live_pictures(film, frame)?;
        }
        let plan = self.small_plan.as_ref().map(|(_, _, plan)| plan).expect("made above");
        let away = |(first, last, _): &(i64, i64, bool)| (first - frame).max(frame - last).max(0);
        let near: HashMap<(String, i64), i64> = plan.iter().map(|(key, shown)| (key.clone(), away(shown))).collect();
        let mut next: Vec<(i64, (String, i64))> = near.iter().filter(|(key, _)| (!playing || plan[*key].2 && plan[*key].1 >= frame) && !self.small.begun(&key.0, key.1)).map(|(key, away)| (*away, key.clone())).collect();
        next.sort();
        let (mut pieces, mut folders) = (Vec::new(), HashMap::new());
        for (_, (hash, first)) in next {
            let Some(media) = film.library.get(&hash) else { continue };
            let (Some(video), Ok(file)) = (media.info.video.as_ref(), self.locate_in(&media.info, &mut folders)) else { continue };
            let of = Source { media: hash, file, width: video.width, height: video.height, clear: None };
            let last = (first + PIECE).min(media.index.pts.len() as i64) - 1;
            if last < first || self.ask_matrices(&film.library, [&of].into_iter()).is_err() {
                continue;
            }
            let (seek, matrix) = (media.index.seek(first, last), self.matrix(media)?);
            pieces.push(Piece { media: of.media, first, last, file: of.file, width: of.width, height: of.height, seek, matrix });
        }
        self.small.want(pieces, near);
        Ok(())
    }

    /// Have the film's pictures read beside the preview, those nearest to `frame` first.
    fn live_pictures(&mut self, film: &Film, frame: i64) -> Result<()> {
        let tl = timeline::of(&film.state)?;
        let hidden = |c: &Clip| tl.video_tracks.iter().any(|t| t.track == c.track && t.hidden);
        let mut near: Vec<(i64, Wanted)> = Vec::new();
        let mut folders = HashMap::new();
        for (i, c) in tl.clips.iter().enumerate().filter(|(_, c)| c.still && !hidden(c)) {
            let (first, end) = (timeline::frame_at_or_after(tl, c.start)?, timeline::frame_at_or_after(tl, c.start.plus(c.duration)?)?);
            let Some(info) = film.library.get(&c.media).map(|m| &m.info).filter(|_| first < end) else { continue };
            let (Some(video), Ok(file)) = (info.video.clone(), self.locate_in(info, &mut folders)) else { continue };
            // As it is at the first of its frames that comes.
            let placed = timeline::placed_at_frame(tl, i, &film.library, film.state.canvas, frame.clamp(first, end - 1))?;
            let size = still_size_of(tl, c, &video, &placed);
            // Those ahead before those behind.
            let away = if end <= frame { film.frames + frame - end } else { (first - frame).max(0) };
            near.push((away, Wanted { media: c.media.clone(), file, video, size }));
        }
        near.sort_by_key(|(away, _)| *away);
        self.pictures.want(near.into_iter().map(|(_, wanted)| wanted).collect());
        Ok(())
    }

    /// [`Workspace::live_frame`] at once, from small copies: the same frame with
    /// softer footage. None when a copy is missing, and when the sharp one is as
    /// quick: its footage is in memory, or a decoder has it next.
    pub fn live_soft(&mut self, film: &Film, frame: i64, view: (u32, u32)) -> Result<Option<Arc<Vec<u8>>>> {
        if !(0..film.frames).contains(&frame) {
            return Ok(None);
        }
        let shown = self.live_shown(film, frame, frame + 1, true)?;
        if shown.iter().all(|(of, source, _)| self.warm.ready(of, *source) || self.sources.get(&of.name(), *source).is_some()) {
            return Ok(None);
        }
        let mut soft = HashMap::new();
        for (of, source, _) in shown {
            let Some(picture) = self.small.get(&of.name(), source) else { return Ok(None) };
            soft.insert((of.name(), source), Arc::new(picture));
        }
        self.soft = Some(soft);
        let drawn = self.live_frame(film, frame, view);
        self.soft = None;
        drawn.map(Some)
    }

    /// Small copies made, and the bytes they take. For tests.
    #[doc(hidden)]
    pub fn live_copied(&self) -> (usize, usize) {
        self.small.held()
    }

    /// Nobody is watching: let go of the open clips, the frames kept in
    /// memory and the card's memory. The card itself stays ready, and so do the
    /// small copies made so far.
    pub fn live_rest(&mut self) {
        self.small.halt();
        self.warm.clear();
        self.sources.clear();
        self.pictures.clear();
        self.painted.clear();
        self.cues.clear();
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.release();
        }
    }

    /// What the open decoders are reckoned to take, the threads of the one with the fewest, and the bytes of
    /// source frames and of small copies and painted masks held. For tests.
    #[doc(hidden)]
    pub fn live_memory(&self) -> (u64, u32, usize, usize) {
        let kept = self.warm.kept.lock().unwrap_or_else(|e| e.into_inner());
        (kept.iter().filter_map(|(k, _)| k.takes()).sum(), self.warm.threads, self.sources.held().0, self.small.held().1 + self.painted.bytes())
    }

    /// Bytes and pictures held of clips that hold still, and files read for them. For tests.
    #[doc(hidden)]
    pub fn pictures_held(&self) -> (usize, usize, usize) {
        self.pictures.held()
    }

    /// Bytes of textures held on the graphics card between frames. For tests.
    #[doc(hidden)]
    pub fn live_card(&self) -> u64 {
        self.renderer.as_ref().map_or(0, |r| r.held())
    }

    /// Clips held open, and bytes of source frames held in memory. For tests.
    #[doc(hidden)]
    pub fn live_held(&self) -> (usize, usize) {
        (self.warm.len().0, self.sources.held().0)
    }
}
