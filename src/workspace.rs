//! The SDK: typed calls over projects inside one workspace root. The MCP
//! service calls [`Workspace::execute`], which dispatches to these same methods.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime};

use rusqlite::Connection;
use sha2::{Digest, Sha256};

use crate::contract::*;
use crate::copying::{Beside, Copies};
use crate::effects::Rgb;
use crate::frames::Frames;
use crate::hold::{self, Lead, Leads};
use crate::ink::{self, Tint};
use crate::live::budget;
use crate::media::{Ahead, Encoder, Format, FrameReader, SoundReader};
use crate::pose::{self, Pose, Poser};
use crate::sheet::{self as lying, Sheet};
use crate::ramp;
use crate::motion::rig::{self, PathRig, TextRig};
use crate::cache::{self, FrameCache, Key};
use crate::paths::{clone_file, from_beside, placed, portable_name, room_for, room_in, Kept, Root};
use crate::picture::Look;
use crate::placed::Placed as InFilm;
use crate::telling::{Reading, Telling};
use crate::pictures::{Pictures, Wanted};
use crate::watch::Watches;
use crate::render::{GpuFault, Group, Image, Looks, Paint, Pixels, Plate, Renderer, Scope, Side, Smaller};
use crate::shutter::Move;
use crate::small::Small;
use crate::solid::draw::Coarse;
use crate::state::{hex, parse_color, sha256_hex};
use crate::effects::look::{self, Step};
use crate::timeline::{self, Library, Placed, Stack};
use crate::sounds::shape::Chain;
use crate::{cutout, groups, locks, mask, order, audio, export, image, media, limiter, listen, peaks, take::{Take, BLOCK}, resample, shape, stall, store, svg, text, timing, whole, yuv, yuv_pass};

mod beating;
mod brief;
mod bringing;
mod effects;
mod following;
mod forecast;
mod landed;
mod live;
mod parts;
mod cueing;
mod sheet;
mod shots;
mod speech;
mod start;
mod tightening;
pub use sheet::Moments;

pub use live::Film;
use live::ReadAs;

/// Longest range one render or comparison accepts.
const MAX_RANGE_FRAMES: i64 = 216_000;
/// Longest range one mix to a sound file or one measurement accepts: an hour at 48 kHz.
const MAX_RANGE_SAMPLES: i64 = 518_400_000;
/// The longest programme brought to a loudness, in samples: 11 hours at 48 kHz.
const MAX_PROGRAMME_SAMPLES: i64 = 2_000_000_000;
/// Quiet stretches and clips `audio_measure` lists at most.
const MOST_QUIET: usize = 10;
const MOST_CLIPS: usize = 20;
/// How long the cutout models stay loaded after their last use.
const MODELS_KEPT: std::time::Duration = std::time::Duration::from_secs(60);
/// A frame given to the card, or already drawn.
enum Drawing {
    Flying(crate::render::Flight),
    Done(Vec<u8>),
}

/// One output frame, and how it came to be.
struct OneFrame {
    rgb: Arc<Vec<u8>>,
    reuse: Reuse,
    /// True when the compositor drew it, now or when it was cached.
    composited: bool,
    key: Option<Key>,
}

/// The last frame written as a PNG, kept so the same frame asked for again
/// is neither read from the cache nor encoded again.
struct PngMemo {
    key: Key,
    rgb: Arc<Vec<u8>>,
    png: Vec<u8>,
    pixels_sha256: String,
    file_sha256: String,
}

/// The most the PNG memo holds: pixels and file together.
const PNG_MEMO_BYTES: usize = 64 << 20;

/// Seconds in a block of [`Workspace::shaped`].
const BLOCK_OF_SHAPED: i64 = crate::sounds::shape::BLOCK;

/// Samples of one clip from `first` of the timeline on, as they come from the clip.
struct Shaped {
    clip: String,
    /// Made for a mix that takes nothing from before.
    clean: bool,
    first: i64,
    pcm: Arc<Vec<f32>>,
}

impl Shaped {
    fn end(&self) -> i64 {
        self.first + (self.pcm.len() / 2) as i64
    }
}

/// The file in the cache directory that notes the decoder's identity.
const DECODER_NOTE: &str = "decoder.id";
/// Samples in one cached piece of a media file's decoded sound.
const SOUND_PIECE: i64 = 1 << 16;
/// Samples of sound with effects that are kept, each four bytes, and as many of the same sound without them.
const SHAPED: usize = 16 << 20;
/// A player's first sound from deeper than this into a source, in seconds,
/// starts from a seek rather than a decode from the start of the file,
/// unless a decoder already going reaches it (decision 0047).
const EXACT_DEPTH_SECONDS: i64 = 8;
/// Seconds decoded and dropped before a seek-started range, for the decoder to settle.
const PREROLL_SECONDS: f64 = 1.0;
/// Seek-started sound a play run keeps, in seconds of source.
const RUN_SECONDS: i64 = 40;
/// How far past a play run a window may start and still read on from its decoder.
const READ_ON_SECONDS: i64 = 10;
/// Play runs kept: one per source.
const RUNS: usize = 8;
/// Longest range one prewarm decodes, in seconds.
const PREWARM_SECONDS: i64 = 30;
/// Finished frames that may wait for the encoder while the next are drawn.
const FRAMES_AHEAD: usize = 3;
/// Bytes of source frames the clips of one frame of a range together hold
/// while they are read ahead.
const READ_AHEAD_BYTES: usize = 128 << 20;

/// How many pixels of a file a range must draw for the file to be decoded as it is and the card to
/// make its colours: 120 frames of 1080p. Below that, asking the file may cost more than it saves.
const PLANES_WORTH: u64 = 120 * 1920 * 1080;
/// The longest a render waits to be told whether a card and a file can do that.
const FORM_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// Samples of a file's sound in memory at once while it is resampled.
const SOURCE_AT_ONCE: i64 = 1 << 20;

/// How many samples of a clip with speed ramps one thread makes at least.
const RAMPED_AT_ONCE: i64 = 4_096;

/// How long a frame of a clip that goes backwards waits for a small copy that is being made:
/// decoders started in the meantime would only hold that up.
const COPY_WAIT: std::time::Duration = std::time::Duration::from_secs(1);

/// Frames apart from each other that one decoder is asked for: each is a part
/// of its command, which has an end.
const APART: usize = 400;

/// How many frames of a clip wait to be drawn, when at most `clips` share the
/// picture with it. Counted with them are the one last drawn, the one in the
/// making and the one the decoder fills, each `pixels` large, and as many of
/// its matte. Zero: too large to read ahead at all.
///
/// `planes`: bytes of a frame that is kept as its decoder gives it.
fn frames_ahead(clips: usize, pixels: usize, planes: Option<usize>, matte: usize) -> usize {
    // RGB8 as it is read, RGBA for the card; a matte is kept as its brightness.
    let (kept, read) = planes.map_or((pixels * 4, pixels * 3), |bytes| (bytes, bytes));
    let (waiting, held) = (kept + matte, read + kept * 2 + matte * (3 + 1 + 1));
    ((READ_AHEAD_BYTES / clips.max(1)).saturating_sub(held) / waiting.max(1)).min(FRAMES_AHEAD)
}

/// How many frames of so many pixels a clip that goes backwards has in memory at
/// once, in `room` bytes: the more, the seldomer a file is gone through again.
fn backwards_at_once(room: usize, pixels: u64) -> usize {
    (room as u64 / (pixels * 4).max(1)).clamp(1, 240) as usize
}

/// A source frame read ahead: as it is, if it goes out so, and for the card, if it is drawn.
#[derive(Clone)]
struct Taken {
    rgb: Option<Arc<Vec<u8>>>,
    drawn: Option<Pixels>,
}

impl Taken {
    /// As it is. Made from the other form when it was not expected to go out
    /// so, as when a frame counted on from the cache turns out damaged.
    fn whole(self) -> Result<Arc<Vec<u8>>> {
        match (self.rgb, self.drawn) {
            (Some(rgb), _) => Ok(rgb),
            (None, Some(Pixels::Planes(yuv::Planes { shape, data }))) => Ok(Arc::new(shape.rgb(&data))),
            (None, Some(Pixels::Rgba(rgba))) => Ok(Arc::new(rgba.data.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect())),
            (None, None) => Err(Error::new(Code::Render, "a source frame was read and not kept")),
        }
    }

    /// For the card, made from the other form likewise.
    fn drawn(self, width: u32, height: u32) -> Result<Pixels> {
        match (self.drawn, self.rgb) {
            (Some(drawn), _) => Ok(drawn),
            (None, Some(rgb)) => Ok(Pixels::Rgba(Arc::new(image::Rgba { width, height, data: Arc::new(image::rgba_of(&rgb)) }))),
            (None, None) => Err(Error::new(Code::Render, "a source frame was read and not kept")),
        }
    }
}

/// Picture decoders kept waiting between requests.
const WARM_DECODERS: usize = 4;
/// The same while a live preview is watched, however small they are: one for each clip in the picture, and
/// those opened ahead. How many large ones there is room for says [`budget`].
const LIVE_DECODERS: usize = budget::DECODERS;
/// Clips that are not in the picture yet are opened up to this many in all, and
/// one of them also past it: the one that comes in next.
const AHEAD_DECODERS: usize = 8;
/// Left free for the decoders some clips share when not every one can have its own.
const SHARED_BYTES: u64 = 128 << 20;
/// How many frames a decoder reads on while a film plays, rather than another being
/// started: that one's first frame takes longer to come, and the clock goes on meanwhile.
const PLAY_REACH: i64 = 150;
/// Sound decoders kept waiting between requests: one for each source a
/// passage of a few tracks plays from.
const WARM_SOUNDS: usize = 8;
/// Decodes of sound run at once, for the sources one mix needs decoded.
const PARALLEL_SOUNDS: usize = 4;
/// Longest stretch of one source decoded alongside others, in seconds; a
/// longer one is decoded alone, so a long mix never holds several whole
/// sources in memory at once.
const PARALLEL_SOUND_SECONDS: i64 = 60;
/// How long a kept decoder waits for a request before it is let go. Short,
/// because while it waits the source file is open, and on Windows an open
/// file cannot be renamed, moved or deleted; long enough for the next step
/// of someone stepping or scrubbing through frames, or for the next window
/// of sound while playing.
const WARM: std::time::Duration = std::time::Duration::from_millis(1000);

/// A video file as a render reads it: the media it holds, by content hash,
/// where it is and its picture size. Another file at the same path is other
/// media, so a decoder of the one never serves the other.
#[derive(Clone)]
struct Source {
    media: String,
    file: PathBuf,
    width: u32,
    height: u32,
    /// The codec of a video that is drawn with its transparency.
    clear: Option<String>,
    /// How often each side is halved as it is read, for a live preview that shows it no larger. Its size above stays the file's.
    halved: u32,
    /// One of so many on a 3D scene that its decoder gets few threads, which take less memory, and that each of its
    /// sides is halved at least so often, wherever it is shown. It gives the same frames as any other of its size.
    many: Option<u32>,
}

impl PartialEq for Source {
    fn eq(&self, o: &Source) -> bool {
        (&self.media, &self.file, self.width, self.height, &self.clear, self.halved) == (&o.media, &o.file, o.width, o.height, &o.clear, o.halved)
    }
}

enum Waiting {
    Frames(Source, FrameReader),
    /// A sound decoder, with the content hash of the media it decodes.
    Sound(String, SoundReader),
}

impl Source {
    fn pixels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    /// How large its pictures are as they are read.
    fn given(&self) -> (u32, u32) {
        (self.width.div_ceil(1 << self.halved), self.height.div_ceil(1 << self.halved))
    }

    /// The same for a decoder, which is only told of another size than the file's.
    fn to(&self) -> Option<(u32, u32)> {
        (self.halved > 0).then(|| self.given())
    }

    /// The pixels its decoder is reckoned by.
    fn weight(&self) -> u64 {
        budget::weight(self.pixels(), self.clear.is_some())
    }

    /// What its frames are kept in memory under: apart from those of the same
    /// media as a whole rectangle.
    fn name(&self) -> String {
        match (self.clear.is_some(), self.halved) {
            (true, _) => format!("{} clear", self.media),
            (false, 0) => self.media.clone(),
            (false, halved) => format!("{} halved {halved}", self.media),
        }
    }

    /// What its small copies are kept under: there is one size of them.
    fn copies(&self) -> String {
        Source { halved: 0, ..self.clone() }.name()
    }

    /// One of its frames as decoded, for the card.
    fn picture(&self, frame: &[u8]) -> image::Rgba {
        let (width, height) = self.given();
        image::Rgba { width, height, data: Arc::new(image::drawn(frame, self.clear.is_some())) }
    }
}

/// The codec to read clip `c` of `video` with its transparency by, when it is drawn with it.
fn clear_of(c: &Clip, video: &VideoInfo) -> Option<String> {
    c.clear.then(|| video.codec.clone())
}

impl Waiting {
    /// What a picture decoder of a live preview takes, in bytes.
    fn takes(&self) -> Option<u64> {
        match self {
            Waiting::Frames(of, r) => Some(budget::decoder(of.weight(), r.threads().unwrap_or(budget::THREADS[0]))),
            Waiting::Sound(..) => None,
        }
    }

    /// How many frames a decoder of `key` reads to get to `frame`, if it can.
    fn away(&self, key: &Source, frame: i64) -> Option<i64> {
        match self {
            Waiting::Frames(of, r) if of == key => r.away(frame),
            _ => None,
        }
    }
}

/// How often a source may be halved as it is read. Of 4K a small copy's size is left then.
const MOST_HALVED: u32 = 3;

/// How many frames before its first one a decoder opened ahead may stand.
const READY: i64 = 4;

/// A frame that is wanted of a source, from a decoder at most so many frames before it.
struct Want<'a> {
    of: &'a Source,
    frame: i64,
    within: i64,
}

/// Which of the kept decoders gives each of these frames soonest. Each has one of its
/// own, but for a frame that is wanted twice, which is read once.
fn assign(kept: &[(Waiting, std::time::Instant)], wanted: &[Want]) -> Vec<Option<usize>> {
    let mut out: Vec<Option<usize>> = Vec::with_capacity(wanted.len());
    for (n, want) in wanted.iter().enumerate() {
        let found = match wanted[..n].iter().position(|w| w.frame == want.frame && w.of == want.of) {
            Some(same) => out[same],
            None => {
                let free = kept.iter().enumerate().filter(|(i, _)| !out.contains(&Some(*i)));
                free.filter_map(|(i, (k, _))| Some((k.away(want.of, want.frame).filter(|n| *n <= want.within)?, i))).min().map(|(_, i)| i)
            }
        };
        out.push(found);
    }
    out
}

/// The decoders kept between requests. A thread started with the first one
/// lets go of any that has waited [`WARM`], and ends with the workspace.
#[derive(Default)]
struct Warm {
    kept: std::sync::Arc<std::sync::Mutex<Vec<(Waiting, std::time::Instant)>>>,
    watched: bool,
    /// Kept until told otherwise: a live preview is being watched.
    live: bool,
    /// And its film plays.
    playing: bool,
    /// But no frame of it is drawn yet: a decoder that is far behind would hold the first one up.
    arriving: bool,
    /// Bytes all of its decoders may take together.
    most: u64,
    /// Threads of one that is for none of `plan`.
    threads: u32,
    /// Threads by the clip a decoder is for: its media, the source frames it shows, and how many.
    plan: Vec<(String, i64, i64, u32)>,
    /// Not every clip in the picture can have a decoder of its own: some share.
    crowded: bool,
    /// Picture decoders whose place nobody wants now and that can go to another of their file: the one used last at the end.
    idle: Vec<(Source, FrameReader)>,
}

impl Warm {
    /// Whether a kept decoder of `key` gives `frame` next, or nearly.
    fn ready(&self, key: &Source, frame: i64) -> bool {
        self.have(&[Want { of: key, frame, within: READY }])[0]
    }

    /// For which of these frames a decoder is kept, each with one of its own.
    fn have(&self, wanted: &[Want]) -> Vec<bool> {
        assign(&self.kept.lock().unwrap_or_else(|e| e.into_inner()), wanted).iter().map(Option::is_some).collect()
    }

    /// Whether a decoder that is behind is read on, however far that is.
    fn reads_on(&self) -> bool {
        self.playing && !self.arriving
    }

    /// Of the sizes a source is read at, the one a kept decoder gives `frame` at: its own if there is one,
    /// otherwise the largest.
    fn size_there(&self, of: &Source, frame: i64) -> Option<u32> {
        let kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        let near = |halved: &u32| {
            let key = Source { halved: *halved, ..of.clone() };
            kept.iter().any(|(k, _)| k.away(&key, frame).is_some_and(|n| n <= self.reach(&key)))
        };
        std::iter::once(of.halved).chain(0..=MOST_HALVED).find(near)
    }

    /// Let go of the decoders that give the pictures of `key` at another size.
    fn drop_other_sizes(&mut self, key: &Source) {
        let other = |k: &Waiting| matches!(k, Waiting::Frames(of, _) if of.halved != key.halved && Source { halved: key.halved, ..of.clone() } == *key);
        let gone = self.kept.lock().unwrap_or_else(|e| e.into_inner()).extract_if(.., |(k, _)| other(k)).collect();
        self.let_go(gone);
    }

    /// Whether one of the kept picture decoders has none yet.
    fn starting(&self) -> bool {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        kept.iter_mut().any(|(k, _)| match k {
            Waiting::Frames(_, r) => !r.there(),
            Waiting::Sound(..) => false,
        })
    }

    /// Let go of the decoders that are for these frames and have no picture yet.
    fn unstarted(&self, wanted: &[Want]) {
        let mut gone = Vec::new();
        {
            let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
            let mut found: Vec<usize> = assign(&kept, wanted).into_iter().flatten().collect();
            found.sort_unstable();
            found.dedup();
            for i in found.into_iter().rev() {
                let waits = match &mut kept[i].0 {
                    Waiting::Frames(_, r) => !r.there(),
                    Waiting::Sound(..) => false,
                };
                if waits {
                    gone.push(kept.remove(i));
                }
            }
        }
        self.let_go(gone);
    }

    /// The most frames one of the kept decoders has to read for these, when there is one for each.
    fn furthest(&self, wanted: &[Want]) -> Option<i64> {
        let kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        assign(&kept, wanted).into_iter().zip(wanted).try_fold(0, |most, (i, want)| Some(most.max(kept[i?].0.away(want.of, want.frame)?)))
    }

    /// For which of these frames a decoder is kept that need not be waited for, each with one of its own.
    fn show(&self, wanted: &[Want]) -> Vec<bool> {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        let found = assign(&kept, wanted);
        let mut there = |i: usize| match &mut kept[i].0 {
            Waiting::Frames(_, r) => r.there(),
            Waiting::Sound(..) => false,
        };
        found.into_iter().map(|i| i.is_some_and(&mut there)).collect()
    }

    /// Whether the decoders kept for these frames can be read without waiting for them to start.
    fn there(&self, wanted: &[Want]) -> bool {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        assign(&kept, wanted).into_iter().flatten().all(|i| match &mut kept[i].0 {
            Waiting::Frames(_, r) => r.there(),
            Waiting::Sound(..) => true,
        })
    }

    /// How far a kept decoder of `key` is read on to a frame that is needed now.
    fn reach(&self, key: &Source) -> i64 {
        if self.reads_on() { PLAY_REACH } else { media::reach(key.pixels() as usize) }
    }

    /// Let go of the decoders that are for a frame of neither `now` nor `soon`. One of a clip
    /// that has ended goes on to the end of its file, so it does not finish by itself.
    fn only(&mut self, now: &[Want], soon: &[Want]) {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        let serve: HashMap<usize, i64> = [now, soon].into_iter().flat_map(|wants| assign(&kept, wants).into_iter().zip(wants)).filter_map(|(i, want)| Some((i?, want.frame))).collect();
        let (mut stay, mut unwanted) = (Vec::new(), Vec::new());
        for (i, (k, since)) in std::mem::take(&mut *kept).into_iter().enumerate() {
            // One with more threads than there is room for now is started anew.
            let fits = |of: &Source, r: &FrameReader| serve.get(&i).is_some_and(|frame| r.threads().is_none_or(|n| n <= self.threads_for(of, *frame)));
            let stays = match &k {
                Waiting::Frames(of, r) => fits(of, r),
                Waiting::Sound(..) => true,
            };
            let of = if stays { &mut stay } else { &mut unwanted };
            of.push((k, since));
        }
        *kept = stay;
        drop(kept);
        let mut gone = Vec::new();
        for (k, since) in unwanted {
            match k {
                Waiting::Frames(of, r) if self.live && r.moves() => self.idle.push((of, r)),
                k => gone.push((k, since)),
            }
        }
        self.let_go(gone);
        self.make_room();
    }

    /// Let go of the idle decoders that are too many beside those kept for a place, the one unused longest first.
    fn make_room(&mut self) {
        let (count, bytes) = {
            let kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
            kept.iter().filter_map(|(k, _)| k.takes()).fold((0, 0), |(n, sum), p| (n + 1, sum + p))
        };
        let mut gone = Vec::new();
        while !self.idle.is_empty() && self.too_many(count + self.idle.len(), bytes + self.idle.iter().map(|(of, r)| budget::decoder(of.weight(), r.threads().unwrap_or(self.threads))).sum::<u64>()) {
            let (of, r) = self.idle.remove(0);
            gone.push((Waiting::Frames(of, r), std::time::Instant::now()));
        }
        self.let_go(gone);
    }

    /// An idle decoder of `key`, to be taken to another place.
    fn take_idle(&mut self, key: &Source) -> Option<FrameReader> {
        let i = self.idle.iter().rposition(|(of, _)| of == key)?;
        Some(self.idle.remove(i).1)
    }

    fn clear(&mut self) {
        let mut gone = std::mem::take(&mut *self.kept.lock().unwrap_or_else(|e| e.into_inner()));
        gone.extend(self.idle.drain(..).map(|(of, r)| (Waiting::Frames(of, r), std::time::Instant::now())));
        self.let_go(gone);
    }

    /// Ending a decoder of large frames takes some 30 ms. While a live preview is watched
    /// nobody waits for that.
    fn let_go(&self, gone: Vec<(Waiting, std::time::Instant)>) {
        if self.live && !gone.is_empty() {
            // Dropped here if no thread can be had.
            let _ = std::thread::Builder::new().name("tomada-decoders-end".into()).spawn(move || drop(gone));
        }
    }

    /// How many threads a decoder gets that is for `frame` of `key`. A frame that several clips show is read once for all.
    fn threads_for(&self, key: &Source, frame: i64) -> u32 {
        self.plan.iter().filter(|(media, first, last, _)| *media == key.media && (*first..=*last).contains(&frame)).map(|(.., n)| *n).min().unwrap_or(self.threads)
    }

    /// What one more decoder for `frame` of `key` would take, in bytes.
    fn price(&self, key: &Source, frame: i64) -> u64 {
        budget::decoder(key.weight(), self.threads_for(key, frame))
    }

    /// Whether so many picture decoders, which take so many bytes together, are too many to keep.
    /// One there always is.
    fn too_many(&self, count: usize, bytes: u64) -> bool {
        match self.live {
            true => count > LIVE_DECODERS || count > 1 && bytes > self.most.saturating_sub(if self.crowded { SHARED_BYTES } else { 0 }),
            false => count > WARM_DECODERS,
        }
    }

    /// Whether one more, for `frame` of `key`, would be let go of at once or in place of another. With
    /// `ahead` it is for a clip that is not in the picture, and not the next one to come in.
    fn full(&self, key: &Source, frame: i64, ahead: bool) -> bool {
        let (count, bytes) = {
            let kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
            kept.iter().filter_map(|(k, _)| k.takes()).fold((1, self.price(key, frame)), |(n, sum), p| (n + 1, sum + p))
        };
        self.too_many(count, bytes) || ahead && count > AHEAD_DECODERS
    }

    /// Whether there is room for one more of each of these.
    fn room_for(&self, keys: &[(&Source, i64)]) -> bool {
        let new: u64 = keys.iter().map(|(key, frame)| self.price(key, *frame)).sum();
        let kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        let (count, bytes) = kept.iter().filter_map(|(k, _)| k.takes()).fold((keys.len(), new), |(n, sum), p| (n + 1, sum + p));
        !self.too_many(count, bytes)
    }

    fn take(&mut self, key: &Source, first: i64, last: i64) -> Option<FrameReader> {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        // The nearest: clips from several places of one file each have a decoder of their own.
        let away = |k: &Waiting| match k {
            Waiting::Frames(k, r) if k == key && (r.serves(first, last) || self.reads_on() && r.reaches(last)) => r.away(first).filter(|n| *n <= PLAY_REACH),
            _ => None,
        };
        let Some((_, i)) = kept.iter().enumerate().filter_map(|(i, (k, _))| Some((away(k)?, i))).min() else {
            for (k, _) in kept.iter() {
                match k {
                    Waiting::Frames(of, r) if of == key => r.refused(first),
                    _ => {}
                }
            }
            return None;
        };
        match kept.remove(i).0 {
            Waiting::Frames(_, reader) => Some(reader),
            Waiting::Sound(..) => None,
        }
    }

    /// A kept sound decoder of `file`, holding the media `hash`, that reads
    /// on to `first`: the one furthest on.
    fn take_sound(&mut self, hash: &str, file: &Path, first: i64) -> Option<SoundReader> {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        let i = kept
            .iter()
            .enumerate()
            .filter_map(|(i, (k, _))| match k {
                Waiting::Sound(h, r) if h == hash && r.file() == file && r.serves(first) => Some((i, r.at())),
                _ => None,
            })
            .max_by_key(|(_, at)| *at)?
            .0;
        match kept.remove(i).0 {
            Waiting::Sound(_, reader) => Some(reader),
            Waiting::Frames(..) => None,
        }
    }

    fn keep(&mut self, key: Source, reader: FrameReader) {
        self.put(Waiting::Frames(key, reader));
    }

    fn keep_sound(&mut self, hash: String, reader: SoundReader) {
        self.put(Waiting::Sound(hash, reader));
    }

    fn put(&mut self, new: Waiting) {
        let mut gone = Vec::new();
        {
            let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
            let sound = new.takes().is_none();
            kept.push((new, std::time::Instant::now()));
            // Let go of the oldest of the same kind beyond its limit.
            loop {
                let same: Vec<(usize, u64)> = kept.iter().enumerate().filter(|(_, (k, _))| k.takes().is_none() == sound).map(|(i, (k, _))| (i, k.takes().unwrap_or(0))).collect();
                let over = if sound { same.len() > WARM_SOUNDS } else { self.too_many(same.len(), same.iter().map(|(_, n)| n).sum()) };
                if !over {
                    break;
                }
                gone.push(kept.remove(same[0].0));
            }
        }
        self.let_go(gone);
        self.make_room();
        if !self.watched && !self.live {
            let kept = std::sync::Arc::downgrade(&self.kept);
            // If the thread cannot start, nothing is let go early; the decoders still end with the workspace.
            self.watched = std::thread::Builder::new()
                .name("tomada-decoders".into())
                .spawn(move || {
                    while let Some(kept) = kept.upgrade() {
                        kept.lock().unwrap_or_else(|e| e.into_inner()).retain(|(_, since)| since.elapsed() < WARM);
                        drop(kept);
                        std::thread::sleep(std::time::Duration::from_millis(200));
                    }
                })
                .is_ok();
        }
    }

    /// Kept picture decoders and kept sound decoders.
    fn len(&self) -> (usize, usize) {
        let kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        let sound = kept.iter().filter(|(k, _)| matches!(k, Waiting::Sound(..))).count();
        (kept.len() - sound, sound)
    }
}

/// What to mix and at what level, for [`Workspace::render_audio`] and
/// [`Workspace::audio_measure`]. The fields are those of the requests of the
/// same names; the default is the whole of the newest revision at 0 dB.
#[derive(Clone, Debug, Default)]
pub struct MixOptions {
    pub revision: Option<i64>,
    pub start: Option<Time>,
    pub end: Option<Time>,
    pub tracks: Option<Vec<u32>>,
    pub master_gain_db: Option<f64>,
    pub loudness_target: Option<f64>,
    pub peak_ceiling: Option<f64>,
    /// With `loudness_target`: take down the peaks that would go over the
    /// ceiling, rather than hold the whole mix under it. See [`Limiting`].
    pub limiter: bool,
    pub overwrite: bool,
    pub clean: bool,
    /// Of an `.mp4` from [`Workspace::render_range_as`]. Left out: `standard`.
    pub quality: Option<Quality>,
    /// Of an `.mp4` in `standard` quality: encoded by an NVIDIA card, where that works.
    pub fast: bool,
    /// Of a file with picture: below 1 a draft, so many times as wide and high.
    pub scale: Option<f64>,
    /// The most a file with picture should take: one that clearly would take longer is refused, with
    /// about how long that is. Left out or 0, nothing is estimated.
    pub minutes: Option<u32>,
}

/// What [`Workspace::sound_begin`] found.
enum Begun {
    /// Every sample, from the cache.
    Ready(Vec<f32>),
    /// Something to decode first.
    Decode(SoundJob),
}

/// Sound to decode for one range of one source: the output samples
/// `first .. end` at the mix's rate, and the cached pieces they complete.
struct SoundJob {
    /// The content hash of the media.
    media: String,
    file: PathBuf,
    channels: u32,
    /// The file's rate and the mix's, when they differ; see [`rates`].
    resampled: Option<(i64, i64)>,
    first: i64,
    end: i64,
    /// The range asked for.
    from: i64,
    length: i64,
    /// The cache's pieces from `first_piece` on, missing ones `None`. Empty without the cache.
    first_piece: i64,
    pieces: Vec<(Key, Option<Vec<f32>>)>,
    /// A decoder to read on from; after decoding, the one worth keeping.
    reader: Option<SoundReader>,
    /// Whether decoding had to start a decoder.
    started: bool,
    /// For a player's sound deep in a source: the play run it reads from or
    /// starts. Then nothing is cached, and the samples are exact only if the
    /// run is.
    run: Option<Run>,
    /// Where the stream's samples sit in its timestamps, its rate and its
    /// length: what a seek needs.
    seek: Option<(i64, u32, i64)>,
    /// How it is made, for a sound that is.
    plan: Option<Arc<crate::sounds::Plan>>,
    /// Whether decoding read anything new, rather than only kept samples.
    read_new: bool,
    /// Whether the samples are those of a decode from the start.
    exact: bool,
}

/// Sound of one source decoded for a player from a seek, rather than from
/// the start of the file (decision 0047), and kept as it is read on: the
/// windows of one play run all come from it, so they join with no seam.
struct Run {
    media: String,
    /// The source sample `buf` starts at.
    first: i64,
    /// Interleaved stereo at the source's rate.
    buf: Vec<f32>,
    /// True for codecs where a seek gives the samples of a decode from the
    /// start: PCM, FLAC and MP3. AAC differs where it substituted noise.
    exact: bool,
}

impl Run {
    fn end(&self) -> i64 {
        self.first + (self.buf.len() / 2) as i64
    }
}

/// What a seek into a source's sound needs: where its first sample sits in
/// the stream's timestamps, counted in samples, its rate and its length.
/// None when the first sample does not fall on a whole sample.
fn seek_of(info: &MediaInfo) -> Option<(i64, u32, i64)> {
    let audio = info.audio.as_ref()?;
    let offset = audio.start.times(Time::int(audio.sample_rate as i64)).ok()?;
    offset.is_integer().then(|| (offset.num() / offset.den(), audio.sample_rate, audio.samples as i64))
}

/// Codecs where a seek with preroll gives the samples of a decode from the start.
fn seek_exact(info: &MediaInfo) -> bool {
    info.audio.as_ref().is_some_and(|a| a.codec.starts_with("pcm_") || a.codec == "flac" || a.codec == "mp3")
}

/// The rates sound is resampled between, when it is: from the file's to the
/// mix's, or at a speed, either way, from as many times the file's. Whole numbers.
fn rates(source: u32, rate: u32, speed: Option<Time>) -> Option<(i64, i64)> {
    let speed = speed.unwrap_or(Time::int(1));
    let (from, to) = (i64::from(source) * speed.num().abs(), i64::from(rate) * speed.den());
    (from != to).then_some((from, to))
}

/// The key a play run's decoder waits under, apart from exact ones.
fn seek_key(media: &str) -> String {
    format!("{media}#seek")
}

impl SoundJob {
    /// The source samples the decode reads, filter halos included.
    fn source_range(&self) -> (i64, i64) {
        match self.resampled {
            Some((source_rate, rate)) => resample::shared(source_rate, rate).needs(self.first, self.end),
            None => (self.first, self.end),
        }
    }

    /// Decode `first .. end`. Needs nothing of the workspace, so it can run on another thread.
    fn decode(&mut self) -> Result<Vec<f32>> {
        let (a, b) = self.source_range();
        if self.run.is_some() {
            // The window of a play run is a second at most, and is read whole.
            if let Ok(raw) = self.read_run(a, b) {
                return Ok(match self.resampled {
                    Some((source_rate, rate)) => resample::shared(source_rate, rate).run(&raw, a, self.first, self.end),
                    None => raw,
                });
            }
            // A seek that did not arrive: decode from the start instead.
            self.run = None;
            self.reader = None;
            self.exact = true;
        }
        self.read_new = true;
        let Some((source_rate, rate)) = self.resampled else {
            return self.source(a, b);
        };
        // Some of the source at a time: a fast clip has up to a hundred times as much of it as of sound.
        let resampler = resample::shared(source_rate, rate);
        let step = resampler.made_from(SOURCE_AT_ONCE);
        let mut out = Vec::with_capacity((self.end - self.first).max(0) as usize * 2);
        let (mut raw, mut from, mut at) = (Vec::new(), a, self.first);
        while at < self.end {
            let to = at.saturating_add(step).min(self.end);
            let (a, b) = resampler.needs(at, to);
            // What the last ones were made from and these are too.
            raw.drain(..(a - from) as usize * 2);
            from = a;
            let have = from + (raw.len() / 2) as i64;
            if self.plan.is_none() && self.reader.is_none() && at > self.first && have > 0 {
                // The file is over.
                raw.resize((b - from) as usize * 2, 0.0);
            } else if b > have {
                raw.extend(self.source(have, b)?);
            }
            out.extend(resampler.run(&raw, from, at, to));
            at = to;
        }
        Ok(out)
    }

    /// Source samples `a .. b`, made or read from the file.
    fn source(&mut self, a: i64, b: i64) -> Result<Vec<f32>> {
        match &self.plan {
            Some(plan) => Ok(plan.run(a, b)),
            None => read_source(&mut self.reader, &mut self.started, &self.file, self.channels, a, b),
        }
    }

    /// Source samples `a .. b` from the play run: what it holds, then
    /// read on from its decoder. If the run cannot reach `a` with the one
    /// decoder it was read with, it starts again from a seek at `a`, so a
    /// range never joins samples of two seeks.
    fn read_run(&mut self, a: i64, b: i64) -> Result<Vec<f32>> {
        let (offset, rate, samples) = self.seek.expect("a play run has what a seek needs");
        let run = self.run.as_mut().expect("a play run");
        let reader_at_end = self.reader.as_ref().is_some_and(|r| r.at() == run.end());
        // A start a little past the run reads on from its decoder rather than seeking again.
        let near = a <= run.end() || (reader_at_end && a - run.end() <= READ_ON_SECONDS * rate as i64);
        let held = a.max(0) >= run.first && near && (b <= run.end() || reader_at_end);
        if !held {
            // One that is new begins where it was told to, which may be long before.
            let first = if run.buf.is_empty() { a.min(run.first) } else { a }.max(0);
            run.first = first;
            run.buf.clear();
            self.reader = Some(SoundReader::open_seek(&self.file, self.channels, first, offset, rate, samples, PREROLL_SECONDS)?);
            self.started = true;
        }
        if b > run.end() {
            let reader = self.reader.as_mut().expect("a decoder at the end of the run");
            let (more, going) = reader.read(run.end(), b)?;
            run.buf.extend_from_slice(&more);
            self.read_new = true;
            if !going {
                self.reader = None;
            }
        }
        let mut out = Vec::with_capacity(((b - a).max(0) * 2) as usize);
        // Before the first sample is silence.
        if a < run.first {
            out.resize(((run.first - a).min(b - a) * 2) as usize, 0.0);
        }
        let from = a.max(run.first);
        let upto = b.min(run.end());
        if from < upto {
            out.extend_from_slice(&run.buf[((from - run.first) * 2) as usize..((upto - run.first) * 2) as usize]);
        }
        // A decode that ended early leaves the rest silent.
        out.resize(((b - a).max(0) * 2) as usize, 0.0);
        // Keep the newest stretch.
        let keep = (RUN_SECONDS * rate as i64 * 2) as usize;
        if run.buf.len() > keep {
            let drop = (run.buf.len() - keep) / 2 * 2;
            run.buf.drain(..drop);
            run.first += (drop / 2) as i64;
        }
        self.exact = run.exact;
        Ok(out)
    }

    /// The range asked for, from the pieces.
    fn assemble(&self) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.length as usize * 2);
        for (i, (_, piece)) in self.pieces.iter().enumerate() {
            let piece = piece.as_ref().expect("every piece was read or decoded");
            let start = (self.first_piece + i as i64) * SOUND_PIECE;
            let (a, b) = (self.from.max(start) - start, (self.from + self.length).min(start + SOUND_PIECE) - start);
            out.extend_from_slice(&piece[a as usize * 2..b as usize * 2]);
        }
        out
    }
}

/// Source samples `first .. end` of a file as interleaved stereo, the same
/// as [`media::decode_audio`] gives, read on from `reader` when it serves.
/// Leaves in `reader` the decoder worth keeping, if any.
/// Sets `started` when it had to start a decoder rather than read on.
fn read_source(reader: &mut Option<SoundReader>, started: &mut bool, file: &Path, channels: u32, first: i64, end: i64) -> Result<Vec<f32>> {
    if first < 0 {
        // Before the first sample is silence.
        let mut out = vec![0.0; (end.min(0) - first).max(0) as usize * 2];
        if end > 0 {
            out.extend(read_source(reader, started, file, channels, 0, end)?);
        }
        return Ok(out);
    }
    let mut from = match reader.take() {
        Some(r) if r.serves(first) => r,
        _ => {
            *started = true;
            SoundReader::open(file, channels, first)?
        }
    };
    let (out, more) = from.read(first, end)?;
    if more {
        *reader = Some(from);
    }
    Ok(out)
}

/// A mixed run of samples and what went into it.
struct Mixed {
    pcm: Vec<f32>,
    spans: Vec<AudioSpan>,
    /// Level changes that touch the run.
    gains: Vec<GainTiming>,
    /// Clips with a fade that are in the run.
    fades: Vec<FadeTiming>,
    ducks: Vec<DuckTiming>,
    /// Tracks with a clip in the run that mute left out.
    silent_tracks: Vec<u32>,
    sources: AudioReuse,
    /// The clips counted in `sources`, and those of them decoded for this mix.
    heard: Vec<String>,
    decoded_clips: Vec<String>,
    /// How high each clip was, before the project's master level.
    traces: Vec<listen::Trace>,
    /// False when some source's samples were started from a seek and may
    /// differ from a decode from the start (decision 0047).
    exact: bool,
}

/// What [`Workspace::heard`] finds in a range.
struct Heard {
    spans: Vec<AudioSpan>,
    gains: Vec<GainTiming>,
    fades: Vec<FadeTiming>,
    ducks: Vec<DuckTiming>,
    silent_tracks: Vec<u32>,
}

/// The size of an export, which `scale` makes a draft: even in both directions, as every format takes it.
fn drafted(canvas: Canvas, scale: Option<f64>) -> (u32, u32) {
    let part = |side: u32| scale.map_or(side, |s| ((side as f64 * s / 2.0).round() as u32 * 2).max(2));
    (part(canvas.width), part(canvas.height))
}

/// A frame as an encoder takes it. One that was made smaller comes from the card with a fourth byte.
fn packed(pixels: &Arc<Vec<u8>>, smaller: bool) -> Arc<Vec<u8>> {
    if smaller { Arc::new(pixels.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect()) } else { pixels.clone() }
}

type Hand = std::sync::mpsc::SyncSender<Arc<Vec<u8>>>;

/// Frames are hashed and given to the encoder on a thread of their own, a few behind the one being drawn.
struct Handing {
    hand: Hand,
    thread: std::thread::JoinHandle<Result<Handed>>,
}

struct Handed {
    encoder: Encoder,
    all: Sha256,
    each: Option<Vec<String>>,
    /// How many there were after the first, which waits for the encoder to begin, and the seconds they took.
    after: (usize, f64),
}

impl Handing {
    fn new(encoder: Encoder, frame_hashes: bool) -> Result<Handing> {
        let (hand, take) = std::sync::mpsc::sync_channel::<Arc<Vec<u8>>>(FRAMES_AHEAD);
        let thread = crate::memory::thread(move || -> Result<Handed> {
            let mut to = Handed { encoder, all: Sha256::new(), each: frame_hashes.then(Vec::new), after: (0, 0.0) };
            for (i, rgb) in take.into_iter().enumerate() {
                let begun = Instant::now();
                let clock = timing::start();
                to.all.update(&rgb[..]);
                if let Some(each) = to.each.as_mut() {
                    each.push(sha256_hex(&rgb));
                }
                let clock = timing::add("beside: hash the frame", clock);
                to.encoder.frame(&rgb)?;
                timing::add("beside: write to the encoder", clock);
                if i > 0 {
                    to.after = (i, to.after.1 + begun.elapsed().as_secs_f64());
                }
            }
            Ok(to)
        })?;
        Ok(Handing { hand, thread })
    }

    /// Once every frame is taken.
    fn end(self) -> Result<Handed> {
        drop(self.hand);
        self.thread.join().unwrap_or_else(|_| Err(Error::new(Code::Render, "handing frames to the encoder failed")))
    }

    /// The seconds a frame takes the encoder, to the end of the file: it holds some back until then.
    fn pace(self) -> Result<f64> {
        let Handed { encoder, after: (count, seconds), .. } = self.end()?;
        let begun = Instant::now();
        encoder.finish()?;
        Ok((seconds + begun.elapsed().as_secs_f64()) / count.max(1) as f64)
    }
}

/// The sound of a render as it is written: what a `.wav` holds, or bare samples.
struct SoundFile {
    file: std::io::BufWriter<std::fs::File>,
    /// Of the samples, and of the file when it has a header.
    samples: Sha256,
    whole: Option<Sha256>,
    peak: f64,
    /// Samples still to come.
    left: usize,
}

impl SoundFile {
    /// For `frames` samples; `rate` for a header.
    fn new(path: &Path, frames: usize, rate: Option<u32>) -> Result<SoundFile> {
        let file = std::fs::File::create(path).map_err(Self::failed)?;
        let mut out = SoundFile { file: std::io::BufWriter::new(file), samples: Sha256::new(), whole: None, peak: 0.0, left: frames };
        if let Some(rate) = rate {
            let header = audio::wav_header(frames, rate);
            out.file.write_all(&header).map_err(Self::failed)?;
            out.whole = Some(Sha256::new_with_prefix(&header));
        }
        Ok(out)
    }

    fn failed(e: std::io::Error) -> Error {
        let code = if e.kind() == std::io::ErrorKind::StorageFull { Code::NoSpace } else { Code::Io };
        Error::new(code, format!("writing audio: {e}"))
    }

    fn write(&mut self, pcm: &[f32]) -> Result<()> {
        let bytes = pcm_bytes(pcm);
        self.samples.update(&bytes);
        if let Some(whole) = self.whole.as_mut() {
            whole.update(&bytes);
        }
        self.peak = pcm.iter().fold(self.peak, |m, v| m.max((*v as f64).abs()));
        self.left = self.left.saturating_sub(pcm.len() / 2);
        self.file.write_all(&bytes).map_err(Self::failed)
    }

    /// Silence for what never came, as past the end of the timeline, and the
    /// hashes of the samples and of the file.
    fn finish(mut self) -> Result<(String, String, f64)> {
        while self.left > 0 {
            self.write(&vec![0.0; self.left.min(BLOCK) * 2])?;
        }
        self.file.flush().map_err(Self::failed)?;
        let samples = hex(&self.samples.finalize());
        Ok((samples.clone(), self.whole.map_or(samples, |w| hex(&w.finalize())), self.peak))
    }
}

/// How a long call is followed and stopped: a flag another thread sets to
/// cancel it, and a function told how far it has got. Cloning shares both.
/// A workspace runs every call under its job; see [`Workspace::set_job`].
#[derive(Clone)]
pub struct Job {
    cancel: Arc<AtomicBool>,
    /// Set when a more urgent call is waiting: work that can stop early
    /// with a useful result, such as a prewarm, stops at its next chunk.
    give_way: Arc<AtomicBool>,
    report: Option<Arc<dyn Fn(f64, &str) + Send + Sync>>,
    /// The share of the whole call the current stage covers.
    range: (f64, f64),
    /// How often memory had run out when the call began.
    shortages: u32,
}

impl Default for Job {
    fn default() -> Job {
        Job::new()
    }
}

impl Job {
    /// A job that reports nothing until given [`Job::on_progress`].
    pub fn new() -> Job {
        Job { cancel: Arc::new(AtomicBool::new(false)), give_way: Arc::new(AtomicBool::new(false)), report: None, range: (0.0, 1.0), shortages: crate::memory::shortages() }
    }

    /// Be told how far a call has got: a fraction from 0 to 1 of the whole
    /// call, never going back, and what it is doing.
    pub fn on_progress(mut self, report: impl Fn(f64, &str) + Send + Sync + 'static) -> Job {
        self.report = Some(Arc::new(report));
        self
    }

    /// Ask the call to stop. It stops at its next frame or clip, removes any
    /// file it had started, and fails with [`Code::Cancelled`].
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Ask the call to finish early with what it has done, because a more
    /// urgent call is waiting. Only a call that can stop part-way with a
    /// useful answer heeds it; `audio_prewarm` stops at its next chunk.
    pub fn give_way(&self) {
        self.give_way.store(true, Ordering::Relaxed);
    }

    fn yielding(&self) -> bool {
        self.give_way.load(Ordering::Relaxed)
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            return Err(Error::new(Code::Cancelled, "cancelled: the call was stopped before it finished, and any file it had started was removed"));
        }
        if self.shortages != crate::memory::shortages() {
            return Err(crate::memory::error(""));
        }
        Ok(())
    }

    /// `within` of the current stage is done.
    fn progress(&self, within: f64, doing: &str) {
        if let Some(report) = &self.report {
            let (lo, hi) = self.range;
            report(lo + (hi - lo) * within.clamp(0.0, 1.0), doing);
        }
    }

    /// Report the whole call done.
    pub(crate) fn progress_done(&self) {
        if let Some(report) = &self.report {
            report(1.0, "done");
        }
    }

    /// Do `work`, and when it fails in a way `again` says another go may
    /// mend, do it again, told of the failure: once for each of `whys`. That
    /// it starts again is reported at once, as the next of them, and the
    /// progress goes on from where it was.
    fn restarting<T>(&mut self, whys: &[&str], mut work: impl FnMut(&dyn Fn(f64, &str), Option<Error>) -> Result<T>, again: impl Fn(&Error) -> bool) -> Result<T> {
        let (mut from, mut failed) = (0.0, None);
        for why in whys.iter().map(Some).chain([None]) {
            let reached = std::cell::Cell::new(0.0f64);
            let progress = |f: f64, doing: &str| {
                reached.set(reached.get().max(f));
                self.progress(from + (1.0 - from) * f, doing);
            };
            let (e, why) = match (work(&progress, failed.take()), why) {
                (Err(e), Some(why)) if again(&e) && !self.is_cancelled() => (e, why),
                (done, _) => return done,
            };
            // A little further, or a client that only takes progress that grows would not hear it.
            from += (1.0 - from) * reached.get();
            from += (1.0 - from) * 0.01;
            self.progress(from, why);
            failed = Some(e);
        }
        unreachable!("the last go returns")
    }

    /// The stage from `lo` to `hi` of the whole call.
    fn stage(&mut self, lo: f64, hi: f64) {
        self.range = (lo, hi);
    }
}

pub struct Workspace {
    root: Root,
    /// Created on first render and kept for the life of the workspace.
    renderer: Option<Renderer>,
    /// Content hashes of media files already read, valid while size and
    /// modification time are unchanged.
    hashed: HashMap<PathBuf, (u64, SystemTime, String)>,
    /// The project whose library was loaded last, and its media stamps by
    /// hash: how [`Workspace::locate`] knows a file without reading it all.
    stamps: (Option<PathBuf>, HashMap<String, store::Stamp>),
    /// The GPU being started on another thread; see [`Workspace::start_gpu_early`].
    gpu_starting: Option<std::thread::JoinHandle<Result<Renderer>>>,
    /// What [`Workspace::footage_copy`] copied last.
    copied_last: Option<Copies>,
    /// A fault for a test to meet after so many more drawn frames.
    gpu_fault: Option<(u32, GpuFault)>,
    /// The last frame written as a PNG. See [`PngMemo`].
    png_memo: Option<PngMemo>,
    png_memo_hits: u64,
    decoder_asks: u64,
    /// Media files read whole to hash them, and sampled for a fingerprint
    /// on use. For tests.
    full_hashes: u64,
    fingerprints: u64,
    /// Decoders left part-way through a file by the last request, newest
    /// last, by file and frame size. The next request for frames just ahead
    /// of one reads on from it. Each is a waiting FFmpeg process.
    /// A decoder nobody has asked for within [`WARM`] is let go, so
    /// the engine does not hold a source file open while it sits idle.
    warm: Warm,
    /// Sound decoders started, for tests.
    sound_starts: u64,
    /// While a long mix is made block by block: the decoders of the clips it
    /// goes on with, by media, the newest last. They wait however long a block takes.
    mixing: Option<Vec<(String, SoundReader)>>,
    /// Picture decoders started, for tests.
    frame_starts: u64,
    /// Those of them that gave planes.
    planes_starts: u64,
    /// Set while mixing for a player, which may start deep sound from a seek.
    seeking: bool,
    /// A player's play runs started from a seek, one per source.
    runs: Vec<Run>,
    /// From how many seconds into a source a player's sound may start from a seek.
    seek_depth: i64,
    /// Composited frames kept for reuse. `None`: every render is clean.
    cache: Option<FrameCache>,
    /// Why there is no cache, when there is none.
    cache_note: Option<String>,
    /// The identity of the decoder, and whether the decoder itself gave it
    /// to this process or it was read from a note an earlier one left.
    decoder: Option<(String, bool)>,
    /// Who the revisions this workspace commits are recorded as made by.
    author: Option<String>,
    /// What stands for the request the calls are for: [`store::request_mark`].
    request: Option<String>,
    /// The scene the calls that follow are for. `None`: the film. See [`Workspace::set_sequence`].
    sequence: Option<String>,
    /// Only where the program gave one: see [`crate::telemetry`].
    pub telemetry: Option<crate::telemetry::Telemetry>,
    /// The projects this workspace watches for commits by anyone.
    watches: Watches,
    /// The job the current call runs under.
    job: Job,
    /// Blocks of clips with effects on their sound: which clip, where it begins, and its samples.
    shaped: Vec<Shaped>,
    /// What clips with effects sound like without them, up to where they were last worked out:
    /// what the next block runs up on, so that no file is gone back in.
    dry: Vec<Shaped>,
    /// One mix is made from beginning to end, so what it worked out itself is as good as new.
    in_one_go: bool,
    /// The last peaks made or read, by cache key, so a call that follows
    /// on the same media reads no file, with or without a cache.
    peaks_memo: Option<(Key, Arc<Vec<i16>>)>,
    beats_memo: Option<(Key, Arc<crate::beats::Found>)>,
    /// The cutout models, loaded, for [`MODELS_KEPT`] after their last use:
    /// a cutout is often corrected and made again.
    cutout_models: Arc<Mutex<Option<(Instant, cutout::models::Real)>>>,
    /// Effect files: those read, and which may be drawn.
    effects: effects::Held,
    /// The layers laid out for the last frames, by all that decides how: the
    /// next, most often of the same project after an edit, need few new.
    laid: HashMap<Vec<u8>, Arc<Drawn>>,
    /// The project file those are of.
    laid_in: Option<String>,
    /// The state every layer of which is among them, by its hash.
    laid_all: Option<String>,
    /// The 3D scenes whose cameras effects followed in the last frame, in the same way.
    led: HashMap<Vec<u8>, Arc<Drawn>>,
    /// Caption cues laid out, by all that decides how they lie.
    cues: HashMap<Vec<u8>, Arc<crate::captions::Laid>>,
    fonts: Fonts,
    /// Source frames of previews, kept to draw them again after an edit.
    sources: Frames,
    /// Those of clips that hold still.
    pictures: Pictures,
    /// What a live preview's decoders may take in a film without pictures, and what pictures get of it.
    live_shares: (u64, usize, usize),
    /// What of it is for the triangles and pictures of 3D scenes, and what the film that is open leaves them.
    live_scenes: (usize, usize),
    /// Whose pictures were unpacked ahead last: the project, its revision and the frame its next scenes begin at. And
    /// for which project and revision its triangles were counted.
    scene_ahead: Option<(String, i64, i64)>,
    /// The last film with scenes a live preview showed, as drawn, by the hash of its state.
    live_seen: Option<(String, State)>,
    scenes_counted: Option<(String, i64)>,
    /// The card had no room for scenes that are not on screen, or was lost with them: see [`Workspace::live_scenes`].
    scenes_unready: bool,
    /// The clips of the film a live preview shows that play from small copies, or their mattes do: by their ids, and whether it is the matte.
    from_small: HashSet<(String, bool)>,
    /// The answers to come of [`media::key_before`], by media and its how manieth decoder, and for which frame it was asked.
    asked_keys: HashMap<(String, usize), (i64, std::sync::mpsc::Receiver<Option<i64>>)>,
    /// Those that came: the frame it was asked for and the key frame before it.
    keys: HashMap<(String, usize), (i64, i64)>,
    /// What the clips that play from small copies had in the first picture of a play, made as small: they
    /// hold it until there is a copy.
    begun_with: Frames,
    /// How large the live preview is shown.
    live_view: Option<(u32, u32)>,
    /// The size of the viewer itself.
    live_asked: Option<(u32, u32)>,
    /// The project of the last request, in memory.
    live_kept: Option<live::InMemory>,
    /// While it plays or is scrubbed, a live preview is drawn at so much of the viewer's width and height.
    live_part: f64,
    /// By media, how often each side of it is halved as it is read then: see [`Source::halved`].
    halved: HashMap<String, u32>,
    /// The frame being drawn is such a one, and not the sharp one of a place that is rested at.
    passing: bool,
    /// The clock has come to what the live preview draws next.
    hurried: bool,
    /// Pictures that stand still in a playing live preview: there is no room for a decoder of their clips.
    standing: Frames,
    /// Shapes of masks as the live preview showed them last.
    painted: mask::Painted,
    /// What files say of their colours, for media whose index does not hold it.
    matrices: HashMap<String, String>,
    /// Which files' frames the card can make RGB8 of.
    forms: media::Forms,
    /// While a few frames are timed for the estimate of an export: the files whose colours the card makes in that,
    /// however few frames of them are read now.
    long: Option<HashSet<String>>,
    /// Set while a frame of a live preview is drawn: how large it is to come back.
    view: Option<(u32, u32)>,
    /// While a draft is drawn, the part of the canvas its 3D scenes are drawn at.
    coarse: Option<Coarse>,
    /// Small copies of footage, for the first look at a new place of a live preview.
    small: Small,
    /// Which of them the film needs and at which of its frames: by project, state and stretch of the film.
    small_plan: Option<(String, String, Option<(u32, u32)>, (i64, i64), live::Plan)>,
    /// Set for one frame of a live preview: the source frames to draw it from.
    soft: Option<HashMap<(String, i64), Arc<image::Rgba>>>,
}

/// Where a workspace keeps composited frames for reuse, and how many.
#[derive(Clone, Debug)]
pub struct CacheConfig {
    /// `None`: `.tomada-cache` inside the workspace root.
    pub dir: Option<PathBuf>,
    /// The directory is kept at or under this size.
    pub max_bytes: u64,
}

impl Default for CacheConfig {
    fn default() -> CacheConfig {
        CacheConfig { dir: None, max_bytes: cache::DEFAULT_MAX_BYTES }
    }
}

/// How one frame of a render was obtained.
#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    /// Nothing to composite: a source frame or black.
    Direct,
    Rendered,
    Reused,
}

/// While it lives this process, and the decoders and the encoder it starts,
/// give way to every other program: a long export leaves the computer usable.
/// Only on Windows, as elsewhere a process may not go back up by itself.
#[cfg_attr(not(windows), allow(dead_code))]
struct GivesWay;

#[cfg(windows)]
impl GivesWay {
    /// None when it runs below normal already, or may not change that.
    fn start() -> Option<GivesWay> {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetPriorityClass, SetPriorityClass, BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS};
        // SAFETY: calls about this process alone.
        let lowered = unsafe { GetPriorityClass(GetCurrentProcess()) == NORMAL_PRIORITY_CLASS && SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) != 0 };
        // Made only then: dropping one puts the priority back up.
        if lowered {
            Some(GivesWay)
        } else {
            None
        }
    }
}

#[cfg(windows)]
impl Drop for GivesWay {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetPriorityClass, NORMAL_PRIORITY_CLASS};
        // SAFETY: as above.
        unsafe { SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS) };
    }
}

#[cfg(not(windows))]
impl GivesWay {
    fn start() -> Option<GivesWay> {
        None
    }
}

/// What rendering a run of frames did.
struct Pass {
    /// The pictures each frame is made of, lowest first.
    stacks: Vec<Stack>,
    /// True when any frame came out of the compositor, now or when it was cached.
    composited: bool,
    how: Vec<How>,
    /// The cache key of each frame that had one.
    keys: Vec<Option<Key>>,
}

/// What is known of the frames of a range as they are drawn, in their order:
/// how each was obtained and its key.
#[derive(Default)]
struct Told {
    how: Vec<How>,
    keys: Vec<Option<Key>>,
    /// Asked for with an empty one: nothing is drawn, and this says what would be.
    plan: Option<Vec<forecast::Due>>,
    /// With `plan`: the files whose colours the card would make, in the film as asked for and in a draft.
    long: [HashSet<String>; 2],
}

/// What lies under the layers of one frame.
enum Under<'a> {
    Black,
    /// The still background, by asset hash.
    Still(&'a str),
    /// One decoded frame of a media file, by content hash, as this decoder gives it.
    Video { media: &'a str, frame: i64, width: u32, height: u32, decoder: &'a str },
}

/// The size a clip that holds still is read at where it lies as `p`: what the largest it is
/// drawn in all its time needs, halved while it is drawn smaller.
fn still_size_of(tl: &Timeline, c: &Clip, video: &VideoInfo, p: &Placed) -> (u32, u32) {
    let keyed = c.keyframes.iter().filter(|l| l.property == Animated::Scale).flat_map(|l| &l.keys).filter_map(|k| if let KeyValue::Number(v) = k.value { Some(v) } else { None });
    let largest = keyed.reduce(f64::max).unwrap_or(c.transform.map_or(1.0, |t| t.scale)) * whole::largest(tl, c);
    // With effects it is drawn at its framed size first.
    let bare = p.blur == 0.0 && !p.looks;
    let at = |scale: f64| if bare { (p.width * scale, p.height * scale) } else { (p.width, p.height) };
    crate::still::size(video, at(largest), at(p.transform.scale))
}

/// Feed one named field to a key. Lengths go in, so fields cannot run together.
fn field(h: &mut Sha256, name: &str, bytes: &[u8]) {
    h.update((name.len() as u64).to_le_bytes());
    h.update(name);
    h.update((bytes.len() as u64).to_le_bytes());
    h.update(bytes);
}

/// A decoded picture, how it lies on the canvas, what effect files do to it, its mask,
/// its transition, and where it is while the shutter is open.
type Picture = (Pixels, Placed, Vec<Step>, Option<mask::Image>, Option<(Step, Side)>, Vec<Move>);

/// The parts of the frames `first .. end`, which no clip covers, in which nothing shows: no layer either, and no still
/// background. A layer may be small or see-through; that it is there is as somebody wanted it.
fn bare(state: &State, rate: Time, first: i64, end: i64) -> Vec<(i64, i64)> {
    if state.background.is_some() {
        return Vec::new();
    }
    let there = |l: &Layer| pose::span(l, rate).map_or(Some((first, end)), |s| s.map_or(Some((first, end)), |s| Some((s.first.max(first), s.end.unwrap_or(end).min(end))))).filter(|(a, b)| a < b);
    let mut shows: Vec<(i64, i64)> = state.layers.iter().filter(|l| !order::hidden(state, l)).filter_map(there).collect();
    shows.sort_unstable();
    let (mut out, mut at) = (Vec::new(), first);
    for (a, b) in shows {
        if a > at {
            out.push((at, a));
        }
        at = at.max(b);
    }
    if at < end {
        out.push((at, end));
    }
    out
}

/// How a video that a 3D scene shows is read: with its transparency, if it has any.
fn film_source(info: &MediaInfo, video: &VideoInfo, file: PathBuf) -> Source {
    Source { media: info.hash.clone(), file, width: video.width, height: video.height, clear: (video.clear == Some(true)).then(|| video.codec.clone()), halved: 0, many: None }
}

/// A video on a part of a 3D scene, over a range of output frames.
struct Screen {
    /// The layer, by its place in the scene, and the part.
    layer: usize,
    part: String,
    of: Source,
    /// Which source frame shows in each output frame. `None`: the layer does not show there.
    frames: Vec<Option<i64>>,
    /// They are far enough from each other in the file that only those are asked for.
    apart: bool,
    reader: Option<FrameReader>,
    /// In a range it is read on a thread of its own instead, while the card draws.
    ahead: Option<Ahead<Arc<crate::solid::glb::Pic>>>,
    /// In a preview it is read on one while the clips are: its decoder comes back with the picture.
    beside: Option<std::thread::JoinHandle<(FrameReader, Result<image::Rgba>)>>,
}

/// Whether the video of `s` is on its 3D scene as in `frame` from the picture before.
fn shows_already(scene: &Scene, s: &Screen, frame: i64) -> bool {
    scene.shown.borrow().get(&s.layer).and_then(|of| of.get(&s.part)).is_some_and(|was| was.frame == frame && was.media == s.of.name())
}

/// The same for a video on a part of a 3D scene that has `count` of them. Many share what is read at once: each is
/// no larger than its share. A sheet stays as it is, as it is many small pictures.
fn shared(mut of: Source, count: usize, sheet: bool) -> Source {
    if count > crate::solid::FEW_VIDEOS {
        let share = crate::solid::SHOWN_PIXELS / count as u64;
        let larger = |of: &Source| u64::from(of.given().0) * u64::from(of.given().1) > share;
        while of.clear.is_none() && !sheet && larger(&of) {
            of.halved += 1;
        }
        of.many = Some(of.halved);
    }
    of
}

/// Threads of each decoder where a 3D scene shows more videos than [`crate::solid::FEW_VIDEOS`].
const FEW_THREADS: u32 = 2;

/// A decoded frame of `of` as it is laid on a 3D scene.
fn on_surface(of: &Source, made: image::Rgba) -> Arc<crate::solid::glb::Pic> {
    use crate::solid::glb::{filled, small, straight, Pic};
    let picture = Pic { width: made.width, height: made.height, data: Arc::try_unwrap(made.data).unwrap_or_else(|kept| kept.to_vec()) };
    Arc::new(small(if of.clear.is_some() { filled(straight(picture)) } else { picture }, 2048))
}

/// One picture drawn over [`Under`] with a transform: a decoded frame of a
/// media file and where it goes.
struct Over<'a> {
    /// Its mask as the project stores it, and the frame of the matte it reads.
    mask: Option<(&'a crate::mask::Mask, Option<i64>)>,
    media: &'a str,
    frame: i64,
    width: u32,
    height: u32,
    placed: Placed,
    /// The size a picture that holds still is read at.
    still: Option<(u32, u32)>,
    /// What its stack does to it, when an effect file is part of it.
    steps: Vec<Step>,
    /// The transition it is in, and which picture of it this is.
    join: Option<(Step, Side)>,
    /// Where it is while the shutter is open, when that is not one place.
    moves: Vec<Move>,
}

/// The key of one composited frame: `base` (see [`Workspace::key_base`]),
/// what lies under the layers, the transformed pictures over that in order,
/// and every layer that is on screen, in paint
/// order, as its stored state. A layer with a motion also takes the frame
/// number, which is the only other thing its pose depends on; one with keys
/// and no motion takes what the keys come to, so it is one entry while it
/// holds still; a layer that is off screen, or hidden behind a clip, takes no
/// part at all. One that is not over every picture says how many it is over.
///
/// Revision numbers, clip ids, clip positions and the range being rendered
/// are not in the key, so the same picture is one entry wherever it appears.
fn frame_key(base: &Sha256, under: &Under, over: &[Over], decoder: &str, scene: &Scene, seats: &Seats, frame: i64, plan: &whole::Plan, films: &[(usize, &str, String, i64)]) -> Result<Key> {
    let mut h = base.clone();
    match under {
        Under::Black => field(&mut h, "black", &[]),
        Under::Still(asset) => field(&mut h, "still", asset.as_bytes()),
        Under::Video { media, frame, width, height, decoder } => {
            field(&mut h, "media", media.as_bytes());
            field(&mut h, "source frame", &frame.to_le_bytes());
            field(&mut h, "source size", &[width.to_le_bytes(), height.to_le_bytes()].concat());
            field(&mut h, "decoder", decoder.as_bytes());
        }
    }
    // A frame with nothing over its base has the key it always had.
    for o in over {
        field(&mut h, "over media", o.media.as_bytes());
        field(&mut h, "over source frame", &o.frame.to_le_bytes());
        field(&mut h, "over source size", &[o.width.to_le_bytes(), o.height.to_le_bytes()].concat());
        field(&mut h, "over decoder", decoder.as_bytes());
        let t = &o.placed.transform;
        field(&mut h, "over transform", &[t.x, t.y, t.scale, t.rotation, t.opacity].map(f64::to_le_bytes).concat());
        field(&mut h, "over framed size", &[o.placed.width, o.placed.height].map(f64::to_le_bytes).concat());
        if let Some((width, height)) = o.still {
            field(&mut h, "over picture read at", &[width.to_le_bytes(), height.to_le_bytes()].concat());
        }
        if o.placed.clear && o.still.is_none() {
            field(&mut h, "over with its transparency", &[]);
        }
        if o.placed.mixed {
            field(&mut h, "over mixed with the next", &[]);
        }
        if !o.moves.is_empty() {
            field(&mut h, "over while the shutter is open", &o.moves.iter().flat_map(|m| m.bits()).collect::<Vec<u8>>());
        }
        if o.placed.blur > 0.0 {
            field(&mut h, "over blur", &o.placed.blur.to_le_bytes());
        }
        if let (Some((mask, matte)), Some(values)) = (o.mask, &o.placed.mask) {
            field(&mut h, "over mask", &serde_json::to_vec(mask).expect("a mask serialises"));
            field(&mut h, "over mask values", &values.bits());
            if let Some(frame) = matte {
                field(&mut h, "over matte frame", &frame.to_le_bytes());
            }
        }
        for step in &o.steps {
            field(&mut h, if matches!(step, Step::Blur(_)) { "over effect blur" } else { "over effect file" }, &step.identity());
        }
    }
    for (i, (step, side)) in over.iter().enumerate().filter_map(|(i, o)| Some((i, o.join.as_ref()?))) {
        field(&mut h, "transition", &step.identity());
        field(&mut h, "transition of", format!("{i} {side:?}").as_bytes());
    }
    for (layer, part, media, source) in films {
        field(&mut h, "video on a surface", format!("{layer} {part} {media} {source}").as_bytes());
        field(&mut h, "decoder of that", decoder.as_bytes());
    }
    for (i, (lain, seat)) in scene.layers.iter().zip(seats.iter()).enumerate() {
        let Some(seat) = seat.filter(|_| lain.covers(frame)) else { continue };
        if seat != over.len() {
            field(&mut h, "over pictures", &(seat as u64).to_le_bytes());
        }
        // On its own clock: where a scene lies in the film changes nothing about its pictures.
        let (layer, film) = (&*lain.drawn, frame);
        let Some(frame) = lain.own(film) else { continue };
        let (lifted, carried) = (&*lain.round(&plan.lifted), &*lain.round(&plan.carried));
        if !scene.placed.is_empty() {
            field(&mut h, "among scenes", &scene.tier(i, film).to_le_bytes());
        }
        match (&layer.rig, layer.pose_in(frame, lifted)?) {
            (Some(_), pose) => {
                field(&mut h, "moving layer", &layer.stored);
                field(&mut h, "at frame", &frame.to_le_bytes());
                // Its own keys are in what is stored of it; those of a group are not, nor the camera of a scene it holds on to.
                if let Some(pose) = pose.filter(|_| layer.poser.as_ref().is_some_and(|p| p.in_moving_group() || p.holds())) {
                    field(&mut h, "moved with its group", &pose.bits());
                }
            }
            (None, Some(pose)) => {
                field(&mut h, "keyed layer", &layer.stored);
                field(&mut h, "posed", &pose.bits());
            }
            (None, None) => field(&mut h, "layer", &layer.stored),
        }
        if let Laid::Scene(laid, _) = &layer.laid {
            field(&mut h, "its shapes", laid.made().as_bytes());
            if laid.moves() {
                if let Some(solid) = layer.solid(Some(frame), lifted, &BTreeMap::new(), scene.coarse)? {
                    field(&mut h, "scene at that time", &solid.key);
                }
            }
        }
        if layer.figure.is_some() {
            field(&mut h, "its parts at frame", &frame.to_le_bytes());
        }
        if let Some(tint) = layer.tint(frame)? {
            field(&mut h, "coloured", &tint.bits());
        }
        let smear = layer.smear(frame, carried)?;
        if !smear.is_empty() {
            field(&mut h, "while the shutter is open", &smear.iter().flatten().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
        }
        if let Some(sheet) = layer.sheet(frame, carried)? {
            field(&mut h, "laid in a scene", &sheet.bits().collect::<Vec<u8>>());
        }
        // Beside a motion too: where a count arrives is not in what is stored of the layer.
        if let Some(told) = layer.told(frame)? {
            field(&mut h, "reads", &told.name);
        }
        if let Some(looks) = layer.looks(Some(frame), scene.files_of(lain), lifted)? {
            for step in &looks.steps {
                field(&mut h, "layer effect", &step.identity());
            }
        }
    }
    for cue in scene.captions.iter().filter(|c| c.covers(frame)) {
        if let Some(of) = cue.of {
            field(&mut h, "of a scene", &[seats.scenes[of] as u64, u64::from(scene.scene_tier(of, frame))].map(u64::to_le_bytes).concat());
        }
        field(&mut h, "caption", &cue.stored);
        if let Some(words) = &cue.laid.spoken {
            field(&mut h, "caption's words", &words.state(&cue.spoken, frame, cue.rate).iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
        }
        let faded = scene.cue_fade(cue, frame, plan)?;
        if faded < 1.0 {
            field(&mut h, "caption faded", &faded.to_le_bytes());
        }
    }
    if !plan.identity.is_empty() {
        field(&mut h, "groups as one picture", &plan.identity);
    }
    Ok(h.finalize().into())
}

fn reuse_of(mode: RenderMode, first: i64, how: &[How]) -> Reuse {
    let count = |what: How| how.iter().filter(|h| **h == what).count() as i64;
    let runs = |what: How| timeline::runs(first, how.iter().map(|h| *h == what));
    Reuse { mode, reused: count(How::Reused), rendered: count(How::Rendered), direct: count(How::Direct), reused_frames: runs(How::Reused), rendered_frames: runs(How::Rendered) }
}

/// Most ranges or paths of one layer that are each measured from pixels in a
/// listing. Past this, ask for one by name.
const MAX_MEASURED_PARTS: usize = 64;
/// Longest path data shown in a listing of paths.
const MAX_LISTED_PATH_DATA: usize = 1024;

/// Embedded files read while layers are laid out. Many layers share a font or
/// a drawing: each is read, checked and made ready once.
struct Assets<'a> {
    conn: &'a Connection,
    bytes: HashMap<String, Arc<Vec<u8>>>,
    fonts: &'a mut Fonts,
}

/// The cameras that effects follow, by the layer each is of.
type Cameras = HashMap<String, look::Seen>;

/// The 3D scenes that something holds on to: as the film as drawn calls them and on its clock, and those of each scene
/// that is placed in it as they are called there, on the clock there.
#[derive(Default)]
struct Held {
    film: Leads,
    scenes: Vec<Leads>,
    none: Leads,
}

impl Held {
    /// Those for what is laid out in the scene `whose`, or in the film itself. Two clips that show one scene have the same.
    fn of_scene(&self, film: &State, whose: Option<&str>) -> &Leads {
        let Some(whose) = whose else { return &self.film };
        let there = film.timeline.as_ref().and_then(|tl| tl.placed.iter().position(|p| p.sequence == whose));
        there.and_then(|i| self.scenes.get(i)).unwrap_or(&self.none)
    }
}

/// Fonts kept from call to call, by the hash of what is in them. One for
/// Chinese or Japanese is many megabytes to read and check.
type Fonts = HashMap<String, shape::Font>;

/// Most bytes of caption cues kept laid out.
const MAX_CUE_BYTES: usize = 32 << 20;

/// Most bytes of fonts kept.
const MAX_FONT_BYTES: usize = 64 << 20;

/// Where the pictures of 3D scenes are read from again, whenever one is drawn.
fn files_of(conn: &Connection) -> Arc<crate::solid::shelf::Files> {
    let project = store::file_of(conn).unwrap_or_default();
    let at = PathBuf::from(&project);
    Arc::new(crate::solid::shelf::Files { whose: project, read: Box::new(move |hash| Ok(Arc::new(store::asset_bytes(&store::open(&at)?, hash)?))) })
}

impl<'a> Assets<'a> {
    fn new(conn: &'a Connection, fonts: &'a mut Fonts) -> Assets<'a> {
        Assets { conn, bytes: HashMap::new(), fonts }
    }

    fn bytes(&mut self, hash: &str) -> Result<Arc<Vec<u8>>> {
        if let Some(bytes) = self.bytes.get(hash) {
            return Ok(bytes.clone());
        }
        let bytes = Arc::new(store::asset_bytes(self.conn, hash)?);
        self.bytes.insert(hash.to_string(), bytes.clone());
        Ok(bytes)
    }

    fn font(&mut self, hash: &str) -> Result<shape::Font> {
        if let Some(font) = self.fonts.get(hash) {
            return Ok(font.clone());
        }
        let font = shape::Font::new(Arc::new(store::asset_bytes(self.conn, hash)?))?;
        if self.fonts.values().map(shape::Font::size).sum::<usize>() + font.size() > MAX_FONT_BYTES {
            self.fonts.clear();
        }
        self.fonts.insert(hash.to_string(), font.clone());
        Ok(font)
    }
}

/// Everything that stays the same from frame to frame: layers laid out once
/// and the still background.
struct Scene {
    canvas: Canvas,
    layers: Vec<Lain>,
    /// The scenes of the film where they lie, and for each what its layers' effects draw with: their
    /// files are those of `files`, and the cameras are its own, on its clock.
    placed: Vec<(Arc<InFilm>, look::Files)>,
    /// The cues of the caption track a range of frames shows, laid out.
    captions: Vec<CueDrawn>,
    background: Option<image::Rgba>,
    /// The asset hash of `background`.
    still: Option<String>,
    /// The effect files its layers draw with.
    files: look::Files,
    /// The shape masks of the clips a range of frames shows, laid out, by clip.
    masks: HashMap<usize, mask::Laid>,
    /// The frames that the videos on its 3D scenes show in the frame being drawn, by layer and part.
    shown: RefCell<HashMap<usize, BTreeMap<String, crate::solid::Shown>>>,
    /// In a draft: see [`crate::solid::draw::Frame::coarse`].
    coarse: Option<Coarse>,
    /// The groups that can be one picture, and the group each layer is in.
    wholes: whole::Wholes,
    paths: Vec<Option<String>>,
    /// Output frames a second, on a timeline.
    rate: Option<Time>,
}

/// A layer as a frame of the film has it. One of a scene is laid out there, and asked about the scene's frame.
struct Lain {
    drawn: Arc<Drawn>,
    /// The scene it is of, by its place in [`Scene::placed`], and how that lies.
    of: Option<(usize, Arc<InFilm>)>,
    /// One of the film itself: the track it is below.
    below: Option<u32>,
}

impl Lain {
    /// The frame it is asked about on its own clock. `None`: its scene does not show then.
    fn own(&self, frame: i64) -> Option<i64> {
        match &self.of {
            None => Some(frame),
            Some((_, p)) => p.covers(frame).then(|| frame - p.frames),
        }
    }

    /// The same of a frame or of being at rest. `None`: it does not show.
    fn at(&self, frame: Option<i64>) -> Option<Option<i64>> {
        frame.map_or(Some(None), |k| self.own(k).map(Some))
    }

    /// Of the groups named as the film has them those round it, as its scene has them.
    fn round<'a>(&self, groups: &'a [String]) -> Cow<'a, [String]> {
        match &self.of {
            None => Cow::Borrowed(groups),
            Some((_, p)) => Cow::Owned(groups.iter().filter_map(|g| p.own(g).map(str::to_string)).collect()),
        }
    }

    fn covers(&self, frame: i64) -> bool {
        self.own(frame).is_some_and(|k| self.drawn.covers(k))
    }

    fn made_in(&self, frame: Option<i64>, canvas: Option<Canvas>, lifted: &[String]) -> Result<Option<Posed>> {
        match self.at(frame) {
            Some(k) => self.drawn.made_in(k, canvas, &self.round(lifted)),
            None => Ok(Some(Posed { made: Vec::new(), blur: 0.0 })),
        }
    }

    fn solid(&self, frame: Option<i64>, lifted: &[String], shown: &BTreeMap<String, crate::solid::Shown>, coarse: Option<Coarse>) -> Result<Option<Arc<crate::solid::draw::Frame>>> {
        self.at(frame).map_or(Ok(None), |k| self.drawn.solid(k, &self.round(lifted), shown, coarse))
    }

    fn posed_key(&self, frame: i64) -> Result<Option<Vec<u8>>> {
        self.own(frame).map_or(Ok(None), |k| self.drawn.posed_key(k))
    }

    fn smear(&self, frame: i64, carried: &[String]) -> Result<Vec<svg::Affine>> {
        self.own(frame).map_or(Ok(Vec::new()), |k| self.drawn.smear(k, &self.round(carried)))
    }

    fn sheet(&self, frame: i64, carried: &[String]) -> Result<Option<Sheet>> {
        self.own(frame).map_or(Ok(None), |k| self.drawn.sheet(k, &self.round(carried)))
    }

    fn seconds(&self, frame: i64) -> Result<Option<Time>> {
        self.drawn.poser.as_ref().zip(self.own(frame)).map(|(p, k)| p.seconds(k)).transpose()
    }
}

/// Over how many pictures of a frame each layer lies, and each scene as a whole.
#[derive(Default)]
struct Seats {
    layers: Vec<Option<usize>>,
    /// Of what is over all of a scene, as its captions are, in the order of [`Scene::placed`].
    scenes: Vec<usize>,
}

impl std::ops::Deref for Seats {
    type Target = [Option<usize>];
    fn deref(&self) -> &[Option<usize>] {
        &self.layers
    }
}

fn glyphs(lines: &[crate::shape::Line]) -> Vec<&crate::text::Shape> {
    lines.iter().flat_map(|l| l.glyphs.iter().map(|g| &g.shape)).collect()
}

/// The first frame of each word of a cue whose look goes by them.
fn spoken_frames(tl: &Timeline, cue: &crate::contract::Cue, style: &CaptionStyle) -> Result<Vec<i64>> {
    if crate::captions::look(style).is_none() {
        return Ok(Vec::new());
    }
    Ok(crate::spoken::starts(cue)?.into_iter().map(|w| crate::spoken::frame(cue, w, tl.frame_rate)).collect())
}

/// A cue laid out, on output frames `first .. end`.
struct CueDrawn {
    first: i64,
    end: i64,
    laid: Arc<crate::captions::Laid>,
    /// The cue's text and resolved style: all that decides how it is drawn.
    stored: Vec<u8>,
    /// The group it is in, which it fades with.
    group: Option<String>,
    /// The frames its words are spoken from, when its look goes by them, and frames a second.
    spoken: Vec<i64>,
    rate: f64,
    /// The scene whose caption it is, by its place in [`Scene::placed`].
    of: Option<usize>,
}

impl CueDrawn {
    /// Its words at a frame, when they are drawn one by one.
    fn shown(&self, frame: Option<i64>) -> Option<crate::spoken::Shown<'_>> {
        Some(self.laid.spoken.as_ref()?.at(&self.spoken, frame?, self.rate))
    }

    /// The picture that [`CueDrawn::shown`] is, over `over` pictures: as [`CueDrawn::groups`].
    fn spoken_groups<'a>(&'a self, shown: &'a crate::spoken::Shown<'a>, over: usize) -> Vec<Group<'a>> {
        use crate::spoken::Inks;
        let paints = |all: &'a [Inks<'a>]| all.iter().map(|i| match i {
            Inks::Lying(shapes, color) => Paint { shapes: shapes.clone(), color: *color, even_odd: false, ..Default::default() },
            Inks::Made(shapes, color) => Paint { shapes: shapes.iter().collect(), color: *color, even_odd: false, ..Default::default() },
        }).collect::<Vec<_>>();
        let mut out = Vec::new();
        if let Some(backing) = &self.laid.backing {
            out.push(Group { paints: vec![Paint { shapes: vec![backing], color: [0.0, 0.0, 0.0, 0.6], even_odd: false, ..Default::default() }], blur: 0.0, over, looks: None, smear: Vec::new(), sheet: None, solid: None });
        }
        if !shown.shadow.is_empty() {
            let looks = Looks { steps: Vec::new(), place: look::Place::whole(0, 0), fade: 0.5, blend: Default::default() };
            out.push(Group { paints: paints(&shown.shadow), blur: self.laid.softness(), over, looks: Some(looks), smear: Vec::new(), sheet: None, solid: None });
        }
        if !shown.ink.is_empty() {
            out.push(Group { paints: paints(&shown.ink), blur: 0.0, over, looks: None, smear: Vec::new(), sheet: None, solid: None });
        }
        out
    }

    fn covers(&self, frame: i64) -> bool {
        self.first <= frame && frame < self.end
    }

    /// Its backing (black at 60%) or its shadow (black at 50%, softened),
    /// then the outline of all its letters and the letters, over `over` pictures.
    /// `cast` is what [`outline_shadow`](crate::captions::Laid::outline_shadow) made.
    fn groups<'a>(&'a self, cast: &'a [text::Shape], over: usize) -> Vec<Group<'a>> {
        let shade = [0.0, 0.0, 0.0, 0.6];
        let mut out = Vec::new();
        if let Some(backing) = &self.laid.backing {
            out.push(Group { paints: vec![Paint { shapes: vec![backing], color: shade, even_odd: false, ..Default::default() }], blur: 0.0, over, looks: None, smear: Vec::new(), sheet: None, solid: None });
        }
        if !self.laid.shadow.is_empty() {
            out.push(Group { paints: vec![Paint { shapes: self.laid.shadow.iter().collect(), color: [0.0, 0.0, 0.0, 0.5], even_odd: false, ..Default::default() }], blur: self.laid.softness(), over, looks: None, smear: Vec::new(), sheet: None, solid: None });
        }
        if !cast.is_empty() {
            // Outlines lie over each other. Laid black and faded as one, their shadow is as dark there as anywhere.
            let looks = Looks { steps: Vec::new(), place: look::Place::whole(0, 0), fade: 0.5, blend: Default::default() };
            out.push(Group { paints: vec![Paint { shapes: cast.iter().collect(), color: [0.0, 0.0, 0.0, 1.0], even_odd: false, ..Default::default() }], blur: self.laid.softness(), over, looks: Some(looks), smear: Vec::new(), sheet: None, solid: None });
        }
        let letters = Paint { shapes: glyphs(&self.laid.lines), color: rgba(self.laid.color, 1.0), even_odd: false, ..Default::default() };
        let outline = (!self.laid.outline.is_empty()).then(|| Paint { shapes: self.laid.outline.iter().collect(), color: rgba(self.laid.outline_color, 1.0), even_odd: false, ..Default::default() });
        out.push(Group { paints: outline.into_iter().chain([letters]).collect(), blur: 0.0, over, looks: None, smear: Vec::new(), sheet: None, solid: None });
        out
    }
}

/// A layer laid out in device space.
enum Laid {
    Title(text::Layout),
    Text(shape::Line),
    Vector(svg::Doc, Vec<svg::Placed>),
    Scene(crate::solid::Laid, Canvas),
    /// It is not on screen in any frame asked for, so nobody needs to know: see [`Drawn::away`].
    Away,
}

struct Drawn {
    id: String,
    /// The scene of the film it is of, by its id. `None`: the film itself.
    whose: Option<String>,
    laid: Laid,
    /// The layer's own colour and opacity. Vector paths bring their own colour.
    color: [f32; 4],
    /// Present when the layer has a motion and the project a timeline.
    rig: Option<Rig>,
    /// What the parts of its drawing do, on a timeline.
    figure: Option<crate::figure::Rig>,
    /// What its text comes to over time, on a timeline, when that changes.
    telling: Option<Telling>,
    /// The keys of its own colours, on a timeline: [`crate::ink`].
    inks: Vec<Keyframes>,
    /// When the layer is on screen. `None`: at every frame.
    span: Option<rig::Span>,
    /// How the layer lies as a whole at a frame. Present on a timeline.
    poser: Option<Poser>,
    /// Its effects, when any is drawn.
    stack: Option<LayerStack>,
    /// The layer as the project stores it: its canonical JSON. With the
    /// assets it names by hash, this is all that decides how it is drawn.
    stored: Vec<u8>,
}

/// The effects of a layer and what they are drawn with.
struct LayerStack {
    effects: Vec<Effect>,
    lanes: Vec<Keyframes>,
    /// The layer's box at rest, which is the picture the effects see.
    bounds: Rect,
    /// The layer's own opacity. It comes after the effects.
    opacity: f32,
    blend: Blend,
}

enum Rig {
    Text(TextRig),
    Paths(PathRig),
}

/// Shapes a motion made for one frame, painted with one colour.
#[derive(Default)]
struct Made {
    shapes: Vec<text::Shape>,
    color: [f32; 4],
    even_odd: bool,
    /// As [`Paint`] has them.
    brush: Option<svg::Brush>,
    folds: svg::Folds,
}

/// A layer as its motion has it at one frame.
struct Posed {
    made: Vec<Made>,
    /// Standard deviation of the layer's blur in pixels. Zero: none.
    blur: f64,
}

impl Posed {
    /// Nothing of it is to be seen yet, or any more.
    fn clear(&self) -> bool {
        self.made.iter().all(|m| m.color[3] <= 0.0)
    }

    /// The box round every outline of it.
    fn bounds(&self) -> Option<Rect> {
        self.made.iter().flat_map(|m| &m.shapes).filter(|s| !s.is_empty()).fold(None, |u, s| union(u, s.bounds))
    }

    fn paints(&self, color: Option<[f32; 4]>) -> Vec<Paint<'_>> {
        self.made.iter().map(|m| Paint { shapes: m.shapes.iter().collect(), color: color.unwrap_or(m.color), even_odd: m.even_odd, brush: m.brush.clone().filter(|_| color.is_none()), folds: if color.is_none() { m.folds.clone() } else { Vec::new() } }).collect()
    }
}

fn rgba(rgb: [u8; 3], alpha: f64) -> [f32; 4] {
    [rgb[0] as f32 / 255.0, rgb[1] as f32 / 255.0, rgb[2] as f32 / 255.0, alpha as f32]
}

/// What a path of a drawing is painted with, so opaque.
fn painted(ink: &svg::Painted, alpha: f64) -> ([f32; 4], Option<svg::Brush>) {
    match ink {
        svg::Painted::Color(rgb) => (rgba(*rgb, alpha), None),
        svg::Painted::Gradient(brush) => ([1.0, 1.0, 1.0, alpha as f32], Some(brush.clone())),
    }
}

/// The same with the colour that keys give it, when they do.
fn painted_as(ink: &svg::Painted, over: Option<Rgb>, alpha: f64) -> ([f32; 4], Option<svg::Brush>) {
    over.map_or_else(|| painted(ink, alpha), |c| (tinted(c, alpha), None))
}

fn tinted(c: Rgb, alpha: f64) -> [f32; 4] {
    let [r, g, b] = c.0.map(|v| (v / 255.0) as f32);
    [r, g, b, alpha as f32]
}

const MASK: [f32; 4] = [1.0, 1.0, 1.0, 1.0];

impl Drawn {
    /// The scene it is of, and its id there.
    fn called(&self) -> (Option<&str>, &str) {
        (self.whose.as_deref(), &self.id)
    }

    /// Of a 3D scene where its camera is so many seconds after it appears.
    fn camera(&self, t: Time) -> Result<look::Camera> {
        match &self.laid {
            Laid::Scene(laid, _) => laid.seen(t),
            _ => Err(Error::new(Code::Corrupt, "a camera of what is no 3D scene")),
        }
    }

    /// What stands for a layer that is on screen only outside the frames asked for. It keeps the place of
    /// the layer among the others, and when it shows; every frame it is asked about it is not on screen.
    fn away(span: rig::Span) -> Drawn {
        Drawn { id: String::new(), whose: None, laid: Laid::Away, color: [0.0; 4], rig: None, figure: None, telling: None, inks: Vec::new(), span: Some(span), poser: None, stack: None, stored: Vec::new() }
    }

    /// Whether the layer is on screen at an output frame.
    fn covers(&self, frame: i64) -> bool {
        self.span.is_none_or(|s| s.covers(frame))
    }

    /// Where the layer's keys have it at an output frame, when it has any.
    fn pose(&self, frame: i64) -> Result<Option<Pose>> {
        self.pose_in(frame, &[])
    }

    /// The same without the opacity of the groups in `lifted`: they are drawn as one picture.
    fn pose_in(&self, frame: i64, lifted: &[String]) -> Result<Option<Pose>> {
        self.poser.as_ref().filter(|p| p.keyed()).map(|p| p.at_but(frame, lifted)).transpose()
    }

    /// The 3D scene it is, as it is drawn at an output frame, or at rest. `None`: it is none, or does not show.
    fn solid(&self, frame: Option<i64>, lifted: &[String], shown: &BTreeMap<String, crate::solid::Shown>, coarse: Option<Coarse>) -> Result<Option<Arc<crate::solid::draw::Frame>>> {
        let Laid::Scene(laid, _) = &self.laid else { return Ok(None) };
        let (t, pose, open) = match (frame, &self.poser) {
            (Some(k), _) if !self.covers(k) => return Ok(None),
            (Some(k), Some(poser)) => (poser.seconds(k)?, self.pose_in(k, lifted)?, poser.open()),
            _ => (Time::ZERO, None, None),
        };
        if pose.is_some_and(|p| p.flat()) {
            return Ok(None);
        }
        laid.frame(t, open, pose.map_or(svg::IDENTITY, |p| p.map()), shown).map(|mut f| {
            if let Some(how) = coarse {
                f.coarse = coarse;
                f.key.extend(how.mark());
            }
            Some(Arc::new(f))
        })
    }

    /// The same bytes in two frames that show its 3D scene alike, but for its videos. `None`: it is none, or
    /// does not show. Quick, as it is asked of every frame of a film.
    fn posed_key(&self, frame: i64) -> Result<Option<Vec<u8>>> {
        let Laid::Scene(laid, _) = &self.laid else { return Ok(None) };
        let Some(poser) = self.poser.as_ref().filter(|p| laid.moves() || p.keyed()) else { return Ok(Some(Vec::new())) };
        let pose = self.pose_in(frame, &[])?;
        if pose.is_some_and(|p| p.flat()) {
            return Ok(None);
        }
        Ok(Some(laid.frame(poser.seconds(frame)?, None, pose.map_or(svg::IDENTITY, |p| p.map()), &BTreeMap::new())?.key))
    }

    /// Where it is while the shutter is open: see [`Poser::smear`].
    fn smear(&self, frame: i64, carried: &[String]) -> Result<Vec<svg::Affine>> {
        // A scene has its own shutter, for what moves in it.
        if matches!(self.laid, Laid::Scene(..)) {
            return Ok(Vec::new());
        }
        self.poser.as_ref().filter(|p| p.keyed() && self.covers(frame)).map_or(Ok(Vec::new()), |p| p.smear(frame, carried))
    }

    /// How its flat picture is laid into a frame, when it lies in a 3D scene: see [`Poser::own_sheet`].
    fn sheet(&self, frame: i64, carried: &[String]) -> Result<Option<Sheet>> {
        self.poser.as_ref().filter(|p| p.lies() && self.covers(frame)).map_or(Ok(None), |p| p.own_sheet(frame, carried))
    }

    /// Whether it is drawn on a flat picture that lies in a 3D scene.
    fn on_sheet(&self) -> bool {
        self.poser.as_ref().is_some_and(Poser::on_sheet)
    }

    /// What the layer's text reads at an output frame, when it changes with time.
    fn told(&self, frame: i64) -> Result<Option<Reading>> {
        let (Some(telling), Some(poser)) = (&self.telling, &self.poser) else { return Ok(None) };
        telling.at(poser.seconds(frame)?).map(Some)
    }

    /// The colours its keys give it at an output frame. `None`: it has no such keys.
    fn tint(&self, frame: i64) -> Result<Option<Tint>> {
        match (&self.poser, self.inks.is_empty()) {
            (Some(poser), false) => ink::tint(&self.inks, poser.seconds(frame)?).map(Some),
            _ => Ok(None),
        }
    }

    /// Whether the layer is not the same at every frame it is on screen.
    fn changes(&self) -> bool {
        self.rig.is_some() || !self.inks.is_empty() || self.figure.is_some() || self.telling.is_some() || self.poser.as_ref().is_some_and(|p| p.keyed()) || matches!(&self.laid, Laid::Scene(laid, _) if laid.moves())
    }

    /// What the layer's effects do at an output frame, or at rest. `None`: it
    /// has none, or is not on screen.
    fn looks(&self, frame: Option<i64>, files: &look::Files, lifted: &[String]) -> Result<Option<Looks>> {
        let Some(stack) = &self.stack else {
            // The opacity of a scene comes after it is drawn, as with effects.
            let faded = match (&self.laid, frame) {
                (Laid::Scene(..), Some(k)) if self.covers(k) => self.pose_in(k, lifted)?.map(|p| p.opacity).filter(|o| *o < 1.0),
                _ => None,
            };
            return Ok(faded.map(|o| Looks { steps: Vec::new(), place: look::Place::whole(0, 0), fade: o as f32, blend: Default::default() }));
        };
        let (at, pose) = match (frame, &self.poser) {
            (Some(frame), _) if !self.covers(frame) => return Ok(None),
            (Some(frame), Some(poser)) => (Some(poser.seconds(frame)?), self.pose_in(frame, lifted)?),
            _ => (None, None),
        };
        if pose.is_some_and(|p| p.flat()) {
            return Ok(None);
        }
        // Seconds since the layer appeared: moving it in time changes no picture.
        let now = frame.zip(self.poser.as_ref()).map(|(k, poser)| poser.now(k)).transpose()?;
        let steps = look::stack(&stack.effects, &stack.lanes, at, at.map_or(0.0, |t| t.as_f64()), files, now)?;
        let place = look::Place::layer(stack.bounds, pose.map_or(svg::IDENTITY, |p| p.map()));
        Ok(Some(Looks { steps, place, fade: pose.map_or(stack.opacity, |p| p.opacity as f32), blend: stack.blend }))
    }

    /// The layer as it appears in a frame.
    fn paints(&self) -> Vec<Paint<'_>> {
        match &self.laid {
            Laid::Title(l) => vec![Paint { shapes: l.shapes.iter().collect(), color: self.color, even_odd: false, ..Default::default() }],
            Laid::Text(l) => vec![Paint { shapes: l.glyphs.iter().map(|g| &g.shape).collect(), color: self.color, even_odd: false, ..Default::default() }],
            Laid::Scene(..) | Laid::Away => Vec::new(),
            Laid::Vector(_, paths) => paths
                .iter()
                .flat_map(|p| {
                    let of = |ink: &svg::Painted, opacity: f64, shape, even_odd| {
                        let (color, brush) = painted(ink, opacity * self.color[3] as f64);
                        Paint { shapes: vec![shape], color, even_odd, brush, folds: p.folds.clone() }
                    };
                    let fill = p.fill.as_ref().map(|fill| of(fill, p.opacity, &p.shape, p.even_odd));
                    let stroke = p.stroke.as_ref().and_then(|s| Some(of(s.ink.as_ref()?, s.opacity, &s.shape, false)));
                    fill.into_iter().chain(stroke)
                })
                .collect(),
        }
    }

    /// What the layer paints at an output frame, when its motion or its keys
    /// decide that. `None`: it has neither, or no frame was asked for, and
    /// it is painted at rest. Nothing made: it is not on screen then, and
    /// neither is evaluated.
    fn made(&self, frame: Option<i64>) -> Result<Option<Posed>> {
        self.made_in(frame, None, &[])
    }

    /// [`Drawn::made`] for a picture of this size: what is outside it is left
    /// out or worked out roughly, where none of it can show.
    fn made_in(&self, frame: Option<i64>, canvas: Option<Canvas>, lifted: &[String]) -> Result<Option<Posed>> {
        let mut made = self.made_flat(frame, canvas, lifted)?;
        // What is soft on a flat picture is so on that, and grows with it.
        if let (Some(posed), Some(frame), true) = (&mut made, frame, self.on_sheet()) {
            if posed.blur > 0.0 {
                posed.blur *= self.poser.as_ref().map_or(Ok(1.0), |p| p.grown(frame))?;
            }
        }
        Ok(made)
    }

    fn made_flat(&self, frame: Option<i64>, canvas: Option<Canvas>, lifted: &[String]) -> Result<Option<Posed>> {
        // Asked for no picture, all of it is wanted: where it lies, on the canvas or not.
        let whole = canvas.is_none() || self.on_sheet() || self.poser.as_ref().is_some_and(Poser::swept) || !frame.map_or(Ok(Vec::new()), |k| self.smear(k, &[]))?.is_empty();
        // Effects may bring in what is outside, and so may the way it goes while the shutter is open.
        let canvas = canvas.filter(|_| self.stack.is_none() && !whole);
        let view = |blur: Option<f64>| {
            let reach = rig::blur_reach(blur.unwrap_or(0.0)) as f64 + 1.0;
            canvas.map(|c| Rect { x0: -reach, y0: -reach, x1: c.width as f64 + reach, y1: c.height as f64 + reach })
        };
        let Some(frame) = frame else { return Ok(None) };
        if !self.covers(frame) {
            return Ok(Some(Posed { made: Vec::new(), blur: 0.0 }));
        }
        let keyed = self.pose_in(frame, lifted)?;
        let told = self.told(frame)?;
        let tint = self.tint(frame)?;
        if self.rig.is_none() && self.figure.is_none() && keyed.is_none() && told.is_none() && tint.is_none() {
            return Ok(None);
        }
        if keyed.is_some_and(|p| p.flat()) {
            return Ok(Some(Posed { made: Vec::new(), blur: 0.0 }));
        }
        // With effects, the opacity comes after them.
        let alpha = keyed.filter(|_| self.stack.is_none()).map_or(self.color[3], |p| p.opacity as f32) as f64;
        // A layer its keys have back where it rests is drawn as at rest, to the bit.
        let keyed = keyed.filter(|p| !p.at_rest());
        let tint = tint.unwrap_or_default();
        let [r, g, b, _] = tint.fill.map_or(self.color, |c| tinted(c, 1.0));
        let shown = told.as_ref().and_then(|t| t.shown.as_deref());
        // The line as it reads now, and the motion made for it.
        let laid = match (&told, &self.laid, &self.rig) {
            (Some(told), _, _) => (told.version.rig.as_ref(), Some(&told.version.line)),
            (None, Laid::Text(line), Some(Rig::Text(rig))) => (Some(rig), Some(line)),
            (None, Laid::Text(line), _) => (None, Some(line)),
            _ => (None, None),
        };
        if let (None, Some(line)) = laid {
            let shape = |g: &shape::Glyph| match &keyed {
                Some(p) => svg::shape_through(&g.outline, svg::compose(p.map(), [g.scale, 0.0, 0.0, -g.scale, g.origin.0, g.origin.1]), view(None)),
                None => g.shape.clone(),
            };
            let made = match shown {
                None => vec![Made { shapes: line.glyphs.iter().map(shape).collect(), color: [r, g, b, alpha as f32], even_odd: false, ..Default::default() }],
                // Each letter as strongly as its word shows; what does not show yet is not there.
                Some(shown) => line
                    .clusters
                    .iter()
                    .zip(shown)
                    .filter(|(_, v)| **v > 0.0)
                    .map(|(c, v)| Made { shapes: line.glyphs[c.glyphs.clone()].iter().map(shape).collect(), color: [r, g, b, (alpha * v) as f32], even_odd: false, ..Default::default() })
                    .collect(),
            };
            return Ok(Some(Posed { made, blur: 0.0 }));
        }
        Ok(Some(match (laid.0, &self.rig, &self.laid) {
            (Some(rig), _, Laid::Text(_)) => {
                let line = laid.1.expect("a text has a line");
                let pose = rig.pose(&self.id, frame)?;
                let made = rig.shapes(line, &pose, keyed.map(|p| p.map()), whole, shown).into_iter().map(|(shapes, opacity)| Made { shapes, color: [r, g, b, (alpha * opacity) as f32], even_odd: false, ..Default::default() }).collect();
                Posed { made, blur: pose.blur.unwrap_or(0.0) }
            }
            (_, rig, Laid::Vector(_, paths)) => {
                let trims = match rig {
                    Some(Rig::Paths(rig)) => Some((rig, rig.pose(&self.id, frame)?)),
                    _ => None,
                };
                let view = view(trims.as_ref().and_then(|(_, pose)| pose.blur));
                let mut out = Vec::new();
                let mut making = svg::Making::frame();
                if let Some(figure) = &self.figure {
                    let at = figure.at(self.poser.as_ref().expect("on a timeline").seconds(frame)?)?;
                    let whole = keyed.map_or(svg::IDENTITY, |p| p.map());
                    for (i, (p, at)) in paths.iter().zip(&at).enumerate() {
                        let map = svg::compose(whole, at.map);
                        let size = map[0].hypot(map[1]).max(map[2].hypot(map[3]));
                        if size <= 0.0 || at.opacity <= 0.0 {
                            continue;
                        }
                        let tint = at.tint.or(tint);
                        let made = |shape, ink: &svg::Painted, over: Option<Rgb>, opacity: f64, even_odd| {
                            let (color, brush) = painted_as(ink, over, opacity * at.opacity * alpha);
                            Made { shapes: vec![shape], color, even_odd, brush: brush.map(|b| b.moved(map)), folds: p.folds.clone() }
                        };
                        if let Some(fill) = &p.fill {
                            out.push(made(p.fill_through(at.cmds.as_deref(), map, size, view, &mut making)?, fill, tint.fill, p.opacity, p.even_odd));
                        }
                        if let Some((s, ink)) = p.stroke.as_ref().and_then(|s| Some((s, s.ink.as_ref()?))) {
                            let own = trims.as_ref().and_then(|(rig, pose)| rig.paths.iter().position(|at| *at == i).map(|n| pose.states[n].fraction));
                            out.push(made(p.stroke_through(at.cmds.as_deref(), map, size, at.trim * own.unwrap_or(1.0), view, &mut making)?, ink, tint.stroke, s.opacity, false));
                        }
                    }
                    return Ok(Some(Posed { made: out, blur: trims.and_then(|(_, pose)| pose.blur).unwrap_or(0.0) }));
                }
                for (i, p) in paths.iter().enumerate() {
                    // A gradient goes where its path goes.
                    let made = |shape, ink: &svg::Painted, over: Option<Rgb>, opacity: f64, even_odd| {
                        let (color, brush) = painted_as(ink, over, opacity * alpha);
                        let brush = brush.map(|b| keyed.map_or(b.clone(), |at| b.moved(at.map())));
                        Made { shapes: vec![shape], color, even_odd, brush, folds: p.folds.clone() }
                    };
                    if let Some(fill) = &p.fill {
                        let shape = keyed.map_or_else(|| Ok(p.shape.clone()), |at| p.fill_at(&at, view, &mut making))?;
                        out.push(made(shape, fill, tint.fill, p.opacity, p.even_odd));
                    }
                    let Some((s, ink)) = p.stroke.as_ref().and_then(|s| Some((s, s.ink.as_ref()?))) else { continue };
                    let state = trims.as_ref().and_then(|(rig, pose)| rig.paths.iter().position(|at| *at == i).map(|n| pose.states[n]));
                    let shape = match (&keyed, state) {
                        (Some(at), _) => p.stroke_at(at, state.map_or(1.0, |s| s.fraction), view, &mut making)?.unwrap_or_default(),
                        (None, Some(state)) if state.fraction < 1.0 => p.drawn(state.drawn_length, &mut making)?,
                        // A whole stroke is the stroke at rest, to the bit.
                        _ => s.shape.clone(),
                    };
                    out.push(made(shape, ink, tint.stroke, s.opacity, false));
                }
                Posed { made: out, blur: trims.and_then(|(_, pose)| pose.blur).unwrap_or(0.0) }
            }
            (_, _, Laid::Scene(..)) => Posed { made: Vec::new(), blur: 0.0 },
            _ => unreachable!("a rig is built for its own kind of layer"),
        }))
    }

    /// Refuse a drawing that would take the card too long, as `made` or at rest.
    fn paintable(&self, made: Option<&Posed>, canvas: Canvas) -> Result<()> {
        let Laid::Vector(..) = &self.laid else { return Ok(()) };
        let work = svg::work::Work::painting(canvas);
        let mut open: &[(u32, f32)] = &[];
        let rest;
        let all: Vec<(&text::Shape, bool, &svg::Folds)> = match made {
            Some(posed) => posed.made.iter().flat_map(|m| m.shapes.iter().map(|s| (s, m.brush.is_some(), &m.folds))).collect(),
            None => {
                rest = self.paints();
                rest.iter().flat_map(|p| p.shapes.iter().map(|s| (*s, p.brush.is_some(), &p.folds))).collect()
            }
        };
        for (shape, shaded, folds) in all {
            work.paint(shape, shaded, canvas)?;
            let same = open.iter().zip(folds).take_while(|(a, b)| a == b).count();
            folds[same..].iter().try_for_each(|_| work.fold(canvas))?;
            open = folds;
        }
        Ok(())
    }

    /// The layer's box at rest: its line box, or its viewBox on the canvas.
    fn line_box(&self, layer: &Layer) -> Rect {
        match (&self.laid, layer) {
            (Laid::Title(l), _) => l.line_box,
            (Laid::Text(l), _) => l.line_box,
            (Laid::Vector(doc, _), Layer::Vector(v)) => svg::view_rect(doc, v.x, v.y, v.scale),
            (Laid::Scene(_, canvas), _) => Rect { x0: 0.0, y0: 0.0, x1: canvas.width as f64, y1: canvas.height as f64 },
            _ => unreachable!("a layer is laid out as its own kind"),
        }
    }

    /// The layer, or the listed glyphs or paths of it, alone in opaque white:
    /// what `layer_inspect` rasterises to find where ink lands.
    fn mask(&self, parts: Option<&[usize]>) -> Vec<Paint<'_>> {
        let wanted = |i: usize| parts.is_none_or(|p| p.contains(&i));
        match &self.laid {
            Laid::Title(l) => vec![Paint { shapes: l.shapes.iter().collect(), color: MASK, even_odd: false, ..Default::default() }],
            Laid::Text(l) => vec![Paint { shapes: l.glyphs.iter().enumerate().filter(|(i, _)| wanted(*i)).map(|(_, g)| &g.shape).collect(), color: MASK, even_odd: false, ..Default::default() }],
            Laid::Scene(..) | Laid::Away => Vec::new(),
            Laid::Vector(_, paths) => paths
                .iter()
                .enumerate()
                .filter(|(i, _)| wanted(*i))
                .flat_map(|(_, p)| {
                    let fill = p.fill.as_ref().map(|_| Paint { shapes: vec![&p.shape], color: MASK, even_odd: p.even_odd, ..Default::default() });
                    let stroke = p.stroke.as_ref().map(|s| Paint { shapes: vec![&s.shape], color: MASK, even_odd: false, ..Default::default() });
                    fill.into_iter().chain(stroke)
                })
                .collect(),
        }
    }
}

impl Scene {
    fn moving(&self) -> bool {
        !self.wholes.is_empty() || self.layers.iter().any(|l| l.of.is_some() || l.drawn.span.is_some() || l.drawn.stack.is_some() || l.drawn.changes())
    }

    /// Where a layer lies among the scenes that show at a frame. All 0 in a film without scenes.
    fn tier(&self, layer: usize, frame: i64) -> u32 {
        let layer = &self.layers[layer];
        crate::placed::tier(self.placed.iter().map(|(p, _)| p), layer.of.as_ref().map(|(_, p)| &**p), layer.below, frame)
    }

    /// The same of a scene and all in it.
    fn scene_tier(&self, of: usize, frame: i64) -> u32 {
        crate::placed::tier(self.placed.iter().map(|(p, _)| p), Some(&self.placed[of].0), None, frame)
    }

    /// The layers with a seat, by their number, in the order they are drawn in.
    fn drawn(&self, seats: &[Option<usize>], frame: Option<i64>) -> Vec<(usize, usize)> {
        let mut seated: Vec<(usize, usize)> = seats.iter().enumerate().filter_map(|(i, s)| Some((i, (*s)?))).collect();
        // Stable: layers in one place stay in paint order.
        seated.sort_by_key(|(i, seat)| (*seat, frame.map_or(0, |k| self.tier(*i, k))));
        seated
    }

    /// Give the effects the cameras they follow, and those in a scene the files of the film.
    fn led_by(files: &mut look::Files, placed: &mut [(Arc<InFilm>, look::Files)], cameras: Cameras, inside: Vec<Cameras>) {
        for ((_, own), cameras) in placed.iter_mut().zip(inside) {
            *own = files.clone();
            own.cameras = cameras;
        }
        files.cameras = cameras;
    }

    /// What the effects of a layer are drawn with.
    fn files_of(&self, layer: &Lain) -> &look::Files {
        layer.of.as_ref().map_or(&self.files, |(of, _)| &self.placed[*of].1)
    }

    fn seconds(&self, frame: Option<i64>) -> Result<Option<Time>> {
        frame.zip(self.rate).map(|(k, rate)| Time::int(k).over(rate)).transpose()
    }

    /// How strongly a cue is drawn by itself, which is as strongly as the groups it is in and in no one picture with.
    fn cue_fade(&self, cue: &CueDrawn, frame: i64, plan: &whole::Plan) -> Result<f64> {
        if self.wholes.is_empty() || cue.group.is_none() {
            return Ok(1.0);
        }
        self.wholes.faded(cue.group.as_deref(), self.seconds(Some(frame))?, &plan.captioned)
    }

    /// Which groups of a frame are one picture: `plates` are its pictures over the lowest, each with
    /// the group its clip is in and how it lies.
    fn plan(&self, plates: &[(Option<&str>, Placed, bool, (Option<u32>, bool))], seats: &[Option<usize>], frame: Option<i64>) -> Result<whole::Plan> {
        if self.wholes.is_empty() {
            return Ok(whole::Plan::default());
        }
        // The layers as [`Scene::groups`] has them: those with a seat, by it.
        let seated = self.drawn(seats, frame);
        let boxed = |i: usize| -> Result<Option<Rect>> {
            let layer = &self.layers[i];
            // Nor where it is while the shutter is open, nor how far the shadows of a scene go.
            if layer.drawn.stack.is_some() || layer.drawn.on_sheet() || matches!(layer.drawn.laid, Laid::Scene(..)) || !frame.map_or(Ok(Vec::new()), |k| layer.smear(k, &[]))?.is_empty() {
                return Ok(None);
            }
            let empty = Rect { x0: 0.0, y0: 0.0, x1: 0.0, y1: 0.0 };
            Ok(Some(match layer.made_in(frame, Some(self.canvas), &[])? {
                None => layer.drawn.paints().iter().flat_map(|p| &p.shapes).filter(|s| !s.is_empty()).fold(None, |u, s| union(u, s.bounds)).unwrap_or(empty),
                Some(posed) => {
                    let reach = rig::blur_reach(posed.blur) as f64;
                    posed.bounds().map_or(empty, |b| Rect { x0: b.x0 - reach, y0: b.y0 - reach, x1: b.x1 + reach, y1: b.y1 + reach })
                }
            }))
        };
        let boxes: Vec<Box<dyn Fn() -> Result<Option<Rect>> + '_>> = seated.iter().map(|(i, _)| Box::new(move || boxed(*i)) as Box<dyn Fn() -> _>).collect();
        let lie: Vec<Box<dyn Fn() -> Result<Option<Rect>> + '_>> = plates.iter().map(|(_, p, ..)| Box::new(move || Ok((!p.smeared).then(|| whole::plate_box(p.width, p.height, &p.transform, self.canvas)))) as Box<dyn Fn() -> _>).collect();
        let anywhere = || Ok(None);
        let mut items: Vec<whole::Item> = Vec::new();
        let mut next = 0;
        for (n, (i, seat)) in seated.iter().enumerate() {
            while next < plates.len() && next < *seat {
                items.push(whole::Item { path: plates[next].0, place: whole::Place::Plate(next), bounds: &*lie[next], tied: plates[next].2, shutter: plates[next].3, blends: false });
                next += 1;
            }
            // One that is off screen lies between nothing.
            if frame.is_none_or(|k| self.layers[*i].covers(k)) {
                items.push(whole::Item { path: self.paths[*i].as_deref(), place: whole::Place::Group(n), bounds: &*boxes[n], tied: false, shutter: self.layers[*i].drawn.poser.as_ref().map_or((None, false), Poser::shutter), blends: self.layers[*i].drawn.stack.as_ref().is_some_and(|s| !s.blend.is_normal()) });
            }
        }
        for (p, lie) in plates.iter().zip(&lie).enumerate().skip(next).map(|(i, x)| ((i, x.0), x.1)) {
            items.push(whole::Item { path: p.1.0, place: whole::Place::Plate(p.0), bounds: &**lie, tied: p.1.2, shutter: p.1.3, blends: false });
        }
        if let Some(cue) = self.captions.iter().find(|c| c.of.is_none() && frame.is_some_and(|k| c.covers(k))) {
            items.push(whole::Item { path: cue.group.as_deref(), place: whole::Place::Caption(seated.len()), bounds: &anywhere, tied: false, shutter: (None, false), blends: false });
        }
        self.wholes.plan(&items, frame.zip(self.rate), &self.files)
    }

    /// Per layer, what its motion makes of it at `frame`. See [`Drawn::made`].
    fn made(&self, frame: Option<i64>, lifted: &[String]) -> Result<Vec<Option<Posed>>> {
        self.layers.iter().map(|l| l.made_in(frame, Some(self.canvas), lifted)).collect()
    }

    /// Per layer, what its effects do at `frame`. See [`Drawn::looks`].
    fn looks(&self, frame: Option<i64>, lifted: &[String]) -> Result<Vec<Option<Looks>>> {
        self.layers.iter().map(|l| l.at(frame).map_or(Ok(None), |k| l.drawn.looks(k, self.files_of(l), &l.round(lifted)))).collect()
    }

    /// Per layer, the 3D scene it is at `frame`.
    fn solids(&self, frame: Option<i64>, lifted: &[String]) -> Result<Vec<Option<Arc<crate::solid::draw::Frame>>>> {
        let shown = self.shown.borrow();
        let none = BTreeMap::new();
        self.layers.iter().enumerate().map(|(i, l)| l.solid(frame, lifted, shown.get(&i).unwrap_or(&none), self.coarse)).collect()
    }

    /// Per layer, where it is while the shutter is open at `frame`.
    fn smears(&self, frame: Option<i64>, carried: &[String]) -> Result<Vec<Vec<svg::Affine>>> {
        self.layers.iter().map(|l| frame.map_or(Ok(Vec::new()), |k| l.smear(k, carried))).collect()
    }

    /// Per layer, how its flat picture is laid into `frame`, when it lies in a 3D scene.
    fn sheets(&self, frame: Option<i64>, carried: &[String]) -> Result<Vec<Option<Sheet>>> {
        self.layers.iter().map(|l| frame.map_or(Ok(None), |k| l.sheet(k, carried))).collect()
    }

    /// Everything to paint, in drawing order: each layer as made, or at rest,
    /// over as many pictures as its seat says. A layer without one is behind a clip.
    fn groups<'a>(&'a self, made: &'a [Option<Posed>], mut looks: Vec<Option<Looks>>, (mut smears, mut sheets): (Vec<Vec<svg::Affine>>, Vec<Option<Sheet>>), mut solids: Vec<Option<Arc<crate::solid::draw::Frame>>>, seats: &[Option<usize>], frame: Option<i64>) -> Vec<Group<'a>> {
        let group = |(i, over): (usize, usize)| {
            let (looks, smear, sheet, solid) = (looks[i].take(), std::mem::take(&mut smears[i]), sheets[i].take(), solids[i].take());
            match &made[i] {
                None => Group { paints: self.layers[i].drawn.paints(), blur: 0.0, over, looks, smear, sheet, solid },
                Some(posed) => Group { paints: posed.paints(None), blur: posed.blur, over, looks, smear, sheet, solid },
            }
        };
        self.drawn(seats, frame).into_iter().map(group).collect()
    }
}

fn union(a: Option<Rect>, b: Rect) -> Option<Rect> {
    Some(a.map_or(b, |u| Rect { x0: u.x0.min(b.x0), y0: u.y0.min(b.y0), x1: u.x1.max(b.x1), y1: u.y1.max(b.y1) }))
}

/// A `file://` URL for an absolute path. A Windows path loses its `\\?\`
/// long-form prefix and takes forward slashes: `file:///C:/clips/a.mp4`.
/// The difference between two states, as [`Workspace::timeline_diff`] gives it.
fn diff(from: i64, to: i64, state_hash: String, before: &State, after: &State) -> TimelineDiff {
    let empty = Timeline { frame_rate: Time::int(1), audio_rate: 0, clips: Vec::new(), audio_tracks: Vec::new(), video_tracks: Vec::new(), master_gain_db: 0.0, target_duration: None, transitions: Vec::new(), captions: None, around: Vec::new(), began: Vec::new(), placed: Vec::new(), scenes: Vec::new(), lasts: None };
    let (a, b) = (before.timeline.as_ref().unwrap_or(&empty), after.timeline.as_ref().unwrap_or(&empty));
    let mut clips = ClipChanges::default();
    for clip in &b.clips {
        match a.clips.iter().find(|c| c.id == clip.id) {
            None => clips.added.push(clip.clone()),
            Some(was) if was != clip => clips.changed.push(clip.clone()),
            Some(_) => {}
        }
    }
    clips.removed = a.clips.iter().filter(|c| !b.clips.iter().any(|d| d.id == c.id)).map(|c| c.id.clone()).collect();
    let mut audio_tracks = AudioTrackChanges::default();
    audio_tracks.changed = b.audio_tracks.iter().filter(|t| !a.audio_tracks.contains(t)).cloned().collect();
    audio_tracks.removed = a.audio_tracks.iter().filter(|t| !b.audio_tracks.iter().any(|u| u.track == t.track)).map(|t| t.track).collect();
    let top = |stream: Stream| b.clips.iter().filter(|c| c.stream == stream).map(|c| c.track).max();
    let tracks = TrackTops { video_top: top(Stream::Video), audio_top: top(Stream::Audio) };
    let mut sections = Vec::new();
    if before.name != after.name {
        sections.push("name".to_string());
    }
    if before.canvas != after.canvas {
        sections.push("canvas".to_string());
    }
    if before.background != after.background {
        sections.push("background".to_string());
    }
    if before.layers != after.layers {
        sections.push("layers".to_string());
    }
    if before.layer_groups != after.layer_groups {
        sections.push("layer_groups".to_string());
    }
    if before.moments != after.moments {
        sections.push("moments".to_string());
    }
    let settings = |t: &Option<Timeline>| t.as_ref().map(|t| (t.frame_rate, t.audio_rate, t.master_gain_db, t.target_duration));
    if settings(&before.timeline) != settings(&after.timeline) {
        sections.push("timeline".to_string());
    }
    if a.video_tracks != b.video_tracks {
        sections.push("video_tracks".to_string());
    }
    if a.transitions != b.transitions {
        sections.push("transitions".to_string());
    }
    if a.captions != b.captions {
        sections.push("captions".to_string());
    }
    TimelineDiff { from, to, state_hash, reset: false, clips, audio_tracks, tracks, sections, sequences: crate::history::scenes(before, after) }
}

fn file_url(path: &str, windows: bool) -> String {
    let encode = |text: &str, keep: &[u8]| -> String { text.bytes().map(|b| if b.is_ascii_alphanumeric() || keep.contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() };
    if !windows {
        return format!("file://{}", encode(path, b"/-_.~"));
    }
    let plain = path.strip_prefix(r"\\?\").unwrap_or(path).replace('\\', "/");
    match plain.strip_prefix("UNC/") {
        Some(share) => format!("file://{}", encode(share, b"/-_.~")),
        None => format!("file:///{}", encode(&plain, b"/-_.~:")),
    }
}

#[cfg(test)]
mod file_url_tests {
    use super::file_url;

    #[test]
    fn hashing_a_file_stops_within_a_megabyte() {
        use super::{file_sha256, file_sha256_until, sha256_hex};
        let file = std::env::temp_dir().join(format!("tomada-hash-{}", std::process::id()));
        std::fs::write(&file, vec![7u8; 5 << 20]).unwrap();
        let asked = std::cell::Cell::new(0);
        let stopped = file_sha256_until(&file, || {
            asked.set(asked.get() + 1);
            asked.get() == 3
        });
        assert!(stopped.is_err() && asked.get() == 3);
        assert_eq!(file_sha256(&file).unwrap(), sha256_hex(&vec![7u8; 5 << 20]));
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn a_path_becomes_a_url_the_other_editor_can_open() {
        assert_eq!(file_url("/clips/a b.mp4", false), "file:///clips/a%20b.mp4");
        assert_eq!(file_url(r"\\?\D:\clips\a b.mp4", true), "file:///D:/clips/a%20b.mp4");
        assert_eq!(file_url(r"C:\clips\a.mp4", true), "file:///C:/clips/a.mp4");
        assert_eq!(file_url(r"\\?\UNC\server\share\a.mp4", true), "file://server/share/a.mp4");
    }
}

/// `TOMADA_TEST_GPU_FAULT=memory@5` makes the GPU of a debug build fail once,
/// after five drawn frames, so a test can watch the server meet it.
fn fault_from_environment() -> Option<(u32, GpuFault)> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let asked = std::env::var("TOMADA_TEST_GPU_FAULT").ok()?;
    let (kind, frames) = asked.split_once('@')?;
    let fault = match kind {
        "memory" => GpuFault::Memory,
        "lost" => GpuFault::Lost,
        "refused" => GpuFault::Refused,
        "late" => GpuFault::LostLate,
        "slow" => GpuFault::Late,
        _ => return None,
    };
    Some((frames.parse().ok()?, fault))
}

/// A name for a media file in an exported folder: its own made portable, and
/// numbered when another file has it in any case.
fn package_name(name: &str, taken: &mut HashSet<String>) -> String {
    let safe = portable_name(name);
    let (stem, extension) = safe.rsplit_once('.').map_or((safe.as_str(), String::new()), |(s, e)| (s, format!(".{e}")));
    let mut out = safe.clone();
    let mut n = 2;
    while !taken.insert(out.to_lowercase()) {
        out = format!("{stem} {n}{extension}");
        n += 1;
    }
    out
}

fn file_sha256(file: &Path) -> std::io::Result<String> {
    file_sha256_until(file, || false)
}

/// [`file_sha256`], failing at the next megabyte once `stop` says so.
fn file_sha256_until(file: &Path, stop: impl Fn() -> bool) -> std::io::Result<String> {
    let mut f = std::fs::File::open(file)?;
    let (mut hasher, mut buf) = (Sha256::new(), vec![0u8; 1 << 20]);
    loop {
        if stop() {
            return Err(std::io::Error::other("stopped"));
        }
        match f.read(&mut buf)? {
            0 => return Ok(hex(&hasher.finalize())),
            n => hasher.update(&buf[..n]),
        }
    }
}

/// Nanoseconds since the Unix epoch; before it counts down.
pub(crate) fn nanos(t: SystemTime) -> i64 {
    match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_nanos() as i64,
        Err(e) => -(e.duration().as_nanos() as i64),
    }
}

fn pcm_bytes(pcm: &[f32]) -> Vec<u8> {
    pcm.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// Most files one `media_import_many` takes.
const MAX_IMPORT_BATCH: usize = 500;

/// How many files a batch import reads at once: half the processor's
/// threads, from 1 to 4. Each file runs up to three programs side by side
/// (its hash, its video index and the decode that counts its sound), so
/// more would only queue on the processor and the disk.
/// `TOMADA_IMPORT_JOBS` sets it, from 1 to 16.
fn import_jobs() -> usize {
    if let Some(n) = std::env::var("TOMADA_IMPORT_JOBS").ok().and_then(|v| v.parse::<usize>().ok()) {
        return n.clamp(1, 16);
    }
    (std::thread::available_parallelism().map_or(2, |n| n.get()) / 2).clamp(1, 4)
}

/// A file to import, checked against the workspace.
struct ImportTarget {
    path: String,
    file: PathBuf,
    relative: String,
    name: String,
    bytes: u64,
    /// Its hash, when this workspace has read the unchanged file whole before.
    known: Option<String>,
    /// Its size and modified time before it was read.
    stamp: (u64, SystemTime),
}

/// A media file outside `folder` that a film made in it may be meant to use:
/// in a folder above it, up to the root `main`, or in one beside those. Only
/// names are looked at, no link is followed, and no more than a few thousand.
fn media_further_up(main: &Path, folder: &Path) -> Option<PathBuf> {
    let mut left = 4000;
    let mut look = |dir: &Path, not: &Path| {
        let (mut files, mut folders) = (Vec::new(), Vec::new());
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if left == 0 {
                break;
            }
            left -= 1;
            let (path, Ok(kind)) = (entry.path(), entry.file_type()) else { continue };
            if entry.file_name().to_string_lossy().starts_with('.') || path == not {
                continue;
            }
            let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if kind.is_dir() {
                folders.push(path);
            } else if kind.is_file() && media::EXTENSIONS.contains(&extension.as_str()) {
                files.push(path);
            }
        }
        folders.sort();
        (files.into_iter().min(), folders)
    };
    let mut below = folder;
    while let Some(up) = below.parent().filter(|up| below != main && up.starts_with(main)) {
        let (file, folders) = look(up, below);
        if let Some(found) = file.or_else(|| folders.iter().find_map(|dir| look(dir, below).0)) {
            return Some(found);
        }
        below = up;
    }
    None
}

/// What reading a file to import found.
struct ImportRead {
    probed: Result<(MediaInfo, media::Index)>,
    /// Its SHA-256, unless it was known already.
    hashed: Option<std::io::Result<String>>,
}

/// Read a file to import: its whole content for its hash, while FFmpeg
/// indexes it, so it takes as long as the slower of the two, not both.
fn read_import(target: &ImportTarget) -> ImportRead {
    let hashing = target.known.is_none().then(|| {
        let file = target.file.clone();
        std::thread::spawn(move || file_sha256(&file))
    });
    let probed = media::probe(&target.file, "", &target.name, &target.relative, target.bytes);
    let hashed = hashing.map(|h| h.join().unwrap_or_else(|_| Err(std::io::Error::other("the hashing thread failed"))));
    ImportRead { probed, hashed }
}

impl Workspace {
    /// All project, asset and output paths must stay inside `root`.
    /// Composited frames are kept for reuse in `.tomada-cache` inside the
    /// root, up to the default limit. If that directory cannot be used the
    /// workspace still opens and every render is clean; `cache_status` says why.
    pub fn new(root: impl AsRef<Path>) -> Result<Workspace> {
        Workspace::with_cache(root, CacheConfig::default())
    }

    /// A workspace without a frame cache: every render draws every frame
    /// from the project alone.
    pub fn without_cache(root: impl AsRef<Path>) -> Result<Workspace> {
        let root = Root::new(root.as_ref())?;
        OPEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(Workspace { root, copied_last: None, forms: Default::default(), long: None, planes_starts: 0, live_scenes: (0, 0), scene_ahead: None, live_seen: None, scenes_counted: None, scenes_unready: false, renderer: None, hashed: HashMap::new(), stamps: (None, HashMap::new()), full_hashes: 0, fingerprints: 0, png_memo: None, png_memo_hits: 0, decoder_asks: 0, gpu_starting: None, gpu_fault: fault_from_environment(), warm: Warm::default(), sound_starts: 0, mixing: None, frame_starts: 0, seeking: false, runs: Vec::new(), seek_depth: EXACT_DEPTH_SECONDS, cache: None, cache_note: Some("this workspace was opened without a frame cache".into()), decoder: None, author: None, request: None, sequence: None, telemetry: None, watches: Watches::default(), job: Job::new(), peaks_memo: None, beats_memo: None, shaped: Vec::new(), dry: Vec::new(), in_one_go: false, effects: Default::default(), matrices: HashMap::new(), view: None, coarse: None, small: Small::default(), small_plan: None, soft: None, sources: Frames::default(), pictures: Pictures::default(), from_small: HashSet::new(), asked_keys: HashMap::new(), keys: HashMap::new(), begun_with: Frames::new(32 << 20), live_view: None, live_asked: None, live_kept: None, live_part: 1.0, halved: HashMap::new(), passing: false, hurried: false, standing: Frames::new(SHARED_BYTES as usize), painted: Default::default(), live_shares: (0, 0, 0), laid: HashMap::new(), laid_in: None, laid_all: None, led: HashMap::new(), cues: HashMap::new(), fonts: Fonts::new(), cutout_models: Arc::default() })
    }

    /// A workspace with its frame cache where and as large as `config` says.
    /// A directory named in `config` that cannot be used is an error.
    pub fn with_cache(root: impl AsRef<Path>, config: CacheConfig) -> Result<Workspace> {
        let mut ws = Workspace::without_cache(root)?;
        let opened = match &config.dir {
            Some(dir) => Some(FrameCache::open(dir, config.max_bytes).map_err(|e| Error::new(Code::Io, format!("frame cache directory {}: {e}", dir.display())))?),
            None => {
                let dir = ws.root.path().join(cache::DEFAULT_DIR);
                // A link that leads out of the root is not followed.
                let inside = std::fs::symlink_metadata(&dir).is_err() || ws.root.folder(cache::DEFAULT_DIR).is_some();
                match inside.then(|| FrameCache::open(&dir, config.max_bytes)) {
                    Some(Ok(cache)) => Some(cache),
                    Some(Err(e)) => {
                        ws.cache_note = Some(format!("{} cannot be used: {e}", dir.display()));
                        None
                    }
                    None => {
                        ws.cache_note = Some(format!("{} leads outside the workspace root", dir.display()));
                        None
                    }
                }
            }
        };
        if let Some(note) = ws.cache_note.as_ref().filter(|_| opened.is_none()) {
            eprintln!("[tomada] no frame cache: {note}");
        }
        if opened.is_some() {
            ws.cache_note = None;
        }
        ws.cache = opened;
        Ok(ws)
    }

    /// The frame cache: where it is, how full, and what it did for this process.
    pub fn cache_status(&mut self) -> CacheStatus {
        match self.cache.as_mut() {
            Some(cache) => cache.status(),
            None => CacheStatus { enabled: false, path: None, max_bytes: 0, bytes: 0, entries: 0, hits: 0, misses: 0, stored: 0, evicted: 0, rejected: 0, audio_entries: 0, audio_bytes: 0, note: self.cache_note.clone() },
        }
    }

    /// Delete every cached frame, decoded sound and peak levels, and the peaks kept in memory. Projects and outputs are not touched.
    pub fn cache_clear(&mut self) -> CacheCleared {
        // Peaks kept in memory go too: the next call decodes, after checking the file.
        self.peaks_memo = None;
        self.beats_memo = None;
        // And the last PNG, so a cleared frame is drawn and kept again.
        self.png_memo = None;
        self.sources.clear();
        self.cache.as_mut().map_or(CacheCleared { entries: 0, bytes: 0 }, |cache| cache.clear())
    }

    fn mode(&self, clean: bool) -> RenderMode {
        if clean || self.cache.is_none() {
            RenderMode::Clean
        } else {
            RenderMode::Incremental
        }
    }

    /// What every composited frame of a scene depends on besides the frame
    /// itself: this build (its source and locked dependencies), the adapter
    /// that rasterises, the canvas and the frame rate.
    ///
    /// A source frame that already is the picture is drawn by no adapter, so
    /// its key names none, and finding it starts no GPU.
    fn key_base(&mut self, scene: &Scene, rate: Time, drawn: bool) -> Result<Sha256> {
        let mut h = Sha256::new();
        field(&mut h, "tomada frame", &[1]);
        field(&mut h, "build", env!("TOMADA_BUILD_ID").as_bytes());
        if drawn {
            let adapter = self.renderer()?.adapter().clone();
            for (name, value) in [("adapter", &adapter.name), ("backend", &adapter.backend), ("device", &adapter.device_type), ("driver", &adapter.driver)] {
                field(&mut h, name, value.as_bytes());
            }
        } else {
            field(&mut h, "source frame", b"as decoded");
        }
        field(&mut h, "canvas", &[scene.canvas.width.to_le_bytes(), scene.canvas.height.to_le_bytes()].concat());
        field(&mut h, "frame rate", rate.to_string().as_bytes());
        Ok(h)
    }

    /// The identity of the decoder, asked of the decoder itself once per process.
    fn decoder_id(&mut self) -> Result<String> {
        if let Some((id, true)) = &self.decoder {
            return Ok(id.clone());
        }
        self.decoder_asks += 1;
        let id = media::identity()?;
        self.decoder = Some((id.clone(), true));
        // Leave a note beside the cache for the next process.
        if let (Some(cache), Some(stamp)) = (self.cache.as_ref(), media::stamp()) {
            let _ = cache::unlinked(&cache.dir().join(DECODER_NOTE)).and_then(|note| std::fs::write(note, format!("{stamp}\n{id}")));
        }
        Ok(id)
    }

    /// The identity of the decoder without running it, when an earlier
    /// process left a note of it beside the cache and the program is the same
    /// file, of the same size, written at the same time. Good for finding
    /// sound that is already decoded; anything that is about to decode asks
    /// the decoder itself with [`Workspace::decoder_id`].
    fn decoder_noted(&mut self) -> Result<String> {
        if let Some((id, _)) = &self.decoder {
            return Ok(id.clone());
        }
        let noted = || -> Option<String> {
            let note = cache::unlinked(&self.cache.as_ref()?.dir().join(DECODER_NOTE)).and_then(std::fs::read_to_string).ok()?;
            let (stamp, id) = note.rsplit_once('\n')?;
            (media::stamp()? == stamp && id.len() == 64).then(|| id.to_string())
        };
        match noted() {
            Some(id) => {
                self.decoder = Some((id.clone(), false));
                Ok(id)
            }
            None => self.decoder_id(),
        }
    }

    pub fn root(&self) -> &Path {
        self.root.path()
    }

    /// Let calls read one file outside the roots: import it, and decode it
    /// where a project links it. Nothing else in its folder is reachable, it is
    /// never written, and a project is never opened this way.
    pub fn add_file(&mut self, file: impl AsRef<Path>) -> Result<()> {
        self.root.add_file(file.as_ref())
    }

    /// Let calls read the files a list names, as it stands at each call:
    /// `{"version": 1, "files": ["<absolute file>", ...]}`.
    pub fn follow_file_list(&mut self, list: impl Into<PathBuf>) {
        self.root.follow_list(list.into());
    }

    /// Let paths be inside another folder as well as the root. Relative
    /// paths still start at the root the workspace was opened with.
    pub fn add_root(&mut self, dir: impl AsRef<Path>) -> Result<()> {
        self.root.add(dir.as_ref())
    }

    /// Follow the desktop app: the folder of every project a running app has
    /// open counts as a root for as long as the app says it is open, and
    /// `app_session` lists those projects. `home` is the per-user Tomada
    /// folder, [`crate::session::home`].
    pub fn follow_app(&mut self, home: impl Into<PathBuf>) {
        self.root.follow(home.into());
    }

    /// The roots of this workspace and the projects open in the desktop app.
    pub fn app_session(&self) -> AppSession {
        let shown = |p: &Path| p.to_string_lossy().into_owned();
        let apps = self.root.app().map(crate::session::sessions).unwrap_or_default();
        AppSession {
            roots: self.root.all().iter().map(|r| shown(r)).collect(),
            files: self.root.files().iter().map(|f| shown(f)).collect(),
            following: self.root.app().is_some(),
            home: self.root.app().map(shown),
            apps: apps
                .into_iter()
                .map(|app| AppInfo {
                    pid: app.pid,
                    app_version: app.app_version,
                    updated: app.updated,
                    projects: app.projects.into_iter().map(|open| self.open_project(open)).collect(),
                })
                .collect(),
        }
    }

    fn open_project(&self, open: crate::session::Open) -> OpenProject {
        let path = open.path.to_string_lossy().into_owned();
        // Inside the first root the short relative form reads best; anywhere
        // else the absolute path is what the tools take.
        let project = match open.path.parent().and_then(|d| std::fs::canonicalize(d).ok()).zip(open.path.file_name()) {
            Some((dir, name)) if dir.starts_with(self.root.path()) => self.root.short(&dir.join(name)),
            _ => path.clone(),
        };
        let branch = open.branch.clone().unwrap_or_else(|| "main".into());
        let tip = self.open(&path).and_then(|conn| Ok((store::tip(&conn, &branch)?, store::branch_note(&conn, &branch).0)));
        let (revision, title, note) = match tip {
            Ok((revision, title)) => (Some(revision), title, None),
            Err(e) => (None, None, Some(e.message)),
        };
        let notes = PathBuf::from(format!("{path}.review")).join("notes.json");
        let review = notes.is_file().then(|| notes.to_string_lossy().into_owned());
        OpenProject { path, project, branch: open.branch, title, shown_revision: open.revision, revision, note, review }
    }

    fn open(&self, project: &str) -> Result<Connection> {
        store::open(&self.root.existing(project, "toma")?)
    }

    /// To put a file into: not where another film has taken the place of the one that is watched here.
    fn open_same(&self, project: &str) -> Result<Connection> {
        let path = self.root.existing(project, "toma")?;
        let conn = store::open(&path)?;
        self.watches.lock().same_film(&path, &conn)?;
        Ok(conn)
    }

    /// A project for stills: a canvas and titles, no timeline.
    pub fn project_create(&mut self, project: &str, width: u32, height: u32) -> Result<ProjectStatus> {
        self.create(project, width, height, None)
    }

    /// A project with a timeline at an exact frame rate, such as
    /// `Time::int(30)` or 30000/1001. `audio_rate` defaults to 48000.
    pub fn project_create_timeline(&mut self, project: &str, width: u32, height: u32, frame_rate: Time, audio_rate: Option<u32>) -> Result<ProjectStatus> {
        self.create(project, width, height, Some(Timeline { frame_rate, audio_rate: audio_rate.unwrap_or(48000), clips: Vec::new(), audio_tracks: Vec::new(), video_tracks: Vec::new(), master_gain_db: 0.0, target_duration: None, transitions: Vec::new(), captions: None, around: Vec::new(), began: Vec::new(), placed: Vec::new(), scenes: Vec::new(), lasts: None }))
    }

    fn create(&mut self, project: &str, width: u32, height: u32, timeline: Option<Timeline>) -> Result<ProjectStatus> {
        let path = self.root.new_file(project, "toma")?;
        if let Err(e) = store::create(&path, Canvas { width, height }, timeline) {
            let _ = std::fs::remove_file(&path);
            return Err(e);
        }
        let mut status = self.project_status(project, None)?;
        // Media beside the project are found from its folder. Those further up count from the first root, and the app takes the project's own folder for it.
        let below = path.strip_prefix(self.root.path()).ok().and_then(Path::parent).filter(|folder| !folder.as_os_str().is_empty());
        if let (Some(folder), Some(name)) = (below, path.file_name()) {
            if let Some(found) = media_further_up(self.root.path(), path.parent().unwrap_or(self.root.path())) {
                let plain = |p: &Path| p.to_string_lossy().replace('\\', "/");
                status.notes.push(format!("this project is in {:?}, a folder below the workspace root, and there is media outside that folder, such as {:?}. The Tomada app opens a project from the folder it is in: it finds the media in that folder and below it, and may not find any other. If the film uses media from outside it, make the project in the root itself, as {:?}, before anything is in it", plain(folder), self.root.short(&found), name.to_string_lossy()));
            }
        }
        Ok(status)
    }

    fn status_summary(&mut self, project: &str, branch: Option<&str>, revision: Option<i64>) -> Result<serde_json::Value> {
        let conn = self.open(project)?;
        let read = store::HistoryRead::new(&conn)?;
        let revision = branch.map(|b| store::on_branch(&read.tx, b, revision)).transpose()?.or(revision);
        let (revision, state, state_hash) = read.replay(revision)?;
        let branches = read.branches()?;
        let head_revision = store::tip(&read.tx, branch.unwrap_or(store::MAIN))?;
        let asked = branch.and_then(|name| branches.iter().find(|b| b.name == name));
        let main = branches.iter().find(|b| b.name == store::MAIN).ok_or_else(|| Error::new(Code::Corrupt, "missing main branch"))?;
        let (assets, embedded_bytes, media) = read.library_counts()?;
        // Never send a partial state that a caller could mistake for a complete one.
        let mut out = serde_json::json!({
            "contract": CONTRACT_VERSION, "revision": revision, "state_hash": state_hash,
            "head_revision": head_revision, "name": state.name, "canvas": state.canvas,
            "main": { "can_undo": main.can_undo, "can_redo": main.can_redo },
            "embedded_bytes": embedded_bytes,
            "counts": { "assets": assets, "media": media, "branches": branches.len(), "layers": state.layers.len() },
            "timeline": state.timeline.map(|t| serde_json::json!({
                "frame_rate": t.frame_rate, "audio_rate": t.audio_rate, "master_gain_db": t.master_gain_db,
                "target_duration": t.target_duration, "clip_count": t.clips.len()
            })),
            "hint": "Call project_status with detail=full for state, branches, assets and media."
        });
        if !state.sequences.is_empty() {
            out["sequences"] = state.sequences.iter().map(|s| serde_json::json!({ "id": s.id, "name": s.name })).collect();
        }
        if let Some(asked) = asked {
            out["branch"] = serde_json::json!(asked);
        }
        Ok(out)
    }

    pub fn project_status(&mut self, project: &str, revision: Option<i64>) -> Result<ProjectStatus> {
        self.project_status_on(project, None, revision)
    }

    /// The project as one of its branches has it: at its tip, or at a revision
    /// in its history.
    pub fn project_status_on(&mut self, project: &str, branch: Option<&str>, revision: Option<i64>) -> Result<ProjectStatus> {
        let conn = self.open(project)?;
        let read = store::HistoryRead::new(&conn)?;
        let conn = &read.tx;
        let revision = branch.map(|b| store::on_branch(conn, b, revision)).transpose()?.or(revision);
        let (revision, state, state_hash) = read.replay(revision)?;
        let branches = read.branches()?;
        let assets = store::assets(conn)?;
        let graphs = crate::plot::graphs(&state, |hash, most| store::svg_head(conn, hash, most));
        if let Ok(path) = self.root.existing(project, "toma") {
            self.watches.lock().read(&path);
        }
        Ok(ProjectStatus {
            contract: CONTRACT_VERSION.into(),
            revision,
            head_revision: store::tip(conn, branch.unwrap_or(store::MAIN))?,
            branch: branch.and_then(|name| branches.iter().find(|b| b.name == name).cloned()),
            state_hash,
            scenes: state.sequences.iter().map(|s| crate::contract::SceneMark { id: s.id.clone(), name: s.name.clone(), hash: s.hash().to_string() }).collect(),
            state,
            embedded_bytes: assets.iter().map(|a| a.bytes).sum(),
            assets,
            branches,
            notes: Vec::new(),
            graphs,
            media: {
                let mut media = store::media_infos(conn)?;
                media.iter_mut().for_each(|m| self.place(conn, m));
                media.sort_by(|a, b| (&a.name, &a.hash).cmp(&(&b.name, &b.hash)));
                media
            },
        })
    }

    pub fn asset_import(&mut self, project: &str, path: &str, kind: AssetKind) -> Result<AssetInfo> {
        self.asset_import_into(project, path, kind, false)
    }

    /// [`Workspace::asset_import`]; with `make_room`, a full project first gives up what was imported and never placed.
    pub fn asset_import_into(&mut self, project: &str, path: &str, kind: AssetKind, make_room: bool) -> Result<AssetInfo> {
        let mut conn = self.open_same(project)?;
        // No file is meant: one would end in .otf or .ttf.
        if let (AssetKind::Font, Some((name, bytes))) = (&kind, crate::captions::bundled_named(path)) {
            return store::import_asset(&mut conn, &name, kind, bytes, make_room);
        }
        let extension = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let allowed: &[&str] = match kind {
            AssetKind::Image => &["png"],
            AssetKind::Font => &["otf", "ttf"],
            AssetKind::Svg => &["svg"],
            AssetKind::Model => &["glb"],
        };
        if !allowed.contains(&extension.as_str()) {
            let bundled = match kind {
                AssetKind::Font => format!(". {}", crate::captions::BUNDLED),
                _ if crate::still::EXTENSIONS.contains(&extension.as_str()) => ". A picture to put over video, or to show for a while, is a clip: media_import, then add_clip".to_string(),
                _ => String::new(),
            };
            return Err(Error::new(Code::InvalidRequest, format!("a {kind:?} asset must be one of {allowed:?}, and {path:?} is not{bundled}")));
        }
        let file = self.root.readable(path, &extension).map_err(|mut e| {
            if kind == AssetKind::Font && e.code == Code::NotFound {
                e.message = format!("{}. {}", e.message, crate::captions::BUNDLED);
            }
            e
        })?;
        let size = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
        if size > store::MAX_ASSET_BYTES {
            return Err(Error::new(Code::InvalidRequest, format!("{path:?} is {size} bytes; the limit for an embedded asset is {}", store::MAX_ASSET_BYTES)));
        }
        let bytes = std::fs::read(&file).map_err(|e| Error::new(Code::Io, format!("reading {path:?}: {e}")))?;
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        store::import_asset(&mut conn, &name, kind, &bytes, make_room)
    }

    /// Link a video or audio file by content hash and index it. The file
    /// stays where it is; the project records its hash, where it was seen and
    /// its frame times. Importing the same bytes from a new place relinks it.
    pub fn media_import(&mut self, project: &str, path: &str) -> Result<MediaInfo> {
        let mut conn = self.open_same(project)?;
        let target = self.import_target(path)?;
        if let Some(info) = Self::imported_unchanged(&self.imported_by_path(&conn)?, &target) {
            return Ok(info);
        }
        let read = read_import(&target);
        self.finish_import(&mut conn, &target, read)
    }

    /// What a project holds that lets an import of an unchanged file read
    /// nothing: by the path each media was imported from, its record and
    /// the size and modified time of its stamp. Read once per call, without
    /// any frame index.
    fn imported_by_path(&self, conn: &Connection) -> Result<HashMap<String, Vec<(MediaInfo, u64, i64)>>> {
        let stamps = store::media_stamps(conn)?;
        let mut out: HashMap<String, Vec<(MediaInfo, u64, i64)>> = HashMap::new();
        for mut info in store::media_infos(conn)? {
            self.place(conn, &mut info);
            if let Some(stamp) = stamps.get(&info.hash) {
                let (size, modified) = (stamp.size, stamp.modified_ns);
                out.entry(info.path.clone()).or_default().push((info, size, modified));
            }
        }
        Ok(out)
    }

    /// The media this project already holds for the file, when it was
    /// imported from the same path and the file still has the size and
    /// modified time its stamp records (decision 0044): importing it again
    /// then reads nothing. Several media may have been imported from one
    /// path as its content changed; the one whose stamp matches is the one.
    /// A file `media_verify` found changed has no stamp, so it is read again,
    /// and so is a video that was never asked whether it has transparency.
    fn imported_unchanged(known: &HashMap<String, Vec<(MediaInfo, u64, i64)>>, target: &ImportTarget) -> Option<MediaInfo> {
        let (size, modified) = target.stamp;
        known.get(&target.relative)?.iter().find(|(info, s, m)| *s == size && *m == nanos(modified) && !store::unasked(info)).map(|(info, _, _)| info.clone())
    }

    /// Import many files at once, reading up to [`import_jobs`] of them side
    /// by side. Each path is imported or refused on its own, and the reply
    /// lists every path in the order given. Nothing is stored until every
    /// file has been read, so a cancel keeps nothing; it takes effect once
    /// the files being read are done, and no new one is started.
    pub fn media_import_many(&mut self, project: &str, paths: &[String]) -> Result<MediaImports> {
        if paths.is_empty() || paths.len() > MAX_IMPORT_BATCH {
            return Err(Error::new(Code::InvalidRequest, format!("paths must list 1 to {MAX_IMPORT_BATCH} files")));
        }
        let mut conn = self.open_same(project)?;
        let targets: Vec<Result<ImportTarget>> = paths.iter().map(|p| self.import_target(p)).collect();
        let known = self.imported_by_path(&conn)?;
        let unchanged: Vec<Option<MediaInfo>> = targets.iter().map(|t| t.as_ref().ok().and_then(|t| Self::imported_unchanged(&known, t))).collect();
        let todo: Vec<usize> = (0..targets.len()).filter(|i| targets[*i].is_ok() && unchanged[*i].is_none()).collect();
        let jobs = import_jobs().min(todo.len()).max(1);
        let mut reads: Vec<Option<ImportRead>> = (0..targets.len()).map(|_| None).collect();
        let job = self.job.clone();
        job.progress(0.0, "reading media");
        let stop = AtomicBool::new(false);
        let next = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|scope| {
            let (send, receive) = std::sync::mpsc::channel();
            for _ in 0..jobs {
                let (send, targets, todo, stop, next) = (send.clone(), &targets, &todo, &stop, &next);
                scope.spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        let Some(&i) = todo.get(next.fetch_add(1, Ordering::Relaxed)) else { break };
                        let Ok(target) = &targets[i] else { continue };
                        if send.send((i, read_import(target))).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(send);
            let mut done = 0;
            for (i, read) in receive {
                reads[i] = Some(read);
                done += 1;
                if job.is_cancelled() {
                    stop.store(true, Ordering::Relaxed);
                }
                job.progress(done as f64 / todo.len().max(1) as f64, "reading media");
            }
        });
        job.check()?;
        let mut out = Vec::with_capacity(paths.len());
        for (((path, target), read), unchanged) in paths.iter().zip(targets).zip(reads).zip(unchanged) {
            let outcome = target.and_then(|target| {
                if let Some(info) = unchanged {
                    return Ok(info);
                }
                let read = read.ok_or_else(|| Error::new(Code::Media, format!("{path:?} was not read")))?;
                self.finish_import(&mut conn, &target, read)
            });
            out.push(match outcome {
                Ok(info) => MediaImport { path: path.clone(), media: Some(info), error: None },
                Err(e) => MediaImport { path: path.clone(), media: None, error: Some(e) },
            });
        }
        let imported = out.iter().filter(|r| r.media.is_some()).count();
        Ok(MediaImports { imported, failed: out.len() - imported, jobs: jobs as u32, results: out })
    }

    /// What importing `path` needs before the file is read: checked here,
    /// on the workspace, so the reading can run on another thread.
    fn import_target(&self, path: &str) -> Result<ImportTarget> {
        let extension = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        if !media::EXTENSIONS.contains(&extension.as_str()) {
            return Err(Error::new(Code::InvalidRequest, format!("media must be one of {:?}", media::EXTENSIONS)));
        }
        let file = self.root.readable(path, &extension)?;
        Ok(ImportTarget {
            path: path.to_string(),
            relative: self.root.short(&file),
            name: file.file_name().unwrap().to_string_lossy().into_owned(),
            bytes: std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0),
            known: self.known_hash(&file)?,
            stamp: Self::size_and_time(&file)?,
            file,
        })
    }

    /// Store what [`read_import`] found: the hash, the media and its stamp.
    fn finish_import(&mut self, conn: &mut Connection, target: &ImportTarget, read: ImportRead) -> Result<MediaInfo> {
        let file = &target.file;
        // A file rewritten after it was looked at may pair a hash of one
        // content with the index of another: refuse it rather than store that.
        if Self::size_and_time(file).ok() != Some(target.stamp) {
            return Err(Error::new(Code::Media, format!("{:?} changed while it was being imported; import it again once it is written", target.path)));
        }
        let hash = match (&target.known, read.hashed) {
            (Some(hash), _) => hash.clone(),
            (None, Some(hashed)) => self.hashed_now(file, target.stamp, hashed)?,
            (None, None) => return Err(Error::new(Code::Io, format!("hashing {:?} failed", target.path))),
        };
        let (mut info, index) = read.probed?;
        info.hash = hash;
        store::tell_of_older_clips(conn, &mut info)?;
        // A file beside the project is stored from the project's folder, so
        // that the two are found wherever they are and whatever the root is.
        let from_root = info.path.clone();
        if let Some(stored) = conn.path().and_then(|p| Path::new(p).parent()).and_then(|folder| from_beside(folder, file)) {
            info.path = stored;
        }
        store::import_media(conn, &info, &index)?;
        info.path = from_root;
        // What the file looked like when it was read, so a later process need
        // not read it all; it is unchanged since, as checked above.
        let (size, modified) = target.stamp;
        if let Ok(sample) = media::sampled_fingerprint(file, size) {
            store::set_media_stamp(conn, &info.hash, &store::Stamp { size, modified_ns: nanos(modified), sample })?;
        }
        Ok(info)
    }

    /// Bytes and source frames kept in memory for previews. For tests.
    #[doc(hidden)]
    pub fn source_frames_held(&self) -> (usize, usize) {
        self.sources.held()
    }

    /// Make every source frame kept in memory wrong, to see what notices. For tests.
    #[doc(hidden)]
    pub fn spoil_source_frames(&mut self) {
        self.sources.spoil();
    }

    /// How many decoders are waiting for a request that follows on. For tests.
    #[doc(hidden)]
    pub fn kept_decoders(&self) -> usize {
        self.warm.len().0
    }

    /// How many play runs started from a seek this workspace holds. For tests.
    #[doc(hidden)]
    pub fn play_runs(&self) -> usize {
        self.runs.len()
    }

    /// Start a player's sound from a seek from `seconds` into a source
    /// rather than the default. For tests that need a seek near the start.
    #[doc(hidden)]
    pub fn set_seek_depth(&mut self, seconds: i64) {
        self.seek_depth = seconds;
    }

    /// How many sound decoders this workspace has started, rather than read
    /// on from one already going. For tests.
    #[doc(hidden)]
    pub fn sound_decoders_started(&self) -> u64 {
        self.sound_starts
    }

    /// How many picture decoders were started, those that several clips shared among them. For tests.
    #[doc(hidden)]
    pub fn frame_decoders_started(&self) -> u64 {
        self.frame_starts
    }

    /// How many of those gave their frames as they are, for the card to make the colours. For tests.
    #[doc(hidden)]
    pub fn planes_decoders_started(&self) -> u64 {
        self.planes_starts
    }

    /// How many of those went over to RGB8 on their way. For tests.
    #[doc(hidden)]
    pub fn planes_decoders_refused(&self) -> u64 {
        self.forms.refused()
    }

    /// Start the GPU now on another thread, so the first frame that needs it
    /// does not wait the few hundred milliseconds it takes. A server calls
    /// this as it starts; whatever needs the GPU first waits for it there.
    /// `TOMADA_GPU_EARLY=0` turns this off, so the GPU starts only when a
    /// frame is first drawn.
    pub fn start_gpu_early(&mut self) {
        if std::env::var_os("TOMADA_GPU_EARLY").is_some_and(|v| v == "0") {
            return;
        }
        if self.renderer.is_none() && self.gpu_starting.is_none() {
            self.gpu_starting = std::thread::Builder::new().name("tomada-gpu".into()).spawn(Renderer::new).ok();
        }
    }

    /// Whether this workspace has started a GPU. For tests.
    ///
    /// A GPU started early is waited for when the workspace is dropped: a
    /// process that ends while a driver is part-way through starting can crash.
    #[doc(hidden)]
    pub fn gpu_started(&self) -> bool {
        self.renderer.is_some() || self.gpu_starting.is_some()
    }

    /// How many PNGs were written from the memo of the last one, and how many
    /// times the decoder was asked who it is. For tests.
    #[doc(hidden)]
    pub fn output_counters(&self) -> (u64, u64) {
        (self.png_memo_hits, self.decoder_asks)
    }

    /// How many media files this workspace has read whole to hash. For tests.
    #[doc(hidden)]
    pub fn media_full_hashes(&self) -> u64 {
        self.full_hashes
    }

    /// How many times this workspace sampled a media file's fingerprint
    /// because its modified time had moved. For tests.
    #[doc(hidden)]
    pub fn media_fingerprints(&self) -> u64 {
        self.fingerprints
    }

    /// How many sound decoders are waiting for a request that reads on. For tests.
    #[doc(hidden)]
    pub fn kept_sound_decoders(&self) -> usize {
        self.warm.len().1
    }

    fn hash_of(&mut self, file: &Path) -> Result<String> {
        match self.known_hash(file)? {
            Some(hash) => Ok(hash),
            None => {
                let stamp = Self::size_and_time(file)?;
                let hashed = file_sha256_until(file, || self.job.is_cancelled());
                self.job.check()?;
                self.hashed_now(file, stamp, hashed)
            }
        }
    }

    /// The hash of a file already read whole by this workspace, while its
    /// size and modified time are unchanged.
    fn known_hash(&self, file: &Path) -> Result<Option<String>> {
        let stamp = Self::size_and_time(file)?;
        Ok(self.hashed.get(file).filter(|(len, modified, _)| (*len, *modified) == stamp).map(|(_, _, hash)| hash.clone()))
    }

    fn size_and_time(file: &Path) -> Result<(u64, SystemTime)> {
        let io = |e: std::io::Error| Error::new(Code::Io, format!("reading {}: {e}", file.display()));
        let meta = std::fs::metadata(file).map_err(io)?;
        Ok((meta.len(), meta.modified().map_err(io)?))
    }

    /// Remember a hash just read whole, under the size and modified time
    /// the file had before it was read.
    fn hashed_now(&mut self, file: &Path, stamp: (u64, SystemTime), hashed: std::io::Result<String>) -> Result<String> {
        self.full_hashes += 1;
        let hash = hashed.map_err(|e| Error::new(Code::Io, format!("reading {}: {e}", file.display())))?;
        self.hashed.insert(file.to_path_buf(), (stamp.0, stamp.1, hash.clone()));
        Ok(hash)
    }

    /// Read the whole of each media file, or of those named, and check it
    /// is the content imported. A file that is records a fresh stamp, so
    /// later uses check it quickly again.
    pub fn media_verify(&mut self, project: &str, only: Option<&[String]>) -> Result<MediaVerified> {
        let conn = self.open(project)?;
        let library = self.library(&conn)?;
        let mut hashes: Vec<&String> = match only {
            Some(only) => {
                for hash in only {
                    if !library.contains_key(hash) {
                        return Err(Error::new(Code::NotFound, format!("media {hash} is not imported in this project")));
                    }
                    if crate::sounds::file::made(&library[hash].info) {
                        return Err(Error::new(Code::InvalidRequest, format!("media {hash} is the sound {:?} made by set_sound: it has no file that could change", library[hash].info.name)));
                    }
                }
                only.iter().collect()
            }
            // A sound that was made has no file to look at.
            None => library.iter().filter(|(_, m)| !crate::sounds::file::made(&m.info)).map(|(hash, _)| hash).collect(),
        };
        hashes.sort();
        hashes.dedup();
        let mut out = Vec::new();
        for hash in hashes {
            self.job.check()?;
            let info = &library[hash].info;
            let mut check = MediaCheck { hash: hash.clone(), name: info.name.clone(), path: info.path.clone(), status: MediaCheckStatus::Missing, found_sha256: None };
            if let Ok(file) = self.media_file(info) {
                let io = |e: std::io::Error| Error::new(Code::Io, format!("reading {}: {e}", file.display()));
                let meta = std::fs::metadata(&file).map_err(io)?;
                self.full_hashes += 1;
                let found = file_sha256(&file).map_err(io)?;
                if found == *hash {
                    check.status = MediaCheckStatus::Ok;
                    let (size, modified) = (meta.len(), meta.modified().map_err(io)?);
                    let stamp = store::Stamp { size, modified_ns: nanos(modified), sample: media::sampled_fingerprint(&file, size).map_err(io)? };
                    store::set_media_stamp(&conn, hash, &stamp)?;
                    self.stamps.1.insert(hash.clone(), stamp);
                    self.hashed.insert(file, (size, modified, found));
                } else {
                    // Proven different: no stamp may pass it again, so its next use is refused.
                    store::clear_media_stamp(&conn, hash)?;
                    self.stamps.1.remove(hash);
                    self.hashed.remove(&file);
                    self.sources.clear();
                    check.status = MediaCheckStatus::Changed;
                    check.found_sha256 = Some(found);
                }
            }
            out.push(check);
        }
        Ok(MediaVerified { media: out })
    }

    /// The media a request names: its SHA-256, or its file name when
    /// exactly one media of the project has that name.
    fn media_named(library: &Library, media: &str) -> Result<MediaInfo> {
        if let Some(found) = library.get(media) {
            return Ok(found.info.clone());
        }
        let named: Vec<&MediaInfo> = library.values().map(|m| &m.info).filter(|m| m.name == media).collect();
        match named[..] {
            [one] => Ok(one.clone()),
            [] => Err(Error::new(Code::NotFound, format!("no media {media:?} in this project: give the SHA-256 media_import returned, or the file name; project_status lists the media"))),
            _ => Err(Error::new(Code::InvalidRequest, format!("{} media are named {media:?}; give the SHA-256 of the one you mean: {}", named.len(), named.iter().map(|m| m.hash.as_str()).collect::<Vec<_>>().join(", ")))),
        }
    }

    /// Names a media file's peaks: its content and the decoder that reads it.
    fn peaks_key(hash: &str, decoder: &str) -> Key {
        let mut h = Sha256::new();
        field(&mut h, "tomada peaks", &[peaks::VERSION]);
        field(&mut h, "decoder", decoder.as_bytes());
        field(&mut h, "media", hash.as_bytes());
        h.finalize().into()
    }

    /// The peak levels of a media file's whole sound, and whether they were
    /// already made. Kept in the cache by the file's content and the
    /// decoder, so a second call reads them; made by one decode of the whole
    /// sound otherwise, after the file is checked against its stamp
    /// (decision 0044). The decode follows the job: it reports progress and
    /// stops when cancelled.
    ///
    /// Of a sound that is made and goes on without end, they reach to `until_s`, and to half a minute at least.
    fn peaks_of(&mut self, info: &MediaInfo, audio: &AudioInfo, until_s: Option<f64>) -> Result<(Arc<Vec<i16>>, bool)> {
        self.may_read(info)?;
        let key = Self::peaks_key(&info.hash, &self.decoder_noted()?);
        if let Some((_, bins)) = self.peaks_memo.as_ref().filter(|(k, _)| *k == key) {
            return Ok((bins.clone(), true));
        }
        if let Some(bins) = self.cache.as_mut().and_then(|c| c.get_peaks(&key)) {
            let bins = Arc::new(bins);
            self.peaks_memo = Some((key, bins.clone()));
            return Ok((bins, true));
        }
        if let Some((_, plan)) = crate::sounds::file::known(&info.hash) {
            let rate = audio.sample_rate as i64;
            let wanted = until_s.map_or(0, |s| (s.clamp(0.0, 86_400.0) * rate as f64).ceil() as i64);
            let count = plan.length().max(30 * rate).max(wanted).min(audio.samples as i64);
            let mut binner = peaks::Binner::new(audio.sample_rate, audio.channels, peaks::bin_count(count as u64, audio.sample_rate));
            for at in (0..count).step_by(BLOCK) {
                self.job.check()?;
                binner.feed(&plan.run(at, (at + BLOCK as i64).min(count)));
            }
            return Ok((Arc::new(binner.finish()), false));
        }
        let file = self.locate(info)?;
        // About to decode: the decoder names itself, not a note of it.
        let key = Self::peaks_key(&info.hash, &self.decoder_id()?);
        let job = self.job.clone();
        let total = audio.samples.max(1) as f64;
        let mut binner = peaks::Binner::new(audio.sample_rate, audio.channels, peaks::bin_count(audio.samples, audio.sample_rate));
        job.check()?;
        job.progress(0.0, "reading sound");
        media::stream_audio(&file, audio.channels, |pcm| {
            job.check()?;
            binner.feed(pcm);
            job.progress(binner.samples() as f64 / total, "reading sound");
            Ok(())
        })?;
        let bins = Arc::new(binner.finish());
        if let Some(cache) = self.cache.as_mut() {
            cache.put_peaks(&key, &bins);
        }
        self.peaks_memo = Some((key, bins.clone()));
        Ok((bins, false))
    }

    /// The bins `start_s .. end_s` covers, of `total`: from the bin that
    /// holds the start to the one that holds the last instant before the end.
    fn peak_range(total: usize, start_s: Option<f64>, end_s: Option<f64>) -> Result<(usize, usize)> {
        let bad = |m: String| Err(Error::new(Code::InvalidRequest, m));
        let per = peaks::BINS_PER_SECOND as f64;
        let length = total as f64 / per;
        let (start, end) = (start_s.unwrap_or(0.0), end_s.unwrap_or(length));
        if !start.is_finite() || !end.is_finite() || start < 0.0 {
            return bad("start_s and end_s are seconds from the start of the sound: numbers, start_s at least 0".into());
        }
        if end <= start {
            return bad(format!("end_s ({end}) must be after start_s ({start})"));
        }
        // A thousandth of a bin of slack, so 0.3 s is bin 300 and not 301 after rounding.
        let first = (start * per + 1e-6).floor() as usize;
        if first >= total {
            return bad(format!("start_s {start} is at or after the end of the sound, which lasts {length} s"));
        }
        let end = ((end * per - 1e-6).ceil().max(0.0) as usize).clamp(first + 1, total);
        Ok((first, end))
    }

    /// A media file's sound as peak levels: mixed to mono at its own rate,
    /// one per millisecond, each the largest absolute sample in it, from 0
    /// to 32767. `columns` makes fewer, each the largest of an even share of
    /// the range. A file without sound is an answer that says so, not an
    /// error. Reads only.
    pub fn media_peaks(&mut self, project: &str, media: &str, start_s: Option<f64>, end_s: Option<f64>, columns: Option<u32>, format: Option<PeaksFormat>) -> Result<MediaPeaks> {
        if columns == Some(0) {
            return Err(Error::new(Code::InvalidRequest, "columns must be 1 or more"));
        }
        let format = format.unwrap_or(PeaksFormat::Base64);
        let conn = self.open(project)?;
        let library = self.library(&conn)?;
        drop(conn);
        let info = Self::media_named(&library, media)?;
        let mut out = MediaPeaks {
            media: info.hash.clone(),
            name: info.name.clone(),
            has_audio: false,
            note: None,
            sample_rate: None,
            channels: None,
            source_start: None,
            duration_s: 0.0,
            start_s: 0.0,
            end_s: 0.0,
            bins_per_second: peaks::BINS_PER_SECOND as u32,
            count: 0,
            seconds_per_value: 1.0 / peaks::BINS_PER_SECOND as f64,
            cached: false,
            peaks: None,
            values: None,
        };
        let Some(audio) = info.audio.clone() else {
            out.note = Some(format!("{} has no sound, only picture, so it has no levels to show", info.name));
            return Ok(out);
        };
        // Refuse an array too long to read before decoding anything.
        let (first, end) = Self::peak_range(peaks::bin_count(audio.samples, audio.sample_rate), start_s, end_s)?;
        let too_many = |n: usize| (format == PeaksFormat::Array && n > PEAKS_ARRAY_MAX).then(|| Error::new(Code::InvalidRequest, format!("that range is {n} values, and format array returns at most {PEAKS_ARRAY_MAX}: pass columns, such as 200, or use format base64")));
        if let Some(e) = too_many(columns.map_or(end - first, |c| (c as usize).min(end - first))) {
            return Err(e);
        }
        let (bins, cached) = self.peaks_of(&info, &audio, end_s.or(start_s.map(|s| s + 30.0)))?;
        // The decode may count a few samples more or fewer than the import did.
        let (first, end) = Self::peak_range(bins.len(), start_s, end_s)?;
        let values = peaks::downsample(&bins[first..end], columns.map_or(0, |c| c as usize));
        if let Some(e) = too_many(values.len()) {
            return Err(e);
        }
        let per = peaks::BINS_PER_SECOND as f64;
        out.has_audio = true;
        out.sample_rate = Some(audio.sample_rate);
        out.channels = Some(audio.channels);
        out.source_start = Some(audio.start);
        out.duration_s = audio.samples as f64 / audio.sample_rate as f64;
        out.start_s = first as f64 / per;
        out.end_s = end as f64 / per;
        out.count = values.len();
        out.seconds_per_value = (end - first) as f64 / per / values.len().max(1) as f64;
        out.cached = cached;
        match format {
            PeaksFormat::Base64 => out.peaks = Some(audio::base64(&values.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>())),
            PeaksFormat::Array => out.values = Some(values),
        }
        Ok(out)
    }

    /// The quiet stretches of a media file's sound: runs of milliseconds
    /// whose peak is at or under `threshold_db` dBFS (default -40), at least
    /// `min_duration_s` long (default 0.3), from the same peaks as
    /// [`Workspace::media_peaks`]. Reads only.
    pub fn media_silences(&mut self, project: &str, media: &str, start_s: Option<f64>, end_s: Option<f64>, threshold_db: Option<f64>, min_duration_s: Option<f64>) -> Result<MediaSilences> {
        let threshold_db = threshold_db.unwrap_or(-40.0);
        let min_duration_s = min_duration_s.unwrap_or(0.3);
        if !threshold_db.is_finite() || !(-120.0..=0.0).contains(&threshold_db) {
            return Err(Error::new(Code::InvalidRequest, "threshold_db must be between -120 and 0 (dBFS)"));
        }
        if !min_duration_s.is_finite() || !(0.001..=3600.0).contains(&min_duration_s) {
            return Err(Error::new(Code::InvalidRequest, "min_duration_s must be between 0.001 and 3600 seconds"));
        }
        let conn = self.open(project)?;
        let library = self.library(&conn)?;
        drop(conn);
        let info = Self::media_named(&library, media)?;
        let mut out = MediaSilences {
            media: info.hash.clone(),
            name: info.name.clone(),
            has_audio: false,
            summary: format!("{} has no sound, only picture, so it has no quiet stretches to find", info.name),
            source_start: None,
            duration_s: 0.0,
            start_s: 0.0,
            end_s: 0.0,
            threshold_db,
            min_duration_s,
            count: 0,
            total_s: 0.0,
            longest_s: 0.0,
            silences: Vec::new(),
            cached: false,
        };
        let Some(audio) = info.audio.clone() else { return Ok(out) };
        Self::peak_range(peaks::bin_count(audio.samples, audio.sample_rate), start_s, end_s)?;
        let (bins, cached) = self.peaks_of(&info, &audio, end_s.or(start_s.map(|s| s + 30.0)))?;
        let (first, end) = Self::peak_range(bins.len(), start_s, end_s)?;
        let per = peaks::BINS_PER_SECOND as f64;
        let min_bins = ((min_duration_s * per - 1e-6).ceil() as usize).max(1);
        let runs = peaks::silences(&bins[first..end], peaks::silent_level(threshold_db), min_bins);
        out.silences = runs.iter().map(|(a, b)| Silence { start_s: (first + a) as f64 / per, end_s: (first + b) as f64 / per }).collect();
        let longest = runs.iter().max_by_key(|(a, b)| (b - a, std::cmp::Reverse(*a))).copied();
        out.has_audio = true;
        out.source_start = Some(audio.start);
        out.duration_s = audio.samples as f64 / audio.sample_rate as f64;
        out.start_s = first as f64 / per;
        out.end_s = end as f64 / per;
        out.count = runs.len();
        out.total_s = runs.iter().map(|(a, b)| b - a).sum::<usize>() as f64 / per;
        out.longest_s = longest.map_or(0.0, |(a, b)| (b - a) as f64 / per);
        out.cached = cached;
        let under = format!("of {min_duration_s} s or more at or under {threshold_db} dBFS");
        out.summary = match (runs.len(), longest) {
            (_, None) => format!("No quiet stretch {under} between {} s and {} s", out.start_s, out.end_s),
            (n, Some((a, _))) => format!(
                "{n} quiet stretch{} {under} between {} s and {} s, {} s in all; the longest is {} s, from {} s",
                if n == 1 { "" } else { "es" },
                out.start_s,
                out.end_s,
                out.total_s,
                out.longest_s,
                (first + a) as f64 / per
            ),
        };
        Ok(out)
    }

    /// A path stored as `./…` starts at the project's own folder, so that a
    /// project and its media can move together (see
    /// [`Workspace::project_export`]). Everything past this point takes a
    /// path from the root, or in full, as an import gives it.
    fn place(&self, conn: &Connection, info: &mut MediaInfo) {
        self.place_from(conn.path().map(Path::new), info);
    }

    /// [`Workspace::place`], for a project whose file is `project`.
    fn place_from(&self, project: Option<&Path>, info: &mut MediaInfo) {
        placed(self.root.path(), project.and_then(Path::parent), &mut info.path);
    }

    /// Refuse media whose file this workspace may not read any more, before
    /// anything kept of it is used. One that is allowed and gone passes: what
    /// was decoded of it is still its sound.
    fn may_read(&self, info: &MediaInfo) -> Result<()> {
        if crate::sounds::file::made(info) {
            return Ok(());
        }
        if info.path.starts_with("./") {
            // It leads out of the project's folder: the same refusal as for reading it.
            return self.media_file(info).map(|_| ());
        }
        if self.root.may_read(&info.path) {
            return Ok(());
        }
        Err(Error::new(Code::NotFound, format!("media {:?} (sha256 {}) is at {:?}, which this engine may not read: it is outside its folders and not among the files allowed by themselves", info.name, info.hash, info.path)))
    }

    /// The file at a media record's path, inside the roots once links are
    /// followed. A path still written `./…` is one [`Workspace::place`]
    /// would not take.
    fn media_file(&self, info: &MediaInfo) -> Result<PathBuf> {
        self.media_file_in(info, &mut HashMap::new()).map(|(file, _)| file)
    }

    /// [`Workspace::media_file`] for many at one time; see [`Root::existing_in`].
    fn media_file_in(&self, info: &MediaInfo, folders: &mut HashMap<PathBuf, PathBuf>) -> Result<(PathBuf, std::fs::Metadata)> {
        if info.path.starts_with("./") {
            return Err(Error::new(Code::UnsafePath, format!("media {:?} (sha256 {}) has the path {:?}, which leads out of the project's folder; import the file from where it is with media_import", info.name, info.hash, info.path)));
        }
        let extension = Path::new(&info.path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        self.root.readable_in(&info.path, &extension, folders)
    }

    /// A project's media, with their stamps ready for [`Workspace::locate`].
    fn library(&mut self, conn: &Connection) -> Result<Library> {
        self.library_of(conn, conn.path().filter(|p| !p.is_empty()).map(PathBuf::from))
    }

    /// [`Workspace::library`] of the project whose file is `project`. A copy in memory does not know it, and without it
    /// no footage beside the project is found.
    fn library_of(&mut self, conn: &Connection, project: Option<PathBuf>) -> Result<Library> {
        let mut library = store::media_library(conn)?;
        library.values_mut().filter(|m| m.info.path.starts_with("./")).for_each(|m| self.place_from(project.as_deref(), &mut Arc::make_mut(m).info));
        self.stamps = (project, store::media_stamps(conn)?);
        // And the sounds that are made, which have no file.
        for media in store::effects::all_made(conn)? {
            let made = match crate::sounds::file::known(&media) {
                Some((made, _)) => made,
                None => {
                    let Some((sound, params)) = store::effects::made(conn, &media)? else { continue };
                    crate::sounds::file::learn(&sound, &params)?
                }
            };
            library.insert(media, made);
        }
        Ok(library)
    }

    /// Record a checked file's stamp in the project its library came from.
    /// A project that cannot be written to is checked again next time.
    fn keep_stamp(&mut self, hash: &str, stamp: store::Stamp) {
        if let Some(project) = &self.stamps.0 {
            if let Ok(conn) = store::open(project) {
                let _ = store::set_media_stamp(&conn, hash, &stamp);
            }
        }
        self.stamps.1.insert(hash.to_string(), stamp);
    }

    /// The file behind a media record, checked against what was imported. A
    /// missing or changed file is an error naming the exact media needed;
    /// nothing else is ever used in its place. A file whose size and modified
    /// time match its stamp is taken as it is; if only the time moved, a
    /// sampled fingerprint decides; without a stamp the whole file is hashed
    /// once and a stamp recorded (decision 0044).
    fn locate(&mut self, media: &MediaInfo) -> Result<PathBuf> {
        self.locate_in(media, &mut HashMap::new())
    }

    /// [`Workspace::locate`] for many at one time; see [`Root::existing_in`].
    fn locate_in(&mut self, media: &MediaInfo, folders: &mut HashMap<PathBuf, PathBuf>) -> Result<PathBuf> {
        let wanted = format!("media {:?} (sha256 {})", media.name, media.hash);
        let (file, meta) = self
            .media_file_in(media, folders)
            .map_err(|e| if media.path.starts_with("./") || self.root.unplaced(&media.path) { Error::new(e.code, format!("{wanted}: {}", e.message)) } else { Error::new(Code::NotFound, format!("{wanted} is not at {:?}; restore the file, or import it from where it is now with media_import", media.path)) })?;
        let changed = |how: String| Error::new(Code::NotFound, format!("the file at {:?} has changed since it was imported ({how}); {wanted} is needed and a different file is never used in its place", media.path));
        let io = |e: std::io::Error| Error::new(Code::Io, format!("reading {}: {e}", file.display()));
        let (size, modified) = (meta.len(), meta.modified().map_err(io)?);
        if let Some((len, time, hash)) = self.hashed.get(&file) {
            if (*len, *time) == (size, modified) && *hash == media.hash {
                return Ok(file);
            }
        }
        let modified_ns = nanos(modified);
        if let Some(stamp) = self.stamps.1.get(&media.hash).cloned() {
            if stamp.size != size {
                return Err(changed(format!("{size} bytes, not {}", stamp.size)));
            }
            if stamp.modified_ns != modified_ns {
                self.fingerprints += 1;
                if media::sampled_fingerprint(&file, size).map_err(io)? != stamp.sample {
                    return Err(changed("its sampled content differs".into()));
                }
                self.keep_stamp(&media.hash, store::Stamp { modified_ns, ..stamp });
            }
        } else {
            let found = self.hash_of(&file)?;
            if found != media.hash {
                return Err(changed(format!("sha256 is now {found}")));
            }
            let sample = media::sampled_fingerprint(&file, size).map_err(io)?;
            self.keep_stamp(&media.hash, store::Stamp { size, modified_ns, sample });
        }
        self.hashed.insert(file.clone(), (size, modified, media.hash.clone()));
        Ok(file)
    }

    /// Edit `main`.
    pub fn edit_apply(&mut self, project: &str, expected_revision: i64, ops: &[Op], batch_id: Option<&str>, label: Option<&str>) -> Result<Commit> {
        self.edit_apply_on(project, store::MAIN, expected_revision, ops, batch_id, label)
    }

    /// Commit a batch at the tip of a branch. `expected_revision` must be that tip.
    pub fn edit_apply_on(&mut self, project: &str, branch: &str, expected_revision: i64, ops: &[Op], batch_id: Option<&str>, label: Option<&str>) -> Result<Commit> {
        let (author, request) = self.by();
        let sequence = self.sequence.clone();
        let measured = self.followed(project, branch, sequence.as_deref(), expected_revision, ops, batch_id)?;
        Ok(self.committing(project, |conn| store::commit_seen(conn, branch, sequence.as_deref(), expected_revision, ops, measured.as_ref(), batch_id, label, store::By { author: author.as_deref(), request: request.as_deref() }), |c| c.0.revision)?.0)
    }

    /// Run a commit with the watch list held, and mark what it made as this
    /// workspace's own before any watch can see it.
    fn committing<T>(&mut self, project: &str, commit: impl FnOnce(&mut Connection) -> Result<T>, revision: impl Fn(&T) -> i64) -> Result<T> {
        let path = self.root.existing(project, "toma")?;
        let mut conn = store::open(&path)?;
        let watches = self.watches.clone();
        let mut list = watches.lock();
        list.same_film(&path, &conn)?;
        let done = commit(&mut conn)?;
        if list.own(&path, revision(&done)) {
            drop(list);
            watches.wake();
        }
        Ok(done)
    }

    /// Record the revisions this workspace commits as made by `author`, such
    /// as the name of the MCP client. `None` records none. It is kept beside
    /// the history and changes no state or hash.
    pub fn set_author(&mut self, author: Option<&str>) {
        self.author = author.map(str::to_string);
        if let Some(t) = &mut self.telemetry {
            t.called_by(author);
        }
    }

    /// Record the revisions that follow as made for `request`, whatever the
    /// caller names it, so that an undo can take back all of one. `None`: the
    /// caller says nothing of it. Set [`Workspace::set_author`] before.
    pub fn set_request(&mut self, request: Option<&str>) {
        self.request = request.and_then(|r| store::request_mark(self.author.as_deref().map(str::trim), r));
    }

    /// Edit, undo, read, draw and mix a scene of the film alone, by its id, as
    /// if it were the project: its own clock, layers and tracks, in the size and
    /// rates of the film. `None`: the film. Such an edit goes on whatever was
    /// done elsewhere since the revision it expects.
    pub fn set_sequence(&mut self, sequence: Option<&str>) {
        if self.sequence.as_deref() != sequence {
            // Known by the revision or the state of the film alone, which are the same.
            (self.scene_ahead, self.scenes_counted, self.live_seen, self.laid_all) = (None, None, None, None);
        }
        self.sequence = sequence.map(str::to_string);
    }

    /// What the calls are for at a revision: the film, or the scene that is set.
    fn film(&self, conn: &Connection, revision: Option<i64>) -> Result<(i64, State, String)> {
        let (revision, state, hash) = store::replay(conn, revision)?;
        Ok(match &self.sequence {
            Some(id) => (revision, crate::sequence::inside(&state, id)?, hash),
            None => (revision, state, hash),
        })
    }

    fn by(&self) -> (Option<String>, Option<String>) {
        (self.author.clone(), self.request.clone())
    }

    /// Run the calls that follow under `job`, which another thread can
    /// cancel and which is told how far each render has got: `render_range`,
    /// `render_audio`, and every other call that mixes sound or draws frames.
    /// Returns the job it replaces.
    pub fn set_job(&mut self, job: Job) -> Job {
        std::mem::replace(&mut self.job, job)
    }

    /// Watch a branch of a project for commits made by anyone, this
    /// workspace included. The server sends what [`Workspace::poll_watches`]
    /// finds as notifications; an SDK caller calls it itself.
    pub fn project_watch(&mut self, project: &str, branch: Option<&str>) -> Result<Watching> {
        self.watch(project, branch, false)
    }

    /// [`Workspace::project_watch`] that tells of every branch as well: see [`BranchNotice`].
    pub fn project_watch_branches(&mut self, project: &str, branch: Option<&str>) -> Result<Watching> {
        self.watch(project, branch, true)
    }

    fn watch(&mut self, project: &str, branch: Option<&str>, branches: bool) -> Result<Watching> {
        let path = self.root.existing(project, "toma")?;
        self.watches.add(project, &path, branch.unwrap_or(store::MAIN), branches, self.root.path())
    }

    pub fn project_unwatch(&mut self, project: &str) -> Result<Unwatched> {
        let path = self.root.existing(project, "toma")?;
        Ok(Unwatched { project: project.into(), was_watching: self.watches.remove(&path) })
    }

    /// Look at every watched project once. See [`Watches::poll`].
    pub fn poll_watches(&self) -> Vec<WatchEvent> {
        self.watches.poll()
    }

    /// The watch list, shared, for a thread that polls it.
    pub fn watches(&self) -> Watches {
        self.watches.clone()
    }

    /// What changed between two revisions, in either direction and across
    /// branches. A `from_revision` the file does not hold gives `reset`.
    pub fn timeline_diff(&mut self, project: &str, from_revision: i64, to_revision: i64) -> Result<TimelineDiff> {
        let conn = self.open(project)?;
        let read = store::HistoryRead::new(&conn)?;
        let (to, after, state_hash) = read.replay(Some(to_revision))?;
        let before = match read.replay(Some(from_revision)) {
            Ok((_, state, _)) => state,
            Err(e) if e.code == Code::NotFound => {
                return Ok(TimelineDiff { from: from_revision, to, state_hash, reset: true, clips: ClipChanges::default(), audio_tracks: AudioTrackChanges::default(), tracks: TrackTops::default(), sections: Vec::new(), sequences: Vec::new() });
            }
            Err(e) => return Err(e),
        };
        drop(read);
        Ok(diff(from_revision, to, state_hash, &before, &after))
    }

    pub fn edit_undo(&mut self, project: &str, expected_revision: i64) -> Result<Undo> {
        self.edit_undo_on(project, store::MAIN, expected_revision)
    }

    pub fn edit_undo_on(&mut self, project: &str, branch: &str, expected_revision: i64) -> Result<Undo> {
        self.edit_undo_from(project, branch, expected_revision, None)
    }

    /// Take back the edit `from` and all since, as one. See [`store::undo`].
    pub fn edit_undo_from(&mut self, project: &str, branch: &str, expected_revision: i64, from: Option<i64>) -> Result<Undo> {
        let ((author, request), sequence) = (self.by(), self.sequence.clone());
        self.committing(project, |conn| store::undo(conn, branch, sequence.as_deref(), expected_revision, from, store::By { author: author.as_deref(), request: request.as_deref() }), |u| u.revision)
    }

    /// Make everything as it was at revision `to`, as one new edit. See [`store::restore`].
    pub fn edit_restore(&mut self, project: &str, expected_revision: i64, to: i64, batch_id: Option<&str>) -> Result<Restored> {
        self.edit_restore_on(project, store::MAIN, expected_revision, to, batch_id)
    }

    pub fn edit_restore_on(&mut self, project: &str, branch: &str, expected_revision: i64, to: i64, batch_id: Option<&str>) -> Result<Restored> {
        if self.sequence.is_some() {
            return Err(Error::new(Code::InvalidRequest, "to makes the whole film as it was at a revision: leave out sequence. Without to, an undo with sequence takes back edits in that scene alone"));
        }
        let (author, request) = self.by();
        self.committing(project, |conn| store::restore(conn, branch, expected_revision, to, batch_id, store::By { author: author.as_deref(), request: request.as_deref() }), |r| r.revision)
    }

    /// Make again the edit the newest undo took back. See [`store::redo`].
    pub fn edit_redo(&mut self, project: &str, expected_revision: i64) -> Result<Redo> {
        self.edit_redo_on(project, store::MAIN, expected_revision)
    }

    pub fn edit_redo_on(&mut self, project: &str, branch: &str, expected_revision: i64) -> Result<Redo> {
        let ((author, request), sequence) = (self.by(), self.sequence.clone());
        self.committing(project, |conn| store::redo(conn, branch, sequence.as_deref(), expected_revision, store::By { author: author.as_deref(), request: request.as_deref() }), |r| r.revision)
    }

    /// Start a named version at any saved revision. Existing branches are untouched.
    pub fn branch_create(&mut self, project: &str, name: &str, revision: i64) -> Result<Branch> {
        self.branch_create_titled(project, name, revision, None)
    }

    /// [`Workspace::branch_create`] with the title a person reads.
    pub fn branch_create_titled(&mut self, project: &str, name: &str, revision: i64, title: Option<&str>) -> Result<Branch> {
        let author = self.author.clone();
        self.naming(project, name, |conn| store::branch_create(conn, name, revision, title, author.as_deref()))
    }

    /// Give a branch another title, or none. See [`store::branch_title`].
    pub fn branch_title(&mut self, project: &str, name: &str, title: Option<&str>) -> Result<Branch> {
        self.naming(project, name, |conn| store::branch_title(conn, name, title))
    }

    /// Make `main` as another branch is, as one new edit. See [`store::branch_to_main`].
    pub fn branch_to_main(&mut self, project: &str, name: &str, expected_revision: i64, batch_id: Option<&str>) -> Result<Restored> {
        let (author, request) = self.by();
        self.committing(project, |conn| store::branch_to_main(conn, name, expected_revision, batch_id, store::By { author: author.as_deref(), request: request.as_deref() }), |r| r.revision)
    }

    fn naming(&mut self, project: &str, name: &str, write: impl FnOnce(&mut Connection) -> Result<Branch>) -> Result<Branch> {
        let path = self.root.existing(project, "toma")?;
        let mut conn = store::open(&path)?;
        // As in `committing`: marked before any watch can see it.
        let watches = self.watches.clone();
        let mut list = watches.lock();
        list.same_film(&path, &conn)?;
        let branch = write(&mut conn)?;
        if list.made(&path, name) {
            drop(list);
            watches.wake();
        }
        Ok(branch)
    }

    pub fn branch_list(&mut self, project: &str) -> Result<Vec<Branch>> {
        store::branches(&self.open(project)?)
    }

    pub fn history_list(&mut self, project: &str) -> Result<Vec<Revision>> {
        store::revisions(&self.open(project)?)
    }

    /// A page of a branch's history, newest first, without the operations. See [`store::history_page`].
    pub fn history_page(&mut self, project: &str, branch: &str, before: Option<i64>, limit: u32) -> Result<HistoryPage> {
        store::history_page(&self.open(project)?, branch, before, limit)
    }

    /// Rebuild every revision on every branch from its stored operations and verify each hash.
    pub fn project_replay(&mut self, project: &str) -> Result<Replay> {
        let conn = self.open(project)?;
        let revisions_verified = store::verify(&conn)?;
        let (head_revision, state, state_hash) = store::replay(&conn, None)?;
        Ok(Replay { revisions_verified, head_revision, state_hash, state, branches: store::branches(&conn)? })
    }

    fn renderer(&mut self) -> Result<&mut Renderer> {
        if self.renderer.is_none() {
            stall::stage("starting the graphics card");
            let started = self.gpu_starting.take().map(|t| t.join().unwrap_or_else(|_| Err(Error::new(Code::Render, "starting the GPU failed"))));
            self.renderer = Some(match started {
                Some(Ok(renderer)) => renderer,
                // Started early and failed: try once more here, for the error of this call.
                _ => Renderer::new()?,
            });
        }
        Ok(self.renderer.as_mut().unwrap())
    }

    /// Draw one frame on the GPU. After any failure the renderer is let go,
    /// which gives back the memory it held; the next use starts a new one.
    fn launched(&mut self, width: u32, height: u32, background: Option<Image>, plates: &[Plate], groups: &[Group], scopes: &[Scope]) -> Result<Drawing> {
        let fault = match &mut self.gpu_fault {
            Some((0, GpuFault::NeverDone)) => Some(GpuFault::NeverDone),
            Some((0, _)) => self.gpu_fault.take().map(|(_, fault)| fault),
            Some((frames, _)) => {
                *frames -= 1;
                None
            }
            None => None,
        };
        // A viewer takes what is quick; a draft is a file to look at.
        let (view, shrinking) = (self.view, matches!(self.coarse, Some(Coarse::Draft(_) | Coarse::Sample(_))));
        // All of it is drawn as large as a passing picture is, not only what comes back from the card. In the viewer's
        // full size only where the canvas is larger than that ever is.
        let large = u64::from(width) * u64::from(height) > live::FULL_HD;
        let small = view.filter(|to| self.passing && (self.live_part < 1.0 || large) && *to != (width, height));
        let renderer = self.renderer()?;
        stall::stage("giving the frame to the graphics card");
        renderer.view = view;
        renderer.shrinking = shrinking;
        renderer.smaller = small.map(|to| Smaller::new((width, height), to));
        if let Some(fault) = fault {
            renderer.fail_next(fault);
        }
        match (renderer.smaller, small) {
            (Some(smaller), Some((width, height))) => smaller.with(plates, groups, scopes, |plates, groups, scopes| self.given_to_card(width, height, background, plates, groups, scopes)),
            _ => self.given_to_card(width, height, background, plates, groups, scopes),
        }
    }

    fn given_to_card(&mut self, width: u32, height: u32, background: Option<Image>, plates: &[Plate], groups: &[Group], scopes: &[Scope]) -> Result<Drawing> {
        let renderer = self.renderer()?;
        let files = crate::render::files(crate::render::steps_of(plates, groups, scopes));
        if !files.is_empty() {
            // A frame still on the card is not these files' doing, nor is the time it takes.
            let settled = renderer.settle();
            settled.map_err(|e| self.let_go(e, &[]))?;
            // On a thread of its own with a time limit: it is waited for here.
            return self.drawn_apart(crate::render::Frame::new(width, height, background, plates, groups, scopes), files).map(Drawing::Done);
        }
        let out = renderer.launch(width, height, background, plates, groups, scopes);
        out.map(Drawing::Flying).map_err(|e| self.let_go(e, &[]))
    }

    /// One frame drawn and waited for.
    fn drawn(&mut self, width: u32, height: u32, background: Option<&image::Rgba>, plates: &[Plate], groups: &[Group]) -> Result<Vec<u8>> {
        let drawing = self.launched(width, height, background.map(Image::Rgba), plates, groups, &[])?;
        self.landed(drawing)
    }

    /// The pixels of a frame given to the card.
    fn landed(&mut self, drawing: Drawing) -> Result<Vec<u8>> {
        match drawing {
            Drawing::Done(rgb) => Ok(rgb),
            Drawing::Flying(flight) => {
                stall::stage("waiting for the graphics card");
                let out = self.renderer()?.land(flight);
                out.map_err(|e| self.let_go(e, &[]))
            }
        }
    }

    /// Make the GPU fail after `frames` more drawn frames, once. For tests.
    #[doc(hidden)]
    pub fn fail_gpu(&mut self, frames: u32, fault: GpuFault) {
        self.gpu_fault = Some((frames, fault));
    }

    /// The same for the next time 3D scenes are made ready, and whether a renderer is there. For tests.
    #[doc(hidden)]
    pub fn fail_scenes(&mut self, fault: GpuFault) {
        self.renderer.as_mut().expect("a frame was drawn").fail_next(fault);
    }

    #[doc(hidden)]
    pub fn renderer_there(&self) -> bool {
        self.renderer.is_some()
    }

    /// Lay one layer out in device space: shape its text, or place its
    /// paths. With a frame rate, a layer that has a motion also gets its rig.
    fn lay(&mut self, conn: &Connection, layer: &Layer, state: &State, rate: Option<Time>) -> Result<Drawn> {
        let mut fonts = Fonts::new();
        let mut assets = Assets::new(conn, &mut fonts);
        let leads = self.leads_of(&mut assets, layer, state, rate)?;
        Self::lay_with(&mut assets, layer, state, rate, &leads)
    }

    /// The scenes that one layer holds on to, by itself or with a group round it.
    fn leads_of(&mut self, assets: &mut Assets, layer: &Layer, state: &State, rate: Option<Time>) -> Result<Leads> {
        let mut out = Leads::new();
        if rate.is_none() {
            return Ok(out);
        }
        let points = hold::of_layer(layer).into_iter().chain(groups::around(state, groups::of(layer)).filter_map(hold::of_group));
        for point in points {
            let Some(scene) = state.layers.iter().find(|l| *l.id() == point.scene).filter(|l| matches!(l, Layer::Scene(_))) else { continue };
            let key = Self::laid_key(assets.conn, scene, state, rate, &Leads::new());
            let drawn = match self.laid.get(&key).or_else(|| self.led.get(&key)) {
                Some(drawn) => drawn.clone(),
                None => Arc::new(Self::lay_with(assets, scene, state, rate, &Leads::new())?),
            };
            out.insert(point.scene.clone(), Self::lead(&key, &drawn, scene)?);
            // Large, as they are elsewhere: only the way it is now is kept.
            self.led.retain(|_, d| d.id != point.scene);
            self.led.insert(key, drawn);
        }
        Ok(out)
    }

    /// A scene that something holds on to, laid out as `drawn` under `key`.
    fn lead(key: &[u8], drawn: &Arc<Drawn>, scene: &Layer) -> Result<Lead> {
        let lies = drawn.poser.clone().ok_or_else(|| Error::new(Code::Corrupt, "a scene without a timeline is held on to"))?;
        let (drawn, start) = (drawn.clone(), scene.time().map_or(Time::ZERO, |(start, _)| start));
        Ok(Lead { name: sha256_hex(key).into(), seen: Arc::new(move |t| drawn.camera(t.minus(start)?)), lies: Arc::new(lies), path: groups::of(scene).map(Arc::from) })
    }

    /// A layer laid out, as it was the last time when nothing about that changed.
    fn laid_layer(&mut self, assets: &mut Assets, layer: &Layer, state: &State, rate: Option<Time>) -> Result<Arc<Drawn>> {
        let leads = self.leads_of(assets, layer, state, rate)?;
        let key = Self::laid_key(assets.conn, layer, state, rate, &leads);
        if let Some(drawn) = self.laid.get(&key) {
            return Ok(drawn.clone());
        }
        // What is kept for frames has the layers of one state, and those asked for since: not without end.
        if self.laid.len() > 4 * state.layers.len() + 1000 {
            self.laid.clear();
        }
        let drawn = Arc::new(Self::lay_with(assets, layer, state, rate, &leads)?);
        self.laid_all = None;
        // Models and their pictures are large: of a scene only the way it is now is kept.
        self.laid.retain(|_, d| !matches!(d.laid, Laid::Scene(..)) || (d.id != drawn.id && state.layers.iter().any(|l| l.id() == d.id)));
        self.laid.insert(key, drawn.clone());
        Ok(drawn)
    }

    /// Everything that decides how a layer is laid out: itself, but for what
    /// changes no picture, the keys of the groups it is in, the canvas and the
    /// frame rate. The assets it names are named by their content.
    /// And of a 3D scene the project: its pictures are read from there again.
    /// Of one that holds on to a scene also how that is seen, as `leads` have it.
    fn laid_key(conn: &Connection, layer: &Layer, state: &State, rate: Option<Time>, leads: &Leads) -> Vec<u8> {
        let whose = matches!(layer, Layer::Scene(_)).then(|| store::file_of(conn).unwrap_or_default());
        let moved: Vec<_> = groups::around(state, groups::of(layer)).filter(|g| !g.keyframes.is_empty()).map(|g| (&g.group, g.anchor, &g.keyframes)).collect();
        let shutter = groups::shutter(state, layer);
        // Of a count to the end of the timeline, where that is.
        let arrives = Self::arrives(layer, state, rate).ok().flatten();
        let mut key = serde_json::to_vec(&(state.canvas, rate, moved, shutter, order::pictured(layer), arrives, whose)).expect("a layer serialises");
        key.extend(hold::name(state, layer, leads).into_iter().flatten());
        key
    }

    /// From when on a counting layer shows its last number: see [`crate::telling::arrives`].
    fn arrives(layer: &Layer, state: &State, rate: Option<Time>) -> Result<Option<Time>> {
        match (layer, rate) {
            (Layer::Text(t), Some(rate)) if t.number.is_some() => crate::telling::arrives(t, layer.time(), timeline::duration(state)?, rate),
            _ => Ok(None),
        }
    }

    /// [`Workspace::lay`], with `assets` to read the embedded files it needs.
    fn lay_with(assets: &mut Assets, layer: &Layer, state: &State, rate: Option<Time>, leads: &Leads) -> Result<Drawn> {
        let canvas = state.canvas;
        let stored = |color: &str, opacity: f64| parse_color(color).map(|rgb| rgba(rgb, opacity)).ok_or_else(|| Error::new(Code::Corrupt, "stored colour is invalid"));
        let id = layer.id().to_string();
        // What names its picture in the cache. A lock changes nothing about that.
        let json = serde_json::to_vec(&order::pictured(layer)).expect("a layer serialises");
        let span = rate.map(|rate| pose::span(layer, rate)).transpose()?.flatten();
        let mut drawn = match layer {
            Layer::Title(t) => Drawn { id, whose: None, laid: Laid::Title(text::layout(&assets.bytes(&t.font)?, t)?), color: stored(&t.color, t.opacity)?, rig: None, figure: None, telling: None, inks: Vec::new(), span, poser: None, stack: None, stored: json },
            Layer::Text(t) => {
                let fonts = std::iter::once(&t.font).chain(&t.fallback).map(|hash| assets.font(hash)).collect::<Result<Vec<_>>>()?;
                let rest = crate::telling::at_rest(t);
                let line = shape::layout_with(&fonts, &rest)?;
                let rig = match (&t.motion, rate.zip(span)) {
                    (Some(m), Some((rate, span))) => Some(Rig::Text(TextRig::new(&line, &rest, m, span, canvas, rate)?)),
                    _ => None,
                };
                let arrives = Self::arrives(layer, state, rate)?;
                let telling = rate.and_then(|rate| Telling::new(t, fonts, t.motion.clone().zip(span).map(|(m, span)| (m, span, canvas, rate)), arrives));
                Drawn { id, whose: None, laid: Laid::Text(line), color: stored(&t.color, t.opacity)?, rig, figure: None, telling, inks: Vec::new(), span, poser: None, stack: None, stored: json }
            }
            Layer::Vector(v) => {
                let doc = svg::parse(&assets.bytes(&v.svg)?)?;
                let paths = svg::place(&doc, v)?;
                let rig = match (&v.motion, rate.zip(span)) {
                    (Some(m), Some((rate, span))) => Some(Rig::Paths(PathRig::new(&paths, m, span, rate)?)),
                    _ => None,
                };
                let figure = if rate.is_some() { crate::figure::Rig::new(&doc, v, &paths)? } else { None };
                Drawn { id, whose: None, laid: Laid::Vector(doc, paths), color: [0.0, 0.0, 0.0, v.opacity as f32], rig, figure, telling: None, inks: Vec::new(), span, poser: None, stack: None, stored: json }
            }
            Layer::Scene(s) => {
                // Models are large: none of their files is kept for the next.
                let laid = crate::solid::Laid::with(&s.scene, &s.staging.keyframes, crate::solid::canvas(state, s), |hash| Ok(Arc::new(store::asset_bytes(assets.conn, hash)?)), Some(&files_of(assets.conn)))?;
                Drawn { id, whose: None, laid: Laid::Scene(laid, canvas), color: [0.0, 0.0, 0.0, 1.0], rig: None, figure: None, telling: None, inks: Vec::new(), span, poser: None, stack: None, stored: json }
            }
        };
        let bounds = drawn.line_box(layer);
        if rate.is_some() {
            drawn.inks = layer.staging().into_iter().flat_map(|s| &s.keyframes).filter(|l| ink::colours(l.property)).cloned().collect();
        }
        drawn.poser = rate.map(|rate| Poser::new(layer, bounds, rate).grouped(state, layer).held(state, layer, leads)).transpose()?;
        if let Some(s) = layer.staging().filter(|s| s.effects.iter().any(|e| !e.bypass) || !s.blend.is_normal()) {
            let opacity = std::mem::replace(&mut drawn.color[3], 1.0);
            drawn.stack = Some(LayerStack { effects: s.effects.clone(), lanes: s.keyframes.clone(), bounds, opacity, blend: s.blend });
        }
        Ok(drawn)
    }

    /// The cameras of the 3D scenes that effects follow or layers hold on to, also of a hidden one: `state` is
    /// with its hidden layers. Asked before [`Workspace::scene`], which then has these laid out already.
    fn cameras(&mut self, conn: &Connection, state: &State) -> Result<(Cameras, Vec<Cameras>, Held)> {
        let film = state;
        let mut before = std::mem::take(&mut self.led);
        let followed = crate::effects::stored::all_leaders(state);
        let rate = state.timeline.as_ref().map(|tl| tl.frame_rate);
        let held: std::collections::BTreeSet<&String> = hold::leaders(state).filter(|_| rate.is_some()).collect();
        let count = state.timeline.as_ref().map_or(0, |tl| tl.placed.len());
        let (mut out, mut inside) = (HashMap::new(), vec![HashMap::new(); count]);
        let mut leads = Held { scenes: vec![Leads::new(); count], ..Held::default() };
        for flat in state.layers.iter().filter(|l| followed.contains(l.id())) {
            let (layer, state, of) = Self::laid_in_its_own(state, flat);
            let Layer::Scene(s) = layer else { continue };
            // A scene holds on to nothing.
            let key = Self::laid_key(conn, layer, state, rate, &Leads::new());
            // One that two clips show was laid out for the first of them.
            let drawn = match self.laid.get(&key).or_else(|| self.led.get(&key)).cloned().or_else(|| before.remove(&key)) {
                Some(drawn) => drawn,
                None => Arc::new(Drawn { whose: of.map(|p| p.sequence.clone()), ..Self::lay_with(&mut Assets::new(conn, &mut self.fonts), layer, state, rate, &Leads::new())? }),
            };
            let there = of.and_then(|p| timeline::of(film).ok()?.placed.iter().position(|q| Arc::ptr_eq(p, q)));
            if held.iter().any(|h| *h == flat.id()) {
                let lead = Self::lead(&key, &drawn, layer)?;
                if let Some(there) = there {
                    // What is in the scene holds on there, on its clock. A group that goes as one is drawn in the film, on that of the film.
                    let lies = Poser::new(flat, drawn.line_box(flat), rate.expect("nothing holds on without")).grouped(film, flat);
                    let (own, by) = (lead.seen.clone(), of.expect("it is there").by);
                    leads.film.insert(flat.id().to_string(), Lead { name: lead.name.clone(), seen: Arc::new(move |t| own(t.minus(by)?)), lies: Arc::new(lies), path: groups::of(flat).map(Arc::from) });
                    leads.scenes[there].insert(s.id.clone(), lead);
                } else {
                    leads.film.insert(s.id.clone(), lead);
                }
            }
            self.led.insert(key, drawn.clone());
            let seen = |start: Time| -> look::Seen {
                let drawn = drawn.clone();
                Arc::new(move |now| drawn.camera(now.map_or(Ok(Time::ZERO), |now| now.minus(start))?))
            };
            let start = s.staging.start;
            if let Some((p, there)) = of.zip(there) {
                inside[there].insert(layer.id().to_string(), seen(start));
                out.insert(flat.id().to_string(), seen(start.plus(p.by)?));
            } else {
                out.insert(layer.id().to_string(), seen(start));
            }
        }
        Ok((out, inside, leads))
    }

    /// Only what layers hold on to, of the same: nothing is laid out for a film without that.
    fn leads(&mut self, conn: &Connection, state: &State) -> Result<Held> {
        if hold::leaders(state).next().is_none() {
            return Ok(Held::default());
        }
        Ok(self.cameras(conn, state)?.2)
    }

    /// The layers of `state` laid out: with a range, only those on screen in some of its frames, and of the others when
    /// they are. One laid out before, for a frame or for the boxes asked for since, is as it was. What is known of
    /// a layer that is not on screen now is kept for when it is: at most one way for each layer the project has.
    fn lay_out(&mut self, conn: &Connection, state: &State, leads: &Held, range: Option<(i64, i64)>) -> Result<Vec<Lain>> {
        let rate = state.timeline.as_ref().map(|tl| tl.frame_rate);
        self.laid_for(conn);
        let mut assets = Assets::new(conn, &mut self.fonts);
        let mut layers = Vec::with_capacity(state.layers.len());
        let (mut now, mut away, mut failed) = (HashMap::new(), HashSet::new(), None);
        let film = state;
        let placed = state.timeline.as_ref().map_or(&[][..], |tl| &tl.placed);
        // Of a long film most scenes show in none of these frames, and what is in them is not looked at one by one.
        let (mut of_last, mut closed) = (None::<(usize, bool)>, HashMap::new());
        let nothing = Arc::new(Drawn::away(rig::Span::over(Time::ZERO, None, Time::int(1))?));
        for flat in &state.layers {
            // Those of a scene follow each other.
            if of_last.is_none_or(|(i, _)| placed[i].own(flat.id()).is_none()) {
                let at = state.timeline.as_ref().and_then(|tl| crate::placed::of(tl, flat.id())).and_then(|p| placed.iter().position(|q| Arc::ptr_eq(p, q)));
                of_last = at.map(|i| (i, range.is_some_and(|(first, end)| first.max(placed[i].first) >= end.min(placed[i].end))));
            }
            if let Some((i, true)) = of_last {
                closed.insert(placed[i].sequence.as_str(), &placed[i]);
                layers.push(Lain { drawn: nothing.clone(), of: Some((i, placed[i].clone())), below: None });
                continue;
            }
            // One of a scene is laid out as it is there, wherever that lies.
            let (layer, state, of) = Self::laid_in_its_own(state, flat);
            let whose = of.map(|p| p.sequence.as_str());
            let leads = leads.of_scene(film, whose);
            if failed.is_some() {
                away.insert((whose, layer.id()));
                continue;
            }
            let range = range.map(|(first, end)| of.map_or((first, end), |p| (first.max(p.first) - p.frames, end.min(p.end) - p.frames)));
            let lain = |drawn| Lain { drawn, of: of.map(|p| (placed.iter().position(|q| Arc::ptr_eq(p, q)).expect("it is one of them"), p.clone())), below: if of.is_none() { layer.staging().and_then(|s| s.below_track) } else { None } };
            let span = rate.map(|rate| pose::span(layer, rate)).transpose()?.flatten();
            // It does not show in what shows of its scene.
            if let Some((span, (first, end))) = span.zip(range).filter(|(s, (first, end))| s.first >= *end || s.end.is_some_and(|e| e <= *first)) {
                debug_assert!(!(first..end).any(|k| span.covers(k)));
                layers.push(lain(Arc::new(Drawn::away(span))));
                away.insert((whose, layer.id()));
                continue;
            }
            let key = Self::laid_key(conn, layer, state, rate, leads);
            // One whose camera something follows may be known from that.
            let drawn = match self.laid.get(&key).or_else(|| self.led.get(&key)) {
                Some(drawn) => drawn.clone(),
                None => match Self::lay_with(&mut assets, layer, state, rate, leads) {
                    Ok(drawn) => Arc::new(Drawn { whose: whose.map(str::to_string), ..drawn }),
                    // What was laid out for this before is let go of all the same.
                    Err(e) => {
                        failed = Some(e);
                        continue;
                    }
                },
            };
            layers.push(lain(drawn.clone()));
            if self.laid.insert(key.clone(), drawn).is_none() {
                (self.laid_all, self.scenes_counted) = (None, None);
            }
            now.insert((whose, layer.id()), key);
        }
        // One that holds on to a scene has that with it, which is large: as it was before an edit it is not kept.
        let outdated = |drawn: &Drawn| drawn.poser.as_ref().is_some_and(|p| p.holds() && p.outdated(leads.of_scene(state, drawn.whose.as_deref())));
        let in_closed = |drawn: &Drawn| drawn.whose.as_deref().and_then(|whose| closed.get(whose)).is_some_and(|p| p.layer(&drawn.id).is_some());
        let held = self.laid.len();
        self.laid.retain(|key, drawn| now.get(&drawn.called()).map_or_else(|| (in_closed(drawn) || away.contains(&drawn.called())) && !outdated(drawn), |k| k == key));
        if self.laid.len() < held {
            self.laid_all = None;
        }
        failed.map_or(Ok(layers), Err)
    }

    /// Lay out every layer of `state` that is not yet, one after the other, until `stop` says so: then false.
    /// What fails is told by the frame that needs it.
    fn lay_ahead(&mut self, conn: &Connection, state: &State, stop: impl Fn() -> bool) -> bool {
        self.laid_for(conn);
        // Without its scene, what holds on is not laid out here.
        let leads = &self.leads(conn, state).unwrap_or_default();
        let state = &*order::shown(state);
        let rate = state.timeline.as_ref().map(|tl| tl.frame_rate);
        let mut assets = Assets::new(conn, &mut self.fonts);
        let (mut now, mut left) = (HashMap::new(), HashSet::new());
        let film = state;
        for flat in &state.layers {
            let (layer, state, of) = Self::laid_in_its_own(state, flat);
            let whose = of.map(|p| p.sequence.as_str());
            let leads = leads.of_scene(film, whose);
            if !left.is_empty() || stop() {
                left.insert((whose, layer.id()));
                continue;
            }
            let key = Self::laid_key(conn, layer, state, rate, leads);
            if !self.laid.contains_key(&key) {
                let known = self.led.get(&key).cloned();
                let Some(drawn) = known.or_else(|| Self::lay_with(&mut assets, layer, state, rate, leads).ok().map(|d| Arc::new(Drawn { whose: whose.map(str::to_string), ..d }))) else { continue };
                self.laid.insert(key.clone(), drawn);
                self.scenes_counted = None;
            }
            now.insert((whose, layer.id()), key);
        }
        let outdated = |drawn: &Drawn| drawn.poser.as_ref().is_some_and(|p| p.holds() && p.outdated(leads.of_scene(state, drawn.whose.as_deref())));
        // Of those it came to, only the way they are now is kept, also when it was ended.
        self.laid.retain(|key, drawn| now.get(&drawn.called()).map_or_else(|| left.contains(&drawn.called()) && !outdated(drawn), |k| k == key));
        left.is_empty()
    }

    /// A layer where it is laid out: one of a scene that is placed in the film in that scene, and any other in the film.
    fn laid_in_its_own<'a>(state: &'a State, layer: &'a Layer) -> (&'a Layer, &'a State, Option<&'a Arc<InFilm>>) {
        let of = state.timeline.as_ref().and_then(|tl| crate::placed::of(tl, layer.id()));
        match of.and_then(|p| Some((p, p.layer(p.own(layer.id())?)?))) {
            Some((p, own)) => (own, &p.state, Some(p)),
            None => (layer, state, None),
        }
    }

    /// The layers kept are those of this project from here on. The 3D scenes of another are large, and never of use again.
    fn laid_for(&mut self, conn: &Connection) {
        let file = store::file_of(conn);
        if self.laid_in != file {
            crate::solid::shelf::let_go();
            self.laid.retain(|_, d| !matches!(d.laid, Laid::Scene(..)));
            (self.laid_in, self.laid_all) = (file, None);
        }
    }

    /// `leads` are those of the state with its hidden layers. With a range, only the layers on screen in some of its frames are laid out.
    fn scene(&mut self, conn: &Connection, state: &State, leads: &Held, range: Option<(i64, i64)>) -> Result<Scene> {
        let background = match &state.background {
            Some(hash) => Some(match parts::still(hash) {
                Some(still) => still,
                None => image::decode_png(&store::asset_bytes(conn, hash)?)?,
            }),
            None => None,
        };
        let layers = self.lay_out(conn, state, leads, range)?;
        Ok(Scene { canvas: state.canvas, layers, placed: state.timeline.iter().flat_map(|tl| &tl.placed).map(|p| (p.clone(), look::Files::default())).collect(), captions: Vec::new(), background, still: state.background.clone(), files: Default::default(), masks: HashMap::new(), shown: Default::default(), coarse: self.coarse, wholes: whole::Wholes::of(state, &leads.film)?, paths: state.layers.iter().map(|l| groups::of(l).map(str::to_string)).collect(), rate: state.timeline.as_ref().map(|tl| tl.frame_rate) })
    }

    /// The cues that show on output frames `first .. end`, laid out, unless
    /// the caption track is hidden.
    fn lay_captions(&mut self, conn: &Connection, tl: &Timeline, canvas: Canvas, first: i64, end: i64) -> Result<Vec<CueDrawn>> {
        let mut out = Vec::new();
        // Each imported font is read once.
        let mut read: HashMap<String, Vec<u8>> = HashMap::new();
        for (track, cue) in tl.captions.iter().filter(|c| !c.hidden).flat_map(|track| track.cues.iter().map(move |cue| (track, cue))) {
            let (a, b) = (timeline::frame_at_or_after(tl, cue.start)?, timeline::frame_at_or_after(tl, cue.end)?);
            if b <= first || a >= end || a >= b {
                continue;
            }
            let style = crate::captions::style_of(&track.style, cue);
            let imported = crate::captions::fonts_of(&track.style, cue);
            // The text, the style and every font it may draw from.
            let stored = serde_json::to_vec(&(&cue.text, &style, &imported)).expect("a cue serialises");
            let key = [&stored[..], &canvas.width.to_le_bytes(), &canvas.height.to_le_bytes()].concat();
            let laid = match self.cues.get(&key) {
                Some(laid) => laid.clone(),
                None => {
                    for hash in &imported {
                        if !read.contains_key(hash) {
                            read.insert(hash.clone(), store::asset_bytes(conn, hash)?);
                        }
                    }
                    let fonts: Vec<&[u8]> = imported.iter().map(|h| read[h].as_slice()).chain(crate::captions::bundled(style.weight)).collect();
                    let laid = Arc::new(crate::captions::lay(&fonts, cue, &style, canvas)?);
                    if self.cues.values().map(|l| l.bytes()).sum::<usize>() + laid.bytes() > MAX_CUE_BYTES {
                        self.cues.clear();
                    }
                    self.cues.insert(key, laid.clone());
                    laid
                }
            };
            let spoken = spoken_frames(tl, cue, &style)?;
            out.push(CueDrawn { first: a, end: b, laid, stored, group: cue.group.clone(), spoken, rate: tl.frame_rate.as_f64(), of: None });
        }
        // Those of the scenes that show, on the film's clock, for as long as their scene is there.
        for (i, p) in tl.placed.iter().enumerate().filter(|(_, p)| p.first < end && p.end > first) {
            let inner = timeline::of(&p.state)?;
            for mut cue in self.lay_captions(conn, inner, canvas, first.max(p.first) - p.frames, end.min(p.end) - p.frames)? {
                (cue.first, cue.end) = ((cue.first + p.frames).max(p.first), (cue.end + p.frames).min(p.end));
                cue.spoken.iter_mut().for_each(|k| *k += p.frames);
                (cue.group, cue.of) = (cue.group.map(|g| p.named(&g)), Some(i));
                out.push(cue);
            }
        }
        Ok(out)
    }

    /// Composite the scene over `picture`, or over the still background when
    /// there is none, with every picture of `over` drawn on that by its
    /// transform. With a frame, every layer is as its motion has it then;
    /// without one, every layer is at rest. With a frame, the cues
    /// that show on it are drawn over everything. `seats` says how many
    /// pictures of `over` lie below each layer.
    fn composite(&mut self, scene: &Scene, picture: Option<Image>, over: &[Picture], seats: &Seats, frame: Option<i64>, plan: &whole::Plan) -> Result<Vec<u8>> {
        let drawing = self.composite_ahead(scene, picture, over, seats, frame, plan)?;
        self.landed(drawing)
    }

    /// [`Workspace::composite`], returning while the card draws.
    fn composite_ahead(&mut self, scene: &Scene, picture: Option<Image>, over: &[Picture], seats: &Seats, frame: Option<i64>, plan: &whole::Plan) -> Result<Drawing> {
        let clock = timing::start();
        let made = scene.made(frame, &plan.lifted)?;
        for ((layer, made), _) in scene.layers.iter().zip(&made).zip(seats.iter()).filter(|(_, seat)| seat.is_some()) {
            layer.drawn.paintable(made.as_ref(), scene.canvas)?;
        }
        let cues: Vec<(&CueDrawn, Vec<text::Shape>, Option<crate::spoken::Shown>)> = scene.captions.iter().filter(|c| frame.is_some_and(|k| c.covers(k))).map(|c| match c.shown(frame) {
            None => (c, c.laid.outline_shadow(), None),
            shown => (c, Vec::new(), shown),
        }).collect();
        let mut groups = scene.groups(&made, scene.looks(frame, &plan.lifted)?, (scene.smears(frame, &plan.carried)?, scene.sheets(frame, &plan.carried)?), scene.solids(frame, &plan.lifted)?, seats, frame);
        // By what the groups are in order, while there is anything of a scene to put between them.
        let mut order: Vec<(usize, u32)> = match frame.filter(|_| cues.iter().any(|(c, ..)| c.of.is_some())) {
            Some(k) => scene.drawn(seats, frame).into_iter().map(|(i, over)| (over, scene.tier(i, k))).collect(),
            None => Vec::new(),
        };
        let mut scopes = plan.scopes.clone();
        timing::add("cpu: pose the layers", clock);
        for (cue, cast, shown) in &cues {
            let fade = frame.map_or(Ok(1.0), |k| scene.cue_fade(cue, k, plan))?;
            if fade <= 0.0 {
                continue;
            }
            // Those of a scene lie over all of it, and under what the film has over that.
            let place = cue.of.zip(frame).map(|(of, k)| (seats.scenes[of], scene.scene_tier(of, k)));
            let from = place.map_or(groups.len(), |place| order.partition_point(|at| *at <= place));
            let over = place.map_or(over.len(), |(over, _)| over);
            let these = match shown {
                Some(shown) => cue.spoken_groups(shown, over),
                None => cue.groups(cast, over),
            };
            let many = these.len();
            if from < groups.len() {
                for scope in &mut scopes {
                    // One that ends or begins here is of something else.
                    let past = |at: usize, by: usize| if at > by { at + many } else { at };
                    scope.groups = if scope.groups.start >= from { scope.groups.start + many..scope.groups.end + many } else { scope.groups.start..past(scope.groups.end, from) };
                }
            }
            groups.splice(from..from, these);
            if let Some(place) = place {
                order.splice(from..from, std::iter::repeat_n(place, many));
            }
            // Its shadow, outline and letters fade as one.
            if fade < 1.0 {
                scopes.push(Scope { plates: 0..0, groups: from..from + many, steps: Vec::new(), fade: fade as f32, smear: Vec::new(), sheet: None, on: svg::IDENTITY });
            }
        }
        let plates: Vec<Plate> = over
            .iter()
            .map(|(image, p, steps, mask, join, moves)| Plate { image: image.image(), steps, moves, clear: p.clear, mixed: p.mixed, halved: p.still, join: join.as_ref().map(|(step, side)| (step, *side)), mask: mask.as_ref().filter(|m| !m.edge.shows_all()), width: p.width, height: p.height, x: p.transform.x, y: p.transform.y, scale: p.transform.scale, rotation: p.transform.rotation, opacity: p.transform.opacity, blur: p.blur, held: 1.0 })
            .collect();
        self.launched(scene.canvas.width, scene.canvas.height, picture.or(scene.background.as_ref().map(Image::Rgba)), &plates, &groups, &scopes)
    }

    fn draw(&mut self, conn: &Connection, state: &State) -> Result<Vec<u8>> {
        self.effects.spent.clear();
        let all = state;
        let state = &*order::shown(state);
        let (cameras, inside, leads) = self.cameras(conn, all)?;
        let mut scene = self.scene(conn, state, &leads, None)?;
        scene.files = self.effect_files(conn, state, &[], None, None)?;
        Scene::led_by(&mut scene.files, &mut scene.placed, cameras, inside);
        let seats = Seats { layers: vec![Some(0); scene.layers.len()], scenes: Vec::new() };
        let plan = scene.plan(&[], &seats, None)?;
        self.composite(&scene, None, &[], &seats, None, &plan)
    }

    /// One output frame of a timeline as packed RGB8: the video under it and
    /// every layer as its motion has it then. Frames past the last clip show
    /// the still background or black under the layers.
    fn frame_rgb(&mut self, conn: &Connection, state: &State, library: &Library, frame: i64, clean: bool) -> Result<OneFrame> {
        Self::on_timeline(state, frame)?;
        self.frame_of(conn, state, library, frame, clean)
    }

    /// Refuse a frame the timeline does not have.
    fn on_timeline(state: &State, frame: i64) -> Result<()> {
        timeline::of(state).map_err(|_| Error::new(Code::InvalidRequest, "frame picks an output frame of a timeline, and this project has none; leave frame out, or create the project with frame_rate"))?;
        let frames = timeline::frames(state)?;
        if !(0..frames).contains(&frame) {
            return Err(Error::new(Code::InvalidRequest, format!("frame {frame} is outside the timeline, which has frames 0 .. {frames}")));
        }
        Ok(())
    }

    /// [`Workspace::frame_rgb`] of a frame known to be there.
    fn frame_of(&mut self, conn: &Connection, state: &State, library: &Library, frame: i64, clean: bool) -> Result<OneFrame> {
        let mut out = None;
        let pass = self.frames(conn, state, library, frame, frame + 1, clean, |_, rgb| {
            out = Some(rgb.clone());
            Ok(())
        })?;
        let rgb = out.ok_or_else(|| Error::new(Code::Render, "the frame was not rendered"))?;
        Ok(OneFrame { rgb, reuse: reuse_of(self.mode(clean), frame, &pass.how), composited: pass.composited, key: pass.keys[0] })
    }

    /// Rasterise a mask on an empty canvas and box the pixels that got ink.
    fn ink(&mut self, canvas: Canvas, mask: Vec<Paint>, blur: f64, sheet: Option<Sheet>) -> Result<(Option<PixelRect>, u64)> {
        let rgb = self.drawn(canvas.width, canvas.height, None, &[], &[Group { paints: mask, blur, over: 0, looks: None, smear: Vec::new(), sheet, solid: None }])?;
        let (mut pixels, mut b) = (0u64, PixelRect { x0: u32::MAX, y0: u32::MAX, x1: 0, y1: 0 });
        for (i, px) in rgb.chunks_exact(3).enumerate() {
            if px[0] > 0 {
                let (x, y) = (i as u32 % canvas.width, i as u32 / canvas.width);
                pixels += 1;
                b = PixelRect { x0: b.x0.min(x), y0: b.y0.min(y), x1: b.x1.max(x + 1), y1: b.y1.max(y + 1) };
            }
        }
        Ok(((pixels > 0).then_some(b), pixels))
    }

    /// Render output frames `first .. end` of a timeline, handing each to
    /// `sink` as packed RGB8, and report what every frame showed and how it
    /// was obtained.
    ///
    /// A frame is made of the clip on top and, while the one above has a
    /// transform, the clips of the tracks below; see [`timeline::stacks`].
    /// A source frame the size of the canvas with no transform and nothing
    /// over it is passed through untouched, which is what the compositor
    /// would produce. Every
    /// other frame is composited. Unless `clean` is set or the workspace has
    /// no cache, a composited frame is looked up by the key of its picture
    /// first, and stored under it once drawn. A frame that is found is not
    /// decoded, posed or drawn.
    #[allow(clippy::too_many_arguments)]
    fn frames(&mut self, conn: &Connection, state: &State, library: &Library, first: i64, end: i64, clean: bool, sink: impl FnMut(i64, &Arc<Vec<u8>>) -> Result<()>) -> Result<Pass> {
        self.frames_of(conn, state, library, first, end, clean, None, sink)
    }

    /// [`Workspace::frames`], or only those of them that are in `these`, the
    /// last one among them: the others are read past where a decoder goes
    /// through them, and not drawn. They count as [`How::Direct`].
    #[allow(clippy::too_many_arguments)]
    fn frames_of(&mut self, conn: &Connection, state: &State, library: &Library, first: i64, end: i64, clean: bool, these: Option<&HashSet<i64>>, mut sink: impl FnMut(i64, &Arc<Vec<u8>>) -> Result<()>) -> Result<Pass> {
        let due = |from: i64| (from..end).find(|k| these.is_none_or(|t| t.contains(k))).unwrap_or(end);
        // Frames are handed over by several paths, and some are still on the card while others are
        // ready. Whoever takes them gets each once and in its turn, or an error.
        self.effects.spent.clear();
        let next = std::cell::Cell::new(due(first));
        let mut in_turn = |k: i64, rgb: &Arc<Vec<u8>>| {
            if k != next.get() {
                return Err(Error::new(Code::Render, format!("frame {k} was ready when frame {} was due", next.get())));
            }
            sink(k, rgb)?;
            next.set(due(k + 1));
            Ok(())
        };
        let mut told = Told::default();
        let mut pass = self.frames_held(conn, state, library, first, end, clean, false, these, &mut told, &mut in_turn);
        let (mut one, mut again) = (false, None);
        while next.get() < end {
            let Err(e) = &pass else { break };
            if end - first > 1 && !one && e.code == Code::GpuMemory {
                // Two frames at once did not fit on the card. One at a time may: go on from the first not handed over.
                eprintln!("[tomada] going on from frame {} with one frame on the card at a time", next.get());
                one = true;
            } else if again != Some(next.get()) && e.message.starts_with(crate::render::NOT_DONE) {
                // The computer may have slept while it waited for the card. Each frame gets one more try.
                eprintln!("[tomada] drawing frame {} once more: the wait for it was too long", next.get());
                again = Some(next.get());
            } else {
                break;
            }
            let done = (next.get() - first) as usize;
            told.how.truncate(done);
            told.keys.truncate(done);
            // What it has stored stays its own: the first part of the film.
            if let Some(cache) = self.cache.as_mut() {
                cache.settle();
            }
            pass = self.frames_held(conn, state, library, next.get(), end, clean, one, these, &mut told, &mut in_turn);
            if pass.is_ok() {
                pass = timeline::stacks(timeline::of(state)?, library, state.canvas, first, end).map(|stacks| (stacks, true));
            }
        }
        if pass.is_ok() && next.get() != end {
            pass = Err(Error::new(Code::Render, format!("frame {} was not drawn", next.get())));
        }
        // A frame left on the card by a render that ended early is not the next call's affair.
        if pass.is_err() {
            if let Some(Err(e)) = self.renderer.as_mut().map(Renderer::settle) {
                self.let_go(e, &[]);
            }
        }
        // Whatever the render planned to read from the cache, it is done with.
        if let Some(cache) = self.cache.as_mut() {
            // Frames being stored in the background are in place before the call returns.
            cache.settle();
            cache.release();
        }
        // After a range, the card's memory goes back; between previews one frame's worth is kept.
        if let Some(renderer) = self.renderer.as_mut().filter(|_| end - first > 1) {
            renderer.release();
        }
        pass.map(|(stacks, composited)| Pass { stacks, composited, how: told.how, keys: told.keys })
    }

    // `land!` keeps the frame it fetched for the next also where a frame of its own follows.
    #[allow(clippy::too_many_arguments, unused_assignments)]
    fn frames_held(&mut self, conn: &Connection, state: &State, library: &Library, first: i64, end: i64, clean: bool, one_by_one: bool, these: Option<&HashSet<i64>>, told: &mut Told, mut sink: impl FnMut(i64, &Arc<Vec<u8>>) -> Result<()>) -> Result<(Vec<Stack>, bool)> {
        // Hidden layers are not even laid out.
        let all = state;
        let state = &*order::shown(state);
        let clock = timing::start();
        stall::stage("laying the frame out");
        let tl = timeline::of(state)?;
        let mut stacks = timeline::stacks(tl, library, state.canvas, first, end)?;
        // A frame nobody asked for is passed by, as if it were in the cache, and shows nothing: a
        // clip that is in none of the others need not have its file, nor its effects be allowed.
        let passed: Vec<bool> = (first..end).map(|k| these.is_some_and(|t| !t.contains(&k))).collect();
        stacks.iter_mut().zip(&passed).filter(|(_, passed)| **passed).for_each(|(stack, _)| stack.clear());
        let stacks = stacks;
        stall::clips(stacks.first().map_or(0, Vec::len));
        let clock = timing::add("prepare: find the clips of each frame", clock);
        let (cameras, inside, leads) = self.cameras(conn, all)?;
        let mut scene = self.scene(conn, state, &leads, Some((first, end)))?;
        scene.captions = self.lay_captions(conn, tl, scene.canvas, first, end)?;
        let clock = timing::add("prepare: lay out the layers that show", clock);
        let Canvas { width, height } = scene.canvas;
        let plain = state.layers.is_empty();
        // With a motion or captions in the scene every frame is its own picture.
        let moving = scene.moving() || !scene.captions.is_empty();
        let captioned = |k: i64| scene.captions.iter().any(|c| c.covers(k));
        let at = |k: i64| moving.then_some(k);
        let size_of = |clip: usize| -> Result<(u32, u32)> {
            let info = &library[&tl.clips[clip].media].info;
            info.video.as_ref().map(|v| (v.width, v.height)).ok_or_else(|| Error::new(Code::Corrupt, format!("media {} has no video index", info.hash)))
        };
        // Every file the range shows must still be the file that was
        // imported, also when all of its frames turn out to be cached.
        stall::stage("checking the media files");
        let mut files: HashMap<usize, Source> = HashMap::new();
        let mut folders = HashMap::new();
        for (clip, _) in stacks.iter().flatten() {
            if !files.contains_key(clip) {
                let (width, height) = size_of(*clip)?;
                let media = &tl.clips[*clip].media;
                let clear = library[media].info.video.as_ref().and_then(|v| clear_of(&tl.clips[*clip], v));
                files.insert(*clip, Source { media: media.clone(), file: self.locate_in(&library[media].info, &mut folders)?, width, height, clear, halved: 0, many: None });
            }
        }
        if self.passing {
            for (clip, source) in stacks.iter().flatten().filter(|(clip, _)| !tl.clips[*clip].still) {
                let of = self.at_size(&files[clip], *source, ReadAs::There);
                files.insert(*clip, of);
            }
        }
        let clock = timing::add("prepare: check the media files", clock);
        stall::stage("reading the effect files");
        scene.files = self.effect_files(conn, state, &stacks, Some((first, end)), these)?;
        Scene::led_by(&mut scene.files, &mut scene.placed, cameras, inside);
        let effect_files = scene.files.clone();
        stall::stage("placing the clips");
        // The matte each masked clip reads, a file like any other.
        let mut mattes: HashMap<usize, Source> = HashMap::new();
        for clip in files.keys().copied().collect::<Vec<_>>() {
            let Some(m) = &tl.clips[clip].mask else { continue };
            if let Some(hash) = &m.matte {
                let info = &library.get(hash).ok_or_else(|| Error::new(Code::NotFound, format!("the matte of clip {:?}, media {hash}, is not imported in this project", tl.clips[clip].id)))?.info;
                let video = info.video.as_ref().ok_or_else(|| Error::new(Code::Corrupt, format!("media {} has no video index", info.hash)))?;
                mattes.insert(clip, Source { media: hash.clone(), file: self.locate_in(info, &mut folders)?, width: video.width, height: video.height, clear: None, halved: 0, many: None });
            } else if let Some(laid) = mask::Laid::new(m, |hash| store::asset_bytes(conn, hash))? {
                scene.masks.insert(clip, laid);
            }
        }
        let matte_of = |clip: usize, source: i64, offset: usize| -> Result<Option<i64>> { Ok(mask::matte_frame(tl, clip, library, source, first + offset as i64)?.map(|(_, frame)| frame)) };
        // How each clip of the range lies on the canvas: once for a clip
        // without keys, at each frame for one with them.
        let mut places: HashMap<(usize, i64), Placed> = HashMap::new();
        for (offset, stack) in stacks.iter().enumerate() {
            for (clip, _) in stack {
                let varies = timeline::varies(tl, *clip);
                let k = if varies { first + offset as i64 } else { 0 };
                if !places.contains_key(&(*clip, k)) {
                    let placed = if varies { timeline::placed_at_frame(tl, *clip, library, scene.canvas, k)? } else { timeline::placed(&tl.clips[*clip], library, scene.canvas, Time::ZERO)? };
                    places.insert((*clip, k), placed);
                }
            }
        }
        let place = |clip: usize, offset: usize| places[&(clip, if timeline::varies(tl, clip) { first + offset as i64 } else { 0 })];
        // The pictures among the clips.
        let stills: HashSet<usize> = files.keys().filter(|clip| tl.clips[**clip].still).copied().collect();
        // The size a picture is read at for one frame.
        let still_size = |clip: usize, offset: usize| -> Option<(u32, u32)> {
            let video = library[&tl.clips[clip].media].info.video.as_ref().filter(|_| stills.contains(&clip))?;
            Some(still_size_of(tl, &tl.clips[clip], video, &place(clip, offset)))
        };
        // What effect files do to a clip's picture at one frame.
        let steps = |clip: usize, offset: usize| -> Result<Vec<Step>> {
            if !place(clip, offset).looks {
                return Ok(Vec::new());
            }
            let c = &tl.clips[clip];
            look::steps(c, Time::int(first + offset as i64).over(tl.frame_rate)?.minus(c.start)?, &effect_files)
        };
        // Where a clip is while the shutter is open at one frame.
        let smear = |clip: usize, offset: usize, plan: &whole::Plan| -> Result<Vec<Move>> {
            let p = place(clip, offset);
            if p.smeared { crate::shutter::of_clip(tl, &tl.clips[clip], (p.width, p.height), first + offset as i64, &plan.carried) } else { Ok(Vec::new()) }
        };
        // The transition an effect file makes of a clip and the one before it.
        let join = |clip: usize, offset: usize| -> Result<Option<(Step, Side)>> {
            let Some(j) = timeline::joined(tl, clip, first + offset as i64)? else { return Ok(None) };
            let side = match (j.leaving, j.alone) {
                (false, alone) => Side::In { with: !alone },
                (true, true) => Side::Out,
                // Drawn by the one coming in.
                (true, false) => return Ok(None),
            };
            Ok(Some((look::transition(&tl.transitions[j.transition], j.progress, &effect_files)?, side)))
        };
        // The lowest picture of a frame, when it is the canvas exactly, is
        // what lies under the rest. Every other picture of a frame is drawn
        // over that by its framed size and its transform.
        let split = |offset: usize, stack: &Stack| -> (Option<(usize, i64)>, Vec<(usize, i64, Placed)>) {
            let base = stack.first().copied().filter(|(clip, _)| place(*clip, offset).plain(scene.canvas) && !matches!(timeline::joined(tl, *clip, first + offset as i64), Ok(Some(_))));
            let over = stack.iter().skip(base.is_some() as usize).map(|(clip, frame)| (*clip, *frame, place(*clip, offset))).collect();
            (base, over)
        };
        // Over how many of those pictures each layer is drawn. The one that is
        // the canvas exactly is under them all, and hides what is below it.
        let seats: Vec<Seats> = stacks
            .iter()
            .enumerate()
            .map(|(offset, stack)| {
                let base = split(offset, stack).0.is_some() as usize;
                let layers = order::seats(state, library, stack, first + offset as i64)?.into_iter().map(|seat| seat.map(|n| n - base)).collect();
                let below = |track: u32| stack.iter().filter(|(clip, _)| tl.clips[*clip].track < track).count();
                Ok(Seats { layers, scenes: tl.placed.iter().map(|p| below(p.tracks.1).saturating_sub(base)).collect() })
            })
            .collect::<Result<_>>()?;
        // The videos on the surfaces of 3D scenes, files like any other.
        let mut screens = self.screens(&scene, library, &(first..end).collect::<Vec<_>>(), |offset, layer| !passed[offset] && seats[offset][layer].is_some(), these.is_some(), &mut folders)?;
        let filmed = |offset: usize| screens.iter().any(|s| s.frames[offset].is_some());
        let filmed: Vec<bool> = (0..stacks.len()).map(filmed).collect();
        // Which groups of a frame are one picture, and its pictures over the lowest with the opacity
        // of those that are not.
        type Planned = (Vec<(usize, i64, Placed)>, whole::Plan);
        let planned = |offset: usize, over: Vec<(usize, i64, Placed)>| -> Result<Planned> {
            if scene.wholes.is_empty() {
                return Ok((over, whole::Plan::default()));
            }
            let k = first + offset as i64;
            // Drawn with the one before it, or mixed with the next.
            let tied = |n: usize| {
                over[n].2.mixed || over.get(n + 1).is_some_and(|(clip, ..)| matches!(timeline::joined(tl, *clip, k), Ok(Some(j)) if !j.leaving && !j.alone))
            };
            let shutter = |c: &Clip| (crate::shutter::for_clip(tl, c), c.keyframes.iter().any(|l| crate::shutter::moves(l.property)));
            let plates: Vec<_> = over.iter().enumerate().map(|(n, (clip, _, placed))| (tl.clips[*clip].group.as_deref(), *placed, tied(n), shutter(&tl.clips[*clip]))).collect();
            let plan = scene.plan(&plates, &seats[offset], Some(k))?;
            let at = Some(Time::int(k).over(tl.frame_rate)?);
            let mut over = over;
            for (clip, _, placed) in &mut over {
                placed.transform.opacity *= scene.wholes.faded(tl.clips[*clip].group.as_deref(), at, &plan.lifted)?;
            }
            Ok((over, plan))
        };
        // Nothing to composite: black, or a source frame that already is the picture.
        let no_still = scene.background.is_none();
        let direct: Vec<bool> = stacks
            .iter()
            .enumerate()
            .map(|(offset, stack)| !captioned(first + offset as i64) && match split(offset, stack) {
                (None, over) if over.is_empty() => plain && no_still,
                (Some((clip, _)), over) if over.is_empty() => plain && (files[&clip].width, files[&clip].height) == (width, height),
                _ => false,
            })
            .collect();
        // What a live preview shows comes back from the card, in the viewer's size.
        let direct = if self.view.is_some() { vec![false; direct.len()] } else { direct };

        // A frame that needs compositing is kept in the cache. So is a source
        // frame asked for on its own, which is a preview: it needs no
        // compositing, but reaching it again would cost a seek.
        let preview = end - first == 1;
        let remember = preview && !clean;
        let kept: Vec<bool> = stacks.iter().zip(&direct).zip(&passed).map(|((stack, direct), passed)| !passed && (!direct || (preview && !stack.is_empty()))).collect();
        let mut keys: Vec<Option<Key>> = vec![None; stacks.len()];
        // The decoder named in the keys: the one an earlier process noted, until something decodes.
        let mut keyed_decoder = String::new();
        if !clean && self.cache.is_some() && kept.contains(&true) {
            // Only a frame the compositor draws needs the adapter in its key.
            let drawn = kept.iter().zip(&direct).any(|(kept, direct)| *kept && !*direct);
            let base = self.key_base(&scene, tl.frame_rate, drawn)?;
            let decoder = if stacks.iter().zip(&kept).zip(&filmed).any(|((stack, kept), filmed)| (!stack.is_empty() || *filmed) && *kept) { self.decoder_noted()? } else { String::new() };
            keyed_decoder = decoder.clone();
            for (offset, stack) in stacks.iter().enumerate().filter(|(offset, _)| kept[*offset]) {
                let (under, over) = split(offset, stack);
                let (over, plan) = planned(offset, over)?;
                let under = match (under, &scene.still) {
                    (Some((clip, frame)), _) => Under::Video { media: &tl.clips[clip].media, frame, width: files[&clip].width, height: files[&clip].height, decoder: &decoder },
                    (None, Some(asset)) => Under::Still(asset),
                    (None, None) => Under::Black,
                };
                let over = over.iter().map(|(clip, frame, placed)| Ok(Over { mask: tl.clips[*clip].mask.as_ref().map(|m| Ok::<_, Error>((m, matte_of(*clip, *frame, offset)?))).transpose()?, media: &tl.clips[*clip].media, frame: *frame, width: files[clip].width, height: files[clip].height, placed: *placed, still: still_size(*clip, offset), steps: steps(*clip, offset)?, join: join(*clip, offset)?, moves: smear(*clip, offset, &plan)? })).collect::<Result<Vec<Over>>>()?;
                // By the name of how it is read: one with its transparency is another picture.
                let films: Vec<(usize, &str, String, i64)> = screens.iter().filter_map(|s| Some((s.layer, s.part.as_str(), s.of.name(), s.frames[offset]?))).collect();
                keys[offset] = Some(frame_key(&base, &under, &over, &decoder, &scene, &seats[offset], first + offset as i64, &plan, &films)?);
            }
        }
        // A frame expected from the cache needs no decoding. Claiming it keeps
        // it there while this render stores the frames before it.
        let expected: Vec<bool> = keys.iter().zip(&passed).map(|(key, passed)| *passed || key.is_some_and(|key| self.cache.as_mut().is_some_and(|cache| cache.claim(&key)))).collect();
        // How much is read of each file whose colours the card can make, those shown first first. Not of a
        // clip with a frame that goes out as it is. `draft`: every frame is drawn there.
        let suited = |draft: bool| -> Vec<(&Source, u64)> {
            let drawn = |offset: usize| !passed[offset] && (draft || !expected[offset] && !direct[offset]);
            let mixed: HashSet<usize> = stacks.iter().enumerate().filter(|(offset, _)| !draft && !expected[*offset] && direct[*offset]).flat_map(|(_, stack)| stack.iter().map(|(clip, _)| *clip)).collect();
            let suits = |clip: usize| !stills.contains(&clip) && !mixed.contains(&clip) && !tl.clips[clip].backwards() && files[&clip].clear.is_none();
            let mut read: Vec<(&Source, u64)> = Vec::new();
            for (_, stack) in stacks.iter().enumerate().filter(|(offset, _)| drawn(*offset)) {
                for of in stack.iter().filter(|(clip, _)| suits(*clip)).map(|(clip, _)| &files[clip]) {
                    match read.iter_mut().find(|(known, _)| known.media == of.media) {
                        Some((_, pixels)) => *pixels += of.pixels(),
                        None => read.push((of, of.pixels())),
                    }
                }
            }
            read
        };
        if let Some(plan) = told.plan.as_mut() {
            told.long = [false, true].map(|draft| suited(draft).into_iter().filter(|(_, pixels)| *pixels >= PLANES_WORTH).map(|(of, _)| of.media.clone()).collect());
            let mut before = HashMap::new();
            for (offset, stack) in stacks.iter().enumerate() {
                if offset % 256 == 0 {
                    self.job.check()?;
                }
                // One like the frame before it is drawn once.
                let again = offset > 0 && keys[offset].is_some() && keys[offset] == keys[offset - 1];
                let shows = |i: usize| seats[offset][i].is_some() && scene.layers[i].covers(first + offset as i64);
                let layers: Vec<usize> = (0..scene.layers.len()).filter(|i| shows(*i)).collect();
                // What each 3D scene is there: only one that is not as in the frame before is drawn.
                let mut now = HashMap::new();
                for i in layers.iter().copied().filter(|i| matches!(scene.layers[*i].drawn.laid, Laid::Scene(..))) {
                    let films: Vec<Option<i64>> = screens.iter().filter(|s| s.layer == i).map(|s| s.frames[offset]).collect();
                    if let Some(key) = scene.layers[i].posed_key(first + offset as i64)? {
                        now.insert(i, (key, films));
                    }
                }
                let scenes = now.iter().filter(|(i, it)| before.get(*i) != Some(*it)).count();
                let filmed = now.values().any(|(_, films)| films.iter().any(Option::is_some));
                before = now;
                plan.push(forecast::Due { drawn: !(expected[offset] || direct[offset] || again), like: (stack.iter().map(|(clip, _)| *clip).collect(), layers), scenes, filmed });
            }
            return Ok((stacks, false));
        }
        // About to decode with keys made from a noted decoder: ask the decoder itself, and if it
        // is not the one noted, make the keys again with the one that will draw the frames.
        let decodes = stacks.iter().zip(&expected).zip(&filmed).any(|((stack, expected), filmed)| (!stack.is_empty() || *filmed) && !expected);
        if decodes && !keyed_decoder.is_empty() && self.decoder_id()? != keyed_decoder {
            return self.frames_held(conn, all, library, first, end, clean, one_by_one, these, told, sink);
        }

        let clock = timing::add("prepare: place the clips and make the keys", clock);
        if decodes {
            let shown = stacks.iter().zip(&expected).filter(|(_, expected)| !**expected).flat_map(|(stack, _)| stack.iter().map(|(clip, _)| *clip));
            let clips: HashSet<usize> = shown.collect();
            self.ask_matrices(library, clips.iter().flat_map(|clip| files.get(clip).into_iter().chain(mattes.get(clip))).chain(screens.iter().map(|s| &s.of)))?;
        }
        // Whether the card can make the colours of long stretches of video: not for the few frames
        // of a sheet. Asked beside this, and waited for where the first of them is opened.
        let mut colours = None;
        // A draft is made smaller by the card at the very end, so its clips are read as the film's are.
        let draft = matches!(self.coarse, Some(Coarse::Draft(_) | Coarse::Sample(_)));
        if decodes && !preview && !one_by_one && these.is_none() && (self.view.is_none() || draft) && !self.warm.live {
            let always = std::env::var("TOMADA_PLANES").is_ok_and(|v| v == "1");
            let of_the_film = self.long.take();
            let worth = |of: &Source, pixels: u64| of_the_film.as_ref().map_or(pixels >= PLANES_WORTH, |long| long.contains(&of.media));
            let long = suited(false).into_iter().filter(|(of, pixels)| worth(of, *pixels) || always).map(|(of, _)| of);
            let wait = if always || std::env::var("TOMADA_PLANES").is_ok_and(|v| v == "2") { FORM_WAIT * 60 } else { FORM_WAIT };
            colours = self.ask_forms(library, long)?.map(|(trial, asking)| (trial, std::time::Instant::now() + wait, asking));
        }
        timing::add("prepare: ask files about their colours", clock);
        // What stands still from frame to frame is drawn once; for a clean render, in that render.
        if let Some(renderer) = self.renderer.as_mut().filter(|_| clean) {
            renderer.forget();
        }
        told.keys.extend_from_slice(&keys);
        let how = &mut told.how;
        let mut composited = false;
        // The frame before, by key: a run of frames showing the same thing is drawn once.
        let mut memo: Option<(Key, Arc<Vec<u8>>)> = None;
        // Without keys, frames with no clip and no motion all look the same.
        let mut still: Option<Arc<Vec<u8>>> = None;
        let mut black: Option<Arc<Vec<u8>>> = None;
        // One decoder for each clip being read.
        let mut readers: HashMap<usize, FrameReader> = HashMap::new();
        // In a range each reads ahead on a thread of its own.
        let mut ahead: HashMap<usize, Ahead<Taken>> = HashMap::new();
        let mut matte_ahead: HashMap<usize, Ahead<Arc<Vec<u8>>>> = HashMap::new();
        let mut matte_readers: HashMap<usize, FrameReader> = HashMap::new();
        // Of a clip that goes backwards some frames are read at once, forwards, and shown from the last.
        let mut back: HashMap<usize, HashMap<i64, Arc<image::Rgba>>> = HashMap::new();
        let mut matte_back: HashMap<usize, HashMap<i64, Arc<Vec<u8>>>> = HashMap::new();
        // A shape that holds still is made into pixels once.
        let mut shapes: HashMap<usize, (mask::Values, mask::Fit, Arc<Vec<u8>>)> = HashMap::new();
        // The pictures of the clips showing now, each as large as it is read.
        let mut pictured: HashMap<usize, ((u32, u32), Arc<image::Rgba>)> = HashMap::new();
        let job = self.job.clone();
        // In a live preview a source frame that is in the picture twice, as over its own blurred copy, is read once.
        let live = self.warm.live && remember;
        // The frame the card is drawing while the next is prepared: its number, its key.
        let mut flying: Option<(i64, Option<Key>, Drawing)> = None;
        // Fetch it and pass it on, in its turn.
        macro_rules! land {
            () => {
                if let Some((k, key, drawing)) = flying.take() {
                    let rgb = Arc::new(self.landed(drawing)?);
                    let clock = timing::start();
                    sink(k, &rgb)?;
                    timing::add("encode: hand the frame on", clock);
                    if let Some(key) = key {
                        // A picture with a loop that did not end is drawn again each time, to say so each time.
                        if self.effects.spent.is_empty() {
                            self.keep_frame(&key, width, height, &rgb, preview);
                        }
                        memo = Some((key, rgb));
                    }
                }
            };
        }
        for (offset, stack) in stacks.iter().enumerate() {
            job.check()?;
            job.progress(offset as f64 / stacks.len() as f64, "drawing frames");
            let k = first + offset as i64;
            if passed[offset] {
                how.push(How::Direct);
                continue;
            }
            let key = keys[offset];
            // The same picture as the one being drawn: it is needed now.
            if key.is_some() && flying.as_ref().is_some_and(|(_, of, _)| *of == key) {
                land!();
            }
            if let Some(key) = key {
                if let Some((_, rgb)) = memo.as_ref().filter(|(held, _)| *held == key) {
                    let rgb = rgb.clone();
                    land!();
                    sink(k, &rgb)?;
                    memo = Some((key, rgb));
                    (composited, _) = (composited || !direct[offset], how.push(How::Reused));
                    continue;
                }
                let remembered = self.png_memo.as_ref().is_some_and(|m| m.key == key) && self.cache.as_mut().is_some_and(|cache| cache.has(&key));
                if let Some(m) = self.png_memo.as_ref().filter(|_| remembered) {
                    // The last PNG's frame, still in memory and still in the cache: no need to read it.
                    let rgb = m.rgb.clone();
                    land!();
                    sink(k, &rgb)?;
                    memo = Some((key, rgb));
                    (composited, _) = (composited || !direct[offset], how.push(How::Reused));
                    continue;
                }
                let cache = self.cache.as_mut().expect("keys are made only with a cache");
                if let Some(rgb) = cache.has(&key).then(|| cache.get(&key, width, height)).flatten().map(Arc::new) {
                    land!();
                    let clock = timing::start();
                    sink(k, &rgb)?;
                    timing::add("encode: hand the frame on", clock);
                    memo = Some((key, rgb));
                    (composited, _) = (composited || !direct[offset], how.push(How::Reused));
                    continue;
                }
            }
            if stack.is_empty() {
                let (_, plan) = planned(offset, Vec::new())?;
                if direct[offset] {
                    land!();
                    sink(k, black.get_or_insert_with(|| Arc::new(vec![0; width as usize * height as usize * 3])))?;
                    how.push(How::Direct);
                    continue;
                }
                if key.is_some() || moving {
                    self.show_films(&scene, library, &mut screens, offset, &expected, remember)?;
                    let drawing = self.composite_ahead(&scene, None, &[], &seats[offset], at(k), &plan)?;
                    land!();
                    flying = Some((k, key, drawing));
                    if one_by_one {
                        land!();
                    }
                    (composited, _) = (true, how.push(How::Rendered));
                    continue;
                }
                land!();
                if still.is_none() {
                    still = Some(Arc::new(self.composite(&scene, None, &[], &seats[offset], at(k), &plan)?));
                }
                sink(k, still.as_ref().expect("drawn above"))?;
                (composited, _) = (true, how.push(How::Rendered));
                continue;
            }
            // Expected from the cache, and not there after all, or not whole: this frame is decoded
            // too, so its files are asked what the others were.
            if expected[offset] {
                self.ask_matrices(library, stack.iter().flat_map(|(clip, _)| files.get(clip).into_iter().chain(mattes.get(clip))))?;
            }
            // A preview is likely asked for again, after an edit: its source frames are kept in
            // memory, and those found there are not decoded. A clean one has no part in that.
            let mut held: HashMap<(String, i64), Arc<image::Rgba>> = HashMap::new();
            // Clips of which there is nothing to show yet.
            let mut absent: HashSet<usize> = HashSet::new();
            if preview && !direct[offset] {
                // While a live preview plays, the next frame of such a clip is one before this one.
                let live_back = self.warm.live && remember && self.soft.is_none();
                // It is shown from small copies, which are made in good time; without one, a few are read at once.
                let sharing: usize = stack.iter().map(|(clip, _)| &tl.clips[*clip]).filter(|c| c.backwards()).map(|c| 1 + c.mask.as_ref().is_some_and(|m| m.matte.is_some()) as usize).sum();
                let mut copied: HashMap<(String, i64), Arc<image::Rgba>> = HashMap::new();
                let mut wanted: Vec<(&Source, i64)> = Vec::new();
                // The source frames that the clip of each of them shows: another clip may show another shot of the file.
                let mut within: HashMap<(String, i64), (i64, i64)> = HashMap::new();
                for (clip, source) in stack {
                    let c = &tl.clips[*clip];
                    let shot = |is_matte: bool| -> Result<(i64, i64)> {
                        if c.still {
                            return Ok((0, i64::MAX));
                        }
                        let index = &library[&c.media].index;
                        let end = c.duration.minus(Time::int(1).over(tl.frame_rate)?)?.max(Time::ZERO);
                        let (mut a, mut b) = (c.frame_at(index, Time::ZERO)?, c.frame_at(index, end)?);
                        if is_matte {
                            let k = first + offset as i64;
                            let of = |frame: i64| Ok::<_, Error>(mask::matte_frame(tl, *clip, library, frame, k)?.map_or(0, |(_, frame)| frame));
                            (a, b) = (of(a)?, of(b)?);
                        }
                        Ok((a.min(b), a.max(b)))
                    };
                    let own = (!stills.contains(clip)).then(|| (&files[clip], *source));
                    let matte = matte_of(*clip, *source, offset)?.map(|frame| (&mattes[clip], frame));
                    for ((of, frame), is_matte) in own.map(|o| (o, false)).into_iter().chain(matte.map(|m| (m, true))) {
                        if live_back && self.warm.playing {
                            within.insert((of.name(), frame), shot(is_matte)?);
                        }
                        // Too many play at once for this one to have a decoder. It holds still where its copy is not
                        // made yet, and stays away where there is none at all: the others play on. Not in the first
                        // picture, which is waited for.
                        let key = (c.id.clone(), is_matte);
                        if live_back && self.warm.playing && !c.backwards() && self.from_small.contains(&key) {
                            // Asked before it is looked for, as the last one comes just before the piece is done.
                            let can = self.small.coming(&of.copies(), frame);
                            let coming = can && !self.warm.arriving;
                            let mut copy = self.small.get(&of.copies(), frame);
                            if copy.is_none() && coming {
                                let shot = within[&(of.name(), frame)];
                                copy = self.small.nearest(&of.copies(), frame, shot).or_else(|| self.begun_with.nearest(&of.copies(), frame, shot).map(|made| image::Rgba::clone(&made)));
                            }
                            // One that could not be made: from now on this clip is read from its file.
                            if copy.is_none() && !can {
                                self.from_small.remove(&key);
                            }
                            if copy.is_some() || coming {
                                let copy = copy.unwrap_or_else(|| {
                                    let under = !is_matte && place(*clip, offset).plain(scene.canvas);
                                    if !under && !is_matte {
                                        absent.insert(*clip);
                                    }
                                    image::Rgba { width: 2, height: 2, data: Arc::new([0, 0, 0, if under { 255 } else { 0 }].repeat(4)) }
                                });
                                copied.insert((of.name(), frame), Arc::new(copy));
                                continue;
                            }
                        }
                        if live_back && c.backwards() {
                            if let Some(copy) = self.warm.playing.then(|| self.small.get_soon(&of.copies(), frame, COPY_WAIT)).flatten() {
                                copied.insert((of.name(), frame), Arc::new(copy));
                                continue;
                            }
                            let shown = |k: i64| {
                                let into = Time::int(k).over(tl.frame_rate).and_then(|t| t.minus(c.start)).ok().filter(|into| *into < c.duration)?;
                                let frame = c.frame_at(&library[&c.media].index, into).ok()?;
                                if is_matte { mask::matte_frame(tl, *clip, library, frame, k).ok()?.map(|(_, frame)| frame) } else { Some(frame) }
                            };
                            let coming = (first + offset as i64..).map_while(shown);
                            self.before_it(of, &library[&of.media], frame, coming, sharing)?;
                        }
                        wanted.push((of, frame));
                    }
                }
                // Late already: a decoder that has no picture yet is not waited for where there is a copy of this one.
                if live_back && self.hurried && self.warm.playing && !self.warm.arriving {
                    let wants: Vec<Want> = wanted.iter().map(|(of, frame)| Want { of, frame: *frame, within: self.warm.reach(of) }).collect();
                    let mut shows = self.warm.show(&wants).into_iter();
                    wanted.retain(|(of, frame)| {
                        if shows.next() == Some(true) || self.sources.get(&of.name(), *frame).is_some() {
                            return true;
                        }
                        let Some(copy) = self.small.get(&of.copies(), *frame) else { return true };
                        copied.insert((of.name(), *frame), Arc::new(copy));
                        false
                    });
                }
                // A clip shown from its original gives the same frame to one that is not.
                copied.retain(|(name, frame), _| !wanted.iter().any(|(of, f)| f == frame && of.name() == *name));
                held = match self.soft.take() {
                    Some(small) => small,
                    None => self.held(&wanted, &within, library, remember)?,
                };
                held.extend(copied);
            }
            if preview && !direct[offset] {
                self.begin_films(&scene, library, &mut screens, offset, remember)?;
            }
            // A clip that has left the picture is done with.
            readers.retain(|clip, _| stack.iter().any(|(c, _)| c == clip));
            matte_readers.retain(|clip, _| stack.iter().any(|(c, _)| c == clip));
            back.retain(|clip, _| stack.iter().any(|(c, _)| c == clip));
            matte_back.retain(|clip, _| stack.iter().any(|(c, _)| c == clip));
            ahead.retain(|clip, _| stack.iter().any(|(c, _)| c == clip));
            matte_ahead.retain(|clip, _| stack.iter().any(|(c, _)| c == clip));
            pictured.retain(|clip, _| stack.iter().any(|(c, _)| c == clip));
            for (clip, _) in stack {
                let Some(size) = still_size(*clip, offset).filter(|size| pictured.get(clip).is_none_or(|p| p.0 != *size)) else { continue };
                let of = &files[clip];
                let video = library[&of.media].info.video.clone().expect("a picture has a size");
                let clock = timing::start();
                // A clean render has no part in what is remembered.
                let made = match clean {
                    true => Arc::new(crate::still::read(&of.file, &video, size)?),
                    false => self.pictures.get(&Wanted { media: of.media.clone(), file: of.file.clone(), video, size })?,
                };
                timing::add("decode: read a picture", clock);
                pictured.insert(*clip, (size, made));
            }
            // One may have a matte all the same, which plays by the picture's own clock.
            for (clip, source) in stack.iter().copied().filter(|(clip, _)| stills.contains(clip)) {
                let Some(frame) = matte_of(clip, source, offset)? else { continue };
                let of = &mattes[&clip];
                if !held.contains_key(&(of.media.clone(), frame)) && !matte_readers.get(&clip).is_some_and(|r| r.reaches(frame)) {
                    // To the last frame of the run that is not expected from the cache, as for a video.
                    let run = stacks[offset..].iter().enumerate().filter(|(i, _)| !passed[offset + i]).take_while(|(_, s)| s.iter().any(|(c, _)| *c == clip)).filter(|(i, _)| !expected[offset + i]);
                    let mut frames = run.map(|(i, _)| matte_of(clip, source, offset + i)).collect::<Result<Vec<_>>>()?.into_iter().flatten().chain([frame]).collect::<Vec<_>>();
                    frames.sort_unstable();
                    frames.dedup();
                    let among = these.filter(|_| !preview).map(|_| &frames[..]);
                    matte_readers.insert(clip, self.reader(of, &library[&of.media], frame, *frames.last().expect("the frame itself"), preview, among)?);
                }
            }
            for (nth, (clip, source)) in stack.iter().copied().enumerate().filter(|(_, (clip, _))| !stills.contains(clip)) {
                // One decoder per run of frames with the same clip in them. It stops
                // at the last frame of the run that is not expected from the cache.
                let run = || stacks[offset..].iter().enumerate().filter(|(i, _)| !passed[offset + i]).map_while(|(i, s)| s.iter().find(|(c, _)| *c == clip).map(|(_, f)| (i, *f))).filter(|(i, _)| *i == 0 || !expected[offset + i]).map(|(_, f)| f);
                if !preview && tl.clips[clip].backwards() {
                    // As many as there is room for, among the clips that show with it.
                    let sharing = stacks[offset..].iter().take_while(|s| s.iter().any(|(c, _)| *c == clip)).map(Vec::len).max().unwrap_or(1);
                    let room = |of: &Source| backwards_at_once(READ_AHEAD_BYTES / sharing.max(1), of.pixels());
                    if !back.get(&clip).is_some_and(|b| b.contains_key(&source)) {
                        // Those of before go first.
                        back.remove(&clip);
                        let of = &files[&clip];
                        let made = self.some_frames(of, &library[&of.media], run(), room(of), |read| Arc::new(of.picture(read)))?;
                        back.insert(clip, made);
                    }
                    if let Some(first) = matte_of(clip, source, offset)? {
                        if !matte_back.get(&clip).is_some_and(|b| b.contains_key(&first)) {
                            matte_back.remove(&clip);
                            let of = &mattes[&clip];
                            let frames = run().map(|f| matte_of(clip, f, offset)).collect::<Result<Vec<_>>>()?;
                            let made = self.some_frames(of, &library[&of.media], frames.into_iter().flatten(), room(of), |read| Arc::new(mask::brightness(read, 3)))?;
                            matte_back.insert(clip, made);
                        }
                    }
                    continue;
                }
                // The form its frames are read in, when the card makes RGB8 of them: only where every
                // one of the stretch is drawn.
                let planes = match &colours {
                    Some((trial, until, _)) if files[&clip].clear.is_none() && !readers.contains_key(&clip) && !ahead.get(&clip).is_some_and(|a| a.reaches(source)) => {
                        let mut shown = stacks[offset..].iter().enumerate().filter(|(i, _)| !passed[offset + i]).take_while(|(_, s)| s.iter().any(|(c, _)| *c == clip)).map(|(i, _)| offset + i);
                        let drawn = shown.all(|at| (at != offset && expected[at]) || !direct[at]);
                        let left = || until.saturating_duration_since(std::time::Instant::now());
                        let clock = timing::start();
                        let form = loop {
                            if !drawn {
                                break None;
                            }
                            job.check()?;
                            let step = left().min(std::time::Duration::from_millis(50));
                            match (self.forms.of(&files[&clip].media, step), trial.passed(step)) {
                                (Some(None), _) | (_, Some(false)) => break None,
                                (Some(form), Some(true)) => break form,
                                _ if left().is_zero() => break None,
                                _ => {}
                            }
                        };
                        timing::add("prepare: wait for a file's form", clock);
                        form
                    }
                    _ => None,
                };
                // How many frames wait for their turn, when they are kept in that form.
                let ahead_of = |planes: Option<usize>| {
                    // Four bytes to a pixel with transparency where there are three without.
                    let pixels = |of: &Source| of.width as usize * of.height as usize * if of.clear.is_some() { 4 } else { 3 } / 3;
                    let sharing = stacks[offset..].iter().zip(&passed[offset..]).filter(|(_, passed)| !**passed).map(|(s, _)| s).take_while(|s| s.iter().any(|(c, _)| *c == clip)).map(Vec::len).max().unwrap_or(1);
                    frames_ahead(sharing, pixels(&files[&clip]), planes, mattes.get(&clip).map_or(0, pixels))
                };
                // Some forms are larger than RGB8. One that leaves no room to read ahead is not worth it.
                let planes = planes.filter(|p| ahead_of(Some(p.bytes())) > 0 || ahead_of(None) == 0);
                // Read on a thread beside this one, or here: a clip stays with what it began with.
                let waiting = if preview || readers.contains_key(&clip) {
                    0
                } else if ahead.get(&clip).is_some_and(|a| a.reaches(source)) {
                    1
                } else {
                    ahead_of(planes.as_ref().map(|p| p.bytes())).max(ahead.contains_key(&clip) as usize)
                };
                // Of frames apart from each other only those are read, however large, on a thread that
                // a cancel can end while it is still on its way to the next.
                let apart = these.is_some() || tl.clips[clip].speeds()?.1 >= Time::int(2);
                if waiting > 0 || (apart && !preview) {
                    let rising = |mut frames: Vec<i64>| {
                        frames.sort_unstable();
                        frames.dedup();
                        if apart {
                            frames.truncate(APART);
                        }
                        frames
                    };
                    if !ahead.get(&clip).is_some_and(|a| a.reaches(source)) {
                        let of = &files[&clip];
                        let shape = of.clone();
                        // Which of them go out as they are and which are drawn.
                        let mut uses: HashMap<i64, (bool, bool)> = HashMap::new();
                        let shown = stacks[offset..].iter().enumerate().filter(|(i, _)| !passed[offset + i]).map_while(|(i, s)| s.iter().find(|(c, _)| *c == clip).map(|(_, f)| (i, *f)));
                        for (i, frame) in shown.filter(|(i, _)| *i == 0 || !expected[offset + i]) {
                            let of = uses.entry(frame).or_default();
                            (of.0, of.1) = (of.0 || direct[offset + i], of.1 || !direct[offset + i]);
                        }
                        let frames = rising(uses.keys().copied().collect());
                        let last = *frames.last().expect("the frame itself");
                        let among = apart.then_some(&frames[..]);
                        let reader = match &planes {
                            Some(shape) => self.planes_reader(of, &library[&of.media], shape, source, last, among)?,
                            None => self.reader(of, &library[&of.media], source, last, false, among)?,
                        };
                        ahead.remove(&clip);
                        let (plain, forms) = (reader.plain(), self.forms.clone());
                        let told = std::cell::Cell::new(false);
                        ahead.insert(clip, Ahead::new(reader, frames, waiting, move |frame, read| {
                            let still = plain.as_ref().is_some_and(|still| still.load(std::sync::atomic::Ordering::SeqCst));
                            if planes.is_some() && !still && !told.replace(true) {
                                forms.refuse(&shape.media);
                            }
                            if let Some(shape) = planes.as_ref().filter(|_| still) {
                                return Taken { rgb: None, drawn: Some(Pixels::Planes(yuv::Planes { shape: shape.clone(), data: Arc::new(read.to_vec()) })) };
                            }
                            let (whole, drawn) = uses.get(&frame).copied().unwrap_or((true, true));
                            // One with transparency never goes out as it is.
                            let clear = shape.clear.is_some();
                            Taken { rgb: (whole && !clear).then(|| Arc::new(read.to_vec())), drawn: (drawn || clear).then(|| Pixels::Rgba(Arc::new(shape.picture(read)))) }
                        }));
                    }
                    if let Some(first) = matte_of(clip, source, offset)? {
                        if !matte_ahead.get(&clip).is_some_and(|a| a.reaches(first)) {
                            let of = &mattes[&clip];
                            let frames = rising(run().map(|f| matte_of(clip, f, offset)).collect::<Result<Vec<_>>>()?.into_iter().flatten().filter(|f| *f >= first).collect());
                            let reader = self.reader(of, &library[&of.media], first, *frames.last().expect("the frame itself"), false, apart.then_some(&frames[..]))?;
                            matte_ahead.remove(&clip);
                            matte_ahead.insert(clip, Ahead::new(reader, frames, waiting, |_, rgb| Arc::new(mask::brightness(rgb, 3))));
                        }
                    }
                    continue;
                }
                let twice = live && stack[..nth].iter().any(|(c, s)| *s == source && files[c] == files[&clip]);
                if !twice && !held.contains_key(&(files[&clip].name(), source)) && !readers.get(&clip).is_some_and(|r| r.reaches(source)) {
                    let last = run().max().unwrap_or(source);
                    readers.insert(clip, self.reader(&files[&clip], &library[&tl.clips[clip].media], source, last, preview, None)?);
                }
                if let Some(first) = matte_of(clip, source, offset)? {
                    let hash = tl.clips[clip].mask.as_ref().and_then(|m| m.matte.as_ref()).expect("a clip with a matte frame has a matte");
                    let mut before = stack[..nth].iter().filter(|(c, _)| live && mattes.get(c) == mattes.get(&clip));
                    let twice = before.any(|(c, s)| matches!(matte_of(*c, *s, offset), Ok(Some(frame)) if frame == first));
                    if !twice && !held.contains_key(&(hash.clone(), first)) && !matte_readers.get(&clip).is_some_and(|r| r.reaches(first)) {
                        let last = matte_of(clip, run().max().unwrap_or(source), offset)?.unwrap_or(first).max(first);
                        matte_readers.insert(clip, self.reader(&mattes[&clip], &library[hash], first, last, preview, None)?);
                    }
                }
            }
            if direct[offset] {
                let (clip, source) = stack[0];
                let clock = timing::start();
                let rgb = &match ahead.get_mut(&clip) {
                    _ if back.contains_key(&clip) => Taken { rgb: None, drawn: back[&clip].get(&source).cloned().map(Pixels::Rgba) }.whole()?,
                    Some(ahead) => ahead.frame_unless(source, &|| job.check())?.whole()?,
                    None => Arc::new(readers.get_mut(&clip).expect("opened above").frame(source)?.to_vec()),
                };
                timing::add("decode: read a source frame", clock);
                land!();
                let clock = timing::start();
                sink(k, rgb)?;
                timing::add("encode: hand the frame on", clock);
                how.push(How::Direct);
                if let Some(key) = key {
                    self.keep_frame(&key, width, height, rgb, preview);
                }
                continue;
            }
            let sources = &mut self.sources;
            let mut read: HashMap<(String, i64), Arc<image::Rgba>> = HashMap::new();
            // One frame of a clip's media or of its matte: from memory, or read now and then kept there.
            let mut take = |of: &Source, frame: i64, reader: Option<&mut FrameReader>| -> Result<Arc<image::Rgba>> {
                let named = (of.name(), frame);
                if let Some(picture) = held.get(&named).or_else(|| read.get(&named)) {
                    return Ok(picture.clone());
                }
                let clock = timing::start();
                let rgb = reader.expect("opened above").frame(frame)?;
                let clock = timing::add("decode: read a source frame", clock);
                let made = Arc::new(of.picture(rgb));
                timing::add("cpu: RGB to RGBA", clock);
                stall::stage("making the pictures");
                if remember {
                    sources.put(&of.name(), frame, &made);
                }
                if live {
                    read.insert(named, made.clone());
                }
                Ok(made)
            };
            let mut picture = |clip: usize, source: i64| {
                if let Some((_, made)) = pictured.get(&clip) {
                    return Ok(Pixels::Rgba(made.clone()));
                }
                if let Some(made) = back.get(&clip).and_then(|b| b.get(&source)) {
                    return Ok(Pixels::Rgba(made.clone()));
                }
                let Some(ahead) = ahead.get_mut(&clip) else { return take(&files[&clip], source, readers.get_mut(&clip)).map(Pixels::Rgba) };
                let clock = timing::start();
                let made = ahead.frame_unless(source, &|| job.check())?.drawn(files[&clip].given().0, files[&clip].given().1)?;
                timing::add("decode: wait for a source frame", clock);
                Ok(made)
            };
            let (under, over) = split(offset, stack);
            let (over, plan) = planned(offset, over)?;
            let under = match under {
                Some((clip, source)) => Some(picture(clip, source)?),
                None => None,
            };
            let mut pictures: Vec<Picture> = Vec::new();
            let mut kept_mattes: Vec<(String, i64, Arc<image::Rgba>)> = Vec::new();
            for (clip, source, mut placed) in over {
                let image = picture(clip, source)?;
                placed.clear |= absent.contains(&clip);
                let mask = match (&tl.clips[clip].mask, placed.mask) {
                    (Some(m), Some(values)) => {
                        let fit = mask::Fit::new(placed.width, placed.height, &values, m.matte.is_none());
                        let image = match (scene.masks.get(&clip), shapes.get(&clip)) {
                            (Some(_), Some((v, f, alpha))) if (*v, *f) == (values, fit) => mask::Image { alpha: alpha.clone(), width: fit.width + 2 * fit.margin, height: fit.height + 2 * fit.margin, fit, invert: m.invert, edge: mask::Edge::default() },
                            (Some(laid), _) => {
                                let image = match live {
                                    true => self.painted.image(laid, m, &values, fit, (placed.width, placed.height), scene.canvas)?,
                                    false => laid.image(&values, fit, placed.width, placed.height, scene.canvas, m.invert)?,
                                };
                                shapes.insert(clip, (values, fit, image.alpha.clone()));
                                image
                            }
                            (None, _) => {
                                let frame = matte_of(clip, source, offset)?.ok_or_else(|| Error::new(Code::Corrupt, format!("the mask of clip {:?} has neither shape nor matte", tl.clips[clip].id)))?;
                                let mut size = (mattes[&clip].width, mattes[&clip].height);
                                let before = kept_mattes.iter().find(|(of, f, _)| live && *f == frame && Some(of) == m.matte.as_ref()).map(|(_, _, made)| made.clone());
                                let alpha = match (matte_ahead.get_mut(&clip), held.get(&(m.matte.clone().unwrap_or_default(), frame)).or(before.as_ref())) {
                                    _ if matte_back.get(&clip).is_some_and(|b| b.contains_key(&frame)) => matte_back[&clip][&frame].clone(),
                                    (Some(ahead), _) => ahead.frame_unless(frame, &|| job.check())?,
                                    (None, Some(matte)) => {
                                        size = (matte.width, matte.height);
                                        Arc::new(mask::brightness(&matte.data, 4))
                                    }
                                    (None, None) => {
                                        let rgb = matte_readers.get_mut(&clip).expect("opened above").frame(frame)?;
                                        if remember {
                                            let made = image::Rgba { width: mattes[&clip].width, height: mattes[&clip].height, data: Arc::new(image::rgba_of(rgb)) };
                                            kept_mattes.push((m.matte.clone().unwrap_or_default(), frame, Arc::new(made)));
                                        }
                                        Arc::new(mask::brightness(rgb, 3))
                                    }
                                };
                                mask::Image { alpha, width: size.0, height: size.1, fit, invert: m.invert, edge: mask::Edge::default() }
                            }
                        };
                        Some(mask::Image { edge: mask::Edge::new(m, &values), ..image })
                    }
                    _ => None,
                };
                pictures.push((image, placed, steps(clip, offset)?, mask, join(clip, offset)?, smear(clip, offset, &plan)?));
            }
            kept_mattes.iter().for_each(|(media, frame, made)| self.sources.put(media, *frame, made));
            if live && self.warm.playing && self.warm.arriving {
                for (clip, source) in stack {
                    let matte = matte_of(*clip, *source, offset)?.map(|frame| (&mattes[clip], frame, true));
                    for (of, frame, is_matte) in Some((&files[clip], *source, false)).into_iter().chain(matte) {
                        if !self.from_small.contains(&(tl.clips[*clip].id.clone(), is_matte)) {
                            continue;
                        }
                        let named = (of.name(), frame);
                        let Some(made) = held.get(&named).or_else(|| read.get(&named)).cloned().or_else(|| self.sources.get(&named.0, frame)) else { continue };
                        let (w, h) = crate::small::size(made.width, made.height);
                        let whole = PixelRect { x0: 0, y0: 0, x1: made.width, y1: made.height };
                        let data = crate::picture::sized(made.width, &made.data, 4, whole, (w, h));
                        self.begun_with.put(&of.copies(), frame, &Arc::new(image::Rgba { width: w, height: h, data: Arc::new(data) }));
                    }
                }
            }
            self.show_films(&scene, library, &mut screens, offset, &expected, remember)?;
            // The card starts on this frame before the one before it is fetched.
            let drawing = self.composite_ahead(&scene, under.as_ref().map(Pixels::image), &pictures, &seats[offset], at(k), &plan)?;
            land!();
            flying = Some((k, key, drawing));
            if one_by_one {
                land!();
            }
            (composited, _) = (true, how.push(How::Rendered));
        }
        land!();
        timing::report("frames", end - first);
        let clock = timing::start();
        // Keep the decoders that have frames left, for a request that follows on. A few at most.
        for (clip, reader) in readers {
            if reader.unfinished() {
                self.warm.keep(files[&clip].clone(), reader);
            }
        }
        for (clip, reader) in matte_readers {
            if reader.unfinished() {
                self.warm.keep(mattes[&clip].clone(), reader);
            }
        }
        for s in screens {
            // One that has come to its end goes on giving its last frame, which a live preview may ask for again.
            if let Some(reader) = s.reader.filter(|r| self.warm.live || r.unfinished()) {
                self.warm.keep(s.of, reader);
            }
        }
        timing::add("decode: stop the decoders", clock);
        Ok((stacks, composited))
    }

    /// The videos on the 3D scenes of `scene`, and what each shows in these output frames where
    /// `seen(place among them, layer)` says that the layer is in the picture.
    fn screens(&mut self, scene: &Scene, library: &Library, frames: &[i64], seen: impl Fn(usize, usize) -> bool, apart: bool, folders: &mut HashMap<PathBuf, PathBuf>) -> Result<Vec<Screen>> {
        let mut out = Vec::new();
        for (i, layer) in scene.layers.iter().enumerate() {
            let (Laid::Scene(laid, _), Some(_)) = (&layer.drawn.laid, &layer.drawn.poser) else { continue };
            let count = laid.videos().count();
            // An edit has checked it, a stranger's project has not.
            let pixels = laid.videos().filter_map(|(_, v)| library.get(&v.media)?.info.video.as_ref()).map(|v| v.width as u64 * v.height as u64).sum();
            crate::solid::videos_fit(count, pixels)?;
            for (part, video) in laid.videos() {
                let missing = || Error::new(Code::NotFound, format!("part {part:?} of layer {:?} shows media {}, which is not imported in this project", layer.drawn.id, video.media));
                let media = library.get(&video.media).ok_or_else(missing)?;
                let info = media.info.video.as_ref().ok_or_else(missing)?;
                let shows = |(at, k): (usize, &i64)| match layer.seconds(*k)?.filter(|_| seen(at, i) && layer.covers(*k)) {
                    Some(seconds) => video.frame(&media.index, seconds, info.end).map(Some),
                    None => Ok(None),
                };
                let frames = frames.iter().enumerate().map(shows).collect::<Result<Vec<_>>>()?;
                if let Some(shown) = frames.iter().flatten().next() {
                    let mut of = shared(film_source(&media.info, info, self.locate_in(&media.info, folders)?), count, laid.is_sheet(part));
                    if self.passing {
                        of = self.at_size(&of, *shown, ReadAs::There);
                    }
                    out.push(Screen { layer: i, part: part.clone(), of, frames, apart: apart || video.speed >= Time::int(2), reader: None, ahead: None, beside: None });
                }
            }
        }
        Ok(out)
    }

    /// Begin to read what the videos on 3D scenes show in a preview, so that it is there when its clips are.
    fn begin_films(&mut self, scene: &Scene, library: &Library, screens: &mut [Screen], offset: usize, remember: bool) -> Result<()> {
        let mut begun = HashSet::new();
        for s in screens {
            let Some(frame) = s.frames[offset].filter(|frame| !shows_already(scene, s, *frame)) else { continue };
            // On two surfaces the same one is read once: the second finds it in memory.
            if remember && (self.sources.has(&s.of.name(), frame) || !begun.insert((s.of.name(), frame))) {
                continue;
            }
            self.ask_matrices(library, [&s.of].into_iter())?;
            let (of, mut reader) = (s.of.clone(), self.reader(&s.of, &library[&s.of.media], frame, frame, remember, None)?);
            s.beside = Some(crate::memory::thread(move || {
                let made = reader.frame(frame).map(|read| of.picture(read));
                (reader, made)
            })?);
        }
        Ok(())
    }

    /// Read what the videos on 3D scenes show in the frame at `offset` of a range, and put it into `scene`.
    /// Each has a decoder that goes on through the range. With `remember` they are kept in memory, as the
    /// footage of any preview.
    fn show_films(&mut self, scene: &Scene, library: &Library, screens: &mut [Screen], offset: usize, expected: &[bool], remember: bool) -> Result<()> {
        // With the clips below them, which read ahead as well.
        let (share, job) = (screens.len() + 1, self.job.clone());
        for s in screens {
            let Some(frame) = s.frames[offset] else { continue };
            if shows_already(scene, s, frame) {
                continue;
            }
            let clock = timing::start();
            let named = s.of.name();
            let range = s.frames.len() > 1 && !remember;
            let picture = match self.sources.get(&named, frame).filter(|_| remember) {
                Some(made) => on_surface(&s.of, image::Rgba::clone(&made)),
                None => {
                    let made = s.beside.take().map(|read| read.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)));
                    if made.is_none() && !s.ahead.as_ref().is_some_and(|a| a.reaches(frame)) && !s.reader.as_ref().is_some_and(|r| r.reaches(frame)) {
                        // As far as it goes on in the file, without what is expected from the cache.
                        let mut wanted = vec![frame];
                        for (next, _) in s.frames[offset..].iter().zip(&expected[offset..]).filter(|(_, expected)| !**expected) {
                            match (next, wanted[wanted.len() - 1]) {
                                (Some(next), last) if *next > last => wanted.push(*next),
                                (Some(next), last) if *next < last => break,
                                _ => {}
                            }
                        }
                        let among = s.apart && !remember;
                        if among {
                            wanted.truncate(APART);
                        }
                        (s.reader, s.ahead) = (None, None);
                        // A project from before it was kept, or a frame that was to come from the cache.
                        self.ask_matrices(library, [&s.of].into_iter())?;
                        let last = wanted[wanted.len() - 1];
                        let reader = self.reader(&s.of, &library[&s.of.media], frame, last, remember, among.then_some(&wanted[..]))?;
                        if range {
                            let (of, waiting) = (s.of.clone(), frames_ahead(share, s.of.pixels() as usize, None, 0));
                            s.ahead = Some(Ahead::new(reader, wanted, waiting, move |_, read| on_surface(&of, of.picture(read))));
                        } else {
                            s.reader = Some(reader);
                        }
                    }
                    match &mut s.ahead {
                        Some(ahead) => ahead.frame_unless(frame, &|| job.check())?,
                        None => {
                            let made = match made {
                                Some((reader, made)) => {
                                    s.reader = Some(reader);
                                    made?
                                }
                                None => s.of.picture(s.reader.as_mut().expect("opened above").frame(frame)?),
                            };
                            if remember {
                                self.sources.put(&named, frame, &Arc::new(made.clone()));
                            }
                            on_surface(&s.of, made)
                        }
                    }
                }
            };
            // Named with whether it was read with its transparency: imported again, a file may have some.
            let shown = crate::solid::Shown { media: named, frame, picture };
            scene.shown.borrow_mut().entry(s.layer).or_default().insert(s.part.clone(), shown);
            timing::add("decode: a video on a surface", clock);
        }
        Ok(())
    }

    /// Store a drawn frame in the cache: for a preview now, as its file is the
    /// same PNG; in a range while the next frames are drawn.
    fn keep_frame(&mut self, key: &Key, width: u32, height: u32, rgb: &Arc<Vec<u8>>, preview: bool) {
        let cache = self.cache.as_mut().expect("keys are made only with a cache");
        match preview {
            true => cache.put(key, width, height, rgb),
            false => cache.put_later(key, width, height, rgb),
        }
    }

    /// Ask the files of `media` that are about to be decoded what they say of
    /// their colours, where that matters and their index does not hold it:
    /// all at once, and only the first time a project from before it was
    /// kept is drawn by this engine.
    fn ask_matrices<'a>(&mut self, library: &Library, sources: impl Iterator<Item = &'a Source>) -> Result<()> {
        let mut asked: HashMap<&String, &PathBuf> = HashMap::new();
        for of in sources {
            if self.matrix(&library[&of.media]).is_err() {
                asked.insert(&of.media, &of.file);
            }
        }
        if asked.is_empty() {
            return Ok(());
        }
        stall::stage("asking files about their colours");
        let (hashes, files): (Vec<&String>, Vec<PathBuf>) = asked.into_iter().map(|(hash, file)| (hash, file.clone())).unzip();
        let said: Vec<(String, String)> = hashes.into_iter().cloned().zip(media::matrices(&files)?).collect();
        // A project that cannot be written to is asked about again by the next process.
        if let Some(Ok(mut conn)) = self.stamps.0.as_ref().map(|p| store::open(p)) {
            let _ = store::set_media_matrices(&mut conn, &said);
        }
        self.matrices.extend(said);
        Ok(())
    }

    /// Ask for the forms of the frames of `sources`, and try the card out, each only
    /// once and without waiting. Files are asked until what is returned is let
    /// go. `None`: FFmpeg makes the colours of all.
    fn ask_forms<'a>(&mut self, library: &Library, sources: impl Iterator<Item = &'a Source>) -> Result<Option<(yuv_pass::Trial, media::Asking)>> {
        // For tests and for comparing: `0` never, `1` always, however short
        // the film, whatever the card and however long it takes to say. `2`: as
        // `1`, and of films that are long enough, as usual.
        let said = std::env::var("TOMADA_PLANES").unwrap_or_default();
        let forced = matches!(said.as_str(), "1" | "2");
        let mut files = Vec::new();
        for of in sources.filter(|_| said != "0") {
            files.push(media::Askable { media: of.media.clone(), file: of.file.clone(), width: of.width, height: of.height, matrix: self.matrix(&library[&of.media])? });
        }
        if files.is_empty() {
            return Ok(None);
        }
        // The note that a card is being tried is kept for all of the person's projects, or else beside
        // the cache. Where there is no place for one it is not tried: a driver that takes the engine
        // down would do so at every export.
        let own = crate::session::local().map(|dir| dir.join("cards")).filter(|dir| std::fs::create_dir_all(dir).is_ok());
        let marks: Vec<PathBuf> = own.into_iter().chain(self.cache.as_ref().map(|cache| cache.dir().to_path_buf())).collect();
        // Forced it leaves no note.
        let marks = (!forced).then_some(&marks[..]);
        let renderer = self.renderer()?;
        // A card that is the processor itself has nothing to give.
        if renderer.adapter().software && !forced {
            return Ok(None);
        }
        let trial = renderer.try_colours(!forced, marks);
        Ok(Some((trial, self.forms.ask(files))))
    }

    /// A decoder of `of` that gives its frames as they are.
    fn planes_reader(&mut self, of: &Source, media: &timeline::Media, shape: &Arc<yuv::Shape>, first: i64, last: i64, among: Option<&[i64]>) -> Result<FrameReader> {
        let clock = timing::start();
        self.frame_starts += 1;
        self.planes_starts += 1;
        let reader = FrameReader::open_planes(&of.file, shape, first, last, among, &media.index);
        timing::add("decode: start a decoder for the card", clock);
        reader
    }

    /// What a file says of its colours. An error where that decides how it is
    /// read and nobody has asked: a guess would draw wrong colours, and the
    /// cache would keep them as right.
    fn matrix(&self, media: &timeline::Media) -> Result<Option<String>> {
        let said = media.index.matrix.as_ref().or_else(|| self.matrices.get(&media.info.hash));
        if said.is_none() && media.info.video.as_ref().is_some_and(media::asks_matrix) {
            return Err(Error::new(Code::Media, format!("media {:?} (sha256 {}) was not asked what its colours were made with", media.info.name, media.info.hash)));
        }
        Ok(said.cloned())
    }

    /// The source frames of `wanted` that are in memory. When more are
    /// missing than decoders are kept for (stepping through a frame of a few
    /// clips is quicker with those), the missing ones are decoded here, many
    /// at once, and are among them. Without `remember` the memory is neither
    /// read nor filled.
    fn held(&mut self, wanted: &[(&Source, i64)], within: &HashMap<(String, i64), (i64, i64)>, library: &Library, remember: bool) -> Result<HashMap<(String, i64), Arc<image::Rgba>>> {
        let mut held = HashMap::new();
        let mut missing: Vec<(&Source, i64)> = Vec::new();
        for (of, frame) in wanted {
            match self.sources.get(&of.name(), *frame).filter(|_| remember) {
                Some(picture) => {
                    held.insert((of.name(), *frame), picture);
                }
                None if missing.iter().any(|(m, f)| (m.name(), f) == (of.name(), frame)) => {}
                None => missing.push((of, *frame)),
            }
        }
        if self.warm.live && self.warm.playing {
            let before = held.len();
            // What stands still does so until a decoder of its own has a picture.
            let wants: Vec<Want> = missing.iter().map(|(of, frame)| Want { of, frame: *frame, within: self.warm.reach(of) }).collect();
            let mut shows = self.warm.show(&wants).into_iter();
            missing.retain(|(of, frame)| {
                if shows.next() == Some(true) {
                    return true;
                }
                let shot = within.get(&(of.name(), *frame));
                let Some(picture) = shot.and_then(|shot| self.standing.nearest(&of.name(), *frame, *shot)) else { return true };
                held.insert((of.name(), *frame), picture);
                false
            });
            // Nothing does any more: the room is for decoders again.
            if held.len() == before {
                self.standing.clear();
            }
            if missing.is_empty() {
                return Ok(held);
            }
        }
        if self.warm.live {
            // Decoders that are open have the next frame there already.
            let wants: Vec<Want> = missing.iter().map(|(of, frame)| Want { of, frame: *frame, within: self.warm.reach(of) }).collect();
            let have = self.warm.have(&wants);
            // While the film plays each clip gets a decoder that stays. When there is no room for all
            // of them, some must be left for those that the others share.
            let all: u64 = missing.iter().map(|(of, frame)| self.warm.price(of, *frame)).sum();
            self.warm.crowded = false;
            self.warm.crowded = self.warm.playing && (self.warm.too_many(missing.len(), all) || !self.standing.is_empty());
            let (mut count, mut bytes) = (0, 0);
            for ((of, frame), _) in missing.iter().zip(&have).filter(|(_, have)| **have) {
                (count, bytes) = (count + 1, bytes + self.warm.price(of, *frame));
            }
            let mut have = have.into_iter();
            missing.retain(|(of, frame)| {
                if have.next() == Some(true) {
                    return false;
                }
                let price = self.warm.price(of, *frame);
                let room = self.warm.playing && !self.warm.too_many(count + 1, bytes + price);
                if room {
                    (count, bytes) = (count + 1, bytes + price);
                }
                !room
            });
            if missing.is_empty() {
                return Ok(held);
            }
        }
        if missing.len() <= WARM_DECODERS && !self.warm.playing {
            return Ok(held);
        }
        stall::stage("many clips in one go");
        let clock = timing::start();
        let mut asked = Vec::new();
        for (of, frame) in &missing {
            let media = &library[&of.media];
            asked.push(media::Wanted { to: of.to(), file: of.file.clone(), width: of.width, height: of.height, frame: *frame, seek: media.index.seek(*frame, *frame), matrix: self.matrix(media)?, media: of.media.clone(), clear: of.clear.clone() });
        }
        let (made, started) = media::frames_at_once(&asked, self.warm.live)?;
        self.frame_starts += started;
        timing::add("decode: many clips at once", clock);
        for ((of, frame), data) in missing.into_iter().zip(made) {
            let (width, height) = of.given();
            let picture = Arc::new(image::Rgba { width, height, data: Arc::new(data) });
            if remember {
                self.sources.put(&of.name(), frame, &picture);
            }
            // Read once. Anew for every frame, all the others would stand still as well.
            if self.warm.live && self.warm.playing {
                self.standing.put(&of.name(), frame, &picture);
            }
            held.insert((of.name(), frame), picture);
        }
        Ok(held)
    }

    /// The first `most` of `frames`, in whatever order they come, read in one go.
    fn some_frames<T>(&mut self, of: &Source, media: &timeline::Media, frames: impl Iterator<Item = i64>, most: usize, make: impl Fn(&[u8]) -> T) -> Result<HashMap<i64, T>> {
        let mut rising: Vec<i64> = Vec::new();
        for f in frames {
            if !rising.contains(&f) {
                rising.push(f);
            }
            if rising.len() >= most {
                break;
            }
        }
        rising.sort_unstable();
        let (Some(first), Some(last)) = (rising.first().copied(), rising.last().copied()) else { return Ok(HashMap::new()) };
        let mut reader = self.reader(of, media, first, last, false, Some(&rising))?;
        let mut out = HashMap::new();
        for f in rising {
            self.job.check()?;
            out.insert(f, make(reader.frame(f)?));
        }
        Ok(out)
    }

    /// Have source frame `frame` in memory, and with it as many of those that are `coming`,
    /// as a clip that goes backwards comes to them, as fit in half the memory for frames
    /// when `sharing` files do the same.
    fn before_it(&mut self, of: &Source, media: &timeline::Media, frame: i64, coming: impl Iterator<Item = i64>, sharing: usize) -> Result<()> {
        if self.sources.get(&of.name(), frame).is_some() {
            return Ok(());
        }
        let most = backwards_at_once(self.sources.most() / 2 / sharing.max(1), of.pixels());
        // Of a slow clip or a long matte the same one may come again and again: not looked for without end.
        let coming = std::iter::once(frame).chain(coming.take(most * 4));
        for (f, made) in self.some_frames(of, media, coming, most, |read| Arc::new(of.picture(read)))? {
            self.sources.put(&of.name(), f, &made);
        }
        Ok(())
    }

    /// A decoder of `of` from frame `first` to `last`: one the last request
    /// left just behind, or a new one. With `among`, a new one that gives
    /// those frames of them alone.
    fn reader(&mut self, of: &Source, media: &timeline::Media, first: i64, last: i64, preview: bool, among: Option<&[i64]>) -> Result<FrameReader> {
        if let Some(wanted) = among {
            let clock = timing::start();
            self.frame_starts += 1;
            let reader = FrameReader::open_among(&of.file, of.width, of.height, wanted, &media.index, self.matrix(media)?.as_deref(), of.clear.as_deref(), if self.warm.live { Some(self.warm.threads_for(of, wanted[0])) } else { of.many.map(|_| FEW_THREADS) }, of.to());
            timing::add("decode: start a decoder", clock);
            return reader;
        }
        if let Some(reader) = self.warm.take(of, first, last) {
            return Ok(reader);
        }
        self.new_reader(of, media, first, last, preview)
    }

    /// [`Workspace::reader`], never one that is kept for another clip.
    fn new_reader(&mut self, of: &Source, media: &timeline::Media, first: i64, last: i64, preview: bool) -> Result<FrameReader> {
        let clock = timing::start();
        // One frame on its own is a preview: the frames after it are likely next.
        let index = &media.index;
        let matrix = self.matrix(media)?;
        // One of a live preview goes on to the end of its file, so that it never runs out within a clip.
        // It waits where it is read to, however much is left.
        let ahead = if self.warm.live { index.pts.len() as i64 } else { media::LOOK_AHEAD };
        let last = if preview { (first + ahead).min(index.pts.len() as i64 - 1).max(last) } else { last };
        let seek = index.seek(first, last);
        // One that is open already is there sooner. If it fails, or cannot, a new one is opened.
        if let Some(mut idle) = self.warm.take_idle(of) {
            if matches!(idle.goto(first, last, seek.as_ref()), Ok(true)) {
                timing::add("decode: move a decoder", clock);
                return Ok(idle);
            }
        }
        self.frame_starts += 1;
        if self.warm.live {
            stall::stage("starting a decoder");
            return FrameReader::open_live(&of.file, of.width, of.height, first, last, seek, matrix.as_deref(), &of.media, self.warm.threads_for(of, first), of.clear.as_deref(), of.to());
        }
        let reader = match of.many.is_some() {
            true => FrameReader::open_small(&of.file, of.width, of.height, first, last, seek.as_ref(), matrix.as_deref(), of.clear.as_deref(), FEW_THREADS, of.to()),
            false => FrameReader::open(&of.file, of.width, of.height, first, last, seek.as_ref(), matrix.as_deref(), of.clear.as_deref()),
        };
        timing::add("decode: start a decoder", clock);
        reader
    }

    /// The key of one piece of a media file's decoded sound: this build, the
    /// decoder, the file's content and which piece. Nothing about a project,
    /// a clip or a level is in it, so an edit never changes it.
    ///
    /// Sound resampled to another rate is kept under its own keys, which
    /// also name the resampler and both rates.
    fn sound_key(&mut self, media: &str, piece: i64, resampled: Option<(i64, i64)>) -> Result<Key> {
        let decoder = self.decoder_noted()?;
        let mut h = Sha256::new();
        field(&mut h, "tomada sound", &[1]);
        field(&mut h, "build", env!("TOMADA_BUILD_ID").as_bytes());
        field(&mut h, "decoder", decoder.as_bytes());
        field(&mut h, "media", media.as_bytes());
        field(&mut h, "piece", &[SOUND_PIECE.to_le_bytes(), piece.to_le_bytes()].concat());
        if let Some((from, to)) = resampled {
            field(&mut h, "resampler", resample::ID.as_bytes());
            field(&mut h, "rates", &[from.to_le_bytes(), to.to_le_bytes()].concat());
        }
        Ok(h.finalize().into())
    }

    /// Samples `from .. from + length` of a media file's sound at `rate` Hz
    /// as interleaved stereo floats, and whether any of them had to be
    /// decoded. At the file's own rate these are its samples; at another
    /// they are resampled, and sample `n` is the sound `n / rate` seconds
    /// after the file's first sample.
    ///
    /// Decoded sound is kept in the cache in pieces of [`SOUND_PIECE`]
    /// samples, so a short range reads a few small files. A piece that is
    /// missing or fails its check is decoded again, together with any between
    /// it and the next missing one. The media file is only opened, and only
    /// then verified, when something has to be decoded.
    fn sound(&mut self, info: &MediaInfo, rate: u32, speed: Option<Time>, from: i64, length: i64, clean: bool) -> Result<(Vec<f32>, bool, bool)> {
        match self.sound_begin(info, rate, speed, from, length, clean)? {
            Begun::Ready(pcm) => Ok((pcm, false, true)),
            Begun::Decode(mut job) => {
                let decoded = job.decode();
                self.sound_finish(job, decoded)
            }
        }
    }

    /// The sound of a clip with speed ramps in output samples `first .. end`, made from
    /// that of its file as it is, some of it at a time.
    fn ramped_sound(&mut self, info: &MediaInfo, clip: &Clip, rate: u32, first: i64, end: i64, clean: bool) -> Result<(Vec<f32>, bool, bool)> {
        // Its decoder is held from one part to the next, however long making them takes.
        let mine = self.mixing.is_none();
        if mine {
            self.mixing = Some(Vec::new());
        }
        let made = self.ramped_parts(info, clip, rate, first, end, clean);
        if mine {
            for (media, reader) in self.mixing.take().into_iter().flatten() {
                self.warm.keep_sound(media, reader);
            }
        }
        made
    }

    fn ramped_parts(&mut self, info: &MediaInfo, clip: &Clip, rate: u32, first: i64, end: i64, clean: bool) -> Result<(Vec<f32>, bool, bool)> {
        let audio = info.audio.as_ref().ok_or_else(|| Error::new(Code::Corrupt, format!("media {} has no audio index", clip.media)))?;
        let way = clip.way()?;
        let reader = ramp::Reader { way: &way, source_rate: audio.sample_rate, source_start: audio.start, rate };
        let into = |n: i64| Time::int(n).over(Time::int(rate as i64))?.minus(clip.start);
        let whole = audio.end.minus(audio.start)?.times(Time::int(audio.sample_rate as i64))?.ceil();
        let step = (SOURCE_AT_ONCE as f64 / reader.fastest()) as i64;
        let (mut out, mut fresh, mut exact, mut at) = (Vec::with_capacity((end - first) as usize * 2), false, true, first);
        while at < end {
            self.job.check()?;
            let to = (at + step.max(1)).min(end);
            // Before the file and behind it there is silence.
            let (a, b) = reader.needs(into(at)?, into(to - 1)?)?;
            let (a, b) = (a.clamp(0, whole), b.clamp(0, whole));
            let source = match a < b {
                true => {
                    let (pcm, decoded, from_start) = self.sound(info, audio.sample_rate, None, a, b - a, clean)?;
                    fresh |= decoded;
                    exact &= from_start;
                    pcm
                }
                false => Vec::new(),
            };
            // Each sample is made by itself, so several threads make the same ones as one.
            let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8) as i64;
            let part = ((to - at) / threads + 1).max(RAMPED_AT_ONCE);
            let made = |from: i64| reader.run(&source, a, (from..(from + part).min(to)).map(into));
            let starts: Vec<i64> = (at..to).step_by(part as usize).collect();
            let parts: Vec<Result<Vec<f32>>> = match starts.len() {
                1 => vec![made(at)],
                _ => std::thread::scope(|scope| {
                    let made = &made;
                    let running: Vec<_> = starts.iter().map(|from| scope.spawn(move || made(*from))).collect();
                    running.into_iter().map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
                }),
            };
            for part in parts {
                out.extend(part?);
            }
            at = to;
        }
        Ok((out, fresh, exact))
    }

    /// [`Workspace::sound`] for several ranges at once, keyed by the first
    /// of each: whatever has to be decoded is decoded side by side.
    fn sounds_together(&mut self, wanted: &[(usize, &MediaInfo, Option<Time>, i64, i64)], rate: u32, clean: bool) -> Result<Vec<(usize, (Vec<f32>, bool, bool))>> {
        let mut out = Vec::new();
        let mut jobs = Vec::new();
        for (key, info, speed, from, length) in wanted {
            match self.sound_begin(info, rate, *speed, *from, *length, clean)? {
                Begun::Ready(pcm) => out.push((*key, (pcm, false, true))),
                Begun::Decode(job) => jobs.push((*key, job)),
            }
        }
        let decoded: Vec<(usize, SoundJob, Result<Vec<f32>>)> = if jobs.len() > 1 {
            std::thread::scope(|scope| {
                let running: Vec<_> = jobs
                    .into_iter()
                    .map(|(key, mut job)| {
                        scope.spawn(move || {
                            let pcm = job.decode();
                            (key, job, pcm)
                        })
                    })
                    .collect();
                running.into_iter().map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
            })
        } else {
            jobs.into_iter()
                .map(|(key, mut job)| {
                    let pcm = job.decode();
                    (key, job, pcm)
                })
                .collect()
        };
        // Every decoder is kept or let go before any failure is reported.
        let mut failed = None;
        for (key, job, pcm) in decoded {
            match self.sound_finish(job, pcm) {
                Ok(got) => out.push((key, got)),
                Err(e) => failed = failed.or(Some(e)),
            }
        }
        match failed {
            Some(e) => Err(e),
            None => Ok(out),
        }
    }

    /// The first half of [`Workspace::sound`]: what the cache holds, and
    /// what is left to decode, with a kept decoder to read on from if one
    /// serves. The decoding can then run on any thread.
    fn sound_begin(&mut self, info: &MediaInfo, rate: u32, speed: Option<Time>, from: i64, length: i64, clean: bool) -> Result<Begun> {
        self.may_read(info)?;
        let channels = info.audio.as_ref().map(|a| a.channels).unwrap_or(2);
        let resampled = rates(info.audio.as_ref().map_or(rate, |a| a.sample_rate), rate, speed);
        let mut job = SoundJob { media: info.hash.clone(), file: PathBuf::new(), channels, resampled, first: from, end: from + length, from, length, first_piece: 0, pieces: Vec::new(), reader: None, started: false, run: None, seek: None, read_new: false, exact: true, plan: crate::sounds::file::known(&info.hash).map(|(_, plan)| plan) };
        // A player's play run that reaches this range goes on, so its windows join.
        // Backwards each window lies before the last: such a run is read a good way before the place, and serves until there.
        let back = speed.is_some_and(Time::is_negative);
        let seeking = self.seeking && !clean && job.plan.is_none();
        if seeking {
            let (a, _) = job.source_range();
            // Or starts a little past it: the run's decoder reads on over the gap.
            let gap = READ_ON_SECONDS * info.audio.as_ref().map_or(rate, |a| a.sample_rate) as i64;
            if let Some(i) = self.runs.iter().position(|r| r.media == info.hash && a.max(0) >= r.first && a <= r.end() + gap) {
                let run = self.runs.remove(i);
                return self.run_job(info, job, run);
            }
        }
        if !(clean || self.cache.is_none()) {
            let (first_piece, last_piece) = (from.div_euclid(SOUND_PIECE), (from + length - 1).div_euclid(SOUND_PIECE));
            let floats = SOUND_PIECE as usize * 2;
            let mut pieces = Vec::new();
            for piece in first_piece..=last_piece {
                let key = self.sound_key(&info.hash, piece, resampled)?;
                let found = self.cache.as_mut().and_then(|cache| cache.get_sound(&key, floats));
                pieces.push((key, found));
            }
            let missing = || pieces.iter().enumerate().filter(|(_, p)| p.1.is_none()).map(|(i, _)| i);
            let (Some(a), Some(b)) = (missing().next(), missing().last()) else {
                job.first_piece = first_piece;
                job.pieces = pieces;
                return Ok(Begun::Ready(job.assemble()));
            };
            // About to decode: the pieces must be named for the decoder that
            // is really here. If it is not the one noted, look again under its name.
            if self.decoder.as_ref().is_some_and(|(_, asked)| !asked) {
                let noted = self.decoder_noted()?;
                if self.decoder_id()? != noted {
                    return self.sound_begin(info, rate, speed, from, length, clean);
                }
            }
            job.first = (first_piece + a as i64) * SOUND_PIECE;
            job.end = job.first + (b - a + 1) as i64 * SOUND_PIECE;
            job.first_piece = first_piece;
            job.pieces = pieces;
        }
        if job.plan.is_some() {
            return Ok(Begun::Decode(job));
        }
        job.file = self.locate(info)?;
        let start = job.source_range().0.max(0);
        let back = back && seeking && seek_of(info).is_some();
        job.reader = self.mixing.as_mut().and_then(|held| {
            let serves = |(media, r): &(String, SoundReader)| *media == job.media && r.serves(start);
            let i = held.iter().enumerate().filter(|(_, h)| serves(h)).max_by_key(|(_, h)| h.1.at())?.0;
            Some(held.remove(i).1)
        });
        if job.reader.is_none() && !back {
            job.reader = self.warm.take_sound(&job.media, &job.file, start);
        }
        // Deep in a source with no decoder going there, a player's sound starts from a seek.
        let source_rate = info.audio.as_ref().map_or(rate, |a| a.sample_rate) as i64;
        if back || seeking && job.reader.is_none() && start > self.seek_depth * source_rate && seek_of(info).is_some() {
            let (a, b) = match resampled {
                Some((source_rate, rate)) => resample::shared(source_rate, rate).needs(from, from + length),
                None => (from, from + length),
            };
            let a = if back { a.min((b - RUN_SECONDS * source_rate).max(0)) } else { a };
            let run = Run { media: info.hash.clone(), first: a, buf: Vec::new(), exact: seek_exact(info) };
            return self.run_job(info, job, run);
        }
        Ok(Begun::Decode(job))
    }

    /// A job that reads `run`: the range asked for exactly, nothing cached.
    fn run_job(&mut self, info: &MediaInfo, mut job: SoundJob, run: Run) -> Result<Begun> {
        job.first = job.from;
        job.end = job.from + job.length;
        job.pieces.clear();
        if job.file.as_os_str().is_empty() {
            job.file = self.locate(info)?;
        }
        job.seek = seek_of(info);
        job.reader = self.warm.take_sound(&seek_key(&info.hash), &job.file, run.end());
        job.run = Some(run);
        Ok(Begun::Decode(job))
    }

    /// The second half of [`Workspace::sound`]: the decoded pieces go into
    /// the cache, the decoder is kept if it has more to give, and the range
    /// asked for comes back, with true for decoded.
    fn sound_finish(&mut self, mut job: SoundJob, decoded: Result<Vec<f32>>) -> Result<(Vec<f32>, bool, bool)> {
        self.sound_starts += u64::from(job.started);
        let key = if job.run.is_some() { seek_key(&job.media) } else { job.media.clone() };
        if let Some(reader) = job.reader.take() {
            match self.mixing.as_mut().filter(|_| job.run.is_none()) {
                Some(held) => held.push((key, reader)),
                None => self.warm.keep_sound(key, reader),
            }
        }
        if let Some(run) = job.run.take() {
            self.runs.push(run);
            let extra = self.runs.len().saturating_sub(RUNS);
            self.runs.drain(..extra);
            let decoded = decoded?;
            return Ok((decoded, job.read_new, job.exact));
        }
        let decoded = decoded?;
        if job.pieces.is_empty() {
            return Ok((decoded, true, true));
        }
        let floats = SOUND_PIECE as usize * 2;
        let a = (job.first / SOUND_PIECE - job.first_piece) as usize;
        for (i, (key, piece)) in job.pieces.iter_mut().enumerate().skip(a) {
            if piece.is_none() && (i - a + 1) * floats <= decoded.len() {
                let p = decoded[(i - a) * floats..(i - a + 1) * floats].to_vec();
                if let Some(cache) = self.cache.as_mut() {
                    cache.put_sound(key, &p);
                }
                *piece = Some(p);
            }
        }
        Ok((job.assemble(), true, true))
    }

    /// What is heard in output samples `first .. end`, and what touches it.
    fn heard(tl: &Timeline, library: &Library, first: i64, end: i64, tracks: Option<&[u32]>) -> Result<Heard> {
        let track_of: HashMap<&str, u32> = tl.clips.iter().map(|c| (c.id.as_str(), c.track)).collect();
        // `tracks` narrows the mix; mute decides what is heard among them.
        let unheard: Vec<u32> = timeline::tracks(tl).into_iter().filter(|t| !t.heard).map(|t| t.track).collect();
        let named = |clip: &str| tracks.is_none_or(|t| t.contains(&track_of[clip]));
        let on = |clip: &str| named(clip) && !unheard.contains(&track_of[clip]);
        let all = timeline::audio_spans(tl, library, first, end)?;
        let mut silent_tracks: Vec<u32> = all.iter().filter(|s| named(&s.clip) && !on(&s.clip)).map(|s| track_of[s.clip.as_str()]).filter(|t| crate::footage::known(*t)).collect();
        silent_tracks.sort();
        silent_tracks.dedup();
        Ok(Heard {
            spans: all.into_iter().filter(|s| on(&s.clip)).collect(),
            gains: timeline::gain_timings(tl)?.into_iter().filter(|g| on(&g.clip) && g.first_sample < end && g.end_sample > first).collect(),
            fades: timeline::fade_timings(tl)?.into_iter().filter(|f| on(&f.clip) && f.first_sample < end && f.end_sample > first).collect(),
            // A duck comes from the timeline alone, whichever tracks were asked for.
            ducks: timeline::duck_timings(tl)?
                .into_iter()
                .filter(|d| tracks.is_none_or(|t| t.contains(&d.track)) && !unheard.contains(&d.track) && d.first_sample - d.attack_samples < end && d.end_sample + d.recovery_samples > first)
                .collect(),
            silent_tracks,
        })
    }

    /// [`Workspace::mix`] a block at a time, at one level more, each block
    /// given to `each`: the same samples in as much memory as a block takes.
    /// What comes back has no samples of its own.
    #[allow(clippy::too_many_arguments)]
    fn mix_through(&mut self, tl: &Timeline, library: &Library, first: i64, end: i64, tracks: Option<&[u32]>, factor: f64, clean: bool, mut each: impl FnMut(&[f32]) -> Result<()>) -> Result<Mixed> {
        let whole = self.job.range;
        let Heard { spans, gains, fades, ducks, silent_tracks } = Self::heard(tl, library, first, end, tracks)?;
        let files = Self::files_heard(tl, library, &spans)?;
        let mut all = Mixed { pcm: Vec::new(), spans, gains, fades, ducks, silent_tracks, sources: AudioReuse { mode: self.mode(clean), reused: 0, decoded: 0 }, heard: Vec::new(), decoded_clips: Vec::new(), traces: Vec::new(), exact: true };
        let (mut heard, mut decoded) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
        let block = BLOCK as i64;
        if end - first > block {
            self.mixing = Some(Vec::new());
        }
        if clean {
            self.shaped.retain(|s| !s.clean);
            self.dry.retain(|s| !s.clean);
        }
        self.in_one_go = true;
        let done = (|| -> Result<()> {
            let mut at = first;
            while at < end {
                let to = (at + block).min(end);
                let share = |s: i64| whole.0 + (whole.1 - whole.0) * (s - first) as f64 / (end - first) as f64;
                self.job.stage(share(at), share(to));
                let mut mixed = self.mix(tl, library, at, to, tracks, clean)?;
                if factor != 1.0 {
                    mixed.pcm.iter_mut().for_each(|v| *v = audio::scaled(*v, factor));
                }
                each(&mixed.pcm)?;
                all.sources.mode = mixed.sources.mode;
                all.exact &= mixed.exact;
                heard.extend(mixed.heard);
                decoded.extend(mixed.decoded_clips);
                listen::follow(&mut all.traces, mixed.traces);
                if let Some(held) = self.mixing.as_mut() {
                    // A decoder is held for as long as a clip in the next block reads its file.
                    let mut wanted: HashMap<&str, usize> = HashMap::new();
                    for (media, ..) in files.iter().filter(|(_, first, end)| *end > to && *first < to + block) {
                        *wanted.entry(media).or_default() += 1;
                    }
                    let mut keep = Vec::new();
                    for h in std::mem::take(held).into_iter().rev() {
                        if let Some(n) = wanted.get_mut(h.0.as_str()).filter(|n| **n > 0) {
                            *n -= 1;
                            keep.push(h);
                        }
                    }
                    keep.reverse();
                    *held = keep;
                }
                at = to;
            }
            Ok(())
        })();
        self.mixing = None;
        self.in_one_go = false;
        self.job.range = whole;
        done?;
        all.sources.reused = (heard.len() - decoded.len()) as i64;
        all.sources.decoded = decoded.len() as i64;
        (all.heard, all.decoded_clips) = (heard.into_iter().collect(), decoded.into_iter().collect());
        Ok(all)
    }

    /// Mix output samples `first .. end` to interleaved stereo floats. Each
    /// clip is a whole-sample copy of its source, with its level changes
    /// applied; overlapping clips are summed in timeline order. A sample only
    /// one clip touches, outside every level change, is that clip's sample,
    /// bit for bit.
    ///
    /// Every output sample is a function of the timeline and its own index
    /// alone: nothing carries from one sample to the next, so any range of a
    /// mix equals the same samples of the whole.
    fn mix(&mut self, tl: &Timeline, library: &Library, first: i64, end: i64, tracks: Option<&[u32]>, clean: bool) -> Result<Mixed> {
        // The clips with effects on their sound come after the others, each worked out by itself.
        let chains = tl.clips.iter().filter(|c| c.stream == Stream::Audio && !c.effects.is_empty());
        let chains = chains.filter_map(|c| (|| Ok(timeline::clip_timing(tl, c).and_then(|t| Chain::new(c, tl.audio_rate, t.first, t.end_index))?.map(|chain| (c, chain))))().transpose()).collect::<Result<Vec<_>>>()?;
        let shaped: HashSet<&str> = chains.iter().map(|(c, _)| c.id.as_str()).collect();
        let track_of: HashMap<&str, u32> = tl.clips.iter().map(|c| (c.id.as_str(), c.track)).collect();
        let clip_db: HashMap<&str, f64> = tl.clips.iter().map(|c| (c.id.as_str(), c.gain_db)).collect();
        let track_db: HashMap<u32, f64> = tl.audio_tracks.iter().map(|t| (t.track, t.gain_db)).collect();
        let starts: HashMap<&str, i64> = tl.clips.iter().filter(|c| c.stream == Stream::Audio).map(|c| Ok((c.id.as_str(), timeline::clip_timing(tl, c)?.first))).collect::<Result<_>>()?;
        // The clips whose level follows keys, and what each sample of them is multiplied by.
        let mut envelopes: HashMap<&str, audio::Envelope> = HashMap::new();
        for c in tl.clips.iter().filter(|c| c.stream == Stream::Audio) {
            if let Some(lane) = c.keyframes.iter().find(|l| l.property == Animated::Gain) {
                envelopes.extend(audio::Envelope::new(&lane.keys, c.start, tl.audio_rate)?.map(|e| (c.id.as_str(), e)));
            }
        }
        let Heard { spans, gains, fades, ducks, silent_tracks } = Self::heard(tl, library, first, end, tracks)?;
        let count = (end - first).max(0) as usize;
        let (mut out, mut written) = (vec![0f32; count * 2], vec![false; count]);
        let (mut reused, mut decoded) = (0, 0);
        let job = self.job.clone();
        let ramped: HashMap<&str, &Clip> = tl.clips.iter().filter(|c| c.stream == Stream::Audio && c.ramped()).map(|c| (c.id.as_str(), c)).collect();
        // Source positions before the first sample are silence.
        let reach = |span: &AudioSpan| {
            if ramped.contains_key(span.clip.as_str()) {
                return (0, span.end_sample - span.first_sample);
            }
            if span.speed.is_some_and(Time::is_negative) {
                return (0, (span.end_sample - span.first_sample).min(span.source_first_sample + 1));
            }
            let skip = (-span.source_first_sample).max(0);
            (skip, span.end_sample - span.first_sample - skip)
        };
        // The first of those samples in the order of the source.
        let from = |span: &AudioSpan| match span.speed.is_some_and(Time::is_negative) {
            true => span.source_first_sample + 1 - reach(span).1,
            false => span.source_first_sample + reach(span).0,
        };
        // The sound of the spans ahead, decoded together.
        let mut ahead: HashMap<usize, (Vec<f32>, bool, bool)> = HashMap::new();
        let mut exact = true;
        let (mut heard, mut decoded_clips, mut traces) = (Vec::new(), Vec::new(), Vec::new());
        for (done, span) in spans.iter().enumerate().filter(|(_, s)| !shaped.contains(s.clip.as_str())) {
            job.check()?;
            job.progress(done as f64 / spans.len() as f64, "mixing sound");
            let scene = Self::scene_played(tl, &span.media)?;
            let (skip, length) = reach(span);
            if length <= 0 {
                continue;
            }
            if !ahead.contains_key(&done) {
                let short = |span: &AudioSpan| !ramped.contains_key(span.clip.as_str()) && !span.media.starts_with(crate::sequence::MEDIA) && reach(span).1 > 0 && reach(span).1 <= PARALLEL_SOUND_SECONDS * tl.audio_rate as i64;
                // Not one that is read already and waits for its turn: read again it would be from the cache.
                let mut batch: Vec<usize> = if short(span) { (done..spans.len()).filter(|i| short(&spans[*i]) && !shaped.contains(spans[*i].clip.as_str()) && !ahead.contains_key(i)).take(PARALLEL_SOUNDS).collect() } else { vec![] };
                if self.mixing.is_some() {
                    // Two clips of one long file one after the other are read by one decoder.
                    // What is there from the last batch is not read again.
                    let mut seen = HashSet::new();
                    batch.retain(|i| !ahead.contains_key(i) && seen.insert(&spans[*i].media));
                }
                if batch.len() > 1 {
                    ahead.extend(self.sounds_together(&batch.iter().map(|i| (*i, &library[&spans[*i].media].info, spans[*i].speed, from(&spans[*i]), reach(&spans[*i]).1)).collect::<Vec<_>>(), tl.audio_rate, clean)?);
                }
            }
            let (mut pcm, fresh, from_start) = match (ahead.remove(&done), ramped.get(span.clip.as_str())) {
                (Some(got), _) => got,
                // A scene is a mix of its own, which the clip plays as it would a file.
                _ if scene.is_some() => {
                    let mixed = self.mix(timeline::of(scene.expect("just asked"))?, library, from(span), from(span) + length, None, clean)?;
                    (mixed.pcm, mixed.sources.decoded > 0, mixed.exact)
                }
                (None, Some(clip)) => self.ramped_sound(&library[&span.media].info, clip, tl.audio_rate, span.first_sample, span.end_sample, clean)?,
                (None, None) => self.sound(&library[&span.media].info, tl.audio_rate, span.speed, from(span), length, clean)?,
            };
            if span.speed.is_some_and(Time::is_negative) {
                pcm.reverse();
                pcm.chunks_exact_mut(2).for_each(|both| both.swap(0, 1));
            }
            exact &= from_start;
            heard.push(span.clip.clone());
            if fresh {
                decoded += 1;
                decoded_clips.push(span.clip.clone());
            } else {
                reused += 1;
            }
            let start = span.first_sample + skip;
            // Each sample of the clip is multiplied once, by the product of
            // its fades, of the level change over it, of the clip's own
            // level times its track's level, and of its track's duck. Where
            // that is 1 the sample is not touched.
            let shapes: Vec<audio::Shape> =
                gains.iter().filter(|g| g.clip == span.clip).map(|g| audio::Shape { first: g.first_sample, end: g.end_sample, factor: audio::amplitude(g.gain_db), ramp: g.ramp_samples, whole: g.whole_first_sample.zip(g.whole_end_sample) }).collect();
            let fade = fades.iter().find(|f| f.clip == span.clip).map(|f| audio::Fades { first: f.first_sample, end: f.end_sample, fade_in: f.fade_in_samples, fade_out: f.fade_out_samples });
            let mut stretches: Vec<(i64, i64)> = shapes.iter().map(|s| (s.first, s.end)).collect();
            // The clip's own level and its track's reach every sample of it.
            let keyed = envelopes.get(span.clip.as_str()).map(|e| e.factors(start, start + length));
            let own = if keyed.is_some() { 1.0 } else { audio::amplitude(clip_db[span.clip.as_str()]) };
            let whole = own * audio::amplitude(track_db.get(&track_of[span.clip.as_str()]).copied().unwrap_or(0.0));
            if whole != 1.0 || keyed.is_some() {
                stretches.push((start, start + length));
            }
            stretches.extend(fade.iter().flat_map(|f| f.touched()));
            // How far down the track is at each sample of the clip: the deepest duck there.
            let mut down: Vec<f64> = Vec::new();
            for d in ducks.iter().filter(|d| d.track == track_of[span.clip.as_str()]) {
                let duck = audio::Duck { first: d.first_sample, end: d.end_sample, factor: audio::amplitude(d.depth_db), attack: d.attack_samples, recovery: d.recovery_samples };
                let (a, b) = duck.touched();
                let (a, b) = (a.max(start), b.min(start + length));
                if a < b {
                    down.resize(length as usize, 1.0);
                    for n in a..b {
                        let at = (n - start) as usize;
                        down[at] = down[at].min(duck.at(n));
                    }
                    stretches.push((a, b));
                }
            }
            stretches.sort();
            let mut done = start;
            for (a, b) in stretches {
                for n in a.max(done)..b.min(start + length) {
                    let level = fade.map_or(1.0, |f| f.at(n)) * shapes.iter().find(|s| s.first <= n && n < s.end).map_or(1.0, |s| s.at(n)) * keyed.as_ref().map_or(whole, |k| k[(n - start) as usize] * whole) * down.get((n - start) as usize).copied().unwrap_or(1.0);
                    let at = (n - start) as usize * 2;
                    pcm[at] = audio::scaled(pcm[at], level);
                    pcm[at + 1] = audio::scaled(pcm[at + 1], level);
                }
                done = done.max(b.min(start + length));
            }
            traces.push(listen::Trace::new(&span.clip, track_of[span.clip.as_str()], starts[span.clip.as_str()], &pcm, start, tl.audio_rate));
            let at = (start - first) as usize;
            for (i, frame) in pcm.chunks_exact(2).enumerate() {
                let o = at + i;
                if written[o] {
                    out[o * 2] += frame[0];
                    out[o * 2 + 1] += frame[1];
                } else {
                    out[o * 2] = frame[0];
                    out[o * 2 + 1] = frame[1];
                    written[o] = true;
                }
            }
        }
        let unheard: HashSet<u32> = if chains.is_empty() { HashSet::new() } else { timeline::tracks(tl).into_iter().filter(|t| !t.heard).map(|t| t.track).collect() };
        for (clip, chain) in chains.iter().filter(|(c, _)| tracks.is_none_or(|t| t.contains(&c.track)) && !unheard.contains(&c.track)) {
            let (from, until) = chain.heard();
            let (a, b) = (from.max(first), until.min(end));
            if a >= b {
                continue;
            }
            job.check()?;
            let mut pcm = self.shaped(tl, library, clip, chain, (a, b), clean)?;
            exact &= pcm.1;
            heard.push(clip.id.clone());
            if pcm.2 {
                decoded += 1;
                decoded_clips.push(clip.id.clone());
            } else {
                reused += 1;
            }
            // Its own level and fades went in before the effects; those of the track come after.
            let level = audio::amplitude(track_db.get(&clip.track).copied().unwrap_or(0.0));
            let down: Vec<audio::Duck> = ducks.iter().filter(|d| d.track == clip.track).map(|d| audio::Duck { first: d.first_sample, end: d.end_sample, factor: audio::amplitude(d.depth_db), attack: d.attack_samples, recovery: d.recovery_samples }).collect();
            if level != 1.0 || !down.is_empty() {
                for (i, both) in pcm.0.chunks_exact_mut(2).enumerate() {
                    let by = level * down.iter().map(|d| d.at(a + i as i64)).fold(1.0, f64::min);
                    both.iter_mut().for_each(|v| *v = audio::scaled(*v, by));
                }
            }
            traces.push(listen::Trace::new(&clip.id, clip.track, starts[clip.id.as_str()], &pcm.0, a, tl.audio_rate));
            for (i, frame) in pcm.0.chunks_exact(2).enumerate() {
                let o = (a - first) as usize + i;
                out[o * 2] += frame[0];
                out[o * 2 + 1] += frame[1];
                written[o] = true;
            }
        }
        // The master fader multiplies the sum once.
        let master = audio::amplitude(tl.master_gain_db);
        if master != 1.0 {
            out.iter_mut().for_each(|v| *v = audio::scaled(*v, master));
        }
        let sources = AudioReuse { mode: self.mode(clean), reused, decoded };
        Ok(Mixed { pcm: out, spans, gains, fades, ducks, silent_tracks, sources, heard, decoded_clips, traces, exact })
    }

    /// The scene that a clip with this media plays. `None`: it plays a file.
    fn scene_played<'a>(tl: &'a Timeline, media: &str) -> Result<Option<&'a State>> {
        let Some(id) = media.strip_prefix(crate::sequence::MEDIA) else { return Ok(None) };
        let scene = tl.scenes.iter().find(|(known, _)| known == id);
        scene.map(|(_, s)| Some(&**s)).ok_or_else(|| Error::new(Code::NotFound, format!("a clip plays sequence {id:?}, which is not there")))
    }

    /// The files read for these spans and when: those of a scene for as long as that is heard.
    fn files_heard(tl: &Timeline, library: &Library, spans: &[AudioSpan]) -> Result<Vec<(String, i64, i64)>> {
        let mut out = Vec::new();
        for s in spans {
            let Some(scene) = Self::scene_played(tl, &s.media)? else {
                out.push((s.media.clone(), s.first_sample, s.end_sample));
                continue;
            };
            let by = s.first_sample - s.source_first_sample;
            let inner = timeline::audio_spans(timeline::of(scene)?, library, s.source_first_sample, s.end_sample - by)?;
            out.extend(inner.into_iter().map(|i| (i.media, i.first_sample + by, i.end_sample + by)));
        }
        Ok(out)
    }

    /// Samples `.0 .. .1` of one clip with the effects on its sound, before its track's level: whether
    /// they are those of a decode from the start, and whether any of them had to be decoded. They are
    /// put together from whole blocks, a few of which are kept for whoever asks next.
    fn shaped(&mut self, tl: &Timeline, library: &Library, clip: &Clip, chain: &Chain, (a, b): (i64, i64), clean: bool) -> Result<(Vec<f32>, bool, bool)> {
        // The clip alone, as it is without them.
        let alone = Timeline { clips: vec![Clip { effects: Vec::new(), keyframes: clip.keyframes.iter().filter(|l| l.property != Animated::Effect).cloned().collect(), ..clip.clone() }], audio_tracks: Vec::new(), master_gain_db: 0.0, ..tl.clone() };
        let mut id = sha256_hex(&serde_json::to_vec(&(clip, tl.audio_rate)).expect("a clip serialises"));
        // The scene it plays can be another, under the same name.
        if let Some(scene) = Self::scene_played(tl, &clip.media)? {
            id.push_str(&crate::state::state_hash(scene));
        }
        // A mix that is to come from the files alone takes only what it made of them itself.
        let in_one_go = self.in_one_go;
        let usable = |s: &Shaped| s.clip == id && s.clean == clean && (!clean || in_one_go);
        // A mix from beginning to end comes back to the last block of each clip alone; a player may to others.
        let blocks = if in_one_go { 1 } else { 3 };
        let keep = |all: &mut Vec<Shaped>, new: Shaped, most: usize| {
            while all.iter().filter(|s| s.clip == new.clip && s.clean == new.clean).count() >= most {
                let i = all.iter().position(|s| s.clip == new.clip && s.clean == new.clean).expect("just counted");
                all.remove(i);
            }
            all.push(new);
            while all.len() > 1 && all.iter().map(|s| s.pcm.len()).sum::<usize>() > SHAPED {
                all.remove(0);
            }
        };
        let (mut out, mut exact, mut fresh) = (Vec::with_capacity((b - a) as usize * 2), true, false);
        for block in chain.blocks(a, b).collect::<Vec<_>>() {
            let kept = self.shaped.iter().position(|s| usable(s) && s.first == block);
            let pcm = match kept {
                Some(i) => self.shaped.remove(i).pcm,
                None => {
                    let (from, until) = chain.needs(block);
                    // It goes on where the last block ended, wherever that is known.
                    let had = self.dry.iter().position(|s| usable(s) && s.first <= from && (from + 1..until).contains(&s.end())).map(|i| self.dry.remove(i));
                    let mut dry = had.map_or(Vec::new(), |s| s.pcm[(from - s.first) as usize * 2..].to_vec());
                    let more = self.mix(&alone, library, from + (dry.len() / 2) as i64, until, None, clean)?;
                    exact &= more.exact;
                    fresh |= more.sources.decoded > 0;
                    dry.extend_from_slice(&more.pcm);
                    let made = Arc::new(chain.run(block, &dry));
                    if exact && (!clean || self.in_one_go) {
                        // The next block needs no more of it than its own run-up.
                        let next = chain.needs(block + BLOCK_OF_SHAPED * tl.audio_rate as i64).0.clamp(from, until);
                        keep(&mut self.dry, Shaped { clip: id.clone(), clean, first: next, pcm: Arc::new(dry.split_off((next - from) as usize * 2)) }, 1);
                    }
                    made
                }
            };
            let (from, until) = (a.max(block), b.min(block + (pcm.len() / 2) as i64));
            if from < until {
                out.extend_from_slice(&pcm[(from - block) as usize * 2..(until - block) as usize * 2]);
            }
            // From a seek they may differ a little: only for whoever asked.
            if exact && (!clean || self.in_one_go) {
                keep(&mut self.shaped, Shaped { clip: id.clone(), clean, first: block, pcm }, blocks);
            }
        }
        out.resize((b - a) as usize * 2, 0.0);
        Ok((out, exact, fresh))
    }

    /// The revision a read of the film is of: the one given, which must be in
    /// the history of the branch when that is given too, or the tip of the
    /// branch, read once so the whole of a render comes from that one state
    /// however the branch moves meanwhile. Neither: main's tip.
    fn pinned(&mut self, project: &str, revision: Option<i64>, branch: Option<&str>) -> Result<Option<i64>> {
        match branch {
            None => Ok(revision),
            Some(branch) => store::on_branch(&self.open(project)?, branch, revision).map(Some),
        }
    }

    /// The sample range a request names: the first sample at or after each
    /// instant, kept inside the timeline. Defaults to everything.
    fn sample_range(state: &State, start: Option<Time>, end: Option<Time>) -> Result<(i64, i64)> {
        let rate = Time::int(timeline::of(state)?.audio_rate as i64);
        let total = timeline::duration(state)?.times(rate)?.ceil();
        let at = |t: Option<Time>, default: i64| -> Result<i64> {
            Ok(match t {
                Some(t) => t.times(rate)?.ceil().clamp(0, total),
                None => default,
            })
        };
        let (first, last) = (at(start, 0)?, at(end, total)?);
        if first >= last {
            return Err(Error::new(Code::InvalidRequest, format!("the requested range holds no samples; the timeline has {total} samples ({} s)", timeline::duration(state)?)));
        }
        if last - first > MAX_RANGE_SAMPLES {
            return Err(Error::new(Code::InvalidRequest, format!("a mix is limited to {MAX_RANGE_SAMPLES} samples; choose a shorter range")));
        }
        Ok((first, last))
    }

    /// The samples of the whole programme, which is measured whatever range
    /// of it is wanted. Asked before any output is begun.
    fn programme(state: &State, options: &MixOptions) -> Result<(i64, i64)> {
        let rate = timeline::of(state)?.audio_rate as i64;
        let total = timeline::duration(state)?.times(Time::int(rate))?.ceil();
        if options.loudness_target.is_some() && total > MAX_PROGRAMME_SAMPLES {
            return Err(Error::new(Code::InvalidRequest, format!("loudness_target measures the whole timeline, whatever range is rendered, and takes at most {} s of it at {rate} Hz; this one is {} s. Use master_gain_db, or finish it as several projects", MAX_PROGRAMME_SAMPLES / rate, total / rate)));
        }
        Ok((0, total))
    }

    /// A range of a mix at one fixed level, the level applied once after the
    /// project's own master. `render_audio` at a fixed level,
    /// `audio_measure` and `render_pcm_window` all mix through here, so each
    /// gives the same samples for the same range.
    #[allow(clippy::too_many_arguments)]
    fn mix_fixed(&mut self, tl: &Timeline, library: &Library, first: i64, end: i64, tracks: Option<&[u32]>, master_gain_db: f64, clean: bool) -> Result<Mixed> {
        let mut mixed = self.mix(tl, library, first, end, tracks, clean)?;
        let factor = audio::amplitude(master_gain_db);
        mixed.pcm.iter_mut().for_each(|v| *v = audio::scaled(*v, factor));
        Ok(mixed)
    }

    fn master(options: &MixOptions) -> Result<f64> {
        let db = options.master_gain_db.unwrap_or(0.0);
        if !db.is_finite() || db < GAIN_DB.0 || db > GAIN_DB.1 {
            return Err(Error::new(Code::InvalidRequest, format!("master_gain_db must be between {} and {}", GAIN_DB.0, GAIN_DB.1)));
        }
        Ok(db)
    }

    /// What a request asks of the loudness, before anything is mixed.
    fn loudness_asked(options: &MixOptions) -> Result<()> {
        if options.loudness_target.is_some() && options.master_gain_db.is_some() {
            return Err(Error::new(Code::InvalidRequest, "give master_gain_db for a fixed level or loudness_target for a measured one, not both"));
        }
        if options.peak_ceiling.is_some() && options.loudness_target.is_none() {
            return Err(Error::new(Code::InvalidRequest, "peak_ceiling needs loudness_target"));
        }
        if options.limiter && options.loudness_target.is_none() {
            return Err(Error::new(Code::InvalidRequest, "limiter needs loudness_target, such as -14: it takes down the peaks that stand between the mix and that loudness"));
        }
        let (target, ceiling) = (options.loudness_target.unwrap_or(-14.0), options.peak_ceiling.unwrap_or(-1.0));
        if !target.is_finite() || !(-70.0..=0.0).contains(&target) || !ceiling.is_finite() || !(-60.0..=0.0).contains(&ceiling) {
            return Err(Error::new(Code::InvalidRequest, "loudness_target must be between -70 and 0 LUFS and peak_ceiling between -60 and 0 dBTP"));
        }
        Ok(())
    }

    /// A clip whose sound is no number at some sample has no loudness, and
    /// neither has a mix that holds it.
    fn sound_of_numbers(mixed: &Mixed, pcm_ok: bool, rate: u32) -> Result<()> {
        if let Some((n, t)) = mixed.traces.iter().filter_map(|t| Some((t.broken?, t))).min_by_key(|(n, _)| *n) {
            let (at, offset) = (listen::time_of(n, rate), listen::time_of(n - t.starts, rate));
            return Err(Error::new(Code::Media, format!("the sound of clip {:?} on audio track {} holds a sample that is infinite or not a number, at {at} s ({offset} s into the clip), so the mix has no loudness. Cut that moment out with split_clip and remove_clip, or make the file again without it", t.clip, t.track)));
        }
        if !pcm_ok {
            return Err(Error::new(Code::InvalidRequest, "the clips add up to more than a sample can hold somewhere in the mix, so it has no loudness; turn them down"));
        }
        Ok(())
    }

    /// Mixes samples `first .. end` as `options` ask for them, into `out`:
    /// at a fixed level, or at what brings the whole programme to a
    /// loudness, whichever part is wanted. Gives what is in it, and the
    /// level. A long programme is kept in the file `scratch` meanwhile.
    #[allow(clippy::too_many_arguments)]
    fn mastered(&mut self, tl: &Timeline, library: &Library, state: &State, options: &MixOptions, (first, end): (i64, i64), scratch: &Path, out: &mut SoundFile) -> Result<(Mixed, f64, Option<Normalization>)> {
        let (tracks, rate) = (options.tracks.as_deref(), tl.audio_rate);
        let Some(target) = options.loudness_target else {
            let master_gain_db = Self::master(options)?;
            let mixed = self.mix_through(tl, library, first, end, tracks, audio::amplitude(master_gain_db), options.clean, |pcm| out.write(pcm))?;
            return Ok((mixed, master_gain_db, None));
        };
        let ceiling = options.peak_ceiling.unwrap_or(-1.0);
        let (whole_first, whole_end) = Self::programme(state, options)?;
        let stage = self.job.range;
        self.job.range.1 = stage.0 + (stage.1 - stage.0) * 0.8;
        let mut take = Take::new((whole_end - whole_first) as usize, rate, scratch, false)?;
        let (mut measured, mut finite) = (audio::Measured::new(rate), true);
        let mut whole = self.mix_through(tl, library, whole_first, whole_end, tracks, 1.0, options.clean, |pcm| {
            measured.push(pcm);
            finite &= pcm.iter().all(|v| v.is_finite());
            take.push(pcm)
        })?;
        self.job.range = stage;
        Self::sound_of_numbers(&whole, finite, rate)?;
        let measured = measured.levels();
        let (Some(loudness), Some(peak)) = (measured.integrated_lufs, measured.true_peak_dbtp) else {
            return Err(Error::new(Code::InvalidRequest, "the programme is silent or shorter than 400 ms, so it has no loudness to bring to a target; use master_gain_db"));
        };
        // The part that is wanted goes out. The end of a range of frames can lie past the last sample.
        let (a, b) = (first.clamp(whole_first, whole_end) - whole_first, end.clamp(whole_first, whole_end) - whole_first);
        let mut at = 0i64;
        let mut part = |pcm: &[f32]| {
            let count = pcm.len() as i64 / 2;
            let (from, to) = ((a - at).clamp(0, count), (b - at).clamp(0, count));
            at += count;
            if from < to { out.write(&pcm[from as usize * 2..to as usize * 2]) } else { Ok(()) }
        };
        let job = self.job.clone();
        job.progress(0.8, "bringing the mix to its loudness");
        let short = |result: &Levels| listen::tidy(target - result.integrated_lufs.unwrap_or(target));
        let mut gain_db = target - loudness;
        let over = peak + gain_db > ceiling;
        let (result, limited_by_ceiling, limiter, note) = if options.limiter && over {
            let made = limiter::limit(&take, (loudness, peak), target, ceiling, || job.check())?;
            gain_db = made.gain_db;
            limiter::apply(&take, &made, |pcm| {
                job.check()?;
                part(pcm)
            })?;
            let at = |sample: usize| listen::time_of(whole_first + sample as i64, rate);
            let master = audio::amplitude(tl.master_gain_db);
            let who = |sample: usize| listen::who(&whole.traces, whole_first + sample as i64, rate, master);
            let places: Vec<LimitedPlace> = made.places.iter().map(|p| LimitedPlace { at: at(p.sample), reduction_db: listen::tidy(p.reduction_db), clips: who(p.sample) }).collect();
            let short = short(&made.result);
            let note = (!made.reached).then(|| match made.stopped_at {
                Some(p) => format!(
                    "{target} LUFS is not reached: {short} LU are missing. This is the loudest it gets before the limiter itself is heard. Louder, the sound at {} s{} would be taken down by more than {} dB, or by {} dB and more for 400 ms. Turn it down there with set_gain, or with set_clip_gain for its whole clip, and render again; or take this one",
                    at(p.sample),
                    who(p.sample).first().map_or(String::new(), |c| format!(", mostly clip {:?},", c.clip)),
                    limiter::DEEPEST_DB,
                    limiter::SUSTAINED_DB
                ),
                None if short < 0.0 => format!("{target} LUFS is passed by {} LU: this sound does not come nearer to it", -short),
                None => format!("{target} LUFS is not reached: {short} LU are missing"),
            });
            let limiting = Limiting { reached: made.reached, max_reduction_db: places.first().map_or(0.0, |p| p.reduction_db), limited_s: made.seconds, places, note };
            (made.result, !made.reached, Some(limiting), None)
        } else {
            if over {
                gain_db = ceiling - peak;
            }
            // The level is applied to 32-bit samples, so the peak can land a
            // hair over the ceiling. Measure what was made and step down until it does not.
            let result = loop {
                let (factor, mut levelled) = (audio::amplitude(gain_db), audio::Measured::new(rate));
                take.each(|_, pcm| {
                    job.check()?;
                    levelled.push(&pcm.iter().map(|v| audio::scaled(*v, factor)).collect::<Vec<f32>>());
                    Ok(())
                })?;
                let result = levelled.levels();
                match result.true_peak_dbtp {
                    Some(over) if over > ceiling => gain_db -= (over - ceiling).max(1e-6),
                    _ => break result,
                }
            };
            let factor = audio::amplitude(gain_db);
            take.each(|_, pcm| part(&pcm.iter().map(|v| audio::scaled(*v, factor)).collect::<Vec<f32>>()))?;
            let missing = short(&result);
            let note = (over && missing > 0.1).then(|| format!("{target} LUFS is not reached: {missing} LU are missing, because the loudest moment is at the ceiling. With limiter: true only such moments are taken down"));
            (result, over, options.limiter.then(|| Limiting { reached: true, max_reduction_db: 0.0, limited_s: 0.0, places: Vec::new(), note: None }), note)
        };
        // The whole programme was mixed; what is reported is the range that was asked for.
        let Heard { spans, gains, fades, ducks, silent_tracks } = Self::heard(tl, library, first, end, tracks)?;
        (whole.spans, whole.gains, whole.fades, whole.ducks, whole.silent_tracks) = (spans, gains, fades, ducks, silent_tracks);
        Ok((whole, gain_db, Some(Normalization { target_lufs: target, peak_ceiling_dbtp: ceiling, measured, gain_db, limited_by_ceiling, result, limiter, note })))
    }

    /// The files no output of a project may replace: the project itself and
    /// every source file it links. Where each is now is looked up only when an
    /// output would replace something, in one order so that two lists compare.
    /// Read from the project at each call: anyone may have linked a file since the last.
    fn kept(&self, conn: &Connection, project: &str) -> Result<Vec<Kept>> {
        Ok(self.kept_of(conn, project, &store::media_library(conn)?))
    }

    /// [`Workspace::kept`] by a list of the project's media that is known to be the newest.
    fn kept_of(&self, conn: &Connection, project: &str, library: &Library) -> Vec<Kept> {
        let sources = library.values().map(|m| {
            let mut info = std::borrow::Cow::Borrowed(&m.info);
            if info.path.starts_with("./") {
                self.place(conn, info.to_mut());
            }
            Kept { file: PathBuf::from(&info.path), what: format!("{:?}, a source file this project links", info.name) }
        });
        let mut kept: Vec<Kept> = std::iter::once(Kept { file: PathBuf::from(project), what: "the project file".into() }).chain(sources).collect();
        kept[1..].sort_by(|a, b| (&a.file, &a.what).cmp(&(&b.file, &b.what)));
        kept
    }

    /// Mix a range of a revision's sound to a 32-bit float stereo `.wav`.
    ///
    /// With `master_gain_db` (default 0) the mix is the sources, the level
    /// changes and that one level, so two renders at the same setting can be
    /// compared sample for sample. With `loudness_target` the whole programme
    /// is measured first, whatever range is asked for, and one level is
    /// chosen for all of it: see [`Normalization`].
    pub fn render_audio(&mut self, project: &str, output: &str, options: &MixOptions) -> Result<AudioRender> {
        let out = self.render_audio_staged(project, output, options);
        self.job.stage(0.0, 1.0);
        out
    }

    fn render_audio_staged(&mut self, project: &str, output: &str, options: &MixOptions) -> Result<AudioRender> {
        if !Path::new(output).extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("wav")) {
            return Err(Error::new(Code::InvalidRequest, "output must end in .wav"));
        }
        Self::loudness_asked(options)?;
        let conn = self.open(project)?;
        let (revision, state, state_hash) = self.film(&conn, options.revision)?;
        let state = crate::placed::seen(state)?;
        let tl = timeline::of(&state)?;
        let library = self.library(&conn)?;
        let (first, end) = Self::sample_range(&state, options.start, options.end)?;
        Self::programme(&state, options)?;
        let pending = self.root.begin(output, "wav", options.overwrite, &self.kept(&conn, project)?)?;
        self.job.stage(0.0, 0.9);
        let mut out = SoundFile::new(pending.tmp(), (end - first) as usize, Some(tl.audio_rate))?;
        let (mixed, master_gain_db, normalization) = self.mastered(tl, &library, &state, options, (first, end), pending.side(), &mut out)?;
        self.job.stage(0.9, 1.0);
        self.job.progress(0.0, "writing the file");
        let (audio_sha256, file_sha256, sample_peak) = out.finish()?;
        self.job.check()?;
        let path = pending.commit(&self.kept(&conn, project)?)?;
        self.job.progress(1.0, "done");
        self.job.stage(0.0, 1.0);
        Ok(AudioRender {
            warnings: if options.start.is_none() && options.end.is_none() && options.tracks.is_none() { timeline::sound_cut(&state).into_iter().collect() } else { Vec::new() },
            path: path.to_string_lossy().into_owned(),
            revision,
            state_hash,
            audio_rate: tl.audio_rate,
            first_sample: first,
            end_sample: end,
            audio_sha256,
            file_sha256,
            master_gain_db,
            sample_peak_dbfs: audio::decibels(sample_peak),
            tracks: options.tracks.clone(),
            audio: mixed.spans,
            gains: mixed.gains,
            fades: mixed.fades,
            ducks: mixed.ducks,
            silent_tracks: mixed.silent_tracks,
            sources: mixed.sources,
            normalization,
        })
    }

    /// Measure the loudness and peaks of a range of a revision's mix at a
    /// fixed level. Writes nothing.
    pub fn audio_measure(&mut self, project: &str, options: &MixOptions) -> Result<Loudness> {
        if options.loudness_target.is_some() || options.peak_ceiling.is_some() || options.limiter {
            return Err(Error::new(Code::InvalidRequest, "audio_measure measures at a fixed level; loudness_target, peak_ceiling and limiter belong to render_audio and render_range"));
        }
        let master_gain_db = Self::master(options)?;
        let conn = self.open(project)?;
        let (revision, state, state_hash) = self.film(&conn, options.revision)?;
        let state = crate::placed::seen(state)?;
        let tl = timeline::of(&state)?;
        let library = self.library(&conn)?;
        let (first, end) = Self::sample_range(&state, options.start, options.end)?;
        let (rate, own) = (tl.audio_rate, audio::amplitude(master_gain_db));
        // Writes nothing but, for a long one, a scratch file that goes with the call.
        static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let scratch = std::env::temp_dir().join(format!("tomada-mix-{}-{}.tmp", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
        let mut take = Take::new((end - first) as usize, rate, &scratch, false)?;
        let (mut measured, mut finite) = (audio::Measured::new(rate), true);
        let mixed = self.mix_through(tl, &library, first, end, options.tracks.as_deref(), own, options.clean, |pcm| {
            measured.push(pcm);
            finite &= pcm.iter().all(|v| v.is_finite());
            take.push(pcm)
        })?;
        Self::sound_of_numbers(&mixed, finite, rate)?;
        let factor = audio::amplitude(tl.master_gain_db) * own;
        let peaks = listen::peaks(&take)?.into_iter().filter_map(|(n, high)| {
            let n = first + n as i64;
            Some(MixPeak { at: listen::time_of(n, rate), true_peak_dbtp: listen::tidy(audio::decibels(high)?), clips: listen::who(&mixed.traces, n, rate, factor) })
        });
        let (peaks, mut quiet) = (peaks.collect(), listen::quiet(&take, first)?);
        let more_quiet = quiet.len().saturating_sub(MOST_QUIET);
        if more_quiet > 0 {
            quiet.sort_by_key(|q| std::cmp::Reverse(q[1].minus(q[0]).unwrap_or(Time::ZERO)));
            quiet.truncate(MOST_QUIET);
            quiet.sort();
        }
        let mut clips = listen::loudest(&mixed.traces, rate, factor);
        let more_clips = clips.len().saturating_sub(MOST_CLIPS);
        clips.truncate(MOST_CLIPS);
        Ok(Loudness { revision, state_hash, audio_rate: rate, first_sample: first, end_sample: end, master_gain_db, levels: measured.levels(), peaks, quiet, more_quiet, clips, more_clips, silent_tracks: mixed.silent_tracks, sources: mixed.sources })
    }

    /// Samples `start_sample .. start_sample + n_samples` of a pinned
    /// revision's mix, cut at the end of the timeline, inline in the reply:
    /// the same samples `render_audio` writes for that range with the same
    /// `tracks` and `master_gain_db`, with no file. For a player that
    /// schedules sound on its own clock, one window after another; windows
    /// joined end to end are the mix of their whole range. A window holds at
    /// most one second.
    #[allow(clippy::too_many_arguments)]
    pub fn render_pcm_window(&mut self, project: &str, revision: i64, start_sample: i64, n_samples: i64, tracks: Option<&[u32]>, master_gain_db: Option<f64>, clean: bool) -> Result<PcmWindow> {
        let master_gain_db = Self::master(&MixOptions { master_gain_db, ..MixOptions::default() })?;
        let conn = self.open(project)?;
        let (revision, state, state_hash) = self.film(&conn, Some(revision))?;
        let state = crate::placed::seen(state)?;
        let tl = timeline::of(&state)?;
        let library = self.library(&conn)?;
        drop(conn);
        let rate = tl.audio_rate as i64;
        let total = timeline::duration(&state)?.times(Time::int(rate))?.ceil();
        if start_sample < 0 || n_samples < 1 || n_samples > rate {
            return Err(Error::new(Code::InvalidRequest, format!("start_sample must be 0 or more and n_samples between 1 and {rate} (one second at the timeline's rate)")));
        }
        if start_sample >= total {
            return Err(Error::new(Code::InvalidRequest, format!("start_sample {start_sample} is at or after the end of the timeline, which has {total} samples")));
        }
        let end = start_sample.checked_add(n_samples).map_or(total, |e| e.min(total));
        // A player's window: deep sound may start from a seek (decision 0047).
        self.seeking = true;
        let mixed = self.mix_fixed(tl, &library, start_sample, end, tracks, master_gain_db, clean);
        self.seeking = false;
        let mixed = mixed?;
        let bytes = audio::pcm_bytes(&mixed.pcm);
        Ok(PcmWindow {
            revision,
            state_hash,
            audio_rate: tl.audio_rate,
            first_sample: start_sample,
            end_sample: end,
            audio_sha256: sha256_hex(&bytes),
            pcm: audio::base64(&bytes),
            silent_tracks: mixed.silent_tracks,
            sources: mixed.sources,
            exact: mixed.exact,
        })
    }

    /// Decode the sound of `start_sample .. start_sample + n_samples` of a
    /// pinned revision into the cache, for a player about to ask for windows
    /// of it: a project just opened, a seek that settled, the seconds ahead
    /// of the playhead. Every heard track, or those of `tracks`. Nothing is
    /// mixed or returned. Decoders are left waiting at the end of the range,
    /// so the next range reads on. Like a render it can be cancelled, and
    /// stops at the next clip.
    pub fn audio_prewarm(&mut self, project: &str, revision: i64, start_sample: i64, n_samples: i64, tracks: Option<&[u32]>) -> Result<Prewarm> {
        let conn = self.open(project)?;
        let (revision, state, state_hash) = self.film(&conn, Some(revision))?;
        let state = crate::placed::seen(state)?;
        let tl = timeline::of(&state)?;
        let library = self.library(&conn)?;
        drop(conn);
        let rate = tl.audio_rate as i64;
        let total = timeline::duration(&state)?.times(Time::int(rate))?.ceil();
        if start_sample < 0 || n_samples < 1 || n_samples > PREWARM_SECONDS * rate {
            return Err(Error::new(Code::InvalidRequest, format!("start_sample must be 0 or more and n_samples between 1 and {} ({PREWARM_SECONDS} seconds at the timeline's rate)", PREWARM_SECONDS * rate)));
        }
        if start_sample >= total {
            return Err(Error::new(Code::InvalidRequest, format!("start_sample {start_sample} is at or after the end of the timeline, which has {total} samples")));
        }
        let end = start_sample.checked_add(n_samples).map_or(total, |e| e.min(total));
        // In chunks of one piece of decoded sound, so a window a player asks
        // for meanwhile waits for one chunk at most: the server sets the
        // job's yield when one arrives, and the prewarm stops there.
        let (mut at, mut yielded, mut exact) = (start_sample, false, true);
        let (mut heard, mut decoded) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
        let mut mode = self.mode(false);
        self.seeking = true;
        let done = (|| -> Result<()> {
            while at < end {
                if at > start_sample && self.job.yielding() {
                    yielded = true;
                    return Ok(());
                }
                let to = ((at / SOUND_PIECE + 1) * SOUND_PIECE).min(end);
                let share = |s: i64| (s - start_sample) as f64 / (end - start_sample) as f64;
                self.job.stage(share(at), share(to));
                let mixed = self.mix(tl, &library, at, to, tracks, false)?;
                mode = mixed.sources.mode;
                heard.extend(mixed.heard);
                decoded.extend(mixed.decoded_clips);
                exact &= mixed.exact;
                at = to;
            }
            Ok(())
        })();
        self.seeking = false;
        self.job.stage(0.0, 1.0);
        done?;
        let sources = AudioReuse { mode, reused: (heard.len() - decoded.len()) as i64, decoded: decoded.len() as i64 };
        Ok(Prewarm { revision, state_hash, audio_rate: tl.audio_rate, first_sample: start_sample, end_sample: at, cached: self.cache.is_some(), sources, exact, yielded })
    }

    /// The texts of a project that hold `find`, and when they show: with a range, those that show in it.
    pub fn find_texts(&mut self, project: &str, revision: Option<i64>, start: Option<Time>, end: Option<Time>, find: &str) -> Result<FoundTexts> {
        let conn = self.open(project)?;
        let (revision, state, _) = self.film(&conn, revision)?;
        let range = if start.is_none() && end.is_none() { None } else { Some(timeline::frame_range(&state, start, end)?) };
        crate::finding::find(&state, find, revision, range)
    }

    /// Resolve a revision's timeline without rendering: where every clip
    /// lands on the output grid, which source frames and samples each run of
    /// output uses, and what deserves a look.
    pub fn timeline_inspect(&mut self, project: &str, revision: Option<i64>, start: Option<Time>, end: Option<Time>) -> Result<TimelineInspection> {
        let conn = self.open(project)?;
        let (revision, state, state_hash) = self.film(&conn, revision)?;
        let tl = timeline::of(&state)?;
        let library = self.library(&conn)?;
        let frames = timeline::frames(&state)?;
        let (first_frame, end_frame) = if frames == 0 { (0, 0) } else { timeline::frame_range(&state, start, end)? };
        // What is drawn and heard goes without what is hidden with its group; what there is, with it.
        let seen = crate::footage::shown(state.clone());
        let seen_tl = timeline::of(&seen)?;
        let stacks = timeline::stacks(seen_tl, &library, state.canvas, first_frame, end_frame)?;
        let video = timeline::video_spans(seen_tl, &stacks, first_frame)?;
        let mut audio = timeline::audio_spans(seen_tl, &library, timeline::sample_at_frame(tl, first_frame)?, timeline::sample_at_frame(tl, end_frame)?)?;
        let unseen: HashSet<&str> = tl.clips.iter().filter(|c| crate::footage::hidden(&state, &c.group)).map(|c| c.id.as_str()).collect();
        let there = |clip: &str| !unseen.contains(clip);
        audio.retain(|s| there(&s.clip));
        let clips = tl.clips.iter().map(|c| timeline::clip_timing(tl, c)).collect::<Result<Vec<_>>>()?;
        let duration = timeline::duration(&state)?;
        let mut warnings = timeline::warnings(tl, &library, &clips, &video, |a, b| bare(&seen, tl.frame_rate, a, b));
        warnings.extend(crate::notes::off_target(&state));
        warnings.extend(timeline::sound_cut(&state));
        let mut cues = Vec::new();
        for cue in seen_tl.captions.iter().flat_map(|c| &c.cues) {
            let (a, b) = (timeline::frame_at_or_after(tl, cue.start)?, timeline::frame_at_or_after(tl, cue.end)?);
            if a < b && a < end_frame && b > first_frame {
                cues.push(CueTiming { id: cue.id.clone(), start: cue.start, end: cue.end, first_frame: a, end_frame: b });
            }
            if a >= b {
                warnings.push(format!("cue {} is shorter than a frame and is never shown", cue.id));
            } else if b > frames {
                warnings.push(format!("cue {} runs past the last clip, at frame {frames}; frames after it are not drawn", cue.id));
            }
        }
        for (c, m) in tl.clips.iter().filter_map(|c| Some((c, c.mask.as_ref()?))) {
            // Of a picture, past its ends too, that is as wanted.
            let Some(video) = m.matte.as_ref().filter(|_| !c.still).and_then(|hash| library.get(hash)?.info.video.as_ref()) else { continue };
            // On the source's clock; a matte holds its first and last frame past its ends.
            let (from, until) = (video.start.plus(m.matte_start)?, video.end.plus(m.matte_start)?);
            let Some(source) = library.get(&c.media) else { continue };
            // The source frames the clip plays, with a dissolve's past its own ends.
            let (start, end) = timeline::plays(tl, c)?;
            let (a, b) = source.index.shown(start, end)?;
            // Files round their times, to a millisecond at most.
            let slack = Time::new(1, 500).expect("a time");
            if from > source.index.time_of(a)?.plus(slack)? || until < source.index.time_of(b)?.plus(slack)? {
                let (first, last) = timeline::source_range(tl, c).and_then(|(a, b)| source.index.shown(a, b))?;
                let how = if last - first + 1 > cutout::MAX_FRAMES {
                    format!("It is longer than one matte may be, {} frames: split it with split_clip, then call matte_make and set_mask for each part", cutout::MAX_FRAMES)
                } else {
                    format!("For a matte of all of it call matte_make with clip {} and the same person and points, and set_mask with the mask it gives", c.id)
                };
                warnings.push(format!("the matte of clip {0} covers source times {from} .. {until} s and the clip plays {start} .. {end} s, its transitions included: outside the matte its first or last frame is held, and the cutout falls out of step. {how}", c.id));
            }
        }
        for layer in state.layers.iter().filter(|l| l.staging().is_some_and(|s| s.timed())) {
            let Some(span) = pose::span(layer, tl.frame_rate)? else { continue };
            if span.end.is_some_and(|end| end <= span.first) {
                warnings.push(format!("layer {} is on screen for less than a frame and is never shown", layer.id()));
            } else if span.first >= frames {
                warnings.push(format!("layer {} appears at frame {}, and the timeline ends at frame {frames}: it is never shown. Give it a duration to make the timeline as long", layer.id(), span.first));
            }
        }
        Ok(TimelineInspection {
            revision,
            state_hash,
            frame_rate: tl.frame_rate,
            audio_rate: tl.audio_rate,
            duration,
            frames,
            samples: duration.times(Time::int(tl.audio_rate as i64))?.ceil(),
            first_frame,
            end_frame,
            warnings,
            clips,
            video,
            audio,
            gains: timeline::gain_timings(tl)?.into_iter().filter(|g| there(&g.clip)).collect(),
            fades: timeline::fade_timings(tl)?.into_iter().filter(|f| there(&f.clip)).collect(),
            ducks: timeline::duck_timings(seen_tl)?,
            tracks: timeline::tracks(tl),
            cues,
            video_tracks: {
                let mut numbers: Vec<u32> = tl.clips.iter().filter(|c| c.stream == Stream::Video).map(|c| c.track).chain(tl.video_tracks.iter().map(|t| t.track)).collect();
                numbers.sort();
                numbers.dedup();
                numbers.into_iter().map(|n| locks::video_track(tl, n)).collect()
            },
            hidden_layers: state.layers.iter().filter(|l| order::hidden(&state, l)).map(|l| l.id().to_string()).collect(),
            locked_layers: state.layers.iter().filter(|l| groups::locked(&state, l)).map(|l| l.id().to_string()).collect(),
            groups: groups::listed(&state)?,
            sequences: crate::sequence::listed(&state)?,
            order: if state.layers.is_empty() { Vec::new() } else { order::spans(&seen, &library, &stacks, first_frame)? },
        })
    }

    /// Render a time range of a revision with picture and sound. The range is
    /// widened to whole frames and defaults to the whole timeline. `.mkv`
    /// output is lossless and decodes to exactly the frames and samples
    /// hashed here; `.mp4` is for viewing.
    #[allow(clippy::too_many_arguments)]
    pub fn render_range(&mut self, project: &str, output: &str, revision: Option<i64>, start: Option<Time>, end: Option<Time>, overwrite: bool, frame_hashes: bool) -> Result<RangeRender> {
        self.render_range_as(project, output, frame_hashes, &MixOptions { revision, start, end, overwrite, ..MixOptions::default() })
    }

    /// [`Workspace::render_range`] with every frame drawn from the project
    /// alone: the frame cache is neither read nor written.
    #[allow(clippy::too_many_arguments)]
    pub fn render_range_clean(&mut self, project: &str, output: &str, revision: Option<i64>, start: Option<Time>, end: Option<Time>, overwrite: bool, frame_hashes: bool) -> Result<RangeRender> {
        self.render_range_as(project, output, frame_hashes, &MixOptions { revision, start, end, overwrite, clean: true, ..MixOptions::default() })
    }

    /// [`Workspace::render_range`] with its sound mixed as `options` ask: at
    /// `master_gain_db`, or brought to a `loudness_target`, with the samples
    /// [`Workspace::render_audio`] gives for the same range. `tracks` is not taken.
    pub fn render_range_as(&mut self, project: &str, output: &str, frame_hashes: bool, options: &MixOptions) -> Result<RangeRender> {
        let (start, end) = (options.start, options.end);
        // The whole film is an export. A part may be a preview somebody waits for.
        let _gives_way = if start.is_none() && end.is_none() { GivesWay::start() } else { None };
        let out = self.render_range_staged(project, output, frame_hashes, options);
        self.job.stage(0.0, 1.0);
        out
    }

    /// Every staged call puts the stage back to the whole call when it ends, failed or not.
    fn render_range_staged(&mut self, project: &str, output: &str, frame_hashes: bool, options: &MixOptions) -> Result<RangeRender> {
        let &MixOptions { revision, start, end, overwrite, clean, .. } = options;
        let format = match Path::new(output).extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
            Some("mkv") => Format::Mkv,
            Some("mp4") => Format::Mp4(options.quality.unwrap_or_default()),
            _ => return Err(Error::new(Code::InvalidRequest, "output must end in .mp4 (H.264 and AAC: for viewing, YouTube and other sites) or .mkv (lossless and very large, for checking)")),
        };
        if format == Format::Mkv && options.quality.is_some() {
            return Err(Error::new(Code::InvalidRequest, "quality is for an .mp4, the file for YouTube and other sites; an .mkv is lossless, and very large"));
        }
        if options.fast && !matches!(format, Format::Mp4(Quality::Standard)) {
            return Err(Error::new(Code::InvalidRequest, "fast is for an .mp4 in standard quality: leave out quality, or fast"));
        }
        if options.tracks.is_some() {
            return Err(Error::new(Code::InvalidRequest, "a render with picture has every heard track; mute the others with set_track"));
        }
        if options.scale.is_some_and(|s| !(0.1..=1.0).contains(&s)) {
            return Err(Error::new(Code::InvalidRequest, "scale is from 0.1 to 1: below 1 the file is a smaller draft, such as 0.33 for a third of the width and height"));
        }
        let scale = options.scale.filter(|s| *s < 1.0);
        Self::loudness_asked(options)?;
        let conn = self.open(project)?;
        let (revision, state, state_hash) = self.film(&conn, revision)?;
        let state = crate::placed::seen(state)?;
        let tl = timeline::of(&state)?;
        let library = self.library(&conn)?;
        let (first_frame, end_frame) = timeline::frame_range(&state, start, end)?;
        if end_frame - first_frame > MAX_RANGE_FRAMES {
            return Err(Error::new(Code::InvalidRequest, format!("a render is limited to {MAX_RANGE_FRAMES} frames; choose a shorter range")));
        }
        let (width, height) = drafted(state.canvas, scale);
        if format != Format::Mkv && (width % 2 == 1 || height % 2 == 1) {
            return Err(Error::new(Code::InvalidRequest, "an .mp4 needs even canvas dimensions; render to .mkv instead"));
        }
        let (first_sample, end_sample) = (timeline::sample_at_frame(tl, first_frame)?, timeline::sample_at_frame(tl, end_frame)?);
        Self::programme(&state, options)?;
        let begun = Instant::now();
        let pending = self.root.begin(output, format.extension(), overwrite, &self.kept(&conn, project)?)?;
        let mut format = format;
        // A larger film goes the usual way, and nothing is wrong with that.
        let fast = options.fast && media::fast_is_for(width, height);
        if fast {
            match media::card_encodes(width, height, tl.frame_rate, &|| self.job.check()) {
                Ok(()) => format = Format::Fast,
                Err(e) => eprintln!("[tomada] the card's encoder does not work here, so FFmpeg's own is used: {e}"),
            }
            self.job.check()?;
        }
        // Before anybody waits.
        let (estimated, long) = match options.minutes.filter(|m| *m > 0) {
            Some(minutes) => {
                // Written to files of its own, which go when it is over: a long mix is kept where the film will be
                // written, and only where nothing is yet.
                let trial = self.root.begin(output, format.extension(), overwrite, &self.kept(&conn, project)?)?;
                self.agreed(minutes, &conn, &state, &library, (first_frame, end_frame), clean, scale, &forecast::Made { pending: &trial, format, samples: (first_sample, end_sample) })?
            }
            None => (false, None),
        };
        // One that already said it takes longer was not too low.
        let too_low = estimated && long.is_none();
        // A render with picture decodes its sound each time; only render_audio and audio_measure keep decoded sound.
        self.job.stage(0.0, 0.05);
        let mut sound = SoundFile::new(pending.side(), (end_sample - first_sample) as usize, None)?;
        // The film's own file is not begun yet: a long mix waits in its place.
        let (mixed, _, normalization) = self.mastered(tl, &library, &state, &MixOptions { clean: true, ..options.clone() }, (first_sample, end_sample), pending.tmp(), &mut sound)?;
        let Mixed { spans: audio, silent_tracks, .. } = mixed;
        let (audio_sha256, ..) = sound.finish()?;

        let (count, handed) = (end_frame - first_frame, std::cell::Cell::new(0i64));
        // Drawn, encoded and finished. Outside is what no other encoder mends, inside what this one failed at.
        let written = |ws: &mut Self, format: Format, from: f64| -> Result<Result<(Pass, Sha256, Option<Vec<String>>)>> {
            let encoder = match Encoder::start(pending.tmp(), format, width, height, tl.frame_rate, pending.side(), tl.audio_rate) {
                Ok(encoder) => encoder,
                Err(e) => return Ok(Err(e)),
            };
            let handing = Handing::new(encoder, frame_hashes)?;
            ws.job.stage(from, 0.97);
            handed.set(0);
            // A draft is made smaller on the card, as for a viewer, and neither reads nor fills the cache.
            (ws.view, ws.coarse) = (scale.map(|_| (width, height)), scale.map(Coarse::Draft));
            let pass = ws.frames(&conn, &state, &library, first_frame, end_frame, clean || scale.is_some(), |_, pixels| {
                handed.set(handed.get() + 1);
                handing.hand.send(packed(pixels, scale.is_some())).map_err(|_| Error::new(Code::Render, "the encoder stopped taking frames"))
            });
            (ws.view, ws.coarse) = (None, None);
            // An encoder that failed first is why no more frames could be handed over. A render that failed or was
            // cancelled ends here, and its encoder with it.
            let Handed { encoder, all, each, .. } = match handing.end() {
                Ok(handed) => handed,
                Err(e) => return Ok(Err(e)),
            };
            let pass = pass?;
            ws.job.stage(0.97, 1.0);
            ws.job.progress(0.0, "finishing the file");
            ws.job.check()?;
            let clock = timing::start();
            if let Err(e) = encoder.finish() {
                return Ok(Err(e));
            }
            timing::add("encode: wait for the encoder to finish", clock);
            timing::report("file", count);
            Ok(Ok((pass, all, each)))
        };
        let mut done = written(self, format, 0.05)?;
        if format == Format::Fast {
            // A driver can lose frames and call it done.
            done = done.and_then(|done| match media::frames_in(pending.tmp())? {
                n if n == count => Ok(done),
                n => Err(Error::new(Code::Media, format!("the file has {n} frames and not {count}"))),
            });
            if let Err(e) = &done {
                // Another encoder needs the disk as well.
                if e.code != Code::NoSpace {
                    self.job.check()?;
                    eprintln!("[tomada] the card's encoder failed after {} frames, so FFmpeg's own makes the file: {e}", handed.get());
                    format = Format::Mp4(Quality::Standard);
                    // Progress goes on from where it was.
                    let from = 0.05 + 0.92 * handed.get() as f64 / count.max(1) as f64;
                    done = written(self, format, from.min(0.96))?;
                }
            }
        }
        let (pass, all, each) = done?;
        let unlike = (fast && format != Format::Fast).then(|| "fast: the graphics card's encoder did not work on this computer, so the file was made the usual way, which takes longer".to_string());
        let Pass { stacks, composited, how, .. } = pass;
        let file_sha256 = file_sha256(pending.tmp()).map_err(|e| Error::new(Code::Io, format!("reading the render back: {e}")))?;
        // Cancelled while the file was finished: it is removed, not published.
        self.job.progress(0.5, "writing the file");
        self.job.check()?;
        let path = pending.commit(&self.kept(&conn, project)?)?;
        self.job.progress(1.0, "done");
        self.job.stage(0.0, 1.0);
        let video = timeline::video_spans(tl, &stacks, first_frame)?;
        let clips = tl.clips.iter().map(|c| timeline::clip_timing(tl, c)).collect::<Result<Vec<_>>>()?;
        let over = options.minutes.filter(|m| *m > 0).and_then(|m| forecast::overrun(begun.elapsed().as_secs_f64(), m, too_low));
        let encoded = (normalization.is_some() && format != Format::Mkv).then(|| "loudness and true peak are of the sound before it is encoded: AAC can put a peak a few tenths of a dB higher. For a strict limit ask for a lower peak_ceiling, or render an .mkv".to_string());
        Ok(RangeRender {
            path: path.to_string_lossy().into_owned(),
            revision,
            state_hash,
            format: format.extension().into(),
            lossless: format == Format::Mkv,
            width,
            height,
            fast: options.fast.then_some(format == Format::Fast),
            draft: scale.map(|_| format!("a draft of {width}x{height}. The finished film is {}x{} and also draws 3D scenes finer; for that leave out scale", state.canvas.width, state.canvas.height)),
            frame_rate: tl.frame_rate,
            first_frame,
            end_frame,
            audio_rate: tl.audio_rate,
            first_sample,
            end_sample,
            frames_sha256: hex(&all.finalize()),
            audio_sha256,
            frame_hashes: each,
            file_sha256,
            normalization,
            silent_tracks,
            warnings: timeline::warnings(tl, &library, &clips, &video, |a, b| bare(&state, tl.frame_rate, a, b)).into_iter().chain((start.is_none() && end.is_none()).then(|| [crate::notes::off_target(&state), timeline::sound_cut(&state)]).into_iter().flatten().flatten()).chain(self.turns_spent()).chain(unlike).chain(encoded).chain(long).chain(over).collect(),
            video,
            audio,
            adapter: if composited { Some(self.renderer()?.adapter().clone()) } else { None },
            reuse: reuse_of(self.mode(clean || scale.is_some()), first_frame, &how),
        })
    }

    /// Whether an export of this project can be `fast` on this computer.
    pub fn fast_check(&mut self, project: &str) -> Result<FastCheck> {
        let conn = self.open(project)?;
        let (_, state, _) = store::replay(&conn, None)?;
        let (width, height) = (state.canvas.width, state.canvas.height);
        if !media::fast_is_for(width, height) {
            return Ok(FastCheck { works: false, why: Some("fast is for films up to 1920x1080, or as many pixels".into()) });
        }
        let tried = media::card_encodes(width, height, timeline::of(&state)?.frame_rate, &|| self.job.check());
        self.job.check()?;
        Ok(FastCheck { works: tried.is_ok(), why: tried.err().map(|e| e.message) })
    }

    /// Render a range twice and compare: once the way `render_range` does,
    /// reusing cached frames, and once from the project alone. Frames that
    /// differ are reported and their cache entries deleted. Nothing is
    /// written to the workspace.
    pub fn render_verify(&mut self, project: &str, revision: Option<i64>, start: Option<Time>, end: Option<Time>) -> Result<Verification> {
        let out = self.render_verify_staged(project, revision, start, end);
        self.job.stage(0.0, 1.0);
        out
    }

    fn render_verify_staged(&mut self, project: &str, revision: Option<i64>, start: Option<Time>, end: Option<Time>) -> Result<Verification> {
        let conn = self.open(project)?;
        let (revision, state, state_hash) = self.film(&conn, revision)?;
        let state = crate::placed::seen(state)?;
        let library = self.library(&conn)?;
        let (first_frame, end_frame) = timeline::frame_range(&state, start, end)?;
        if end_frame - first_frame > MAX_RANGE_FRAMES {
            return Err(Error::new(Code::InvalidRequest, format!("a verification is limited to {MAX_RANGE_FRAMES} frames; choose a shorter range")));
        }
        let (mut all, mut each) = (Sha256::new(), Vec::<[u8; 32]>::new());
        self.job.stage(0.0, 0.5);
        let incremental = self.frames(&conn, &state, &library, first_frame, end_frame, false, |_, rgb| {
            all.update(&rgb[..]);
            each.push(Sha256::digest(&rgb[..]).into());
            Ok(())
        })?;
        let (mut clean_all, mut differs) = (Sha256::new(), Vec::<bool>::new());
        self.job.stage(0.5, 1.0);
        self.frames(&conn, &state, &library, first_frame, end_frame, true, |_, rgb| {
            clean_all.update(&rgb[..]);
            let same = each.get(differs.len()).is_some_and(|hash| hash[..] == Sha256::digest(&rgb[..])[..]);
            differs.push(!same);
            Ok(())
        })?;
        for (key, _) in incremental.keys.iter().zip(&differs).filter(|(_, differs)| **differs) {
            if let (Some(key), Some(cache)) = (key, self.cache.as_mut()) {
                cache.purge(key);
            }
        }
        if differs.contains(&true) {
            // The wrong frame may have been made of a wrong source frame.
            self.sources.clear();
        }
        self.job.progress(1.0, "done");
        self.job.stage(0.0, 1.0);
        Ok(Verification {
            revision,
            state_hash,
            first_frame,
            end_frame,
            identical: differs.len() == each.len() && !differs.contains(&true),
            mismatched_frames: timeline::runs(first_frame, differs.iter().copied()),
            incremental_frames_sha256: hex(&all.finalize()),
            clean_frames_sha256: hex(&clean_all.finalize()),
            reuse: reuse_of(self.mode(false), first_frame, &incremental.how),
            adapter: if incremental.composited { Some(self.renderer()?.adapter().clone()) } else { None },
        })
    }

    /// Render two revisions over the same range with the same settings and
    /// compare them: every frame's pixels and every sample of the mix. Also
    /// reports which frames the two timelines resolve differently, so a
    /// difference anywhere else stands out.
    pub fn render_compare(&mut self, project: &str, a: i64, b: i64, start: Option<Time>, end: Option<Time>) -> Result<Comparison> {
        self.render_compare_as(project, a, b, start, end, false)
    }

    /// [`Workspace::render_compare`] with both revisions drawn from the
    /// project alone, without the frame cache.
    pub fn render_compare_clean(&mut self, project: &str, a: i64, b: i64, start: Option<Time>, end: Option<Time>) -> Result<Comparison> {
        self.render_compare_as(project, a, b, start, end, true)
    }

    fn render_compare_as(&mut self, project: &str, a: i64, b: i64, start: Option<Time>, end: Option<Time>, clean: bool) -> Result<Comparison> {
        let out = self.render_compare_staged(project, a, b, start, end, clean);
        self.job.stage(0.0, 1.0);
        out
    }

    fn render_compare_staged(&mut self, project: &str, a: i64, b: i64, start: Option<Time>, end: Option<Time>, clean: bool) -> Result<Comparison> {
        let conn = self.open(project)?;
        let (_, state_a, _) = self.film(&conn, Some(a))?;
        let state_a = crate::placed::seen(state_a)?;
        let (_, state_b, _) = self.film(&conn, Some(b))?;
        let state_b = crate::placed::seen(state_b)?;
        let (tl_a, tl_b) = (timeline::of(&state_a)?, timeline::of(&state_b)?);
        let library = self.library(&conn)?;
        // The range covers whichever version is longer.
        let longest = if timeline::frames(&state_a)? >= timeline::frames(&state_b)? { &state_a } else { &state_b };
        let longer = timeline::of(longest)?;
        let (first_frame, end_frame) = timeline::frame_range(longest, start, end)?;
        if end_frame - first_frame > MAX_RANGE_FRAMES {
            return Err(Error::new(Code::InvalidRequest, format!("a comparison is limited to {MAX_RANGE_FRAMES} frames; choose a shorter range")));
        }
        let render = |ws: &mut Workspace, state: &State| -> Result<(Vec<Stack>, Vec<[u8; 32]>, Reuse)> {
            let mut hashes = Vec::new();
            let pass = ws.frames(&conn, state, &library, first_frame, end_frame, clean, |_, rgb| {
                hashes.push(Sha256::digest(&rgb[..]).into());
                Ok(())
            })?;
            Ok((pass.stacks, hashes, reuse_of(ws.mode(clean), first_frame, &pass.how)))
        };
        self.job.stage(0.0, 0.45);
        let (shown_a, pixels_a, a_reuse) = render(self, &state_a)?;
        self.job.stage(0.45, 0.9);
        let (shown_b, pixels_b, b_reuse) = render(self, &state_b)?;
        let differing: Vec<bool> = pixels_a.iter().zip(&pixels_b).map(|(x, y)| x != y).collect();
        // What a frame draws from: the media, source frame, transform, effects and keys of each of its
        // pictures, not the clip ids. Keys count by their source times, which a move or trim keeps.
        type Lane = ((Animated, Option<String>, Option<EffectParam>), Vec<(Option<Time>, KeyValue, KeyEase)>);
        // A hold has one source time, and its keys and what reads the time still have their own.
        let clock = |c: &Clip, into: Time| if c.holds() { c.source_in.plus(into) } else { c.source_at(into) };
        let on_source = |c: &Clip| -> Vec<Lane> {
            c.keyframes.iter().map(|l| ((l.property, l.effect.clone(), l.param), l.keys.iter().map(|k| (clock(c, k.at).ok(), k.value, k.ease)).collect())).collect()
        };
        // A keyed clip's values, and an effect file's time, are read at the frame's exact time, finer than its source frame: that counts too.
        let source = |tl: &Timeline, s: &Stack, k: i64| {
            s.iter()
                .map(|(clip, frame)| {
                    let c = &tl.clips[*clip];
                    let exact = (!c.keyframes.is_empty() || look::has_looks(c) || c.mask.as_ref().is_some_and(|m| m.on_picture)).then(|| Time::int(k).over(tl.frame_rate).and_then(|t| t.minus(c.start)).and_then(|t| clock(c, t)).ok()).flatten();
                    // How strongly a dissolve draws it, by the bits of the weight.
                    let dissolve = timeline::dissolve_weight(tl, *clip, k).ok().flatten().map(f64::to_bits);
                    // And what a transition by an effect file makes of it.
                    let joined = timeline::joined(tl, *clip, k).ok().flatten().map(|j| {
                        let t = &tl.transitions[j.transition];
                        // Its id decides its seed.
                        (t.id.clone(), t.hash.clone(), t.params.clone(), j.leaving, j.progress.to_bits())
                    });
                    ((c.media.clone(), c.clear, c.shutter), *frame, c.transform, c.framing, c.effects.clone(), on_source(c), exact, (dissolve, joined), c.mask.clone())
                })
                .collect::<Vec<_>>()
        };
        // Each layer that is not hidden, with the keys of the groups round it, whatever those are called.
        let drawn = |state: &State| {
            let moved = |l: &Layer| groups::around(state, groups::of(l)).filter(|g| !g.keyframes.is_empty() || hold::of_group(g).is_some()).map(|g| (g.anchor, g.keyframes.clone(), hold::of_group(g).cloned())).collect::<Vec<_>>();
            order::shown(state).layers.iter().map(|l| (order::pictured(l), moved(l), groups::shutter(state, l))).collect::<Vec<_>>()
        };
        let (whole_a, whole_b) = (whole::changing(&state_a)?, whole::changing(&state_b)?);
        // The groups that move clips or are one picture, those that are there then.
        let wholes_differ = |k: i64| {
            let then = |tl: &Timeline| Time::int(k).over(tl.frame_rate).ok();
            then(tl_a).map(|t| whole::changing_at(&whole_a, t)) != then(tl_b).map(|t| whole::changing_at(&whole_b, t))
        };
        // A hidden scene shows in what follows its camera. Where only one side follows it, the effect itself differs, and only where that is.
        let (follows_a, follows_b) = (crate::effects::stored::all_leaders(&order::shown(&state_a)), crate::effects::stored::all_leaders(&order::shown(&state_b)));
        let lent = |state: &State| state.layers.iter().filter(|l| follows_a.contains(l.id()) && follows_b.contains(l.id())).map(order::pictured).collect::<Vec<_>>();
        let scene_differs = drawn(&state_a) != drawn(&state_b) || lent(&state_a) != lent(&state_b) || state_a.background != state_b.background || state_a.canvas != state_b.canvas;
        // The cue a frame shows, by its text and resolved style.
        type Shown = (i64, i64, (String, CaptionStyle, Vec<String>, Vec<i64>));
        let shown_cues = |tl: &Timeline| -> Result<Vec<Shown>> {
            let Some(track) = tl.captions.as_ref().filter(|c| !c.hidden) else { return Ok(Vec::new()) };
            track.cues.iter().map(|c| {
                let style = crate::captions::style_of(&track.style, c);
                let words = spoken_frames(tl, c, &style)?;
                Ok((timeline::frame_at_or_after(tl, c.start)?, timeline::frame_at_or_after(tl, c.end)?, (c.text.clone(), style, crate::captions::fonts_of(&track.style, c), words)))
            }).collect()
        };
        // A layer below a track changes places when a clip changes tracks.
        let seats = |state: &State, s: &Stack, k: i64| order::seats(state, &library, s, k).ok();
        // Those of the film, and of each scene where it lies.
        let everywhere = |tl: &Timeline| -> Result<Vec<Vec<Shown>>> {
            let scene = |p: &Arc<crate::placed::Placed>| {
                let cues = shown_cues(timeline::of(&p.state)?)?.into_iter().map(|(a, b, look)| ((a + p.frames).max(p.first), (b + p.frames).min(p.end), look));
                Ok(cues.filter(|(a, b, _)| a < b).collect())
            };
            std::iter::once(shown_cues(tl)).chain(tl.placed.iter().map(scene)).collect()
        };
        let (cues_a, cues_b) = (everywhere(tl_a)?, everywhere(tl_b)?);
        fn cue_at(cues: &[Shown], k: i64) -> Option<&(String, CaptionStyle, Vec<String>, Vec<i64>)> {
            let i = cues.partition_point(|c| c.0 <= k);
            i.checked_sub(1).map(|i| &cues[i]).filter(|c| k < c.1).map(|c| &c.2)
        }
        let cues_at = |all: &[Vec<Shown>], k: i64| all.iter().filter_map(|cues| cue_at(cues, k).cloned()).collect::<Vec<_>>();
        let affected: Vec<bool> = shown_a.iter().zip(&shown_b).enumerate().map(|(offset, (x, y))| { let k = first_frame + offset as i64; scene_differs || wholes_differ(k) || source(tl_a, x, k) != source(tl_b, y, k) || seats(&state_a, x, k) != seats(&state_b, y, k) || cues_at(&cues_a, k) != cues_at(&cues_b, k) }).collect();

        let (first_sample, end_sample) = (timeline::sample_at_frame(longer, first_frame)?, timeline::sample_at_frame(longer, end_frame)?);
        self.job.stage(0.9, 0.95);
        let (mut pcm_a, mut pcm_b) = (Vec::new(), Vec::new());
        self.mix_through(tl_a, &library, first_sample, end_sample, None, 1.0, true, |pcm| Ok(pcm_a.extend_from_slice(pcm)))?;
        self.job.stage(0.95, 1.0);
        self.mix_through(tl_b, &library, first_sample, end_sample, None, 1.0, true, |pcm| Ok(pcm_b.extend_from_slice(pcm)))?;
        self.job.progress(1.0, "done");
        self.job.stage(0.0, 1.0);
        let differs = |i: usize| pcm_a[i * 2].to_bits() != pcm_b[i * 2].to_bits() || pcm_a[i * 2 + 1].to_bits() != pcm_b[i * 2 + 1].to_bits();
        let samples = pcm_a.len() / 2;
        let first_differing = (0..samples).find(|i| differs(*i));
        Ok(Comparison {
            a,
            b,
            first_frame,
            end_frame,
            differing_frames: timeline::runs(first_frame, differing.iter().copied()),
            affected_frames: timeline::runs(first_frame, affected.iter().copied()),
            unexpected_frames: timeline::runs(first_frame, differing.iter().zip(&affected).map(|(d, a)| *d && !*a)),
            first_sample,
            end_sample,
            audio_identical: first_differing.is_none(),
            first_differing_sample: first_differing.map(|i| first_sample + i as i64),
            differing_samples: (0..samples).filter(|i| differs(*i)).count() as i64,
            a_audio_sha256: sha256_hex(&pcm_bytes(&pcm_a)),
            b_audio_sha256: sha256_hex(&pcm_bytes(&pcm_b)),
            a_reuse,
            b_reuse,
        })
    }

    /// Write a revision as a cuts-only OpenTimelineIO file another editor can
    /// open, with a report of what the file keeps. The project and its
    /// history are not touched. Media links are relative to the exported file
    /// unless `absolute_media_paths` is set.
    pub fn timeline_export(&mut self, project: &str, output: &str, revision: Option<i64>, overwrite: bool, absolute_media_paths: bool) -> Result<Export> {
        let conn = self.open(project)?;
        let (revision, state, state_hash) = store::replay(&conn, revision)?;
        if let Some(c) = timeline::of(&state)?.clips.iter().find(|c| c.sequence().is_some()) {
            return Err(Error::new(Code::Unsupported, format!("clip {:?} shows a scene of this film, and a file for another editor can't hold scenes yet. Render the film with render_range, or scene by scene with sequence", c.id)));
        }
        let state = crate::footage::written(state);
        let library = self.library(&conn)?;
        let pending = self.root.begin(output, "otio", overwrite, &self.kept(&conn, project)?)?;
        let root = self.root.path().to_path_buf();
        let from = pending.tmp().parent().unwrap_or(&root).to_path_buf();
        let url = |m: &MediaInfo| {
            let file = root.join(&m.path);
            let (a, b): (Vec<_>, Vec<_>) = (from.components().collect(), file.components().collect());
            let shared = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
            // Nothing shared means another disk: no relative path leads there.
            if absolute_media_paths || shared == 0 {
                return file_url(&file.to_string_lossy(), cfg!(windows));
            }
            let up = std::iter::repeat_n("..".to_string(), a.len() - shared);
            up.chain(b[shared..].iter().map(|c| c.as_os_str().to_string_lossy().into_owned())).collect::<Vec<_>>().join("/")
        };
        let name = Path::new(project).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let (doc, mut report) = export::otio(&format!("{name} r{revision}"), &state, &library, &url)?;
        let mut used: Vec<&MediaInfo> = library.values().map(|m| &m.info).filter(|m| timeline::of(&state).is_ok_and(|tl| tl.clips.iter().any(|c| c.media == m.hash && c.sound.is_none() && !export::left_out(tl, c)))).collect();
        used.sort_by(|a, b| a.hash.cmp(&b.hash));
        for m in used {
            if let Err(e) = self.locate(m) {
                if e.code == Code::Cancelled {
                    return Err(e);
                }
                report.dropped.push(ExportNote { item: m.hash.clone(), note: format!("the link will not resolve: {}", e.message) });
            }
        }
        let bytes = serde_json::to_vec_pretty(&doc).expect("timeline serialises");
        std::fs::write(pending.tmp(), &bytes).map_err(|e| Error::new(Code::Io, format!("writing {output:?}: {e}")))?;
        let path = pending.commit(&self.kept(&conn, project)?)?;
        Ok(Export { path: path.to_string_lossy().into_owned(), revision, state_hash, format: "otio".into(), file_sha256: sha256_hex(&bytes), report })
    }

    /// Write the caption track of a revision as an `.srt` or `.vtt` subtitle
    /// file, chosen by the extension of `output`. Cue times round outward to
    /// whole milliseconds without overlapping; styles are not carried. The
    /// project and its history are not touched.
    pub fn captions_export(&mut self, project: &str, output: &str, revision: Option<i64>, overwrite: bool) -> Result<Export> {
        let conn = self.open(project)?;
        let (revision, state, state_hash) = store::replay(&conn, revision)?;
        let state = crate::placed::with_cues(state)?;
        let whole = timeline::of(&state)?.captions.as_ref().map_or(0, |c| c.cues.len());
        let state = crate::footage::shown(state);
        let format = match Path::new(output).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()) {
            Some(e) if e == "srt" || e == "vtt" => e,
            _ => return Err(Error::new(Code::InvalidRequest, format!("{output:?} must end in .srt or .vtt"))),
        };
        let track = timeline::of(&state)?.captions.as_ref().filter(|c| !c.cues.is_empty()).ok_or_else(|| {
            let why = if whole > 0 { format!("all {whole} captions of revision {revision} are hidden with their group; show it with set_group, hidden false, to export them") } else { format!("revision {revision} has no captions to export") };
            Error::new(Code::InvalidRequest, why)
        })?;
        let text = crate::captions::sidecar(track, format == "vtt")?;
        let pending = self.root.begin(output, &format, overwrite, &self.kept(&conn, project)?)?;
        std::fs::write(pending.tmp(), text.as_bytes()).map_err(|e| Error::new(Code::Io, format!("writing {output:?}: {e}")))?;
        let path = pending.commit(&self.kept(&conn, project)?)?;
        let mut report = ExportReport::default();
        let count = track.cues.len();
        report.survived.push(ExportNote { item: "captions".into(), note: format!("{count} cue{} with {} text and timing to the millisecond", if count == 1 { "" } else { "s" }, if count == 1 { "its" } else { "their" }) });
        if track.style != CaptionStyle::default() || track.cues.iter().any(|c| c.style.is_some()) {
            report.dropped.push(ExportNote { item: "captions".into(), note: "caption styles (font, weight, size, position, background, color, outline and the look of the spoken word) are not part of a subtitle file; the player draws the cues its own way".into() });
        }
        if whole > count {
            report.dropped.push(ExportNote { item: "captions".into(), note: format!("{} more are hidden with their group in the project, and their sound is silent, so they are not in the file", whole - count) });
        }
        if track.hidden {
            report.survived.push(ExportNote { item: "captions".into(), note: "the track is hidden in the project, so these cues are not burned into renders; the subtitle file carries them all the same".into() });
        }
        Ok(Export { path: path.to_string_lossy().into_owned(), revision, state_hash, format, file_sha256: sha256_hex(text.as_bytes()), report })
    }

    /// Copy a project, with its whole history and every branch, and the
    /// original of every media it links into a new folder: `<folder>.toma`
    /// and `media/`. The copy finds its media from its own folder, so the
    /// folder can be moved, sent and edited anywhere. Every file is checked
    /// against its content hash as it is copied. An original that a branch
    /// uses at its tip and that is missing or changed refuses the export; one
    /// that none does is left out and listed. The folder appears only once
    /// it is complete, and the project itself is not changed.
    pub fn project_export(&mut self, project: &str, output: &str) -> Result<ProjectExport> {
        let out = self.project_export_staged(project, output);
        self.job.stage(0.0, 1.0);
        out
    }

    fn project_export_staged(&mut self, project: &str, output: &str) -> Result<ProjectExport> {
        let conn = self.open(project)?;
        let pending = self.root.begin_folder(output)?;
        self.job.progress(0.0, "preparing");
        let folder = pending.target().file_name().unwrap().to_string_lossy().into_owned();
        let name = format!("{folder}.toma");
        let file = pending.tmp().join(&name);
        // The new disk's room, asked again below once the media are known.
        let size = conn.path().and_then(|p| std::fs::metadata(p).ok()).map_or(0, |m| m.len());
        // Twice: the draft and the file made from it are there together for a moment.
        room_for(pending.tmp(), size.saturating_mul(2))?;
        // The records are changed in a draft, and the file to hand on is then
        // written from the draft's records: a file changed in place would
        // keep old paths in its unused parts.
        let writing = |e: std::io::Error| Error::new(Code::Io, format!("writing {output:?}: {e}"));
        let draft = pending.tmp().join("draft");
        std::fs::create_dir(&draft).map_err(writing)?;
        store::copy_to(&conn, &draft.join(&name))?;
        // From here on the copy says what the project is; the project itself may move on.
        let mut copy = store::open(&draft.join(&name))?;
        let mut used = HashSet::new();
        for branch in store::branches(&copy)? {
            let (_, state, _) = store::replay(&copy, Some(branch.tip))?;
            for (_, state) in crate::sequence::each(&state)? {
                used.extend(crate::sequence::files(&state));
            }
        }
        // What `library` readies for `locate`, without reading any frame index.
        self.stamps = (conn.path().filter(|p| !p.is_empty()).map(PathBuf::from), store::media_stamps(&conn)?);
        let mut media = store::media_infos(&copy)?;
        media.sort_by(|a, b| (&a.name, &a.hash).cmp(&(&b.name, &b.hash)));
        let (mut found, mut left_out, mut lacking, mut paths, mut taken) = (Vec::new(), Vec::new(), Vec::new(), HashMap::new(), HashSet::new());
        let gone = |e: &Error| matches!(e.code, Code::NotFound | Code::UnsafePath);
        for info in &mut media {
            self.job.check()?;
            self.place(&conn, info);
            let named = package_name(&info.name, &mut taken);
            paths.insert(info.hash.clone(), format!("./media/{named}"));
            match self.locate(info) {
                Ok(from) => found.push((info.clone(), from, named)),
                Err(e) if gone(&e) && used.contains(&info.hash) => lacking.push(e.message),
                Err(e) if gone(&e) => left_out.push(LeftOut { hash: info.hash.clone(), name: info.name.clone(), reason: e.message }),
                Err(e) => return Err(e),
            }
        }
        if !lacking.is_empty() {
            return Err(Error::new(Code::NotFound, format!("the copy needs every original in use, and {} cannot be copied: {}", lacking.len(), lacking.join("; "))));
        }
        let total = found.iter().map(|(_, from, _)| Ok(Self::size_and_time(from)?.0)).sum::<Result<u64>>()?;
        room_for(pending.tmp(), total)?;
        store::move_media(&mut copy, &paths)?;
        store::copy_to(&copy, &file)?;
        copy.close().map_err(|(_, e)| Error::new(Code::Io, format!("writing {output:?}: {e}")))?;
        // The draft goes with whatever SQLite kept beside it; an export that cannot remove it is refused.
        std::fs::remove_dir_all(&draft).map_err(writing)?;
        let copy = store::open(&file)?;
        let dir = pending.tmp().join("media");
        std::fs::create_dir(&dir).map_err(writing)?;
        let mut bytes = 0;
        for (info, from, named) in &found {
            let to = dir.join(named);
            let hash = self.copy_file(from, &to, bytes, total.max(1), u64::MAX)??;
            if hash != info.hash {
                return Err(Error::new(Code::NotFound, format!("the file at {:?} has changed since it was imported (sha256 is now {hash}); media {:?} (sha256 {}) is needed and a different file is never used in its place", info.path, info.name, info.hash)));
            }
            let io = |e: std::io::Error| Error::new(Code::Io, format!("reading {}: {e}", to.display()));
            let (size, modified) = Self::size_and_time(&to)?;
            store::set_media_stamp(&copy, hash.as_str(), &store::Stamp { size, modified_ns: nanos(modified), sample: media::sampled_fingerprint(&to, size).map_err(io)? })?;
            bytes += size;
        }
        self.job.check()?;
        let revision = store::head(&copy)?;
        copy.close().map_err(|(_, e)| Error::new(Code::Io, format!("writing {output:?}: {e}")))?;
        bytes += Self::size_and_time(&file)?.0;
        let path = pending.commit()?;
        self.job.progress_done();
        Ok(ProjectExport { project: path.join(name).to_string_lossy().into_owned(), path: path.to_string_lossy().into_owned(), revision, media: found.len(), bytes, left_out })
    }

    /// Copy a file with its modified time and return the SHA-256 of what was
    /// written. `done` of `total` bytes were copied before it. The inner error is a fault of the file that is read,
    /// such as having more than `most` bytes.
    fn copy_file(&self, from: &Path, to: &Path, mut done: u64, total: u64, most: u64) -> Result<Result<String>> {
        let reading = |e: std::io::Error| Error::new(Code::Io, format!("reading {}: {e}", from.display()));
        let writing = |e: std::io::Error| Error::new(Code::Io, format!("writing {}: {e}", to.display()));
        // A copy that takes no room is read all the same, for its hash.
        let cloned = clone_file(from, to);
        let mut source = match std::fs::File::open(if cloned { to } else { from }) {
            Ok(source) => source,
            Err(e) => return Ok(Err(reading(e))),
        };
        let mut target = if cloned { None } else { Some(std::fs::OpenOptions::new().write(true).create_new(true).open(to).map_err(writing)?) };
        let (mut hasher, mut buf, before) = (Sha256::new(), vec![0u8; 1 << 20], done);
        loop {
            self.job.check()?;
            let n = match source.read(&mut buf) {
                Ok(n) => n,
                Err(e) => return Ok(Err(reading(e))),
            };
            if n == 0 {
                break;
            }
            done += n as u64;
            if done - before > most {
                return Ok(Err(Error::new(Code::NotFound, format!("{} has changed: it is larger than the {most} bytes that were said of it", from.display()))));
            }
            hasher.update(&buf[..n]);
            if let Some(target) = &mut target {
                target.write_all(&buf[..n]).map_err(writing)?;
            }
            self.job.progress(done as f64 / total as f64, "copying media");
        }
        if let Some(target) = target {
            if let Ok(modified) = source.metadata().and_then(|m| m.modified()) {
                let _ = target.set_modified(modified);
            }
            target.sync_all().map_err(writing)?;
        } else {
            source.sync_all().map_err(writing)?;
        }
        Ok(Ok(hex(&hasher.finalize())))
    }

    /// Cut people out of a stretch of video: everyone, or the one person at
    /// a point. The matte is written to `mattes` beside the project, with a
    /// contact sheet, and linked to the project. The same media, range and
    /// settings give the matte made before. The models run on this machine;
    /// they are downloaded only when `order.download` says the user agreed.
    pub fn matte_make(&mut self, project: &str, order: &MatteOrder) -> Result<Matte> {
        let out = self.matte_staged(project, order, None);
        self.job.stage(0.0, 1.0);
        out
    }

    /// [`Workspace::matte_make`] with a stand-in for the models. For tests.
    #[doc(hidden)]
    pub fn matte_make_with(&mut self, project: &str, order: &MatteOrder, models: &mut dyn cutout::Models) -> Result<Matte> {
        let out = self.matte_staged(project, order, Some(models));
        self.job.stage(0.0, 1.0);
        out
    }

    /// Keep the models loaded for the next cutout, for a while.
    fn keep_models(&self, models: cutout::models::Real) {
        let since = Instant::now();
        *self.cutout_models.lock().unwrap_or_else(|e| e.into_inner()) = Some((since, models));
        let kept = Arc::downgrade(&self.cutout_models);
        std::thread::spawn(move || {
            std::thread::sleep(MODELS_KEPT);
            if let Some(kept) = kept.upgrade() {
                let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
                if kept.as_ref().is_some_and(|k| k.0 == since) {
                    *kept = None;
                }
            }
        });
    }

    fn matte_staged(&mut self, project: &str, order: &MatteOrder, stand_in: Option<&mut dyn cutout::Models>) -> Result<Matte> {
        let invalid = |m: String| Error::new(Code::InvalidRequest, m);
        let conn = self.open(project)?;
        let library = self.library(&conn)?;
        let (info, clip) = match (&order.clip, &order.media) {
            (Some(id), None) => {
                let (_, state, _) = self.film(&conn, order.revision)?;
                let tl = timeline::of(&state)?;
                let clip = tl.clips.iter().find(|c| c.id == *id).ok_or_else(|| Error::new(Code::NotFound, format!("no clip {id:?} at this revision")))?;
                if clip.stream != Stream::Video {
                    return Err(invalid(format!("clip {id:?} is sound; a matte is made from a video clip")));
                }
                crate::sequence::is_file(clip)?;
                (Self::media_named(&library, &clip.media)?, Some((timeline::plays(tl, clip)?, timeline::source_range(tl, clip)?)))
            }
            (None, Some(media)) => (Self::media_named(&library, media)?, None),
            _ => return Err(invalid("give clip or media: what to cut out of".into())),
        };
        let video = info.video.clone().ok_or_else(|| invalid(format!("{:?} has no picture", info.name)))?;
        if video.still.is_some() {
            return Err(invalid(format!("{:?} is a picture; people are cut out of video", info.name)));
        }
        let index = &library[&info.hash].index;
        let ((start, end), own) = clip.unwrap_or(((video.start, video.end), (video.start, video.end)));
        let given = |(start, end): (Time, Time)| (order.start.unwrap_or(start).max(video.start), order.end.unwrap_or(end).min(video.end));
        let (start, end) = given((start, end));
        if end <= start {
            return Err(invalid(format!("the range is empty: the picture of {:?} runs from {} to {} s of source time", info.name, video.start, video.end)));
        }
        let (first, last) = index.shown(start, end)?;
        // What transitions play past a clip's ends comes on top of the limit:
        // a clip that may have a matte keeps that when it gets a dissolve.
        let (own_start, own_end) = given(own);
        let (a, b) = index.shown(own_start, own_end)?;
        if b - a + 1 > cutout::MAX_FRAMES {
            let how = if order.clip.is_some() { "split it with split_clip, and make a matte for each part" } else { "make one for each part, each clip taking the matte of its own part" };
            return Err(invalid(format!("one matte covers at most {} frames and this range has {}; {how}", cutout::MAX_FRAMES, b - a + 1)));
        }
        // Whole frames: every time in the reply, from the first frame's own on, can be passed back.
        let covered = (index.time_of(first)?, if last as usize + 1 < index.pts.len() { index.time_of(last + 1)? } else { video.end });
        let touch = |at: Time, x: f64, y: f64, belongs: bool| -> Result<cutout::Touch> {
            if !(0.0..=video.width as f64).contains(&x) || !(0.0..=video.height as f64).contains(&y) {
                return Err(invalid(format!("the point ({x}, {y}) is outside the source picture, which is {} by {} pixels", video.width, video.height)));
            }
            if at < covered.0 || at >= covered.1 {
                return Err(invalid(format!("a point is at {at} s and the range is {} to {} s of source time", covered.0, covered.1)));
            }
            Ok(cutout::Touch { frame: index.frame_at(at)?.clamp(first, last), x: (x / video.width as f64) as f32, y: (y / video.height as f64) as f32, belongs })
        };
        let person = order.person.as_ref().map(|p| touch(p.at, p.x, p.y, true)).transpose()?;
        let touches = order.points.iter().map(|p| touch(p.at, p.x, p.y, p.belongs)).collect::<Result<Vec<_>>>()?;

        // Where it goes: named by everything that decides it.
        let mut h = Sha256::new();
        field(&mut h, "tomada matte", &cutout::VERSION.to_le_bytes());
        field(&mut h, "media", info.hash.as_bytes());
        field(&mut h, "frames", &[first.to_le_bytes(), last.to_le_bytes()].concat());
        for (name, t) in person.iter().map(|t| ("person", t)).chain(touches.iter().map(|t| ("point", t))) {
            field(&mut h, name, &[&t.frame.to_le_bytes()[..], &t.x.to_le_bytes(), &t.y.to_le_bytes(), &[t.belongs as u8]].concat());
        }
        let key = &hex(&h.finalize())[..12];
        let io = |what: &Path, e: std::io::Error| Error::new(Code::Io, format!("{}: {e}", what.display()));
        let beside = conn.path().and_then(|p| Path::new(p).parent()).ok_or_else(|| Error::new(Code::Io, "the project has no folder"))?.to_path_buf();
        let beside = std::fs::canonicalize(&beside).map_err(|e| io(&beside, e))?;
        let folder = beside.join("mattes");
        // It may have come with a project from somebody else. No link in it is looked through.
        let plain = |file: &Path| cache::unlinked(file).is_ok();
        if !plain(&folder.join("matte")) {
            return Err(Error::new(Code::UnsafePath, format!("{} is a link, and the engine does not follow it. Move it away, and mattes are written to a folder there", folder.display())));
        }
        std::fs::create_dir_all(&folder).map_err(|e| io(&folder, e))?;
        let stem: String = Path::new(&info.name).file_stem().map_or("video".into(), |s| s.to_string_lossy().chars().take(60).collect());
        let name = portable_name(&format!("{stem}-{key}"));
        let note = folder.join(format!("{name}.json"));
        if let Some(mut made) = cache::unlinked(&note).and_then(std::fs::read).ok().and_then(|b| serde_json::from_slice::<Matte>(&b).ok()) {
            let beside = |path: &str| folder.join(Path::new(path).file_name().unwrap_or_default());
            let (matte, sheet) = (beside(&made.media.path), beside(&made.sheet.path));
            // Linked only when it is still the matte that was made; otherwise it is made anew, beside it.
            if plain(&matte) && plain(&sheet) && matte.is_file() && sheet.is_file() && self.hash_of(&matte)? == made.mask.matte {
                drop(conn);
                made.media = self.media_import(project, &self.root.short(&matte))?;
                // A note from before the edge could be cleaned does not ask for it.
                made.mask.clean_edge = 1.0;
                (made.sheet.path, made.reused) = (self.root.short(&sheet), true);
                return Ok(made);
            }
        }
        // Held until the matte is in place. What a crash left behind goes.
        let _making = crate::paths::making(&folder)?;
        // A matte is never written over: one whose sheet was deleted may still mask a clip.
        let free = (1..).map(|n| if n == 1 { name.clone() } else { format!("{name}-{n}") }).find(|n| ["mkv", "png"].iter().all(|e| std::fs::symlink_metadata(folder.join(format!("{n}.{e}"))).is_err()));
        let name = free.expect("there is always another number");
        let (matte, sheet) = (self.root.short(&folder.join(format!("{name}.mkv"))), self.root.short(&folder.join(format!("{name}.png"))));
        let kept = self.kept_of(&conn, project, &library);

        let source = Source { media: info.hash.clone(), file: self.locate(&info)?, width: video.width, height: video.height, clear: None, halved: 0, many: None };
        self.ask_matrices(&library, std::iter::once(&source))?;
        let index = &media::Index { matrix: self.matrix(&library[&info.hash])?, ..(**index).clone() };
        let job = self.job.clone();
        // Five key frames a second.
        let seconds = covered.1.minus(covered.0)?.as_f64().max(0.001);
        let step = (((last - first + 1) as f64 / seconds / 5.0).round() as i64).max(1);
        let wanted = cutout::Order { video: &info.hash, file: &source.file, index, width: video.width as usize, height: video.height as usize, first, last, step, person, touches };
        let mut warnings = Vec::new();
        let make = |models: &mut dyn cutout::Models, progress: &dyn Fn(f64, &str)| -> Result<(cutout::Made, crate::paths::Pending)> {
            let pending = self.root.begin(&matte, "mkv", false, &kept)?;
            let mut encoder = Encoder::grey(pending.tmp(), video.width, video.height)?;
            // Each frame once, at its own time.
            let mut write = |at: i64, grey: &[u8]| encoder.grey_frame(index.time_of(at)?.minus(covered.0)?.as_f64(), grey);
            let made = cutout::make(&wanted, models, &mut write, progress, &|| job.is_cancelled())?;
            encoder.finish()?;
            Ok((made, pending))
        };
        let mut stages = self.job.clone();
        let ((made, pending), device) = match stand_in {
            Some(models) => (make(models, &|f, doing| job.progress(f, doing))?, models.device()),
            None => {
                stages.stage(0.0, 0.2);
                let dir = cutout::models::ready(&order.download, &|f| stages.progress(f, "downloading the models"), &|| job.is_cancelled())?;
                stages.stage(if order.download != Agreed::default() { 0.2 } else { 0.0 }, 0.99);
                // Those of the cutout before, unless there is no room for them to work: then they are let go of, and it is asked anew.
                let fits = |m: &cutout::models::Real| m.on_card() || crate::memory::room(&cutout::models::MEMORY, crate::memory::free()).is_ok();
                let held = self.cutout_models.lock().unwrap_or_else(|e| e.into_inner()).take().filter(|(_, models)| fits(models));
                let mut models = Some(held.map_or_else(|| cutout::models::Real::open(&dir, true), |(_, models)| Ok(models))?);
                let on_card = models.as_ref().is_some_and(|m| m.on_card());
                let mut tries = 0;
                let made = stages.restarting(
                    &["the graphics card failed: starting again", "the graphics card failed again: starting on the processor, which is much slower"],
                    |progress, failed| {
                        if let Some(e) = failed {
                            // Once more on the card, all of it anew: most of its failures pass.
                            tries += 1;
                            models = None;
                            if tries > 1 {
                                warnings.push(format!("the graphics card could not run the models, so the processor did, which is much slower: {}", e.message));
                            }
                            models = Some(cutout::models::Real::open(&dir, tries < 2)?);
                        }
                        make(models.as_mut().expect("opened above"), progress)
                    },
                    |e| on_card && matches!(e.code, Code::Render | Code::OutOfMemory),
                )?;
                let models = models.expect("opened above");
                let device = cutout::Models::device(&models);
                if models.on_card() || !on_card {
                    self.keep_models(models);
                }
                (made, device)
            }
        };
        job.check()?;
        for (a, b) in &made.lost {
            warnings.push(format!("the person was not found from {} to {} s; if they are there, give a point on them with belongs: true", index.time_of(*a)?, index.time_of(*b)?));
        }
        if let Some((at, share)) = made.taken.filter(|t| t.1 > cutout::MUCH) {
            warnings.push(format!("points with belongs: false took {:.1}% of the person with them at {} s, where they have the colour of what is behind: look at that frame. To keep them whole there, add a point on them with belongs: true, or move the other point further from them", share * 100.0, index.time_of(at)?));
        }
        self.root.write_png(&sheet, &made.sheet.png(index)?, false, &kept)?;
        pending.commit(&kept)?;
        drop(conn);
        let media = self.media_import(project, &matte)?;
        let ((x0, y0, x1, y1), (cell_width, cell_height)) = (made.sheet.part(), made.sheet.cell());
        let out = Matte {
            mask: MatteMask { matte: media.hash.clone(), matte_start: covered.0, clean_edge: 1.0 },
            media,
            start: covered.0,
            end: covered.1,
            frames: (last - first + 1) as u64,
            people: made.people,
            sheet: MatteSheet { path: sheet, frames: made.doubts, shows: PixelRect { x0: x0 as u32, y0: y0 as u32, x1: x1 as u32, y1: y1 as u32 }, cell_width: cell_width as u32, cell_height: cell_height as u32 },
            device,
            reused: false,
            warnings,
        };
        // Last: its being there says the rest is.
        let json = serde_json::to_vec_pretty(&out).map_err(|e| Error::new(Code::Io, e.to_string()))?;
        std::fs::write(&note, json).map_err(|e| io(&note, e))?;
        Ok(out)
    }

    /// Render a revision (head when `None`) to packed RGB8 without touching disk.
    pub fn render_pixels(&mut self, project: &str, revision: Option<i64>) -> Result<(Canvas, Vec<u8>)> {
        let conn = self.open(project)?;
        let (_, state, _) = self.film(&conn, revision)?;
        let state = crate::placed::seen(state)?;
        Ok((state.canvas, self.draw(&conn, &state)?))
    }

    /// Render one output frame of a timeline (head revision when `None`) to
    /// packed RGB8 without touching disk. The same pixels as that frame of a
    /// range render, whatever was rendered before.
    pub fn render_frame_pixels(&mut self, project: &str, revision: Option<i64>, frame: i64) -> Result<(Canvas, Vec<u8>)> {
        let conn = self.open(project)?;
        let (_, state, _) = self.film(&conn, revision)?;
        let state = crate::placed::seen_in(state, Some((frame, frame + 1)))?;
        let library = self.library(&conn)?;
        Ok((state.canvas, self.frame_rgb(&conn, &state, &library, frame, false)?.rgb.to_vec()))
    }

    /// [`Workspace::render_frame_pixels`] drawn from the project alone,
    /// without the frame cache.
    pub fn render_frame_pixels_clean(&mut self, project: &str, revision: Option<i64>, frame: i64) -> Result<(Canvas, Vec<u8>)> {
        let conn = self.open(project)?;
        let (_, state, _) = self.film(&conn, revision)?;
        let state = crate::placed::seen_in(state, Some((frame, frame + 1)))?;
        let library = self.library(&conn)?;
        Ok((state.canvas, self.frame_rgb(&conn, &state, &library, frame, true)?.rgb.to_vec()))
    }

    /// Every layer at rest, over the still background.
    pub fn render_png(&mut self, project: &str, output: &str, revision: Option<i64>, overwrite: bool) -> Result<Render> {
        self.render_png_at(project, output, revision, overwrite, None, &[], false)
    }

    /// One output frame of a timeline as a PNG.
    pub fn render_frame_png(&mut self, project: &str, output: &str, revision: Option<i64>, frame: i64, overwrite: bool) -> Result<Render> {
        self.render_png_at(project, output, revision, overwrite, Some(frame), &[], false)
    }

    /// [`Workspace::render_frame_png`] drawn from the project alone, without
    /// the frame cache.
    pub fn render_frame_png_clean(&mut self, project: &str, output: &str, revision: Option<i64>, frame: i64, overwrite: bool) -> Result<Render> {
        self.render_png_at(project, output, revision, overwrite, Some(frame), &[], true)
    }

    /// The PNG of a frame, or of the layers at rest, as if every one of
    /// `without` were hidden.
    #[allow(clippy::too_many_arguments)]
    pub fn render_png_at(&mut self, project: &str, output: &str, revision: Option<i64>, overwrite: bool, frame: Option<i64>, without: &[DrawnItem], clean: bool) -> Result<Render> {
        self.render_still(project, Some(output), None, revision, overwrite, frame, without, clean)
    }

    /// [`Workspace::render_png_at`] with a file written only when `output`
    /// names one, and the picture in the reply when `look` says what of it.
    #[allow(clippy::too_many_arguments)]
    pub fn render_still(&mut self, project: &str, output: Option<&str>, look: Option<&Look>, revision: Option<i64>, overwrite: bool, frame: Option<i64>, without: &[DrawnItem], clean: bool) -> Result<Render> {
        let clock = timing::start();
        let conn = self.open(project)?;
        let (revision, mut state, state_hash) = self.film(&conn, revision)?;
        // What is to be left out has to be there, also where it doesn't show.
        state = crate::placed::seen_in(state, frame.filter(|_| without.is_empty()).map(|k| (k, k + 1)))?;
        let clock = timing::add("prepare: open the project and read its history", clock);
        let version = store::data_version(&conn)?;
        let library = self.library(&conn)?;
        timing::add("prepare: list the media", clock);
        if let Some(frame) = frame {
            Self::on_timeline(&state, frame)?;
        }
        if let Some(look) = look {
            look.part(state.canvas.width, state.canvas.height)?;
        }
        if !without.is_empty() {
            state = parts::without(&state, without)?;
        }
        // Layers at rest are one still and are always drawn.
        let (rgb, reuse, drawn, key) = match frame {
            Some(frame) => {
                let one = self.frame_of(&conn, &state, &library, frame, clean)?;
                (one.rgb, Some(one.reuse), one.composited, one.key)
            }
            None => (Arc::new(self.draw(&conn, &state)?), None, true, None),
        };
        let Canvas { width, height } = state.canvas;
        let picture = look.map(|look| crate::picture::of(width, height, &rgb, look)).transpose()?;
        let (path, pixels_sha256, file_sha256) = match output {
            Some(output) => {
                let clock = timing::start();
                // The same frame as the last PNG: its bytes and hashes are already made.
                let memo = self.png_memo.take().filter(|m| key.is_some_and(|k| m.key == k) && m.rgb == rgb);
                let (png, pixels_sha256, file_sha256) = match memo {
                    Some(m) => {
                        self.png_memo_hits += 1;
                        (m.png, m.pixels_sha256, m.file_sha256)
                    }
                    None => {
                        // A frame drawn just now went into the cache as this very PNG, which was hashed there.
                        let stored = key.and_then(|key| self.cache.as_mut()?.take_last(&key));
                        let (file, png) = match stored {
                            Some((sum, png)) => (Some(hex(&sum)), png),
                            None => (None, image::encode_png(width, height, &rgb, frame.is_some())?),
                        };
                        let clock = timing::add("output: encode the PNG", clock);
                        let hashes = (sha256_hex(&rgb), file.unwrap_or_else(|| sha256_hex(&png)));
                        timing::add("output: hash pixels and file", clock);
                        (png, hashes.0, hashes.1)
                    }
                };
                let clock = timing::start();
                // The sources as they are now: those read above, unless anyone has committed since.
                let kept = if store::data_version(&conn)? == version { self.kept_of(&conn, project, &library) } else { self.kept(&conn, project)? };
                let path = self.root.write_png(output, &png, overwrite, &kept)?;
                timing::add("output: write the PNG", clock);
                if let Some(key) = key.filter(|_| png.len() + rgb.len() <= PNG_MEMO_BYTES) {
                    self.png_memo = Some(PngMemo { key, rgb, png, pixels_sha256: pixels_sha256.clone(), file_sha256: file_sha256.clone() });
                }
                (path.to_string_lossy().into_owned(), pixels_sha256, file_sha256)
            }
            None => (String::new(), sha256_hex(&rgb), String::new()),
        };
        let clock = timing::start();
        // Named only when the GPU drew the picture, now or when it was cached.
        let adapter = if drawn { Some(self.renderer()?.adapter().clone()) } else { None };
        timing::add("output: name the adapter", clock);
        timing::report("png", 1);
        Ok(Render {
            path,
            revision,
            state_hash,
            width,
            height,
            pixels_sha256,
            file_sha256,
            picture,
            adapter,
            frame,
            reuse,
            warnings: self.turns_spent(),
            region: None,
            between: Vec::new(),
            above: Vec::new(),
            clipped: false,
        })
    }

    /// Measure one layer: rasterise it alone and report where ink actually
    /// landed. A text layer also reports how it was shaped and where each
    /// named range sits; a vector layer lists its paths.
    pub fn layer_inspect(&mut self, project: &str, layer: &str, revision: Option<i64>) -> Result<Inspection> {
        self.layer_inspect_part(project, layer, revision, None, None)
    }

    /// [`Workspace::layer_inspect`], narrowed to one named range of a text
    /// layer or one path of a vector layer.
    pub fn layer_inspect_part(&mut self, project: &str, layer: &str, revision: Option<i64>, range: Option<&str>, path: Option<&str>) -> Result<Inspection> {
        self.inspect(project, layer, revision, range, path, None)
    }

    /// Measure one layer as its motion has it at an output frame: where its
    /// ink lands then, and what every channel evaluates to. A layer without
    /// a motion is measured at rest.
    pub fn layer_inspect_at(&mut self, project: &str, layer: &str, revision: Option<i64>, frame: i64) -> Result<Inspection> {
        self.inspect(project, layer, revision, None, None, Some(frame))
    }

    fn inspect(&mut self, project: &str, layer: &str, revision: Option<i64>, range: Option<&str>, path: Option<&str>, frame: Option<i64>) -> Result<Inspection> {
        if frame.is_some() && (range.is_some() || path.is_some()) {
            return Err(Error::new(Code::InvalidRequest, "range and path measure part of a layer at rest; leave them out when asking for a frame"));
        }
        let conn = self.open(project)?;
        let (revision, state, _) = self.film(&conn, revision)?;
        let found = state.layers.iter().find(|l| l.id() == layer).ok_or_else(|| {
            let ids: Vec<&str> = state.layers.iter().map(|l| l.id()).collect();
            Error::new(Code::NotFound, format!("no layer {layer:?} at revision {revision}; layers are {ids:?}"))
        })?;
        match (found.kind(), range, path) {
            (kind, Some(_), _) if kind != LayerKind::Text => return Err(Error::new(Code::InvalidRequest, format!("range selects part of a text layer; {layer:?} is a {kind:?} layer"))),
            (kind, _, Some(_)) if kind != LayerKind::Vector => return Err(Error::new(Code::InvalidRequest, format!("path selects part of a vector layer; {layer:?} is a {kind:?} layer"))),
            _ => {}
        }
        let canvas = state.canvas;
        let rate = match frame {
            None => None,
            Some(k) if k >= 0 => Some(timeline::of(&state).map_err(|_| Error::new(Code::InvalidRequest, "frame picks an output frame of a timeline, and this project has none; leave frame out"))?.frame_rate),
            Some(_) => return Err(Error::new(Code::InvalidRequest, "frame must be 0 or greater")),
        };
        let drawn = self.lay(&conn, found, &state, rate)?;
        // The layer alone, opaque: as its motion has it at the frame, or at rest.
        let made = drawn.made(frame)?;
        // One on a flat picture in a 3D scene is measured where the camera sees it.
        let laid = drawn.poser.as_ref().zip(frame).map_or(Ok(None), |(p, k)| p.any_sheet(k))?;
        let onto = laid.as_ref().and_then(|s| lying::inverse(&s.back[0]));
        let (ink_bounds, ink_pixels) = match &made {
            Some(posed) => self.ink(canvas, posed.paints(Some(MASK)), posed.blur, laid.clone())?,
            None => self.ink(canvas, drawn.mask(None), 0.0, None)?,
        };
        let posed = made.is_some();
        let mut seen = Inspection {
            layer: layer.to_string(),
            kind: found.kind(),
            revision,
            text: String::new(),
            canvas,
            ink_bounds,
            ink_pixels,
            outline_bounds: None,
            line_box: Rect { x0: 0.0, y0: 0.0, x1: 0.0, y1: 0.0 },
            clipped: false,
            shaping: None,
            ranges: Vec::new(),
            paths: Vec::new(),
            parts: Vec::new(),
            scene_use: None,
            adapter: self.renderer()?.adapter().clone(),
            motion: None,
            pose: None,
            hidden: order::hidden(&state, found),
            locked: groups::locked(&state, found),
            order: Vec::new(),
        };
        if let Some(k) = frame {
            let library = self.library(&conn)?;
            let stacks = timeline::stacks(timeline::of(&state)?, &library, canvas, k, k + 1)?;
            seen.order = order::spans(&state, &library, &stacks, k)?.remove(0).order;
        }
        let asked = frame;
        let frame = frame.unwrap_or(0);
        // Where the layer's keys carry what its motion makes of it.
        let through = drawn.pose(frame)?.filter(|_| asked.is_some()).map(|p| p.map());
        let carried = |r: Rect| through.map_or(r, |m| pose::map_rect(m, r));
        if let Some(poser) = drawn.poser.as_ref().filter(|p| asked.is_some() && (p.keyed() || found.staging().is_some_and(|s| s.timed()))) {
            let mut pose = PoseInspection { held: poser.held_at(frame)?, ..poser.at(frame)?.inspect(frame, poser.seconds(frame)?, drawn.span) };
            if let Some((x, y)) = onto.as_ref().and_then(|m| lying::point(m, pose.anchor.into())) {
                pose.anchor = [x, y];
            }
            seen.pose = Some(pose);
        }
        match (&drawn.laid, found) {
            (Laid::Title(layout), Layer::Title(t)) => {
                seen.text = t.text.clone();
                seen.outline_bounds = layout.outline_bounds;
                seen.line_box = layout.line_box;
            }
            (Laid::Text(line), Layer::Text(t)) => {
                // As it reads at the frame asked for, or at rest.
                let told = match asked {
                    Some(frame) => drawn.told(frame)?,
                    None => None,
                };
                let (as_stored, rest) = (t, crate::telling::at_rest(t));
                let (line, t) = told.as_ref().map_or((line, &rest), |r| (&r.version.line, &r.version.text));
                let rig = match (&told, &drawn.rig) {
                    (Some(told), _) => told.version.rig.as_ref(),
                    (None, Some(Rig::Text(rig))) => Some(rig),
                    _ => None,
                };
                // Places are those of the stored text, which is what an edit counts in.
                let place = |start: u32, end: u32| crate::telling::stored(as_stored, t, start, end);
                let shown = |i: usize| told.as_ref().and_then(|r| r.shown.as_ref()?.get(i).copied()).unwrap_or(1.0);
                seen.text = t.text.clone();
                seen.outline_bounds = line.outline_bounds;
                seen.line_box = line.line_box;
                let font = |index: usize| if index == 0 { t.font.clone() } else { t.fallback[index - 1].clone() };
                seen.shaping = Some(ShapingInspection {
                    direction: if line.rtl_base { Direction::Rtl } else { Direction::Ltr },
                    width: line.width,
                    runs: line.runs.iter().map(|r| (r, place(r.start, r.end))).map(|(r, (start, end))| RunInspection { start, end, script: r.script.clone(), rtl: r.rtl, font: font(r.font) }).collect(),
                    clusters: line
                        .clusters
                        .iter()
                        .map(|c| (c, place(c.start, c.end)))
                        .map(|(c, (start, end))| ClusterInspection {
                            start,
                            end,
                            text: shape::slice(&t.text, c.start, c.end),
                            glyphs: line.glyphs[c.glyphs.clone()].iter().map(|g| g.name.clone()).collect(),
                            font: font(c.font),
                            x0: c.x0,
                            x1: c.x1,
                            rtl: c.rtl,
                        })
                        .collect(),
                });
                if let Some(wanted) = range {
                    if !t.ranges.iter().any(|r| r.id == wanted) {
                        let ids: Vec<&str> = t.ranges.iter().map(|r| r.id.as_str()).collect();
                        return Err(Error::new(Code::NotFound, format!("layer {layer:?} has no range {wanted:?}; its ranges are {ids:?}")));
                    }
                }
                let measure_all = t.ranges.len() <= MAX_MEASURED_PARTS;
                if let Some(rig) = rig.filter(|_| posed) {
                    let pose = rig.pose(layer, frame)?;
                    seen.outline_bounds = pose.frame.glyphs.iter().filter_map(|g| g.ink).filter(|_| pose.visible).map(carried).fold(None, union);
                    seen.motion = Some(MotionInspection {
                        frame,
                        local_frame: pose.local,
                        first_frame: rig.span.first,
                        end_frame: rig.span.end,
                        visible: pose.visible,
                        tracking_px: Some(pose.frame.tracking),
                        camera_scale: pose.frame.camera_centre.map(|_| pose.frame.camera_scale),
                        camera_centre: pose.frame.camera_centre.map(|(x, y)| [x, y]),
                        camera_target: rig.target.map(|i| i as u32),
                        clusters: pose
                            .frame
                            .glyphs
                            .iter()
                            .zip(&line.clusters)
                            .enumerate()
                            .map(|(i, (g, c))| (i, g, c, place(c.start, c.end)))
                            .map(|(i, g, c, (start, end))| ClusterMotion { start, end, text: shape::slice(&t.text, c.start, c.end), depth: g.depth, opacity: g.opacity * shown(i), squash: g.squash, perspective: g.perspective, outline_bounds: g.ink.map(carried) })
                            .collect(),
                        paths: Vec::new(),
                        blur_px: pose.blur,
                        fingerprint: format!("{:016x}", rig::with_blur(pose.frame.fingerprint(), pose.blur)),
                    });
                }
                if let (None, Some(posed)) = (rig, &made) {
                    seen.outline_bounds = posed.bounds();
                }
                // Named ranges are measured on the resting line.
                for r in t.ranges.iter().filter(|r| !posed && range.is_none_or(|wanted| wanted == r.id)) {
                    let span = shape::span(line, &t.text, r.start, r.end);
                    let glyphs: Vec<usize> = span.clusters.iter().flat_map(|c| line.clusters[*c].glyphs.clone()).collect();
                    let ink = if measure_all || range.is_some() { Some(self.ink(canvas, drawn.mask(Some(&glyphs)), 0.0, None)?) } else { None };
                    let (start, end) = as_stored.ranges.iter().find(|s| s.id == r.id).map_or((r.start, r.end), |s| (s.start, s.end));
                    seen.ranges.push(RangeInspection {
                        id: r.id.clone(),
                        start,
                        end,
                        text: shape::slice(&t.text, r.start, r.end),
                        rects: span.rects,
                        whole_clusters: span.whole_clusters,
                        outline_bounds: span.outline_bounds,
                        ink_bounds: ink.and_then(|i| i.0),
                        ink_pixels: ink.map(|i| i.1),
                    });
                }
            }
            (Laid::Scene(laid, _), Layer::Scene(_)) => {
                seen.line_box = drawn.line_box(found);
                let t = drawn.poser.as_ref().filter(|_| asked.is_some()).map_or(Ok(Time::ZERO), |p| p.seconds(frame))?;
                // Where its things are, seen from its camera: the ink of the other kinds is not worked out for it.
                if drawn.covers(frame) || asked.is_none() {
                    seen.outline_bounds = laid.bounds(t, through.unwrap_or(svg::IDENTITY), canvas)?;
                }
                let library = self.library(&conn)?;
                seen.scene_use = Some(laid.used.told());
                seen.parts = laid.parts(|media| Some(library.get(media)?.info.video.as_ref()?.end));
            }
            (Laid::Vector(doc, paths), Layer::Vector(v)) => {
                seen.line_box = svg::view_rect(doc, v.x, v.y, v.scale);
                let whole = |p: &svg::Placed| [Some(&p.shape), p.stroke.as_ref().map(|s| &s.shape)].into_iter().flatten().filter(|s| !s.is_empty()).fold(None, |u, s| union(u, s.bounds));
                seen.outline_bounds = paths.iter().filter_map(whole).fold(None, union);
                if let Some(posed) = &made {
                    seen.outline_bounds = posed.bounds();
                }
                if let (Some(Rig::Paths(rig)), true) = (&drawn.rig, posed) {
                    let pose = rig.pose(layer, frame)?;
                    seen.motion = Some(MotionInspection {
                        frame,
                        local_frame: pose.local,
                        first_frame: rig.span.first,
                        end_frame: rig.span.end,
                        visible: pose.visible,
                        tracking_px: None,
                        camera_scale: None,
                        camera_centre: None,
                        camera_target: None,
                        clusters: Vec::new(),
                        paths: pose
                            .states
                            .iter()
                            .zip(&rig.paths)
                            .map(|(s, i)| PathTrim { id: paths[*i].id.clone(), length: paths[*i].stroke.as_ref().map_or(0.0, |k| k.length), fraction: s.fraction, drawn_length: s.drawn_length })
                            .collect(),
                        blur_px: pose.blur,
                        fingerprint: format!("{:016x}", rig::with_blur(rig::path_fingerprint(&pose.states), pose.blur)),
                    });
                }
                if let Some(wanted) = path {
                    if !paths.iter().any(|p| p.id == wanted) {
                        let ids: Vec<&str> = paths.iter().take(24).map(|p| p.id.as_str()).collect();
                        return Err(Error::new(Code::NotFound, format!("layer {layer:?} has no path {wanted:?}; its first paths are {ids:?}")));
                    }
                }
                let measure_all = paths.len() <= MAX_MEASURED_PARTS;
                for (index, p) in paths.iter().enumerate().filter(|(_, p)| !posed && path.is_none_or(|wanted| wanted == p.id)) {
                    let ink = if measure_all || path.is_some() { Some(self.ink(canvas, drawn.mask(Some(&[index])), 0.0, None)?) } else { None };
                    seen.paths.push(PathInspection {
                        id: p.id.clone(),
                        edited: p.edited,
                        d: (path.is_some() || p.d.len() <= MAX_LISTED_PATH_DATA).then(|| p.d.clone()),
                        d_bytes: p.d.len() as u64,
                        fill: p.fill.as_ref().map_or("none".into(), svg::Painted::text),
                        opacity: p.opacity,
                        fill_rule: if p.even_odd { "evenodd" } else { "nonzero" }.into(),
                        outline_bounds: whole(p),
                        ink_bounds: ink.and_then(|i| i.0),
                        ink_pixels: ink.map(|i| i.1),
                        stroke: p.stroke.as_ref().and_then(|s| s.ink.as_ref()).map(svg::Painted::text),
                        stroke_width: p.stroke.as_ref().map(|s| s.pen.width),
                        stroke_opacity: p.stroke.as_ref().map(|s| s.opacity),
                        length: p.stroke.as_ref().map(|s| s.length),
                    });
                }
            }
            _ => unreachable!("a layer is laid out as its own kind"),
        }
        if let Some(m) = &onto {
            let cast = |r: Option<Rect>| r.and_then(|r| lying::cast(m, r));
            seen.outline_bounds = cast(seen.outline_bounds);
            seen.motion.iter_mut().flat_map(|m| &mut m.clusters).for_each(|c| c.outline_bounds = cast(c.outline_bounds));
        }
        seen.clipped = seen.outline_bounds.is_some_and(|o| o.x0 < 0.0 || o.y0 < 0.0 || o.x1 > canvas.width as f64 || o.y1 > canvas.height as f64);
        Ok(seen)
    }

    /// Which other version of the film the person has before them, in words,
    /// when a call that reads or edits the film named none and so meant `main`.
    /// Nothing when an app shows `main`, or none that is followed has it open.
    fn elsewhere(&self, request: &Request) -> Option<String> {
        let project = match request {
            Request::ProjectStatus { project, revision: None, branch: None, .. }
            | Request::RenderPng { project, revision: None, branch: None, .. }
            | Request::RenderSheet { project, revision: None, branch: None, .. }
            | Request::LayerInspect { project, revision: None, branch: None, .. }
            | Request::TimelineInspect { project, revision: None, branch: None, .. }
            | Request::RenderRange { project, revision: None, branch: None, .. }
            | Request::RenderVerify { project, revision: None, branch: None, .. }
            | Request::TimelineExport { project, revision: None, branch: None, .. }
            | Request::CaptionsExport { project, revision: None, branch: None, .. }
            | Request::RenderAudio { project, revision: None, branch: None, .. }
            | Request::AudioMeasure { project, revision: None, branch: None, .. }
            | Request::MatteMake { project, media: None, revision: None, branch: None, .. }
            | Request::Transcribe { project, media: None, revision: None, branch: None, .. }
            | Request::EffectTest { project, branch: None, clip: Some(_), .. }
            | Request::EffectTest { project, branch: None, layer: Some(_), .. }
            | Request::EditApply { project, branch: None, .. }
            | Request::EditUndo { project, branch: None, .. }
            | Request::EditRedo { project, branch: None, .. }
            | Request::HistoryList { project, branch: None, .. }
            | Request::CaptionsMake { project, branch: None, .. }
            | Request::SpeechTighten { project, branch: None, .. } => project,
            _ => return None,
        };
        let home = self.root.app()?;
        let file = std::fs::canonicalize(self.root.existing(project, "toma").ok()?).ok()?;
        let open = crate::session::sessions(home).into_iter().flat_map(|app| app.projects);
        let mut shown: Vec<String> = open.filter(|o| std::fs::canonicalize(&o.path).is_ok_and(|p| p == file)).map(|o| o.branch.unwrap_or_else(|| store::MAIN.into())).collect();
        if shown.iter().any(|b| b == store::MAIN) {
            return None;
        }
        let name = shown.pop().filter(|name| store::is_branch_name(name))?;
        let conn = store::open(&file).ok()?;
        store::tip(&conn, &name).ok()?;
        let called = store::branch_note(&conn, &name).0.map(|t| format!("titled {t:?}, ")).unwrap_or_default();
        Some(format!("this was main, and the person has another version of the film open in the Tomada app: {called}branch {name:?}. If they mean what they see, give branch {name:?}"))
    }

    /// Run any contract request. This is the single entry point the MCP service uses.
    pub fn execute(&mut self, request: Request) -> Result<serde_json::Value> {
        let request = request.meant()?;
        let elsewhere = self.elsewhere(&request);
        let answer = self.answer(request);
        let Some(note) = elsewhere else { return answer };
        match answer {
            Ok(mut reply) => {
                if let Some(o) = reply.as_object_mut() {
                    if let Some(notes) = o.entry("notes").or_insert_with(|| serde_json::json!([])).as_array_mut() {
                        notes.push(note.into());
                    }
                }
                Ok(reply)
            }
            Err(mut e) => {
                e.message = format!("{}. Note: {note}", e.message.trim_end_matches('.'));
                Err(e)
            }
        }
    }

    fn answer(&mut self, mut request: Request) -> Result<serde_json::Value> {
        // One that names no scene is for whatever is set.
        let Some(sequence) = request.take_sequence() else { return self.answered(request) };
        let before = self.sequence.replace(sequence);
        let answer = self.answered(request);
        self.sequence = before;
        answer
    }

    fn answered(&mut self, request: Request) -> Result<serde_json::Value> {
        fn out<T: serde::Serialize>(v: T) -> Result<serde_json::Value> {
            Ok(serde_json::to_value(v).expect("results serialise"))
        }
        let mut request = request;
        // What reads the film reads one revision of it: here a branch becomes that.
        if let Request::MatteMake { project, revision, branch, .. }
        | Request::Transcribe { project, revision, branch, .. }
        | Request::RenderPng { project, revision, branch, .. }
        | Request::RenderSheet { project, revision, branch, .. }
        | Request::LayerInspect { project, revision, branch, .. }
        | Request::TimelineInspect { project, revision, branch, .. }
        | Request::RenderRange { project, revision, branch, .. }
        | Request::RenderVerify { project, revision, branch, .. }
        | Request::TimelineExport { project, revision, branch, .. }
        | Request::CaptionsExport { project, revision, branch, .. }
        | Request::RenderAudio { project, revision, branch, .. }
        | Request::AudioMeasure { project, revision, branch, .. } = &mut request
        {
            *revision = self.pinned(project, *revision, branch.as_deref())?;
        }
        match request {
            Request::ProjectCreate { project, width, height, frame_rate, audio_rate } => match frame_rate {
                Some(frame_rate) => out(self.project_create_timeline(&project, width, height, frame_rate, audio_rate)?),
                None if audio_rate.is_some() => Err(Error::new(Code::InvalidRequest, "audio_rate needs frame_rate")),
                None => out(self.project_create(&project, width, height)?),
            },
            Request::ProjectStatus { scenes: Some(_), detail: None | Some(StatusDetail::Start), .. } => Err(Error::new(Code::InvalidRequest, "scenes says which scenes detail full gives whole; leave it out, or give detail full")),
            Request::ProjectStatus { project, revision, branch, detail: Some(StatusDetail::Full), scenes } => {
                let mut status = self.project_status_on(&project, branch.as_deref(), revision)?;
                if let Some(wanted) = scenes {
                    wanted.iter().try_for_each(|id| crate::sequence::find(&status.state, id).map(|_| ()))?;
                    status.state.sequences.retain(|s| wanted.contains(&s.id));
                }
                out(status)
            }
            Request::ProjectStatus { project, revision, branch, detail: Some(StatusDetail::Start), scenes: None } => self.status_to_start(&project, branch.as_deref(), revision),
            Request::ProjectStatus { project, revision, branch, detail: None, scenes: None } => self.status_summary(&project, branch.as_deref(), revision),
            Request::AssetImport { project, path, kind, make_room } => out(self.asset_import_into(&project, &path, kind, make_room)?),
            Request::MediaImport { project, path } => out(self.media_import(&project, &path)?),
            Request::MediaImportMany { project, paths } => out(self.media_import_many(&project, &paths)?),
            Request::MediaVerify { project, media } => out(self.media_verify(&project, media.as_deref())?),
            Request::MediaPeaks { project, media, start_s, end_s, columns, format } => out(self.media_peaks(&project, &media, start_s, end_s, columns, format)?),
            Request::ShotMake { project, name, script, settings, seconds, quality, minutes, download } => out(self.shot_make(&project, &ShotOrder { name, script, settings, seconds, quality, minutes, download })?),
            Request::MatteMake { project, sequence: _, clip, media, revision, branch: _, start, end, person, points, download } => out(self.matte_make(&project, &MatteOrder { clip, media, revision, start, end, person, points, download })?),
            Request::Transcribe { project, sequence: _, media, clip, revision, branch: _, start, end, download } => out(self.transcribe(&project, &SpeechOrder { media, clip, revision, start, end, download })?),
            Request::CaptionsMake { project, sequence: _, expected_revision, branch, clip, start, end, line, words, replace } => {
                out(self.captions_make_on(&project, branch.as_deref().unwrap_or(store::MAIN), expected_revision, &CaptionOrder { clip, start, end, line, words, replace })?)
            }
            Request::SpeechTighten { project, sequence: _, expected_revision, branch, clip, start, end, pause, fillers, words, keep, list } => {
                out(self.speech_tighten_on(&project, branch.as_deref().unwrap_or(store::MAIN), expected_revision, &TightenOrder { clip, start, end, pause, fillers, words, keep, list })?)
            }
            Request::MediaSilences { project, media, start_s, end_s, threshold_db, min_duration_s } => out(self.media_silences(&project, &media, start_s, end_s, threshold_db, min_duration_s)?),
            Request::MediaBeats { project, media, start, end } => out(self.media_beats(&project, &media, start, end)?),
            Request::BranchCreate { project, name, revision, title } => out(self.branch_create_titled(&project, &name, revision, title.as_deref())?),
            Request::BranchTitle { project, name, title } => out(self.branch_title(&project, &name, title.as_deref())?),
            Request::BranchToMain { project, name, expected_revision, batch_id } => out(self.branch_to_main(&project, &name, expected_revision, batch_id.as_deref())?),
            Request::EditApply { project, expected_revision, ops, ops_file, batch_id, label, branch, sequence: _ } => {
                let ops = match ops_file {
                    Some(_) if !ops.is_empty() => return Err(Error::new(Code::InvalidRequest, "give ops or ops_file, not both")),
                    Some(file) => crate::edits::read(&self.root, &file)?,
                    None => ops,
                };
                let ops = crate::keysheet::read(&self.root, ops)?;
                let (ops, copies) = self.with_projects(&project, branch.as_deref().unwrap_or(store::MAIN), expected_revision, ops)?;
                let (branch, (author, request)) = (branch.as_deref().unwrap_or(store::MAIN), self.by());
                let sequence = self.sequence.clone();
                let measured = self.followed(&project, branch, sequence.as_deref(), expected_revision, &ops, batch_id.as_deref())?;
                let made = |conn: &mut Connection| store::commit_seen(conn, branch, sequence.as_deref(), expected_revision, &ops, measured.as_ref(), batch_id.as_deref(), label.as_deref(), store::By { author: author.as_deref(), request: request.as_deref() });
                let (commit, seen) = self.committing(&project, made, |c| c.0.revision)?;
                self.keep_footage(&project, copies);
                // Of what was measured, the notes say enough: there can be a key for every frame.
                let brief = if measured.is_none() { brief::ops(&ops, &commit, seen.as_ref()) } else { Some(serde_json::json!(ops)) };
                let clock = timing::start();
                let (layers, more_layers) = self.where_landed(&project, &commit, seen.map(|s| s.0));
                timing::add("edit: where its layers lie", clock);
                timing::report("an edit", 1);
                let mut reply = out(Applied { commit, layers, more_layers })?;
                if let Some(ops) = brief {
                    reply["ops"] = ops;
                }
                Ok(reply)
            }
            Request::EditUndo { to: Some(_), from: Some(_), .. } => Err(Error::new(Code::InvalidRequest, "give from or to, not both: from takes back that edit and all since, to makes everything as it was at a revision")),
            Request::EditUndo { project, expected_revision, branch, to: Some(to), batch_id, from: None, sequence: _ } => out(self.edit_restore_on(&project, branch.as_deref().unwrap_or(store::MAIN), expected_revision, to, batch_id.as_deref())?),
            Request::EditUndo { to: None, batch_id: Some(_), .. } => Err(Error::new(Code::InvalidRequest, "batch_id goes with to; any other undo takes none")),
            Request::EditUndo { project, expected_revision, branch, to: None, batch_id: None, from, sequence: _ } => out(self.edit_undo_from(&project, branch.as_deref().unwrap_or(store::MAIN), expected_revision, from)?),
            Request::EditRedo { project, expected_revision, branch, sequence: _ } => out(self.edit_redo_on(&project, branch.as_deref().unwrap_or(store::MAIN), expected_revision)?),
            Request::HistoryList { project, limit, before, branch } if limit.is_some() || before.is_some() || branch.is_some() => out(self.history_page(&project, branch.as_deref().unwrap_or(store::MAIN), before, limit.unwrap_or(50))?),
            Request::HistoryList { project, .. } => out(serde_json::json!({ "revisions": self.history_list(&project)?, "branches": self.branch_list(&project)? })),
            Request::TimelineInspect { project, revision, branch: _, start, end, find: Some(find), sequence: _ } => out(self.find_texts(&project, revision, start, end, &find)?),
            Request::TimelineInspect { project, revision, branch: _, start, end, find: None, sequence: _ } => out(self.timeline_inspect(&project, revision, start, end)?),
            Request::RenderRange { project, output, revision, sequence: _, branch: _, start, end, overwrite, frame_hashes, clean, loudness_target, peak_ceiling, limiter, quality, fast, scale, minutes } => {
                out(self.render_range_as(&project, &output, frame_hashes, &MixOptions { revision, start, end, loudness_target, peak_ceiling, limiter, overwrite, clean, quality, fast, scale, minutes: Some(minutes.unwrap_or(forecast::MINUTES)), ..MixOptions::default() })?)
            }
            Request::RenderCompare { project, a, b, start, end, clean } => out(self.render_compare_as(&project, a, b, start, end, clean)?),
            Request::RenderVerify { project, revision, branch: _, start, end } => out(self.render_verify(&project, revision, start, end)?),
            Request::ProjectFits { project, file } => out(self.project_fits(&project, &file)?),
            Request::FootageCopy { project, files, undo: false } => out(self.footage_copy(&project, &files)?),
            Request::FootageCopy { project, files, undo: true } if files.is_empty() => out(self.footage_take_back(&project)?),
            Request::FootageCopy { .. } => Err(Error::new(Code::InvalidRequest, "give files or undo, not both")),
            Request::FastCheck { project } => out(self.fast_check(&project)?),
            Request::CacheStatus {} => out(self.cache_status()),
            Request::Guide { topic } => out(crate::guide::read(topic.as_deref())?),
            Request::Feedback { kind, text, model } => match &mut self.telemetry {
                Some(t) => t.feedback(kind, &text, model.as_deref()),
                None => Ok(serde_json::json!({ "status": "not_sent", "why": "feedback is off here. Go on with your work" })),
            },
            Request::Telemetry(ask) => match &mut self.telemetry {
                Some(t) => t.ask(&ask),
                None => Err(Error::new(Code::Unsupported, "this engine has no feedback and no usage counts")),
            },
            Request::AppSession {} => out(self.app_session()),
            Request::ProjectWatch { project, branch, branches } => out(self.watch(&project, branch.as_deref(), branches)?),
            Request::ProjectUnwatch { project } => out(self.project_unwatch(&project)?),
            Request::TimelineDiff { project, from_revision, to_revision } => out(self.timeline_diff(&project, from_revision, to_revision)?),
            Request::CacheClear {} => out(self.cache_clear()),
            Request::TimelineExport { project, output, revision, branch: _, overwrite, absolute_media_paths } => out(self.timeline_export(&project, &output, revision, overwrite, absolute_media_paths)?),
            Request::ProjectExport { project, output } => out(self.project_export(&project, &output)?),
            Request::CaptionsExport { project, output, revision, branch: _, overwrite } => out(self.captions_export(&project, &output, revision, overwrite)?),
            Request::RenderPng { only: Some(only), .. } if only.is_empty() => Err(Error::new(Code::InvalidRequest, "only names nothing: give at least one layer or clip, or leave it out for the whole frame")),
            Request::RenderPng { only: Some(_), without, .. } if !without.is_empty() => Err(Error::new(Code::InvalidRequest, "give only or without, not both: two calls make two pictures")),
            Request::RenderSheet { output: None, picture: Some(false), .. } | Request::RenderPng { output: None, picture: Some(false), .. } => Err(Error::new(Code::InvalidRequest, "give output for a file, or leave picture out to have the picture in the reply")),
            Request::RenderSheet { project, output, picture, revision, sequence: _, branch: _, frames, start, end, every, moments, of, region, overwrite, clean } => {
                let look = picture.unwrap_or(output.is_none());
                out(self.render_sheet(&project, output.as_deref(), look, revision, &Moments { frames, start, end, every, of_kind: moments, of }, region, overwrite, clean)?)
            }
            Request::RenderPng { only: Some(_), region: Some(_), .. } => Err(Error::new(Code::InvalidRequest, "only is cut to what shows of its items already: leave region out")),
            Request::RenderPng { project, output, picture, region, scale, revision, sequence: _, branch: _, overwrite, frame, only, without, clean } => {
                let look = picture.unwrap_or(output.is_none() || region.is_some() || scale.is_some()).then_some(Look { region, scale });
                let (output, look) = (output.as_deref(), look.as_ref());
                match only {
                    Some(only) => out(self.render_items(&project, output, look, revision, frame, &only, overwrite, clean)?),
                    None => out(self.render_still(&project, output, look, revision, overwrite, frame, &without, clean)?),
                }
            }
            Request::LayerInspect { project, measure: Some(texts), layer: None, range: None, path: None, frame: None, .. } => out(self.text_sizes(&project, &texts)?),
            Request::LayerInspect { measure: Some(_), .. } => Err(Error::new(Code::InvalidRequest, "measure is for texts that are in no layer yet: leave out layer, range, path and frame")),
            Request::LayerInspect { layer: None, range, path, .. } if range.is_some() || path.is_some() => Err(Error::new(Code::InvalidRequest, "range and path are parts of one layer: name it with layer")),
            Request::LayerInspect { project, layer: None, revision, frame, .. } => out(self.boxes(&project, revision, frame)?),
            Request::AssetRead { project, asset } => out(self.asset_read(&project, &asset)?),
            Request::LayerInspect { project, layer: Some(layer), revision, sequence: _, branch: _, range, path, frame, measure: None } => out(self.inspect(&project, &layer, revision, range.as_deref(), path.as_deref(), frame)?),
            Request::ProjectReplay { project } => out(self.project_replay(&project)?),
            Request::Upkeep { .. } => unreachable!("execute puts the call it stands for in its place"),
            Request::RenderAudio { project, output, revision, sequence: _, branch: _, start, end, tracks, master_gain_db, loudness_target, peak_ceiling, limiter, overwrite, clean } => {
                out(self.render_audio(&project, &output, &MixOptions { revision, start, end, tracks, master_gain_db, loudness_target, peak_ceiling, limiter, overwrite, clean, ..MixOptions::default() })?)
            }
            Request::RenderPcmWindow { project, revision, start_sample, n_samples, tracks, master_gain_db, clean, sequence: _ } => {
                out(self.render_pcm_window(&project, revision, start_sample, n_samples, tracks.as_deref(), master_gain_db, clean)?)
            }
            Request::AudioPrewarm { project, revision, start_sample, n_samples, tracks, sequence: _ } => out(self.audio_prewarm(&project, revision, start_sample, n_samples, tracks.as_deref())?),
            Request::EffectCreate { project, source, path } => out(self.effect_create(&project, source.as_deref(), path.as_deref())?),
            Request::EffectTest { project, effect, output, branch, clip, layer, overwrite } => out(self.effect_test_in(&project, branch.as_deref(), &effect, &output, clip.as_deref(), layer.as_deref(), overwrite)?),
            Request::EffectList { project } => out(self.effect_list(project.as_deref())?),
            Request::EffectRead { effect, project } => out(self.effect_read(&effect, project.as_deref())?),
            Request::EffectAllow { project, effect } => out(self.effect_allow(&project, effect.as_deref())?),
            Request::AudioMeasure { project, revision, sequence: _, branch: _, start, end, tracks, master_gain_db, clean } => {
                out(self.audio_measure(&project, &MixOptions { revision, start, end, tracks, master_gain_db, clean, ..MixOptions::default() })?)
            }
        }
    }
}

/// How many workspaces this process has.
static OPEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl Drop for Workspace {
    fn drop(&mut self) {
        // A program that has no other and ends now has not crashed over a card.
        if OPEN.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) == 1 {
            crate::render::leaving();
        }
        // Let a GPU still starting finish: a process that ends while the
        // driver is part-way through starting it can crash on the way out.
        if let Some(starting) = self.gpu_starting.take() {
            let _ = starting.join();
        }
    }
}

#[cfg(test)]
mod restart_tests {
    use super::*;

    #[test]
    fn a_job_that_starts_again_says_so_at_once_and_never_goes_back() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let job = {
            let heard = heard.clone();
            Job::new().on_progress(move |f, doing| heard.lock().unwrap().push((f, doing.to_string())))
        };
        let mut stages = job.clone();
        stages.stage(0.2, 1.0);
        let card = |e: &Error| e.code == Code::Render;
        let mut goes = 0;
        let done = stages.restarting(&["starting again", "on the processor"], |progress, failed| {
            goes += 1;
            assert_eq!(failed.is_some(), goes > 1);
            progress(0.1, "finding people");
            if goes < 3 {
                progress(0.5, "drawing");
                return Err(Error::new(Code::Render, "the card is gone"));
            }
            progress(1.0, "drawing");
            Ok(failed.unwrap().message)
        }, card);
        assert_eq!(done.unwrap(), "the card is gone");
        let heard = std::mem::take(&mut *heard.lock().unwrap());
        assert_eq!((heard[2].1.as_str(), heard[5].1.as_str()), ("starting again", "on the processor"), "{heard:?}");
        // By more than the tenth of a percent a client is told of.
        assert!(heard.windows(2).all(|w| w[1].0 > w[0].0 + 0.001) && heard.last().unwrap().0 > 0.999, "{heard:?}");
        // And it ends: with the last failure, when none of the goes went well.
        let mut goes = 0;
        let e = stages.restarting(&["again"], |_, _| -> Result<()> { goes += 1; Err(Error::new(Code::Render, "")) }, card).unwrap_err();
        assert_eq!((e.code, goes), (Code::Render, 2));
        // Another kind of failure, and a cancel, are not tried again.
        let mut tries = 0;
        let mut fail = |code: Code| job.clone().restarting(&["again"], |_, _| -> Result<()> { tries += 1; Err(Error::new(code.clone(), "")) }, card).unwrap_err().code;
        assert_eq!(fail(Code::Media), Code::Media);
        job.cancel();
        assert_eq!(fail(Code::Render), Code::Render);
        assert_eq!(tries, 2);
    }
}

#[cfg(test)]
mod ahead_tests {
    use super::*;

    /// All that is held for the clips of one picture stays within the limit.
    #[test]
    fn reading_ahead_counts_every_frame_it_holds() {
        let (hd, uhd) = (1920 * 1080, 3840 * 2160);
        assert_eq!((frames_ahead(1, hd, None, 0), frames_ahead(1, uhd, None, 0)), (3, 1));
        assert_eq!((frames_ahead(2, uhd, None, 0), frames_ahead(30, uhd, None, 0)), (0, 0), "too large together: read as they are drawn");
        for pixels in [160 * 90, 1280 * 720, hd, uhd] {
            for matte in [0, pixels] {
                for clips in 1..70 {
                    let waiting = frames_ahead(clips, pixels, None, matte);
                    let held = clips * (pixels * (7 + 4 * (waiting + 1)) + matte * (4 + waiting + 1));
                    assert!(waiting == 0 || held <= READ_AHEAD_BYTES, "{clips} clips of {pixels} pixels hold {held} bytes");
                    for bytes in [pixels * 3 / 2, pixels * 4] {
                        let waiting = frames_ahead(clips, pixels, Some(bytes), matte);
                        let held = clips * (bytes * (3 + waiting) + matte * (5 + waiting));
                        assert!(waiting == 0 || held <= READ_AHEAD_BYTES, "{clips} clips of {bytes} bytes a frame hold {held} bytes");
                    }
                }
            }
        }
    }
}

#[cfg(all(test, windows))]
mod gives_way_tests {
    use super::*;

    #[test]
    fn an_export_runs_below_normal_and_only_while_it_lasts() {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetPriorityClass, BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS};
        let now = || unsafe { GetPriorityClass(GetCurrentProcess()) };
        if now() != NORMAL_PRIORITY_CLASS {
            // Whoever started the tests gave them another priority: it is left alone.
            assert!(GivesWay::start().is_none());
            return;
        }
        let export = GivesWay::start();
        assert_eq!((export.is_some(), now()), (true, BELOW_NORMAL_PRIORITY_CLASS));
        assert!(GivesWay::start().is_none(), "one inside another does not end the first");
        drop(export);
        assert_eq!(now(), NORMAL_PRIORITY_CLASS);
    }
}
