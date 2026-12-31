//! Frames for the live preview: drawn as a preview is, at the viewer's size,
//! and handed over as pixels. Nothing of them reaches the disk.

use super::*;
use crate::live::allot::{self, Need};
use crate::small::{Piece, PIECE};

/// How far ahead of the playhead clips are opened, in seconds.
const AHEAD_SECONDS: i64 = 2;

/// Copies that a playing film comes to within so many seconds are made at normal priority: without them a clip stands still.
const COPIED_SOON: i64 = 10;
/// And where there is none of a clip that comes in within so many, one picture of it is copied before all else. Not
/// sooner: a file with one key frame is read from its start for it, which takes half as long as all of its copies.
const NOTHING_YET: i64 = 1;
/// Of a film that was just opened, what shows within so many seconds of the playhead is copied before the rest is looked at:
/// about as much as there is room for.
const COPIED_FIRST: i64 = 60;

/// Pixels of a picture that is read whole, and of a canvas that is drawn whole, while the film plays in the viewer's full size.
pub(super) const FULL_HD: u64 = 1920 * 1088;

/// Into so many parts a clip is divided to find when a group shows it largest.
const BETWEEN: i64 = 16;

/// At what size a source is read.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum ReadAs {
    /// As it is in its file: for the picture of a place that is rested at.
    Whole,
    /// As small as it is shown while the film plays, or at least not much larger.
    Small,
    /// Whatever there is: a decoder that is open, or the picture itself in memory. A small one where there is neither.
    There,
}

/// Pieces of footage a film shows, by media and first source frame, with the first and last of its frames that show them,
/// and whether a clip does that plays from small copies: it goes backwards, or too many play at once.
pub(super) type Plan = HashMap<(String, i64), (i64, i64, bool)>;

/// A video on a part of a 3D scene, over the output frames `first .. end` its layer is there.
struct OnSurface<'a> {
    /// Its place among the layers.
    layer: usize,
    video: &'a crate::solid::Video,
    /// How many the scene has, and whether this one is many small pictures.
    count: usize,
    sheet: bool,
    media: &'a timeline::Media,
    first: i64,
    end: i64,
    /// When the layer appears.
    began: Time,
}

/// A revision of a project, read for one request of a live preview.
pub struct Film {
    project: String,
    revision: i64,
    path: PathBuf,
    /// The file's, from just before it was read.
    stamp: Option<Stamp>,
    conn: Connection,
    /// `conn` is of the file itself, not of a copy in memory.
    held: bool,
    /// There is room for a copy, and none yet.
    fits: bool,
    state_hash: String,
    state: State,
    library: Library,
    pub frames: i64,
    pub frame_rate: Time,
}

/// A project's size and time: while both are the same, so is all that is in it.
type Stamp = (u64, std::time::SystemTime);

fn stamp_of(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// A project as it was read into memory, for the next request of the same preview.
pub(super) struct InMemory {
    path: PathBuf,
    stamp: Stamp,
    conn: Connection,
}

/// So much is read before a look whether something else is wanted: a millisecond's or two.
const PIECE_READ: usize = 4 << 20;

impl Film {
    /// Go on from memory, so that nothing holds the project's file while the film plays or rests: on Windows an open
    /// file can't be replaced. Elsewhere it can, and one that has no room in the preview's memory stays open until the
    /// request ends. Nothing is changed when `stop` ends it, and the next call begins again.
    pub fn let_go(&mut self, stop: impl Fn() -> bool) {
        if !self.fits {
            return;
        }
        match self.in_memory(stop) {
            Ok(Some(memory)) => (self.conn, self.held, self.fits) = (memory, false, false),
            Ok(None) => {}
            Err(_) => self.fits = false,
        }
    }

    /// The file as it is, in one piece: SQLite's own copy is made page by page, and takes a tenth of a second to let go of.
    /// Not for Unix, where closing the file read here would take SQLite's locks off it.
    fn in_memory(&self, stop: impl Fn() -> bool) -> std::result::Result<Option<Connection>, Box<dyn std::error::Error>> {
        // Nobody saves to it meanwhile: a read keeps writers waiting, and what they left half done was put right by it.
        let reading = self.conn.unchecked_transaction()?;
        reading.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))?;
        let mut file = std::fs::File::open(&self.path)?;
        let size = usize::try_from(file.metadata()?.len())?;
        // SAFETY: any size may be asked for, and none given.
        let start = unsafe { rusqlite::ffi::sqlite3_malloc64(size as u64) }.cast::<u8>();
        let Some(start) = std::ptr::NonNull::new(start) else { return Err("no memory".into()) };
        // SAFETY: SQLite gave it just now, `size` bytes long, and it is freed with this.
        let bytes = unsafe { rusqlite::serialize::OwnedData::from_raw_nonnull(start, size) };
        for at in (0..size).step_by(PIECE_READ) {
            if stop() {
                return Ok(None);
            }
            let long = PIECE_READ.min(size - at);
            // SAFETY: within those bytes, which nothing else has yet, and written before they are looked at.
            let piece = unsafe {
                start.as_ptr().add(at).write_bytes(0, long);
                std::slice::from_raw_parts_mut(start.as_ptr().add(at), long)
            };
            file.read_exact(piece)?;
        }
        let mut memory = Connection::open_in_memory()?;
        memory.deserialize(rusqlite::DatabaseName::Main, bytes, true)?;
        // Beside it, as it can't be written to: which file it is of. See `store::file_of`.
        memory.execute_batch("PRAGMA temp_store = MEMORY; CREATE TEMP TABLE came_from (path TEXT)")?;
        memory.execute("INSERT INTO temp.came_from VALUES (?1)", [self.conn.path().unwrap_or_default()])?;
        Ok(Some(memory))
    }

    /// [`Film::let_go`] wherever this runs, and however much room there is. For tests.
    #[doc(hidden)]
    pub fn let_go_anyway(&mut self) {
        self.conn = self.in_memory(|| false).unwrap().unwrap();
        self.held = false;
    }

    /// Whether the project's file is still open for it.
    pub fn holds_file(&self) -> bool {
        self.held
    }

    pub fn revision(&self) -> i64 {
        self.revision
    }

    /// What tells its state from any other's, also from that of another film with as many steps.
    pub fn state_hash(&self) -> &str {
        &self.state_hash
    }
}

impl Workspace {
    /// Keep the decoders of a live preview until it rests, and more of them
    /// than between single calls.
    pub fn watch_live(&mut self) {
        self.warm.live = true;
        media::ask_early();
        self.live_limit(budget::limit(budget::memory()));
    }

    /// How large the preview is shown, in pixels, and at what part of that it is drawn while it plays and while
    /// somebody scrubs: 1 is all of it. From the next [`Workspace::live_film`] on.
    pub fn live_view(&mut self, view: (u32, u32), part: f64) {
        (self.live_asked, self.live_part) = (Some(view), part);
    }

    /// The size of such a picture. A clip shown small there loses nothing by a small copy.
    pub fn live_size(&self) -> Option<(u32, u32)> {
        self.live_view
    }

    /// `of` as it is read for `frame`.
    pub(super) fn at_size(&self, of: &Source, frame: i64, read: ReadAs) -> Source {
        let least = of.many.unwrap_or(0);
        let whole = Source { halved: least, ..of.clone() };
        if read == ReadAs::Whole {
            return whole;
        }
        let small = Source { halved: self.halved.get(&of.media).copied().filter(|_| of.clear.is_none()).unwrap_or(0).max(least), ..of.clone() };
        if read == ReadAs::Small || of.clear.is_some() {
            return small;
        }
        let held = |halved: &u32| self.sources.has(&Source { halved: *halved, ..of.clone() }.name(), frame);
        let there = self.warm.size_there(&small, frame).filter(|n| *n >= least).filter(|n| *n == small.halved || !held(&small.halved));
        let there = there.or_else(|| std::iter::once(small.halved).chain(least..=MOST_HALVED.max(least)).find(held));
        Source { halved: there.unwrap_or(small.halved), ..small }
    }

    /// The most bytes the live preview holds: its decoders, frames, small copies and ring together.
    pub fn live_limit(&mut self, limit: u64) {
        let shares = budget::shares(limit);
        (self.warm.most, self.warm.threads) = (shares.decoders, budget::THREADS[0]);
        self.live_shares = (shares.decoders, shares.pictures, shares.copies);
        self.live_scenes = (shares.scenes, shares.scenes);
        crate::solid::shelf::limit(shares.scenes);
        self.pictures.limit(shares.pictures);
        self.sources.limit(shares.frames);
        self.painted.limit(shares.copies / 2);
        self.small.limit(shares.copies - self.painted.bytes());
    }

    /// How many threads each decoder of the film gets, by the clips that play while it is open: from two
    /// seconds before its own shows until that ends. Who has none, but plays from small copies. How small each file is read. And the threads of a decoder that is for none of them.
    #[allow(clippy::type_complexity)]
    fn live_plan(&self, state: &State, library: &Library) -> Result<(Vec<(String, i64, i64, u32)>, HashSet<(String, bool)>, HashMap<String, u32>, u32)> {
        let tl = timeline::of(state)?;
        let hidden = |c: &Clip| tl.video_tracks.iter().any(|t| t.track == c.track && t.hidden);
        let mut reads: Vec<(&str, i64, i64)> = Vec::new();
        let (canvas, view) = (state.canvas, self.live_view);
        let smaller = view.map_or(1.0, |(w, h)| (f64::from(w) * f64::from(h) / (f64::from(canvas.width) * f64::from(canvas.height))).min(1.0));
        let mut needs: Vec<Need> = Vec::new();
        // By file and not by clip: a frame that two clips show is read once.
        let mut halved: HashMap<String, u32> = HashMap::new();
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
                let rate = video.frame_rate.as_f64() * if c.holds() { 0.0 } else { c.speeds()?.1.as_f64().abs() };
                let load = budget::load(rate, pixels, media.info.bytes as f64 * 8.0 / video.frames.max(1) as f64);
                let shown = Self::shown_at_most(tl, nth, library, state.canvas)? * smaller;
                // What is worked out of a clip's own pixels, as along the edge of a cutout, needs them all.
                // And in the full size only a file larger than that is read smaller: any other plays exactly as it is exported.
                let whole = self.live_part >= 1.0 && u64::from(video.width) * u64::from(video.height) <= FULL_HD;
                let small = if whole || clear || c.backwards() || c.mask.as_ref().is_some_and(|m| m.matte.is_some()) { 0 } else { halvings((video.width, video.height), shown) };
                halved.entry(hash.clone()).and_modify(|n| *n = small.min(*n)).or_insert(small);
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
        // The videos on 3D scenes: no copy of them is made.
        for f in Self::films_of(state, library)? {
            let (Some(video), Some(until)) = (f.media.info.video.as_ref(), Time::int(f.end).over(tl.frame_rate).ok()) else { continue };
            let shows = Time::int(f.first).over(tl.frame_rate)?;
            let pixels = budget::weight(u64::from(video.width) * u64::from(video.height), video.clear == Some(true));
            let load = budget::load(video.frame_rate.as_f64() * f.video.speed.as_f64(), pixels, f.media.info.bytes as f64 * 8.0 / video.frames.max(1) as f64);
            let shown = f64::from(canvas.width) * f64::from(canvas.height) * smaller;
            // One of them may fill the picture, and no more is known here. In the full size it is read as it is exported.
            let small = if self.live_part >= 1.0 { 0 } else { halvings((video.width, video.height), shown) };
            halved.entry(f.video.media.clone()).and_modify(|n| *n = small.min(*n)).or_insert(small);
            needs.push(Need { from: shows.minus(Time::int(AHEAD_SECONDS))?, shows, until, pixels, load, shown, fits_copy: None });
            of.push(Vec::new());
            reads.push((f.video.media.as_str(), 0, f.media.index.pts.len() as i64 - 1));
        }
        // Without a preview that is watched there is no limit to keep to.
        let mut copied = if self.warm.live { allot::copied(&needs, self.warm.most, budget::cores()) } else { vec![false; needs.len()] };
        // Paused, those that play from copies are read too. Too many at once get one thread each; otherwise as many as
        // they would have to play.
        let paused = match copied.contains(&true) {
            true => 1,
            false => allot::threads(&needs, self.warm.most).into_iter().min().unwrap_or(budget::THREADS[0]),
        };
        // In a picture so small that a copy loses nothing in it, one that is there spares all the decoding.
        if self.live_part < 1.0 {
            for ((copied, need), (media, first, last)) in copied.iter_mut().zip(&needs).zip(&reads) {
                *copied |= need.fits_copy == Some(true) && self.small.whole(media, *first, *last);
            }
        }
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
        Ok((plan, small, if self.warm.live { halved } else { HashMap::new() }, paused))
    }

    /// These play from small copies from now on: what is copied first goes by that.
    fn plays_small(&mut self, small: HashSet<(String, bool)>) {
        if small != self.from_small {
            (self.from_small, self.small_plan) = (small, None);
        }
    }

    /// The pixels of the canvas a clip takes when it is largest: at its ends, at the keys of its size and, where
    /// groups may move it, at places between.
    fn shown_at_most(tl: &Timeline, clip: usize, library: &Library, canvas: Canvas) -> Result<f64> {
        let c = &tl.clips[clip];
        let first = timeline::frame_at_or_after(tl, c.start)?;
        let last = (timeline::frame_at_or_after(tl, c.start.plus(c.duration)?)? - 1).max(first);
        let mut most = 0.0f64;
        let keys = c.keyframes.iter().filter(|l| l.property == Animated::Scale).flat_map(|l| &l.keys);
        let keys = keys.map(|key| timeline::frame_at_or_after(tl, c.start.plus(key.at)?)).collect::<Result<Vec<_>>>()?;
        let between = (1..BETWEEN).filter(|_| !tl.around.is_empty()).map(|n| first + (last - first) * n / BETWEEN);
        for k in [first, last].into_iter().chain(between).chain(keys.into_iter().filter(|k| (first..=last).contains(k))) {
            let placed = timeline::placed_at_frame(tl, clip, library, canvas, k)?;
            most = most.max(placed.width * placed.height * placed.transform.scale.powi(2));
        }
        Ok(most)
    }

    /// Whether the film plays from now on. Then the decoders read on further before
    /// others are started, every clip gets one that stays, and no small copies are made but
    /// for clips that play from them.
    pub fn live_playing(&mut self, playing: bool) {
        (self.warm.playing, self.warm.arriving) = (playing, playing);
        self.standing.clear();
        self.asked_keys.clear();
        self.keys.clear();
        self.begun_with.clear();
        if playing {
            crate::solid::shelf::let_go();
            let plan = self.small_plan.as_ref().map(|(.., plan)| plan);
            self.small.halt_but(|piece| plan.and_then(|plan| plan.get(piece)).is_some_and(|(.., played)| *played));
        }
    }

    /// The project that was watched is closed: let go of the small copies of its footage.
    pub fn live_closed(&mut self) {
        self.small.clear();
        self.small_plan = None;
    }

    /// Whether the making of small copies stands still, because somebody waits for a sharp picture.
    pub fn live_copies_wait(&mut self, on: bool) {
        self.small.hold(on);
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
        next.scenes_unready = self.scenes_unready;
        if let Some((dir, _)) = self.small.shelf() {
            next.keep_copies(dir);
        }
        next.watch_live();
        *self = next;
        Ok(true)
    }

    /// Read a revision of a project, the head without one.
    pub fn live_film(&mut self, project: &str, revision: Option<i64>) -> Result<Film> {
        let path = self.root.existing(project, "toma")?;
        let stamp = stamp_of(&path);
        let kept = self.live_kept.take().filter(|k| k.path == path && Some(k.stamp) == stamp);
        let kept = kept.and_then(|k| self.film(&k.conn, revision).ok().map(|read| (k.conn, read)));
        let held = kept.is_none();
        let (conn, (revision, state, state_hash)) = match kept {
            Some(kept) => kept,
            None => {
                let conn = store::open(&path)?;
                let read = self.film(&conn, revision)?;
                (conn, read)
            }
        };
        // Asked for with every picture, and the same until an edit.
        let state = match self.live_seen.take().filter(|(of, _)| *of == state_hash) {
            Some((_, seen)) => seen,
            None => crate::placed::seen(state)?,
        };
        self.live_seen = (!timeline::of(&state)?.placed.is_empty()).then(|| (state_hash.clone(), state.clone()));
        let frame_rate = timeline::of(&state)?.frame_rate;
        let frames = timeline::frames(&state)?;
        let library = self.library_of(&conn, Some(path.clone()))?;
        // A film with pictures in it keeps room for them, taken from the decoders, and so does the project's own copy.
        let (decoders, pictures, _) = self.live_shares;
        let copy = stamp.map(|(bytes, _)| bytes).filter(|bytes| self.warm.live && *bytes <= budget::project(decoders)).unwrap_or(0);
        if self.warm.live {
            let some = timeline::of(&state)?.clips.iter().any(|c| c.still);
            let scenes = state.layers.iter().any(|l| matches!(l, crate::contract::Layer::Scene(_)));
            let left = decoders - copy - if some { pictures as u64 } else { 0 };
            // On a small computer one clip still has its decoder, and the scenes what that leaves.
            let spare = left.saturating_sub(budget::decoder(1920 * 1080, 1));
            self.live_scenes.1 = if scenes { self.live_scenes.0.min(spare as usize) } else { 0 };
            self.warm.most = left - self.live_scenes.1 as u64;
            // At once: what a film opened before had unpacked is the decoders' now.
            crate::solid::shelf::limit(self.live_scenes.1);
            self.scenes_counted = None;
        }
        let (full, whole) = ((state.canvas.width, state.canvas.height), self.live_part >= 1.0);
        let small = u64::from(full.0) * u64::from(full.1) > FULL_HD || !whole;
        self.live_view = self.live_asked.map(|view| if small { Smaller::size(full, view, self.live_part) } else { view });
        let (plan, small, halved, paused) = self.live_plan(&state, &library)?;
        self.halved = halved;
        self.warm.plan = plan;
        self.plays_small(small);
        self.warm.threads = self.warm.plan.iter().map(|(.., n)| *n).min().unwrap_or(paused).min(paused);
        Ok(Film { project: project.to_string(), revision, path, stamp, conn, held, fits: held && copy > 0, state_hash, state, library, frames, frame_rate })
    }

    /// The request is done: what it has of the project in memory is for the next one, as long as the file stays as it is.
    pub fn live_keep(&mut self, film: Film) {
        if let (false, Some(stamp)) = (film.held, film.stamp) {
            self.live_kept = Some(InMemory { path: film.path, stamp, conn: film.conn });
        }
    }

    /// One frame as RGBA, `view` pixels large: what [`Workspace::render_frame_pixels`] draws, made smaller on the card.
    /// While the film plays, footage is read no larger than it is shown, and with a part of the viewer's size asked for
    /// ([`Workspace::live_view`]) the whole frame is drawn at that size.
    pub fn live_frame(&mut self, film: &Film, frame: i64, view: (u32, u32)) -> Result<Arc<Vec<u8>>> {
        if !(0..film.frames).contains(&frame) {
            return Err(Error::new(Code::InvalidRequest, format!("frame {frame} is outside the timeline, which has frames 0 .. {}", film.frames)));
        }
        let mut out = None;
        let soft = self.soft.is_some();
        self.passing |= self.warm.playing;
        self.view = Some(view);
        // Seen for a moment: with as few looks at a 3D scene as a draft has.
        self.coarse = (self.passing && self.live_part < 1.0).then_some(Coarse::Draft(1.0));
        let done = self.frames(&film.conn, &film.state, &film.library, frame, frame + 1, false, |_, pixels| {
            out = Some(pixels.clone());
            Ok(())
        });
        (self.view, self.coarse, self.passing) = (None, None, false);
        // Painted masks take their room from the small copies.
        if self.warm.live {
            self.small.limit(self.live_shares.2 - self.painted.bytes());
        }
        done?;
        if self.warm.live {
            self.scenes_ahead(film, frame)?;
        }
        // From the first sharp frame on.
        self.warm.arriving &= soft;
        out.ok_or_else(|| Error::new(Code::Render, "the frame was not rendered"))
    }

    /// Have the pictures of the 3D scenes that come in next, within two seconds, unpacked beside this, and let the
    /// triangles and pictures of the film's scenes together take no more than their share.
    pub(crate) fn scenes_ahead(&mut self, film: &Film, frame: i64) -> Result<()> {
        use crate::contract::Layer;
        let until = frame + film.frame_rate.num().div_euclid(film.frame_rate.den()).max(1) * 2;
        let (mut some, mut next, mut soon) = (false, i64::MAX, Vec::new());
        for layer in film.state.layers.iter().filter(|l| matches!(l, Layer::Scene(_))) {
            some = true;
            // One of a scene comes in with that at the earliest, and not at all after it.
            let of = crate::placed::of(timeline::of(&film.state)?, layer.id());
            let first = pose::span(layer, film.frame_rate)?.map(|s| s.first).into_iter().chain(of.map(|p| p.first)).max().filter(|first| of.is_none_or(|p| *first < p.end));
            let Some(first) = first.filter(|first| *first > frame && *first <= until && *first <= next) else { continue };
            if first < next {
                (next, soon) = (first, Vec::new());
            }
            soon.push(layer);
        }
        if !some {
            return Ok(());
        }
        // Laid out now if they are not yet. What fails is told by the frame that needs it.
        let state = &film.state;
        let mut next_laid = Vec::new();
        for layer in soon.iter().filter(|l| !order::hidden(state, l)) {
            let (layer, state, of) = Self::laid_in_its_own(state, layer);
            let key = Self::laid_key(&film.conn, layer, state, Some(film.frame_rate), &Leads::new());
            if !self.laid.contains_key(&key) {
                let Ok(drawn) = Self::lay_with(&mut Assets::new(&film.conn, &mut self.fonts), layer, state, Some(film.frame_rate), &Leads::new()) else { continue };
                let drawn = Drawn { whose: of.map(|p| p.sequence.clone()), ..drawn };
                // In place of the way it was: models are large.
                self.laid.retain(|_, d| d.called() != drawn.called());
                self.laid.insert(key.clone(), Arc::new(drawn));
                (self.laid_all, self.scenes_counted) = (None, None);
            }
            next_laid.extend(self.laid.get(&key).cloned());
        }
        let counted = Some((film.project.clone(), film.revision));
        if self.scenes_counted != counted {
            let mut seen = HashSet::new();
            let triangles: usize = self.laid.values().filter_map(|d| match &d.laid {
                Laid::Scene(laid, _) => Some(laid.shapes(&mut seen)),
                _ => None,
            }).sum();
            // However many there are, what is on screen is not unpacked anew for each frame.
            crate::solid::shelf::limit(self.live_scenes.1.saturating_sub(triangles).max(self.live_scenes.1 / 4));
            self.scenes_counted = counted;
        }
        let comes = Some((film.project.clone(), film.revision, next)).filter(|_| !soon.is_empty());
        // What the card has already stays there until then, and is not unpacked for it again.
        let mut next: Vec<_> = next_laid.iter().filter_map(|d| if let Laid::Scene(l, _) = &d.laid { Some((l.drawn(), l.leaves())) } else { None }).collect();
        if let Some(renderer) = self.renderer.as_mut() {
            next.retain(|(shapes, _)| !renderer.touch(shapes));
        }
        if comes.is_some() && self.scene_ahead != comes {
            let leaves: Vec<_> = next.iter().flat_map(|(_, leaves)| leaves).cloned().collect();
            // On the card, or without pictures: looked at again with the next frame, as a card short of memory may let it go.
            if leaves.is_empty() || !crate::solid::shelf::ahead(leaves) {
                self.scene_ahead = None;
                return Ok(());
            }
        }
        self.scene_ahead = comes;
        Ok(())
    }

    /// Every clip that shows in frames `first .. end`, and the matte it reads,
    /// with the source frame it shows first there, and the frame of the film that
    /// does: the soonest first. Without `all`, only those a decoder reads on through, which
    /// is none that goes backwards, and none that plays from small copies. Paused, one of those
    /// keeps the decoder it has in the picture: it is stepped through. `read`: at what size.
    fn live_shown(&mut self, film: &Film, first: i64, end: i64, all: bool, read: ReadAs) -> Result<Vec<(Source, i64, i64)>> {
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
                let Ok(file) = self.locate_in(&media.info, &mut folders) else { continue };
                let clear = clear_of(c, video).filter(|_| own);
                let of = Source { media: hash.clone(), file, width: video.width, height: video.height, clear, halved: 0, many: None };
                shown.push((if own { self.at_size(&of, frame, read) } else { of }, frame, at));
            }
        }
        // Those on 3D scenes have no small copies, which is what `all` asks for.
        if !all {
            shown.extend(self.live_films(film, first, end, read)?);
            // What comes first is opened first.
            shown.sort_by_key(|(.., at)| *at);
        }
        Ok(shown)
    }

    /// The videos on the 3D scenes that show in a film, each over the frames its layer is there.
    fn films_of<'a>(state: &'a State, library: &'a Library) -> Result<Vec<OnSurface<'a>>> {
        let (rate, frames) = (timeline::of(state)?.frame_rate, timeline::frames(state)?);
        let mut out = Vec::new();
        for (i, layer) in state.layers.iter().enumerate().filter(|(_, l)| !order::hidden(state, l)) {
            let Layer::Scene(s) = layer else { continue };
            let span = pose::span(layer, rate)?;
            let (first, end) = (span.map_or(0, |s| s.first), span.and_then(|s| s.end).unwrap_or(frames).min(frames));
            let (first, end) = crate::placed::of(timeline::of(state)?, layer.id()).map_or((first, end), |p| (first.max(p.first), end.min(p.end)));
            let began = layer.time().map_or(Time::ZERO, |(start, _)| start);
            // One that is not imported any more is said when it is drawn.
            let count = s.scene.videos().count();
            let sheet = |part: &String| s.scene.parts.get(part).is_some_and(|p| p.sheet.is_some());
            out.extend(s.scene.videos().filter(|_| first < end).filter_map(|(part, video)| Some(OnSurface { layer: i, video, count, sheet: sheet(part), media: library.get(&video.media)?, first, end, began })));
        }
        Ok(out)
    }

    /// Of those the ones in frames `first .. end`: their files, the source frame each comes in with, and when. `read`: at what size.
    fn live_films(&mut self, film: &Film, first: i64, end: i64, read: ReadAs) -> Result<Vec<(Source, i64, i64)>> {
        let mut folders = HashMap::new();
        let mut out = Vec::new();
        let films: Vec<OnSurface> = Self::films_of(&film.state, &film.library)?.into_iter().filter(|f| first.max(f.first) < end.min(f.end)).collect();
        if films.is_empty() {
            return Ok(out);
        }
        // A layer behind a clip that fills the canvas shows nothing.
        let stacks = timeline::stacks(timeline::of(&film.state)?, &film.library, film.state.canvas, first, end)?;
        let seats = (first..).zip(&stacks).map(|(k, stack)| order::seats(&film.state, &film.library, stack, k)).collect::<Result<Vec<_>>>()?;
        for f in films {
            let Some(video) = f.media.info.video.as_ref() else { continue };
            let Some(at) = (first.max(f.first)..end.min(f.end)).find(|k| seats[(k - first) as usize][f.layer].is_some()) else { continue };
            let Ok(file) = self.locate_in(&f.media.info, &mut folders) else { continue };
            let of = shared(film_source(&f.media.info, video, file), f.count, f.sheet);
            let shows = |k: i64| f.video.frame(&f.media.index, Time::int(k).over(film.frame_rate)?.minus(f.began)?, video.end);
            let mut last = shows(at)?;
            out.push((self.at_size(&of, last, read), last, at));
            if f.video.end == crate::solid::End::Loop {
                // Where it begins again it needs a decoder that stands there, beside the one that comes to its end.
                for k in at + 1..end.min(f.end) {
                    let now = shows(k)?;
                    if now < last {
                        out.push((self.at_size(&of, now, read), now, k));
                        break;
                    }
                    last = now;
                }
            }
        }
        Ok(out)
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
            // One that is open already for a clip that comes in soon serves it at whatever size it reads.
            let (read, next) = if self.warm.playing { (ReadAs::There, ReadAs::There) } else { (ReadAs::Whole, ReadAs::Small) };
            let now = self.live_shown(film, frame, (frame + 1).min(film.frames), false, read)?;
            let soon = self.live_shown(film, frame + 1, Self::live_until(film, frame)?, false, next)?;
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
        let shown = self.live_shown(film, frame, frame + 1, false, ReadAs::Small)?;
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

    /// The preview was just asked for at another size: decoders that give the clips in the picture at the one
    /// before go on until some of the new size, opened for `place`, are there. False when all are right. Also where there
    /// is no room for both, as with a file of 4K: those of before are let go of then, and the next frame opens its own.
    pub fn live_resize(&mut self, film: &Film, frame: i64, place: i64) -> Result<bool> {
        let shown = self.live_shown(film, frame, frame + 1, false, ReadAs::Small)?;
        let other: Vec<(&Source, i64)> = shown.iter().filter(|(of, source, _)| self.warm.size_there(of, *source).is_some_and(|n| n != of.halved)).map(|(of, source, _)| (of, *source)).collect();
        if other.is_empty() || place >= film.frames {
            return Ok(false);
        }
        if !self.warm.room_for(&other) {
            other.iter().for_each(|(of, _)| self.warm.drop_other_sizes(of));
            return Ok(false);
        }
        self.live_leap(film, place)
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
        let shown = self.live_shown(film, frame, frame + 1, false, ReadAs::There).ok()?;
        let wants: Vec<Want> = shown.iter().map(|(of, source, _)| Want { of, frame: *source, within: PLAY_REACH }).collect();
        self.warm.furthest(&wants)
    }

    /// Whether a decoder is open that has no picture yet.
    pub fn live_starting(&self) -> bool {
        self.warm.starting()
    }

    /// The film played here a moment ago and only its size or quality is another: small copies stand in for
    /// decoders that are still to be opened, rather than that the first picture is waited for. False, and it is waited for as
    /// at any other place, when a clip is to play from its copies and has none here: there would be nothing to show of it.
    pub fn live_goes_on(&mut self, film: &Film, frame: i64) -> bool {
        let Ok(all) = self.live_shown(film, frame, frame + 1, true, ReadAs::There) else { return false };
        let Ok(read) = self.live_shown(film, frame, frame + 1, false, ReadAs::There) else { return false };
        let has = |(of, source, _): &(Source, i64, i64)| read.iter().any(|(o, s, _)| (o, s) == (of, source)) || self.small.get(&of.copies(), *source).is_some();
        let on = all.iter().all(has);
        self.warm.arriving &= !on;
        on
    }

    /// Before the sharp picture of `frame` is read: where memory has no room for the decoders of that beside those that
    /// playing on from here would read, these make place.
    pub fn live_make_room(&mut self, film: &Film, frame: i64) {
        let Ok(shown) = self.live_shown(film, frame, frame + 1, false, ReadAs::Whole) else { return };
        let have = self.warm.have(&self.live_wants(&shown, frame));
        let missing: Vec<(&Source, i64)> = shown.iter().zip(have).filter(|((of, source, _), have)| !have && !self.sources.has(&of.name(), *source)).map(|((of, source, _), _)| (of, *source)).collect();
        if !missing.is_empty() && !self.warm.room_for(&missing) {
            missing.iter().for_each(|(of, _)| self.warm.drop_other_sizes(of));
        }
    }

    /// The other way round, once nobody steps on from `frame` any more. True when some made place: then
    /// [`Workspace::live_ahead`] opens those that playing on will read.
    pub fn live_swap(&mut self, film: &Film, frame: i64) -> bool {
        let Ok(next) = self.live_shown(film, frame + 1, (frame + 2).min(film.frames), false, ReadAs::Small) else { return false };
        let have = self.warm.have(&self.live_wants(&next, frame + 1));
        let missing: Vec<(&Source, i64)> = next.iter().zip(have).filter(|(_, have)| !have).map(|((of, source, _), _)| (of, *source)).collect();
        let crowded = !missing.is_empty() && !self.warm.room_for(&missing);
        if crowded {
            missing.iter().for_each(|(of, _)| self.warm.drop_other_sizes(of));
        }
        crowded
    }

    /// Whether the clock has come to the frame that is drawn next. Then a clip whose decoder has no
    /// picture yet shows its small copy, if there is one, instead of being waited for.
    pub fn live_hurry(&mut self, late: bool) {
        self.hurried = late;
    }

    /// Let go of the decoders [`Workspace::live_leap`] opened for `frame` that have no picture yet: those behind go on.
    pub fn live_stay(&mut self, film: &Film, frame: i64) {
        if let Ok(shown) = self.live_shown(film, frame, frame + 1, false, ReadAs::Small) {
            let wants: Vec<Want> = shown.iter().map(|(of, source, _)| Want { of, frame: *source, within: READY }).collect();
            self.warm.unstarted(&wants);
        }
    }

    /// Whether the decoders [`Workspace::live_leap`] opened for `frame` have their first picture ready.
    pub fn live_there(&mut self, film: &Film, frame: i64) -> bool {
        let Ok(shown) = self.live_shown(film, frame, frame + 1, false, ReadAs::Small) else { return true };
        let wants: Vec<Want> = shown.iter().map(|(of, source, _)| Want { of, frame: *source, within: READY }).collect();
        self.warm.there(&wants)
    }

    /// Whether no decoder that `frame` is read from has yet to give its first picture. One that is not
    /// open counts as ready: nothing comes of waiting for it.
    pub fn live_ready(&mut self, film: &Film, frame: i64) -> bool {
        let Ok(shown) = self.live_shown(film, frame, frame + 1, false, ReadAs::There) else { return true };
        // As far on as the frame itself looks for one, not only right where it was opened.
        self.warm.there(&self.live_wants(&shown, frame))
    }

    /// Open the clips that come in within two seconds after `frame`, so that
    /// playing on does not wait for them. Stops when `stop` says so. A clip
    /// that cannot be opened is left for the frame that needs it to report.
    pub fn live_ahead(&mut self, film: &Film, frame: i64, stop: impl Fn() -> bool) -> Result<()> {
        // Paused, what playing on from here will read; as it plays, what it reads now goes on.
        let read = if self.warm.playing { ReadAs::There } else { ReadAs::Small };
        let soon = self.live_shown(film, frame + 1, Self::live_until(film, frame)?, false, read)?;
        let wants = self.live_wants(&soon, frame + 1);
        // Paused, the decoders of the sharp picture stay for a step to the next. Where those to play from have no room
        // beside them, see [`Workspace::live_swap`].
        let steps = if self.warm.playing { Vec::new() } else { self.live_shown(film, frame + 1, (frame + 2).min(film.frames), false, ReadAs::Whole)? };
        self.warm.only(&self.live_wants(&steps, frame + 1), &wants);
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

    /// Get the 3D scenes that are not on screen ready on the card, the nearest to `frame` first and as many as it keeps, so
    /// that a jump to one does not wait for its pictures. What a film without any left there goes.
    pub fn live_scenes(&mut self, film: &Film, frame: i64, stop: impl Fn() -> bool) -> Result<()> {
        let mut near = Vec::new();
        if self.scenes_unready {
            return Ok(());
        }
        // Only what shows is laid out for a frame, and which scenes the film has is told by those laid out: all of them, or
        // the others would be taken for gone and thrown off the card.
        if !self.live_prepare(film, &stop) {
            return Ok(());
        }
        for layer in film.state.layers.iter().filter(|l| matches!(l, crate::contract::Layer::Scene(_))) {
            let Some(span) = pose::span(layer, film.frame_rate)? else { continue };
            let (own, _, of) = Self::laid_in_its_own(&film.state, layer);
            // One in a scene of the film is there only while a clip shows that.
            let first = of.map_or(span.first, |p| span.first.max(p.first));
            let end = of.map(|p| p.end).into_iter().chain(span.end).min();
            if end.is_some_and(|end| end <= first) {
                continue;
            }
            near.push((if first > frame { first - frame } else { end.map_or(0, |end| (frame + 1 - end).max(0)) }, (of.map(|p| p.sequence.as_str()), own.id())));
        }
        near.sort();
        let mut known = HashSet::new();
        let shapes = |called: (Option<&str>, &str)| self.laid.values().find(|d| d.called() == called).and_then(|d| if let Laid::Scene(laid, _) = &d.laid { Some(laid.drawn()) } else { None });
        // A scene of the film that shows twice has its own on the card once.
        let scenes: Vec<_> = near.into_iter().filter(|(_, called)| known.insert(*called)).filter_map(|(_, called)| shapes(called)).collect();
        let done = self.renderer.as_mut().map_or(Ok(()), |r| r.prepare(&scenes, &stop));
        self.scenes_unready = done.is_err();
        done.map_err(|e| self.let_go(e, &[]))
    }

    /// Compile the effect files of the whole film, so that none is compiled while it plays.
    /// Those that are compiled already take no time. False when `stop` ended it.
    pub fn live_effects(&mut self, film: &Film, stop: impl Fn() -> bool) -> Result<bool> {
        let stacks = timeline::stacks(timeline::of(&film.state)?, &film.library, film.state.canvas, 0, film.frames)?;
        self.compile_each(&film.conn, &film.state, &stacks, Some((0, film.frames)), stop)
    }

    /// Lay the film's words, graphics and 3D scenes out, before a frame is asked for or playing comes to them.
    /// Those that are laid out already take no time. False when `stop` ended it. What fails is told by the frame that needs it.
    pub fn live_prepare(&mut self, film: &Film, stop: impl Fn() -> bool) -> bool {
        self.laid_for(&film.conn);
        if self.laid_all.as_deref() == Some(film.state_hash()) {
            return true;
        }
        let all = self.lay_ahead(&film.conn, &film.state, stop);
        self.laid_all = all.then(|| film.state_hash().to_string());
        all
    }

    /// Read the effect files of the whole film. What fails is told by the frame that needs it.
    pub fn live_effect_files(&mut self, film: &Film) {
        if let Ok(stacks) = timeline::of(&film.state).and_then(|tl| timeline::stacks(tl, &film.library, film.state.canvas, 0, film.frames)) {
            let _ = self.effect_files(&film.conn, &film.state, &stacks, Some((0, film.frames)), None);
        }
    }

    /// Have small copies made of the footage the film shows, what is nearest to `frame` first.
    /// While it plays, only of what clips come to that play from them. Those come first at any time.
    pub fn live_copies(&mut self, film: &Film, frame: i64) -> Result<()> {
        self.copies_of(film, frame, (0, film.frames), true)
    }

    /// The same for a film that was just opened, when somebody waits for its pictures: only what shows within
    /// [`COPIED_FIRST`] of `frame`, for to look a long film through takes a tenth of a second. Without `make`
    /// none are made, and only those that are on disk are read.
    pub fn live_copies_first(&mut self, film: &Film, frame: i64, make: bool) -> Result<()> {
        let around = Time::int(COPIED_FIRST).times(film.frame_rate)?.ceil();
        let first = (frame - around).clamp(0, film.frames);
        self.copies_of(film, frame, (first, (frame + around).clamp(first, film.frames)), make)
    }

    fn copies_of(&mut self, film: &Film, frame: i64, span: (i64, i64), make: bool) -> Result<()> {
        let clock = crate::timing::start();
        let tl = timeline::of(&film.state)?;
        let playing = self.warm.playing;
        if playing && self.from_small.is_empty() && !tl.clips.iter().any(|c| c.stream == Stream::Video && c.backwards()) {
            return Ok(());
        }
        if !self.small_plan.as_ref().is_some_and(|(p, h, v, s, _)| (p, h, *v, *s) == (&film.project, &film.state_hash, self.live_view, span)) {
            let mut plan = Plan::new();
            for (k, stack) in (span.0..).zip(timeline::stacks(tl, &film.library, film.state.canvas, span.0, span.1)?) {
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
            self.small_plan = Some((film.project.clone(), film.state_hash.clone(), self.live_view, span, plan));
        }
        if !playing && make {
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
            let of = Source { media: hash, file, width: video.width, height: video.height, clear: None, halved: 0, many: None };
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
        self.small.want(alone.into_iter().chain(pieces), near, make);
        crate::timing::add("beside: plan the small copies", clock);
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
    /// quick: its footage is in memory, or a decoder has it next. With a part of the viewer's size asked for it is
    /// drawn at that, from whatever is quickest, and there always is one.
    pub fn live_soft(&mut self, film: &Film, frame: i64, view: (u32, u32)) -> Result<Option<Arc<Vec<u8>>>> {
        if !(0..film.frames).contains(&frame) {
            return Ok(None);
        }
        // A video on a 3D scene that has to be waited for makes this no quicker.
        let read = if self.live_part < 1.0 { ReadAs::There } else { ReadAs::Whole };
        if !self.live_films(film, frame, frame + 1, read)?.iter().all(|(of, source, _)| self.warm.ready(of, *source) || self.sources.get(&of.name(), *source).is_some()) {
            return Ok(None);
        }
        let quick = |ws: &Workspace, shown: &[(Source, i64, i64)]| shown.iter().all(|(of, source, _)| ws.warm.ready(of, *source) || ws.sources.has(&of.name(), *source));
        let whole = self.live_shown(film, frame, frame + 1, true, ReadAs::Whole)?;
        if self.live_part >= 1.0 && quick(self, &whole) {
            return Ok(None);
        }
        // Worked out from those: to ask again would be to look at every file on disk again, at each step of a dragging hand.
        let shown: Vec<(Source, i64, i64)> = whole.into_iter().map(|(of, source, at)| (self.at_size(&of, source, ReadAs::There), source, at)).collect();
        if quick(self, &shown) {
            self.passing = true;
            return self.live_frame(film, frame, view).map(Some);
        }
        let mut soft = HashMap::new();
        for (of, source, _) in shown {
            let Some(picture) = self.small.get(&of.copies(), source) else {
                if self.live_part >= 1.0 {
                    return Ok(None);
                }
                // Read small, which is less than the sharp one takes. Its decoder is the one that playing on from here needs.
                self.passing = true;
                return self.live_frame(film, frame, view).map(Some);
            };
            soft.insert((of.name(), source), Arc::new(picture));
        }
        self.soft = Some(soft);
        self.passing = true;
        let drawn = self.live_frame(film, frame, view);
        self.soft = None;
        drawn.map(Some)
    }

    /// How often each side of a file is halved as it is read while the film plays, by its hash. For tests.
    #[doc(hidden)]
    pub fn live_halved(&self) -> &HashMap<String, u32> {
        &self.halved
    }

    /// Small copies made, and the bytes they take. For tests.
    #[doc(hidden)]
    pub fn live_copied(&self) -> (usize, usize) {
        self.small.held()
    }

    /// Nobody is watching: let go of the open clips, the project and the frames kept in
    /// memory and the card's memory. The card itself stays ready, and so do the
    /// small copies made so far.
    pub fn live_rest(&mut self) {
        self.live_kept = None;
        self.small.halt();
        self.warm.clear();
        self.sources.clear();
        self.pictures.clear();
        self.painted.clear();
        self.cues.clear();
        crate::solid::shelf::clear();
        self.scene_ahead = None;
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

    /// How many layers are held laid out. For tests.
    #[doc(hidden)]
    pub fn layers_held(&self) -> usize {
        self.laid.len()
    }

    /// Bytes of the pictures of 3D scenes that are unpacked, and how many may be. For tests.
    #[doc(hidden)]
    pub fn scene_pictures_held(&self) -> usize {
        crate::solid::shelf::kept()
    }

    /// Bytes of 3D scenes on the card. For tests.
    #[doc(hidden)]
    pub fn scenes_on_card(&self) -> u64 {
        self.renderer.as_ref().map_or(0, |r| r.scenes_held())
    }

    #[doc(hidden)]
    pub fn scene_pictures_share(&self) -> usize {
        self.live_scenes.1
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

/// How often each side of a picture can be halved as it is read and still have all the pixels it is shown with, or
/// nearly: sizes on the screen are rounded.
fn halvings((width, height): (u32, u32), shown: f64) -> u32 {
    let enough = |n: &u32| f64::from(width) * f64::from(height) / f64::from(1u32 << (2 * n)) >= 0.96 * shown && (width.min(height) >> n) >= 16;
    (1..=MOST_HALVED).take_while(enough).last().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn footage_is_read_no_smaller_than_it_is_shown() {
        let (hd, uhd) = ((1920, 1080), (3840, 2160));
        let shown = |w: u32, h: u32| f64::from(w * h);
        assert_eq!([halvings(hd, shown(1920, 1080)), halvings(hd, shown(1600, 900)), halvings(hd, shown(800, 450)), halvings(hd, shown(400, 226))], [0, 0, 1, 2]);
        assert_eq!([halvings(uhd, shown(1920, 1080)), halvings(uhd, shown(960, 540)), halvings(uhd, shown(480, 270)), halvings(uhd, shown(100, 60))], [1, 2, 3, 3]);
        // Enlarged on the canvas it needs more than it has; and a tiny one stays as it is.
        assert_eq!([halvings(hd, 9.0e6), halvings((40, 24), 1.0)], [0, 0]);
    }
}
