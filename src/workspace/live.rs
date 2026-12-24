//! Frames for the live preview: drawn as a preview is, at the viewer's size,
//! and handed over as pixels. Nothing of them reaches the disk.

use super::*;
use crate::live::allot::{self, Need};
use crate::small::{Piece, PIECE};

/// How far ahead of the playhead clips are opened, in seconds.
const AHEAD_SECONDS: i64 = 2;

/// How long a file that was found unchanged counts as that while a film plays.
const CHECKED: std::time::Duration = std::time::Duration::from_secs(1);

/// Copies that a playing film comes to within so many seconds are made at normal priority: without them a clip stands still.
const COPIED_SOON: i64 = 10;
/// And where there is none of a clip that comes in within so many, one picture of it is copied before all else. Not
/// sooner: a file with one key frame is read from its start for it, which takes half as long as all of its copies.
const NOTHING_YET: i64 = 1;

/// Pieces of footage a film shows, by media and first source frame, with the first and last of its frames that show them,
/// and whether a clip does that plays from small copies: it goes backwards, or too many play at once.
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

    /// How large the preview is shown, in pixels: a clip shown small there loses nothing by a small copy.
    pub fn live_view(&mut self, view: (u32, u32)) {
        self.live_view = Some(view);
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
    /// seconds before its own shows until that ends. And who has none, but plays from small copies.
    #[allow(clippy::type_complexity)]
    fn live_plan(&self, state: &State, library: &Library) -> Result<(Vec<(String, i64, i64, u32)>, HashSet<(String, bool)>)> {
        let tl = timeline::of(state)?;
        let hidden = |c: &Clip| tl.video_tracks.iter().any(|t| t.track == c.track && t.hidden);
        let mut reads: Vec<(&str, i64, i64)> = Vec::new();
        let (canvas, view) = (state.canvas, self.live_view);
        let smaller = view.map_or(1.0, |(w, h)| (f64::from(w) * f64::from(h) / (f64::from(canvas.width) * f64::from(canvas.height))).min(1.0));
        let mut needs: Vec<Need> = Vec::new();
        // The clips each of them is for, or their mattes.
        let mut of: Vec<Vec<(String, bool)>> = Vec::new();
        // Which of them ends where: a clip that goes on in the same file there is read by the same decoder.
        let mut ends: HashMap<(&str, Time, i64), usize> = HashMap::new();
        let mut clips: Vec<(usize, &Clip)> = tl.clips.iter().enumerate().filter(|(_, c)| c.stream == Stream::Video && !hidden(c)).collect();
        clips.sort_by_key(|(_, c)| c.start);
        for (nth, c) in clips {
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
                let clear = c.clear && !matte;
                let pixels = budget::weight(u64::from(video.width) * u64::from(video.height), clear);
                let rate = video.frame_rate.as_f64() * c.speed.map_or(1.0, |s| s.as_f64().abs());
                let load = budget::load(rate, pixels, media.info.bytes as f64 * 8.0 / video.frames.max(1) as f64);
                let shown = Self::shown_at_most(tl, nth, library, state.canvas)? * smaller;
                let copy = crate::small::size(video.width, video.height);
                // One that goes backwards plays from copies anyway, and a copy has no transparency.
                let fits_copy = (!clear && !c.backwards()).then_some(shown <= f64::from(copy.0) * f64::from(copy.1));
                let need = Need { from, shows: c.start, until, pixels, load, shown, fits_copy };
                let goes_on = (!matte).then(|| (first - 1..=first).find_map(|end| ends.remove(&(hash.as_str(), c.start, end)))).flatten();
                let i = match goes_on {
                    Some(i) => {
                        let before = &mut needs[i];
                        before.until = until;
                        before.shown = before.shown.max(need.shown);
                        before.load = before.load.max(need.load);
                        before.fits_copy = before.fits_copy.zip(need.fits_copy).map(|(a, b)| a && b);
                        of[i].push((c.id.clone(), matte));
                        reads[i].2 = last;
                        i
                    }
                    None => {
                        needs.push(need);
                        of.push(vec![(c.id.clone(), matte)]);
                        reads.push((hash.as_str(), first, last));
                        needs.len() - 1
                    }
                };
                ends.insert((hash, until, last), i);
            }
        }
        // Without a preview that is watched there is no limit to keep to.
        let copied = if self.warm.live { allot::copied(&needs, self.warm.most, budget::cores()) } else { vec![false; needs.len()] };
        let mut copy = copied.iter();
        needs.retain(|_| !copy.next().expect("one for each"));
        let mut threads = allot::threads(&needs, self.warm.most).into_iter();
        let (mut plan, mut small) = (Vec::new(), HashSet::new());
        for (((media, first, last), clips), copied) in reads.into_iter().zip(of).zip(copied) {
            match copied {
                true => small.extend(clips),
                false => plan.push((media.to_string(), first, last, threads.next().expect("one for each"))),
            }
        }
        Ok((plan, small))
    }

    /// These play from small copies from now on: what is copied first goes by that.
    fn plays_small(&mut self, small: HashSet<(String, bool)>) {
        if small != self.from_small {
            (self.from_small, self.small_plan) = (small, None);
        }
    }

    /// The pixels of the canvas a clip takes when it is largest: at its ends and at the keys of its size.
    fn shown_at_most(tl: &Timeline, clip: usize, library: &Library, canvas: Canvas) -> Result<f64> {
        let c = &tl.clips[clip];
        let first = timeline::frame_at_or_after(tl, c.start)?;
        let last = (timeline::frame_at_or_after(tl, c.start.plus(c.duration)?)? - 1).max(first);
        let mut most = 0.0f64;
        let keys = c.keyframes.iter().filter(|l| l.property == Animated::Scale).flat_map(|l| &l.keys);
        let keys = keys.map(|key| timeline::frame_at_or_after(tl, c.start.plus(key.at)?)).collect::<Result<Vec<_>>>()?;
        for k in [first, last].into_iter().chain(keys.into_iter().filter(|k| (first..=last).contains(k))) {
            let placed = timeline::placed_at_frame(tl, clip, library, canvas, k)?;
            most = most.max(placed.width * placed.height * placed.transform.scale.powi(2));
        }
        Ok(most)
    }

    /// Whether the film plays from now on. Then the decoders read on further before
    /// others are started, every clip gets one that stays, and no small copies are made but
    /// for clips that play from them.
    pub fn live_playing(&mut self, playing: bool) {
        self.live_unprepare();
        self.checked.clear();
        (self.warm.playing, self.warm.arriving) = (playing, playing);
        self.standing.clear();
        self.asked_keys.clear();
        self.keys.clear();
        self.begun_with.clear();
        if playing {
            let plan = self.small_plan.as_ref().map(|(.., plan)| plan);
            self.small.halt_but(|piece| plan.and_then(|plan| plan.get(piece)).is_some_and(|(.., played)| *played));
        }
    }

    /// The project that was watched is closed: let go of the small copies of its footage.
    pub fn live_closed(&mut self) {
        self.small.clear();
        self.small_plan = None;
    }

    /// Keep the small copies in the folder `dir` as well, for the next time a film is opened.
    pub fn keep_copies(&mut self, dir: &Path) {
        self.small.keep_in(dir);
    }

    /// Pieces of footage whose small copies were found on disk. For tests.
    #[doc(hidden)]
    pub fn live_copies_found(&self) -> usize {
        self.small.shelf().map_or(0, |(_, found)| found)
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
        if let Some((dir, _)) = self.small.shelf() {
            next.keep_copies(dir);
        }
        next.watch_live();
        *self = next;
        Ok(true)
    }

    /// Read a revision of a project, the head without one.
    pub fn live_film(&mut self, project: &str, revision: Option<i64>) -> Result<Film> {
        let conn = self.open(project)?;
        let (revision, state, _) = store::replay(&conn, revision)?;
        let state = crate::footage::shown(state);
        self.checked.clear();
        let frame_rate = timeline::of(&state)?.frame_rate;
        let frames = timeline::frames(&state)?;
        let library = self.library(&conn)?;
        // A film with pictures in it keeps room for them, taken from the decoders.
        let (decoders, pictures, _) = self.live_shares;
        if self.warm.live {
            let some = timeline::of(&state)?.clips.iter().any(|c| c.still);
            self.warm.most = decoders - if some { pictures as u64 } else { 0 };
        }
        let (plan, small) = self.live_plan(&state, &library)?;
        self.warm.plan = plan;
        self.plays_small(small);
        // Paused, those that play from copies are read too, and there are many.
        let few = if self.from_small.is_empty() { budget::THREADS[0] } else { 1 };
        self.warm.threads = self.warm.plan.iter().map(|(.., n)| *n).min().unwrap_or(few).min(few);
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

    /// [`Workspace::locate_in`] for a frame. While a live preview plays, each file is asked at most once a
    /// second; for anything else, a paused preview too, every time.
    pub(super) fn locate_shown(&mut self, media: &MediaInfo, folders: &mut HashMap<PathBuf, PathBuf>) -> Result<PathBuf> {
        // Only a live preview's own frames have a view: not an export or a still from the same workspace.
        if self.view.is_none() || !self.warm.playing {
            return self.locate_in(media, folders);
        }
        self.locate_playing(media, folders)
    }

    fn locate_playing(&mut self, media: &MediaInfo, folders: &mut HashMap<PathBuf, PathBuf>) -> Result<PathBuf> {
        if !self.warm.playing {
            return self.locate_in(media, folders);
        }
        if let Some((_, file)) = self.checked.get(&media.hash).filter(|(at, _)| at.elapsed() < CHECKED) {
            return Ok(file.clone());
        }
        self.checked.remove(&media.hash);
        // A decoder that has yet to open the file: it only counts as checked once that is behind it.
        let starts = self.warm.starts(&media.hash);
        // When it was begun: what changes meanwhile is seen a second after that at the latest.
        let at = Instant::now();
        let file = self.locate_in(media, folders)?;
        if !starts {
            self.checked.insert(media.hash.clone(), (at, file.clone()));
        }
        Ok(file)
    }

    /// Give `frame` to the card, or have it at once where nothing of it needs drawing.
    fn live_launch(&mut self, film: &Film, frame: i64, view: (u32, u32)) -> Result<Drawing> {
        let mut out = None;
        self.effects.spent.clear();
        (self.view, self.apart) = (Some(view), true);
        let done = self.frames_held(&film.conn, &film.state, &film.library, frame, frame + 1, false, false, None, &mut Told::default(), |_, pixels| {
            out = Some(pixels.to_vec());
            Ok(())
        });
        (self.view, self.apart) = (None, false);
        let aloft = self.aloft.take();
        if self.warm.live {
            self.small.limit(self.live_shares.2 - self.painted.bytes());
        }
        done?;
        aloft.or(out.map(Drawing::Done)).ok_or_else(|| Error::new(Code::Render, "the frame was not rendered"))
    }

    /// [`Workspace::live_frame`] of a film that plays: the very same picture. While the card draws it, `next` is
    /// prepared and given to the card as well, for the next call. Whatever else is asked for then, what was
    /// prepared is let go of and never shown.
    pub fn live_played(&mut self, film: &Film, frame: i64, next: Option<i64>, view: (u32, u32)) -> Result<Arc<Vec<u8>>> {
        let ready = self.prepared.take_if(|p| (&p.project, p.revision, p.frame, p.view) == (&film.project, film.revision, frame, view));
        self.live_unprepare();
        let next = next.filter(|next| (0..film.frames).contains(next) && self.warm.playing && !self.warm.arriving && !self.one_at_once);
        if ready.is_none() && next.is_none() {
            return self.live_frame(film, frame, view);
        }
        let now = match ready {
            Some(ready) => ready.drawing,
            None if (0..film.frames).contains(&frame) => self.live_launch(film, frame, view)?,
            None => return self.live_frame(film, frame, view),
        };
        if let Some(next) = next {
            // It is not late: that is for the picture that is waited for.
            let hurried = std::mem::take(&mut self.hurried);
            let drawing = self.live_launch(film, next, view);
            self.hurried = hurried;
            match drawing {
                Ok(drawing) => self.prepared = Some(Prepared { project: film.project.clone(), revision: film.revision, frame: next, view, drawing }),
                // The card is gone, and the picture that was wanted with it.
                Err(e) if self.renderer.is_none() => {
                    return match e.code {
                        Code::GpuLost | Code::GpuMemory => {
                            self.one_at_once = true;
                            Err(e)
                        }
                        _ => self.live_frame(film, frame, view),
                    };
                }
                // Told when it is its turn.
                Err(_) => {}
            }
        }
        let done = self.landed(now);
        if let Err(e) = &done {
            // The second one may be what was too much, also where only the first says so.
            self.one_at_once |= self.prepared.is_some() && matches!(e.code, Code::GpuLost | Code::GpuMemory);
            self.live_unprepare();
        }
        done.map(Arc::new)
    }

    /// A project is opened: what was too much for the card before may not be now.
    pub fn live_opened(&mut self) {
        self.one_at_once = false;
    }

    /// Let go of the picture that was prepared.
    pub fn live_unprepare(&mut self) {
        if let Some(Prepared { drawing: Drawing::Flying(flight), .. }) = self.prepared.take() {
            if let Some(renderer) = self.renderer.as_mut() {
                renderer.abandon(flight);
            }
        }
    }

    /// The frame that is prepared.
    pub fn live_prepared(&self) -> Option<i64> {
        self.prepared.as_ref().map(|p| p.frame)
    }

    /// Whether every picture that holds still in `frame` has been read, at the size it has there.
    fn live_stills_there(&self, film: &Film, frame: i64) -> Result<bool> {
        let tl = timeline::of(&film.state)?;
        if !tl.clips.iter().any(|c| c.still) {
            return Ok(true);
        }
        for (clip, _) in timeline::stacks(tl, &film.library, film.state.canvas, frame, frame + 1)?.into_iter().flatten() {
            let c = &tl.clips[clip];
            let Some(video) = film.library.get(&c.media).and_then(|m| m.info.video.clone()).filter(|_| c.still) else { continue };
            let size = still_size_of(tl, c, &video, &timeline::placed_at_frame(tl, clip, &film.library, film.state.canvas, frame)?);
            // Known by its media and size: the file plays no part.
            if !self.pictures.has(&Wanted { media: c.media.clone(), file: PathBuf::new(), video, size }) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether `frame` can be prepared without waiting for footage: every decoder it takes is open and has it
    /// within `most` frames. The picture before it would wait as well.
    pub fn live_near(&mut self, film: &Film, frame: i64, most: i64) -> bool {
        // A clip that goes backwards may wait for its copy, and has no decoder that says so.
        if self.one_at_once || timeline::of(&film.state).map_or(true, |tl| tl.clips.iter().any(Clip::backwards)) {
            return false;
        }
        if !self.live_stills_there(film, frame).unwrap_or(false) {
            return false;
        }
        let Ok(shown) = self.live_shown(film, frame, frame + 1, false) else { return false };
        let wants = self.live_wants(&shown, frame);
        self.warm.show(&wants).into_iter().all(|shows| shows) && self.warm.furthest(&wants).is_some_and(|away| away <= most)
    }

    /// Every clip that shows in frames `first .. end`, and the matte it reads,
    /// with the source frame it shows first there, and the frame of the film that
    /// does: the soonest first. Without `all`, only those a decoder reads on through, which
    /// is none that goes backwards, and none that plays from small copies. Paused, one of those
    /// keeps the decoder it has in the picture: it is stepped through.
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
                if !all && (self.warm.playing || at > first) && self.from_small.contains(&(c.id.clone(), !own)) {
                    continue;
                }
                let Ok(file) = self.locate_playing(&media.info, &mut folders) else { continue };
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
        // Playing begins, or goes on from another place.
        self.checked.clear();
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
    /// no room for all that are missing, when reading on is quicker, and as long as
    /// [`Workspace::live_asks`] whether it is.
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
        // Where the key frame before that place is no further on than a decoder is, reading on is quicker, and one
        // more decoder would only slow it down.
        let mut asks = false;
        for (nth, (of, source)) in missing.iter().enumerate() {
            let named = (of.media.clone(), nth);
            let Some(away) = self.warm.furthest(&[Want { of, frame: *source, within: i64::MAX }]) else { continue };
            let (on, index) = (source - away, &film.library[&of.media].index);
            if let Some((place, answer)) = self.asked_keys.get(&named) {
                let said = match answer.try_recv() {
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        asks = true;
                        continue;
                    }
                    said => said.ok().flatten(),
                };
                let place = *place;
                self.asked_keys.remove(&named);
                match said.map(|pts| index.pts.partition_point(|p| *p <= pts) as i64 - 1).filter(|key| *key > on) {
                    Some(key) => drop(self.keys.insert(named.clone(), (place, key))),
                    None => return Ok(false),
                }
            }
            // That of a place further on is no earlier.
            if self.keys.get(&named).is_some_and(|(place, key)| *place <= *source && *key > on) {
                continue;
            }
            let Some(answer) = media::key_before(&of.file, index, *source) else { return Ok(false) };
            self.asked_keys.insert(named, (*source, answer));
            asks = true;
        }
        if asks {
            return Ok(false);
        }
        for (of, source) in missing {
            let reader = self.new_reader(of, &film.library[&of.media], source, source, true)?;
            self.warm.keep(of.clone(), reader);
        }
        Ok(true)
    }

    /// Whether the key frame that a leap goes by is being asked for.
    pub fn live_asks(&self) -> bool {
        !self.asked_keys.is_empty()
    }

    /// The clips the preview shows now are too much for this computer: those of them whose copies are all
    /// there go on from those until the film is asked for anew. False when there is none.
    pub fn live_fall(&mut self, film: &Film, frame: i64) -> Result<bool> {
        let tl = timeline::of(&film.state)?;
        let at = Time::int(frame).over(film.frame_rate)?;
        let mut small = self.from_small.clone();
        for c in tl.clips.iter().filter(|c| c.stream == Stream::Video && !c.still && !c.clear && !c.backwards()) {
            let end = c.start.plus(c.duration)?;
            let of = (c.id.clone(), false);
            if c.start > at || end <= at || small.contains(&of) {
                continue;
            }
            let Some(media) = film.library.get(&c.media) else { continue };
            let last = c.duration.minus(Time::int(1).over(film.frame_rate)?)?.max(Time::ZERO);
            let (first, last) = (c.frame_at(&media.index, at.minus(c.start)?)?, c.frame_at(&media.index, last)?);
            if self.small.whole(&c.media, first, last) {
                small.insert(of);
            }
        }
        let fell = small.len() > self.from_small.len();
        self.plays_small(small);
        Ok(fell)
    }

    /// The most frames a decoder has yet to read for `frame`. None: one has to be opened for it.
    pub fn live_away(&mut self, film: &Film, frame: i64) -> Option<i64> {
        let shown = self.live_shown(film, frame, frame + 1, false).ok()?;
        let wants: Vec<Want> = shown.iter().map(|(of, source, _)| Want { of, frame: *source, within: PLAY_REACH }).collect();
        self.warm.furthest(&wants)
    }

    /// Whether a decoder is open that has no picture yet.
    pub fn live_starting(&self) -> bool {
        self.warm.starting()
    }

    /// Whether the clock has come to the frame that is drawn next. Then a clip whose decoder has no
    /// picture yet shows its small copy, if there is one, instead of being waited for.
    pub fn live_hurry(&mut self, late: bool) {
        self.hurried = late;
    }

    /// Let go of the decoders [`Workspace::live_leap`] opened for `frame` that have no picture yet: those behind go on.
    pub fn live_stay(&mut self, film: &Film, frame: i64) {
        if let Ok(shown) = self.live_shown(film, frame, frame + 1, false) {
            let wants: Vec<Want> = shown.iter().map(|(of, source, _)| Want { of, frame: *source, within: READY }).collect();
            self.warm.unstarted(&wants);
        }
    }

    /// Whether the decoders [`Workspace::live_leap`] opened for `frame` have their first picture ready.
    pub fn live_there(&mut self, film: &Film, frame: i64) -> bool {
        let Ok(shown) = self.live_shown(film, frame, frame + 1, false) else { return true };
        let wants: Vec<Want> = shown.iter().map(|(of, source, _)| Want { of, frame: *source, within: READY }).collect();
        self.warm.there(&wants)
    }

    /// Whether no decoder that `frame` is read from has yet to give its first picture. One that is not
    /// open counts as ready: nothing comes of waiting for it.
    pub fn live_ready(&mut self, film: &Film, frame: i64) -> bool {
        let Ok(shown) = self.live_shown(film, frame, frame + 1, false) else { return true };
        // As far on as the frame itself looks for one, not only right where it was opened.
        self.warm.there(&self.live_wants(&shown, frame))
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
    /// While it plays, only of what clips come to that play from them. Those come first at any time.
    pub fn live_copies(&mut self, film: &Film, frame: i64) -> Result<()> {
        let tl = timeline::of(&film.state)?;
        let playing = self.warm.playing;
        if playing && self.from_small.is_empty() && !tl.clips.iter().any(|c| c.stream == Stream::Video && c.backwards()) {
            return Ok(());
        }
        if !self.small_plan.as_ref().is_some_and(|(p, r, v, _)| (p, *r, *v) == (&film.project, film.revision, self.live_view)) {
            let mut plan = Plan::new();
            for (k, stack) in (0..).zip(timeline::stacks(tl, &film.library, film.state.canvas, 0, film.frames)?) {
                for (clip, source) in stack {
                    let c = &tl.clips[clip];
                    // A small copy has no transparency: a video with some is waited for.
                    let own = Some((c.media.clone(), source)).filter(|_| !c.still && !c.clear);
                    for ((hash, source), matte) in own.map(|own| (own, false)).into_iter().chain(mask::matte_frame(tl, clip, &film.library, source, k)?.map(|matte| (matte, true))) {
                        let at = plan.entry((hash, source.div_euclid(PIECE) * PIECE)).or_insert((k, k, false));
                        (at.1, at.2) = (k, at.2 || c.backwards() || self.from_small.contains(&(c.id.clone(), matte)));
                    }
                }
            }
            self.small_plan = Some((film.project.clone(), film.revision, self.live_view, plan));
        }
        if !playing {
            self.live_pictures(film, frame)?;
        }
        let plan = self.small_plan.as_ref().map(|(.., plan)| plan).expect("made above");
        // What only a first look needs comes after all that is played from, and goes before it.
        // While it plays, what is behind goes before what is ahead.
        let away = |(first, last, played): &(i64, i64, bool)| (first - frame).max(frame - last).max(0) + if *played && !(playing && *last < frame) { 0 } else { film.frames };
        let near: HashMap<(String, i64), i64> = plan.iter().map(|(key, shown)| (key.clone(), away(shown))).collect();
        let mut next: Vec<(i64, (String, i64))> = near.iter().filter(|(key, _)| (!playing || plan[*key].2 && plan[*key].1 >= frame) && !self.small.begun(&key.0, key.1)).map(|(key, away)| (*away, key.clone())).collect();
        next.sort();
        let within = Time::int(COPIED_SOON).times(film.frame_rate)?.ceil();
        let soon: HashSet<(String, i64)> = plan.iter().filter(|(_, (shows, _, played))| playing && *played && shows - frame <= within).map(|(key, _)| key.clone()).collect();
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
            // Found to be this media just now.
            let stamp = Self::size_and_time(&of.file).ok();
            let soon = soon.contains(&(of.media.clone(), first));
            pieces.push(Piece { media: of.media, first, last, file: of.file, width: of.width, height: of.height, seek, matrix, stamp, soon, alone: false });
        }
        // A clip that comes in before its copies are there holds one picture.
        let at_once = Time::int(NOTHING_YET).times(film.frame_rate)?.ceil();
        let mut near = near;
        let mut alone = Vec::new();
        if playing {
            for (hash, source, shot) in self.live_soon(film, frame, at_once)? {
                // The one that is next anyway is as quick.
                let next = pieces.first().is_some_and(|p| p.media == hash);
                if next || alone.iter().any(|p: &Piece| p.media == hash && (shot.0..=shot.1).contains(&p.first)) {
                    continue;
                }
                if self.small.place(&hash, source, shot).is_some() || self.begun_with.nearest(&hash, source, shot).is_some() {
                    continue;
                }
                let block = (hash, source.div_euclid(PIECE) * PIECE);
                let Some(of) = pieces.iter().find(|p| p.key() == block) else { continue };
                let Some(media) = film.library.get(&block.0) else { continue };
                let one = Piece { media: block.0.clone(), first: source, last: source, file: of.file.clone(), width: of.width, height: of.height, seek: media.index.seek(source, source), matrix: of.matrix.clone(), stamp: None, soon: true, alone: true };
                near.insert(one.key(), near.get(&block).copied().unwrap_or(0));
                alone.push(one);
            }
        }
        self.small.want(alone.into_iter().chain(pieces), near);
        Ok(())
    }

    /// The clips and mattes that play from small copies and show at `frame` or within so many frames after
    /// it, those that come first at the start: their media, the source frame they begin with, and all they show.
    fn live_soon(&self, film: &Film, frame: i64, within: i64) -> Result<Vec<(String, i64, (i64, i64))>> {
        let tl = timeline::of(&film.state)?;
        let mut out = Vec::new();
        for (i, c) in tl.clips.iter().enumerate() {
            let small = |matte: bool| self.from_small.contains(&(c.id.clone(), matte));
            if !small(false) && !small(true) {
                continue;
            }
            let (from, end) = (timeline::frame_at_or_after(tl, c.start)?, timeline::frame_at_or_after(tl, c.start.plus(c.duration)?)?);
            let first = from.max(frame);
            if first >= end || first > frame + within {
                continue;
            }
            let Some(media) = film.library.get(&c.media) else { continue };
            let at = |k: i64| c.frame_at(&media.index, Time::int(k).over(tl.frame_rate)?.minus(c.start)?.max(Time::ZERO));
            let (a, now, b) = (at(from)?, at(first)?, at(end - 1)?);
            if small(false) {
                out.push((first, c.media.clone(), now, (a.min(b), a.max(b))));
            }
            if small(true) {
                let of = |source: i64, k: i64| mask::matte_frame(tl, i, &film.library, source, k);
                if let (Some((hash, a)), Some((_, now)), Some((_, b))) = (of(a, from)?, of(now, first)?, of(b, end - 1)?) {
                    out.push((first, hash, now, (a.min(b), a.max(b))));
                }
            }
        }
        out.sort_by_key(|(first, ..)| *first);
        Ok(out.into_iter().map(|(_, media, now, shot)| (media, now, shot)).collect())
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
        self.live_unprepare();
        self.small.halt();
        self.warm.clear();
        self.sources.clear();
        self.pictures.clear();
        self.painted.clear();
        self.cues.clear();
        // What was let go of while the card was drawing it is given back once that is done.
        match self.renderer.as_mut().map(Renderer::settle) {
            Some(Err(e)) => drop(self.let_go(e, &[])),
            Some(Ok(())) => self.renderer.iter_mut().for_each(Renderer::release),
            None => {}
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

    /// Pictures that are still on the card. For tests.
    #[doc(hidden)]
    pub fn live_flying(&self) -> u32 {
        self.renderer.as_ref().map_or(0, |r| r.flying())
    }

    /// Clips held open, and bytes of source frames held in memory. For tests.
    #[doc(hidden)]
    pub fn live_held(&self) -> (usize, usize) {
        (self.warm.len().0, self.sources.held().0)
    }
}
