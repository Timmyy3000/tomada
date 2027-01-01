//! The evaluator: which source frame and which source samples are active at
//! each output frame and sample. Pure integer and rational arithmetic over a
//! state and the media index; nothing here touches a file.
//!
//! Output frame `k` is the instant `k / frame_rate`; output sample `n` is
//! `n / audio_rate`. A clip owns the instants in `start .. start + duration`,
//! so it covers frames `ceil(start * rate) .. ceil(end * rate)`. Rounding
//! happens only here, at the output grid.

use std::collections::HashMap;
use std::sync::Arc;

use crate::contract::*;
use crate::media::Index;

#[derive(Clone)]
pub struct Media {
    pub info: MediaInfo,
    /// Shared, so that a record can be given another path without a copy of every frame time.
    pub index: Arc<Index>,
}

pub type Library = HashMap<String, Arc<Media>>;

/// What stands for the scenes of a film among its media: see [`crate::sequence::as_media`].
fn scene_media() -> &'static Media {
    static SCENE: std::sync::OnceLock<Media> = std::sync::OnceLock::new();
    SCENE.get_or_init(|| Media { info: crate::sequence::as_media(crate::sequence::MEDIA).expect("it is one"), index: Arc::new(Index { time_base: None, pts: Vec::new(), matrix: None }) })
}

fn lookup<'a>(library: &'a Library, clip: &Clip) -> Result<&'a Media> {
    if clip.sequence().is_some() {
        return Ok(scene_media());
    }
    library.get(&clip.media).map(|m| &**m).ok_or_else(|| Error::new(Code::NotFound, format!("clip {:?} uses media {} which is not imported in this project", clip.id, clip.media)))
}

pub fn of(state: &State) -> Result<&Timeline> {
    state.timeline.as_ref().ok_or_else(|| Error::new(Code::InvalidRequest, "this project has no timeline; create a project with frame_rate"))
}

/// Where the timeline ends: with its last clip, or with the last text or
/// vector layer that has a duration of its own when that ends later. See [`end`].
pub fn duration(state: &State) -> Result<Time> {
    if let Some(lasts) = of(state)?.lasts {
        return Ok(lasts);
    }
    let (picture, sound) = ends(state)?;
    end(picture, sound, of(state)?.frame_rate)
}

/// Where a film ends whose last picture and last sound end then. The later of the two, but for a sound that would only
/// make one frame more: when it goes on for less than a frame the picture decides, the film ends with the picture's last
/// frame, and the rest of the sound is left out. A sound's samples seldom end where a frame does.
pub fn end(picture: Time, sound: Time, frame_rate: Time) -> Result<Time> {
    if !picture.is_positive() || sound <= picture {
        return Ok(picture.max(sound));
    }
    let (shown, heard) = (picture.times(frame_rate)?, sound.times(frame_rate)?);
    // Compared and never subtracted: of two fractions with large denominators the difference has no exact form.
    if heard.ceil() <= shown.ceil() || heard >= shown.plus(Time::int(1))? {
        return Ok(sound);
    }
    Time::int(shown.ceil()).over(frame_rate)
}

/// The ends of the last video clip or timed layer, hidden ones too, and of the last sound.
fn ends(state: &State) -> Result<(Time, Time)> {
    let (mut picture, mut sound) = (Time::ZERO, Time::ZERO);
    for c in &of(state)?.clips {
        let last = if c.stream == Stream::Video { &mut picture } else { &mut sound };
        *last = (*last).max(c.start.plus(c.duration)?);
    }
    for s in state.layers.iter().filter_map(|l| l.staging()) {
        if let Some(d) = s.duration {
            picture = picture.max(s.start.plus(d)?);
        }
    }
    Ok((picture, sound))
}

/// What is said of a film whose last sound goes on for less than a frame after the picture: see [`end`].
pub fn sound_cut(state: &State) -> Option<String> {
    let (picture, sound) = ends(state).ok()?;
    let tl = of(state).ok()?;
    let end = end(picture, sound, tl.frame_rate).ok()?;
    if end >= sound {
        return None;
    }
    let rate = Time::int(tl.audio_rate as i64);
    let samples = grid(sound, rate).ok()? - grid(end, rate).ok()?;
    // At 29.97 a frame can end within a sample: then nothing is lost.
    (samples > 0).then(|| format!("the last sound goes on for {samples} samples after the last frame of the picture, less than a frame: the film ends with the picture, at {:.3} s, and those are left out", end.as_f64()))
}

/// First output index at or after `t` on a grid of `rate` per second.
pub(crate) fn grid(t: Time, rate: Time) -> Result<i64> {
    Ok(t.times(rate)?.ceil())
}

pub fn frames(state: &State) -> Result<i64> {
    grid(duration(state)?, of(state)?.frame_rate)
}

/// The first sample at or after the start of output frame `frame`. Ranges cut
/// at frames therefore tile the sample line exactly, at any frame rate.
pub fn sample_at_frame(tl: &Timeline, frame: i64) -> Result<i64> {
    grid(Time::int(frame).over(tl.frame_rate)?, Time::int(tl.audio_rate as i64))
}

/// A requested time range as whole output frames, widened to cover it and
/// kept inside the timeline. Defaults to everything.
/// The first output frame at or after timeline time `t`.
pub fn frame_at_or_after(tl: &Timeline, t: Time) -> Result<i64> {
    grid(t, tl.frame_rate)
}

pub fn frame_range(state: &State, start: Option<Time>, end: Option<Time>) -> Result<(i64, i64)> {
    let (tl, total) = (of(state)?, frames(state)?);
    let first = match start {
        Some(s) => s.times(tl.frame_rate)?.floor().max(0),
        None => 0,
    };
    let last = match end {
        Some(e) => grid(e, tl.frame_rate)?.min(total),
        None => total,
    };
    if first >= last {
        let seconds = duration(state)?;
        return Err(Error::new(Code::InvalidRequest, format!("the requested range holds no frames; the timeline has {total} frames ({seconds} s)")));
    }
    Ok((first, last))
}

pub fn clip_timing(tl: &Timeline, c: &Clip) -> Result<ClipTiming> {
    let end = c.start.plus(c.duration)?;
    let rate = match c.stream {
        Stream::Video => tl.frame_rate,
        Stream::Audio => Time::int(tl.audio_rate as i64),
    };
    Ok(ClipTiming {
        id: c.id.clone(),
        stream: c.stream,
        track: c.track,
        media: c.media.clone(),
        start: c.start,
        end,
        source_in: c.source_in,
        duration: c.duration,
        first: grid(c.start, rate)?,
        end_index: grid(end, rate)?,
        on_grid: c.start.times(rate)?.is_integer() && end.times(rate)?.is_integer(),
        gain_db: c.gain_db,
    })
}

/// What one output frame shows: a clip (by position in `tl.clips`) and a
/// zero-based source frame, or nothing.
pub type Shown = Option<(usize, i64)>;

/// Every picture one output frame is made of, lowest first: the clip on the
/// highest track, and under it the clips of lower tracks for as long as the
/// one above does not hide them. A clip hides what is below when it has no
/// transform and its framing covers the canvas, so nothing below it is
/// listed. Empty when no clip is there.
pub type Stack = Vec<(usize, i64)>;

/// How a video clip's picture lies on the canvas: the size its framing
/// gives it there, and its transform, or [`Transform::NONE`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub width: f64,
    pub height: f64,
    pub transform: Transform,
    /// The standard deviation of the blur of the picture at its framed size,
    /// in canvas pixels: every blur of the clip's stack that is not
    /// bypassed, as one. Zero for none, and when `looks`.
    pub blur: f64,
    /// What the clip's mask comes to then, when it has one.
    pub mask: Option<crate::mask::Values>,
    /// An effect file draws on the picture: its whole stack, blurs included,
    /// is drawn in order. See [`crate::effects::look`].
    pub looks: bool,
    /// The media is a picture that holds still.
    pub still: bool,
    /// Some of the picture, or of the video, is transparent.
    pub clear: bool,
    /// Its keys move it while the shutter is open: see [`crate::shutter`].
    pub smeared: bool,
    /// Inside a dissolve with such a picture: this one is drawn together with
    /// the next, each as strongly as the dissolve has it then.
    pub mixed: bool,
    /// How strongly the groups it is in are drawn, which is not in its transform.
    pub faded: f64,
    /// One of them has effects, which can make any part of it see-through.
    pub grouped: bool,
}

impl Placed {
    /// True when the picture is the canvas exactly, opaque: what a clip
    /// with no framing and no transform is.
    pub fn plain(&self, canvas: Canvas) -> bool {
        !self.still && !self.clear && !self.smeared && !self.grouped && self.faded >= 1.0 && self.transform == Transform::NONE && self.blur == 0.0 && self.mask.is_none() && !self.looks && (self.width, self.height) == (canvas.width as f64, canvas.height as f64)
    }

    /// True when nothing below the picture can show. An effect file can
    /// make any part of it see-through.
    pub fn covers(&self, canvas: Canvas) -> bool {
        !self.clear && !self.smeared && !self.grouped && self.faded >= 1.0 && self.transform == Transform::NONE && self.mask.is_none() && !self.looks && self.width >= canvas.width as f64 && self.height >= canvas.height as f64
    }
}

/// A clip's transform `at` seconds into the clip: its keys, where it has them, override it.
pub(crate) fn transform_at(c: &Clip, at: Time) -> Result<Transform> {
    let mut transform = c.transform.unwrap_or(Transform::NONE);
    // An easing that runs past its key stays inside what the property can be.
    for lane in c.keyframes.iter().filter(|l| !matches!(l.property, Animated::Mask | Animated::Effect)) {
        match (lane.property, value_at(&lane.keys, at)?) {
            (Animated::Position, KeyValue::Point { x, y }) => (transform.x, transform.y) = (x, y),
            (Animated::Scale, KeyValue::Number(v)) => transform.scale = v.clamp(MIN_SCALE, MAX_SCALE),
            (Animated::Rotation, KeyValue::Number(v)) => transform.rotation = v,
            (Animated::Opacity, KeyValue::Number(v)) => transform.opacity = v.clamp(0.0, 1.0),
            _ => return Err(Error::new(Code::Corrupt, format!("clip {:?} has a {:?} key of the wrong form", c.id, lane.property))),
        }
    }
    Ok(transform)
}

/// How a clip lies on the canvas `at` seconds into the clip: its keys, where
/// it has them, override its transform and its effects' values.
pub fn placed(c: &Clip, library: &Library, canvas: Canvas, at: Time) -> Result<Placed> {
    let info = &lookup(library, c)?.info;
    let video = info.video.as_ref().ok_or_else(|| Error::new(Code::Corrupt, format!("media {} has no video index", info.hash)))?;
    let (width, height) = c.framing.unwrap_or(Framing::Stretch).size(video.width, video.height, canvas);
    let transform = transform_at(c, at)?;
    let mut radii: Vec<f64> = c.effects.iter().map(|e| e.radius.unwrap_or(0.0)).collect();
    for lane in c.keyframes.iter().filter(|l| l.property == Animated::Effect) {
        if let (Some(i), KeyValue::Number(v)) = (c.effects.iter().position(|e| Some(&e.id) == lane.effect.as_ref()), value_at(&lane.keys, at)?) {
            radii[i] = v.clamp(BLUR_RADIUS.0, BLUR_RADIUS.1);
        }
    }
    // Gaussians in a row are one Gaussian: their variances add.
    let looks = crate::effects::look::has_looks(c);
    let variance: f64 = c.effects.iter().zip(&radii).filter(|(e, _)| !e.bypass && e.effect == EffectKind::Blur).map(|(_, r)| (r / 3.0).powi(2)).sum();
    Ok(Placed { width, height, transform, blur: if looks { 0.0 } else { variance.sqrt() }, looks, mask: crate::mask::values(c, at)?, still: video.still.is_some(), clear: c.clear || video.still.is_some_and(|s| s.clear), smeared: false, mixed: false, faded: 1.0, grouped: false })
}

/// The value of a lane `at` seconds into its clip: held before the first
/// key and after the last, and between two keys the later key's easing of
/// the way from one to the other.
pub fn value_at(keys: &[Keyframe], at: Time) -> Result<KeyValue> {
    // They are in order of time: a lane can have thousands, and every frame asks.
    let after = keys.partition_point(|k| k.at <= at);
    let (a, b) = match (after.checked_sub(1).map(|i| &keys[i]), keys.get(after)) {
        (Some(a), Some(b)) => (a, b),
        (None, Some(only)) | (Some(only), None) => return Ok(only.value),
        (None, None) => return Err(Error::new(Code::Corrupt, "a lane of keys is empty")),
    };
    if let Some(value) = b.ease.stands(a.value, b.value) {
        return Ok(value);
    }
    // Exact where it fits; keys too far apart for that are placed in floating point.
    let p = match (at.minus(a.at), b.at.minus(a.at)) {
        (Ok(into), Ok(span)) => into.as_f64() / span.as_f64(),
        _ => (at.as_f64() - a.at.as_f64()) / (b.at.as_f64() - a.at.as_f64()),
    };
    // Keys too close together for floating point to tell apart hold the earlier one.
    let p = if p.is_finite() { p.clamp(0.0, 1.0) } else { 0.0 };
    let w = b.ease.weight(p);
    let mix = |from: f64, to: f64| from + (to - from) * w;
    Ok(match (a.value, b.value) {
        (KeyValue::Number(from), KeyValue::Number(to)) => KeyValue::Number(mix(from, to)),
        (KeyValue::Point { x: x0, y: y0 }, KeyValue::Point { x: x1, y: y1 }) => KeyValue::Point { x: mix(x0, x1), y: mix(y0, y1) },
        (KeyValue::Color(Rgb(from)), KeyValue::Color(Rgb(to))) => KeyValue::Color(Rgb([0, 1, 2].map(|i| mix(from[i], to[i])))),
        (KeyValue::Space(from), KeyValue::Space(to)) => KeyValue::Space([0, 1, 2].map(|i| mix(from[i], to[i]))),
        // A layer's scale: one number is the same both ways.
        (KeyValue::Number(from), KeyValue::Point { x, y }) => KeyValue::Point { x: mix(from, x), y: mix(from, y) },
        (KeyValue::Point { x, y }, KeyValue::Number(to)) => KeyValue::Point { x: mix(x, to), y: mix(y, to) },
        _ => return Err(Error::new(Code::Corrupt, "a lane of keys mixes numbers, points and colours")),
    })
}

/// The output frames a transition draws, `first .. end`, and its clips by
/// index. One of them can be missing: a frame may be drawn without it.
struct Window {
    from: Option<usize>,
    to: Option<usize>,
    first: i64,
    end: i64,
}

fn windows(tl: &Timeline) -> Result<Vec<Window>> {
    let mut out = Vec::new();
    for t in &tl.transitions {
        let index = |id: &str| tl.clips.iter().position(|c| c.id == id);
        let (from, to) = (index(&t.from), index(&t.to));
        let cut = match (from, to) {
            (_, Some(to)) => tl.clips[to].start,
            (Some(from), None) => tl.clips[from].start.plus(tl.clips[from].duration)?,
            (None, None) => return Err(Error::new(Code::Corrupt, format!("transition {:?} names clips {:?} and {:?}, which are not on the timeline", t.id, t.from, t.to))),
        };
        let (start, stop) = (cut.minus(t.before)?, cut.plus(t.after)?);
        let (mut first, mut end) = (grid(start, tl.frame_rate)?, grid(stop, tl.frame_rate)?);
        if let Some((a, b)) = from.or(to).and_then(|i| crate::placed::window(tl, &tl.clips[i])) {
            (first, end) = (first.max(a), end.min(b));
        }
        out.push(Window { from, to, first, end });
    }
    Ok(out)
}

/// For clip `clip` at output frame `k`: the opacity a dissolve gives it, when
/// it is the clip coming in and `k` is inside the dissolve.
pub fn dissolve_weight(tl: &Timeline, clip: usize, k: i64) -> Result<Option<f64>> {
    let c = &tl.clips[clip];
    let Some(t) = tl.transitions.iter().find(|t| t.to == c.id && t.transition == TransitionKind::Dissolve) else { return Ok(None) };
    progress(tl, t, c.start, k)
}

/// How far a transition on the cut at `cut` is at output frame `k`: from 0 up
/// to 1, and `None` outside it.
fn progress(tl: &Timeline, t: &Transition, cut: Time, k: i64) -> Result<Option<f64>> {
    let (start, length) = (cut.minus(t.before)?, t.before.plus(t.after)?);
    let (first, end) = (grid(start, tl.frame_rate)?, grid(cut.plus(t.after)?, tl.frame_rate)?);
    if !(first <= k && k < end) {
        return Ok(None);
    }
    let p = Time::int(k).over(tl.frame_rate)?.minus(start)?.as_f64() / length.as_f64();
    Ok(Some(p.clamp(0.0, 1.0)))
}

/// For clip `clip` going out at output frame `k` in a dissolve with a picture
/// that holds still or a video with transparency, on either side: how strongly
/// it still shows. A photo of another shape or a logo does not cover it when it
/// comes in, so it has to fade itself. Between other videos it stays as it is under the one coming in, as
/// it always has.
fn fading(tl: &Timeline, clip: usize, k: i64) -> Result<Option<f64>> {
    let id = &tl.clips[clip].id;
    for t in tl.transitions.iter().filter(|t| t.from == *id) {
        let Some(to) = tl.clips.iter().position(|c| c.id == t.to) else { continue };
        if ![clip, to].iter().any(|c| tl.clips[*c].still || tl.clips[*c].clear) {
            continue;
        }
        if let Some(w) = dissolve_weight(tl, to, k)? {
            return Ok(Some(1.0 - w));
        }
    }
    Ok(None)
}

/// The transition by an effect file that a clip is in at an output frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Joined {
    /// Its place in `tl.transitions`.
    pub transition: usize,
    /// The clip is the one going out.
    pub leaving: bool,
    /// The other clip is not on the timeline: a frame drawn without it.
    pub alone: bool,
    pub progress: f64,
}

/// The transition by an effect file, if any, that clip `clip` is in at output
/// frame `k`.
pub fn joined(tl: &Timeline, clip: usize, k: i64) -> Result<Option<Joined>> {
    let c = &tl.clips[clip];
    for (i, t) in tl.transitions.iter().enumerate().filter(|(_, t)| t.transition != TransitionKind::Dissolve) {
        let leaving = t.from == c.id;
        if !leaving && t.to != c.id {
            continue;
        }
        let cut = if leaving { c.start.plus(c.duration)? } else { c.start };
        if let Some(progress) = progress(tl, t, cut, k)? {
            let other = if leaving { &t.to } else { &t.from };
            return Ok(Some(Joined { transition: i, leaving, alone: !tl.clips.iter().any(|c| c.id == *other), progress }));
        }
    }
    Ok(None)
}

/// Whether a clip lies differently from frame to frame: it has keys, or a
/// transition brings it in, or takes it out.
pub fn varies(tl: &Timeline, clip: usize) -> bool {
    let c = &tl.clips[clip];
    !c.keyframes.is_empty() || tl.transitions.iter().any(|t| t.to == c.id || t.from == c.id) || tl.around.iter().any(|g| c.group.as_deref().is_some_and(|p| crate::groups::within(p, &g.group)))
}

/// How clip `clip` lies on the canvas at output frame `k`, with its keys and
/// a dissolve's opacity, moved with the groups it is in.
pub fn placed_at_frame(tl: &Timeline, clip: usize, library: &Library, canvas: Canvas, k: i64) -> Result<Placed> {
    let c = &tl.clips[clip];
    let mut p = placed(c, library, canvas, Time::int(k).over(tl.frame_rate)?.minus(c.start)?)?;
    p.smeared = !crate::shutter::of_clip(tl, c, (p.width, p.height), k, &[])?.is_empty() || crate::whole::sweeps(tl, c, canvas, k)?;
    if let Some(w) = dissolve_weight(tl, clip, k)? {
        p.transform.opacity *= w;
    }
    if let Some(w) = fading(tl, clip, k)? {
        p.transform.opacity *= w;
        p.mixed = true;
    }
    if !tl.around.is_empty() {
        (p.faded, p.grouped) = crate::whole::carry(tl, c, Time::int(k).over(tl.frame_rate)?, &mut p.transform)?;
    }
    Ok(p)
}

/// The stretch of its source between a clip's own ends, from its earliest
/// time to its latest, which is exclusive. Of a
/// clip that holds a frame, as long as one output frame.
pub fn source_range(tl: &Timeline, clip: &Clip) -> Result<(Time, Time)> {
    let until = match clip.holds() {
        true => clip.source_in.plus(Time::int(1).over(tl.frame_rate)?)?,
        false => clip.source_at(clip.duration)?,
    };
    Ok((clip.source_in.min(until), until.max(clip.source_in)))
}

/// The stretch of its source a video clip plays, end exclusive: its own, and
/// what a dissolve at either end plays past that.
pub fn plays(tl: &Timeline, clip: &Clip) -> Result<(Time, Time)> {
    let (mut from, mut until) = source_range(tl, clip)?;
    let named = |i: Option<usize>| i.is_some_and(|i| tl.clips[i].id == clip.id);
    for w in windows(tl)?.iter().filter(|w| named(w.from) || named(w.to)) {
        let source = |k: i64| clip.source_at(Time::int(k).over(tl.frame_rate)?.minus(clip.start)?);
        for at in [source(w.first)?, source(w.end)?] {
            (from, until) = (from.min(at), until.max(at));
        }
    }
    Ok((from, until))
}

pub fn stacks(tl: &Timeline, library: &Library, canvas: Canvas, first: i64, end: i64) -> Result<Vec<Stack>> {
    let windows = windows(tl)?;
    let mut clips = Vec::new();
    // A hidden track is as if it were not there: it is not drawn and covers nothing.
    let hidden = |c: &Clip| tl.video_tracks.iter().any(|t| t.track == c.track && t.hidden);
    for (i, c) in tl.clips.iter().enumerate().filter(|(_, c)| c.stream == Stream::Video && !hidden(c)) {
        let t = clip_timing(tl, c)?;
        // One of a scene shows only while the scene does.
        let (a, b) = crate::placed::window(tl, c).map_or((t.first, t.end_index), |(a, b)| (t.first.max(a), t.end_index.min(b)));
        // A clip with keys, or one a dissolve brings in, may cover the canvas at some frames and not others.
        let covers = if !varies(tl, i) { Some(placed(c, library, canvas, Time::ZERO)?.covers(canvas)) } else { None };
        clips.push((i, c, a, b, &lookup(library, c)?.index, covers));
    }
    // Highest track first. Two clips cannot share a track at one frame.
    clips.sort_by_key(|(_, c, ..)| std::cmp::Reverse(c.track));
    let mut out = Vec::with_capacity((end - first).max(0) as usize);
    for k in first..end {
        let mut stack = Stack::new();
        let mut shown: Vec<usize> = clips.iter().enumerate().filter(|(_, (_, _, a, b, ..))| *a <= k && k < *b).map(|(n, _)| n).collect();
        // Inside a dissolve both clips are drawn: the one coming in just above
        // the one going out, past its own edge.
        for w in windows.iter().filter(|w| w.first <= k && k < w.end) {
            let at = |clip: Option<usize>| clip.and_then(|clip| clips.iter().position(|e| e.0 == clip));
            let in_shown = |n: Option<usize>, shown: &[usize]| n.and_then(|n| shown.iter().position(|s| *s == n));
            let (from, to) = (at(w.from), at(w.to));
            match (from, to, in_shown(from, &shown), in_shown(to, &shown)) {
                (Some(_), Some(to), Some(p), None) => shown.insert(p, to),
                (Some(from), Some(_), None, Some(p)) => shown.insert(p + 1, from),
                // Alone, past its own edge: in its track's place.
                (Some(one), None, None, _) | (None, Some(one), _, None) => {
                    let place = shown.partition_point(|n| *n < one);
                    shown.insert(place, one);
                }
                _ => {}
            }
        }
        for n in shown {
            let (i, c, _, _, index, covers) = &clips[n];
            // Past the clip's own edge the source holds its first or last frame.
            let into = Time::int(k).over(tl.frame_rate)?.minus(c.start)?;
            // Of a scene its own frame, counted as the film's are.
            let source = if c.sequence().is_some() { c.source_at(into)?.times(tl.frame_rate)?.floor() } else { c.frame_at(index, into)? };
            stack.push((*i, source));
            let covers = match covers {
                Some(covers) => *covers,
                // What an effect file makes of two pictures can be see-through anywhere.
                None => joined(tl, *i, k)?.is_none() && placed_at_frame(tl, *i, library, canvas, k)?.covers(canvas),
            };
            if covers {
                break;
            }
        }
        stack.reverse();
        out.push(stack);
    }
    Ok(out)
}

/// The clip on top of each output frame.
pub fn video(tl: &Timeline, library: &Library, canvas: Canvas, first: i64, end: i64) -> Result<Vec<Shown>> {
    Ok(stacks(tl, library, canvas, first, end)?.iter().map(|s| s.last().copied()).collect())
}

pub fn video_spans(tl: &Timeline, stacks: &[Stack], first: i64) -> Result<Vec<VideoSpan>> {
    let mut spans: Vec<VideoSpan> = Vec::new();
    let mut previous: Option<Vec<usize>> = None;
    for (offset, stack) in stacks.iter().enumerate() {
        let k = first + offset as i64;
        let s = stack.last().copied();
        let clips: Vec<usize> = stack.iter().map(|(i, _)| *i).collect();
        if previous.as_ref() != Some(&clips) {
            let c = s.map(|(i, _)| &tl.clips[i]);
            let source_time = match c {
                Some(c) => Some(c.source_at(Time::int(k).over(tl.frame_rate)?.minus(c.start)?)?),
                None => None,
            };
            spans.push(VideoSpan {
                first_frame: k,
                end_frame: k,
                clip: c.map(|c| c.id.clone()),
                media: c.map(|c| c.media.clone()),
                source_first_frame: s.map(|(_, f)| f),
                source_last_frame: None,
                source_time,
                under: clips.iter().rev().skip(1).rev().map(|i| tl.clips[*i].id.clone()).collect(),
            });
            previous = Some(clips);
        }
        let span = spans.last_mut().unwrap();
        span.end_frame = k + 1;
        span.source_last_frame = s.map(|(_, f)| f);
    }
    Ok(spans)
}

/// Every audio clip's contribution to output samples `first .. end`.
pub fn audio_spans(tl: &Timeline, library: &Library, first: i64, end: i64) -> Result<Vec<AudioSpan>> {
    let rate = Time::int(tl.audio_rate as i64);
    let mut spans = Vec::new();
    for c in tl.clips.iter().filter(|c| c.stream == Stream::Audio) {
        let t = clip_timing(tl, c)?;
        let (a, b) = (t.first.max(first), t.end_index.min(end));
        if a >= b {
            continue;
        }
        let info = lookup(library, c)?.info.audio.as_ref().ok_or_else(|| Error::new(Code::Corrupt, format!("media {} has no audio index", c.media)))?;
        // Output sample n plays source sample n + offset, counted at the timeline's rate: a
        // whole-sample shift. A source at another rate is resampled before it gets here.
        // At another speed so is what comes of that.
        let heard = c.source_in.minus(info.start)?;
        let first = match c.backwards() {
            _ if c.ramped() => c.source_at(Time::int(a).over(rate)?.minus(c.start)?)?.minus(info.start)?.times(Time::int(info.sample_rate as i64))?.floor(),
            false => a + heard.over(c.pace())?.minus(c.start)?.times(rate)?.floor(),
            // Its first sample is the last before `source_in`, and from there it goes down.
            true => heard.over(Time::ZERO.minus(c.pace())?)?.plus(c.start)?.times(rate)?.ceil() - 1 - a,
        };
        spans.push(AudioSpan { first_sample: a, end_sample: b, clip: c.id.clone(), media: c.media.clone(), source_first_sample: first, speed: c.speed });
    }
    Ok(spans)
}

/// Where every level change of the timeline lands on the output samples, in
/// clip order. A change covers the first sample at or after each of its ends,
/// as its clip does, so it never reaches outside the clip.
pub fn gain_timings(tl: &Timeline) -> Result<Vec<GainTiming>> {
    let rate = Time::int(tl.audio_rate as i64);
    let mut out = Vec::new();
    for c in tl.clips.iter().filter(|c| c.stream == Stream::Audio) {
        for g in &c.gains {
            let start = c.start.plus(g.offset)?;
            let end = start.plus(g.duration)?;
            let cut = !(g.cut_before.is_zero() && g.cut_after.is_zero());
            out.push(GainTiming {
                whole_first_sample: cut.then(|| grid(start.minus(g.cut_before)?, rate)).transpose()?,
                whole_end_sample: cut.then(|| grid(end.plus(g.cut_after)?, rate)).transpose()?,
                clip: c.id.clone(),
                id: g.id.clone(),
                track: c.track,
                first_sample: grid(start, rate)?,
                end_sample: grid(end, rate)?,
                start,
                end,
                gain_db: g.gain_db,
                ramp_samples: crate::audio::ramp_samples(g.ramp, tl.audio_rate),
            });
        }
    }
    Ok(out)
}

/// Every audio track that has a clip or a setting, in order, and whether it
/// is heard: whether it is not muted. A solo stored by an engine older than
/// contract 0.17.0 is reported and changes nothing: solo is for listening in
/// the app, which narrows its previews with `tracks`.
pub fn tracks(tl: &Timeline) -> Vec<TrackState> {
    let mut numbers: Vec<u32> = tl.clips.iter().filter(|c| c.stream == Stream::Audio).map(|c| c.track).chain(tl.audio_tracks.iter().map(|t| t.track)).collect();
    numbers.sort();
    numbers.dedup();
    numbers
        .into_iter()
        .map(|track| {
            let set = tl.audio_tracks.iter().find(|t| t.track == track);
            let (role, muted, solo, gain_db) = set.map_or((Role::Audio, false, false, 0.0), |t| (t.role, t.muted, t.solo, t.gain_db));
            TrackState { track, role, muted, solo, heard: !muted, gain_db, duck: set.and_then(|t| t.duck.clone()), locked: set.is_some_and(|t| t.locked) }
        })
        .collect()
}

/// The samples of each clip of a scene on a heard track with one of these roles.
fn heard_by_role(tl: &Timeline, roles: &[Role]) -> Result<Vec<(i64, i64)>> {
    let on: Vec<u32> = tracks(tl).iter().filter(|t| t.heard && roles.contains(&t.role)).map(|t| t.track).collect();
    tl.clips.iter().filter(|c| c.stream == Stream::Audio && on.contains(&c.track)).map(|c| clip_timing(tl, c).map(|t| (t.first, t.end_index))).collect()
}

/// Every clip a ducking track ducks under: the clips of other heard audio
/// tracks whose role the duck names. By ducking track, then by time.
pub fn duck_timings(tl: &Timeline) -> Result<Vec<DuckTiming>> {
    let states = tracks(tl);
    let mut out = Vec::new();
    let ramps = |duck: &Duck| (crate::audio::ramp_samples(duck.attack, tl.audio_rate), crate::audio::ramp_samples(duck.recovery, tl.audio_rate));
    for t in &states {
        let Some(duck) = &t.duck else { continue };
        let from = out.len();
        for c in tl.clips.iter().filter(|c| c.stream == Stream::Audio && c.track != t.track) {
            // What is said in a scene counts by the roles it has there, wherever its clip lies.
            if let Some(scene) = c.sequence().and_then(|id| tl.scenes.iter().find(|(known, _)| known == id)) {
                if states.iter().any(|s| s.track == c.track && s.heard) {
                    let (whole, (attack_samples, recovery_samples)) = (clip_timing(tl, c)?, ramps(duck));
                    for (first, end) in heard_by_role(of(&scene.1)?, &duck.by)? {
                        let by = |n: i64| -> Result<i64> { Ok(n + grid(c.start.minus(c.source_in)?, Time::int(tl.audio_rate as i64))?) };
                        let (first_sample, end_sample) = (by(first)?.max(whole.first), by(end)?.min(whole.end_index));
                        if first_sample < end_sample {
                            out.push(DuckTiming { track: t.track, clip: c.id.clone(), clip_track: c.track, first_sample, end_sample, attack_samples, recovery_samples, depth_db: duck.depth_db });
                        }
                    }
                }
                continue;
            }
            if !states.iter().any(|s| s.track == c.track && s.heard && duck.by.contains(&s.role)) {
                continue;
            }
            let timing = clip_timing(tl, c)?;
            let (attack_samples, recovery_samples) = ramps(duck);
            if timing.first < timing.end_index {
                out.push(DuckTiming {
                    track: t.track,
                    clip: c.id.clone(),
                    clip_track: c.track,
                    first_sample: timing.first,
                    end_sample: timing.end_index,
                    attack_samples,
                    recovery_samples,
                    depth_db: duck.depth_db,
                });
            }
        }
        out[from..].sort_by(|a, b| (a.first_sample, a.clip_track, &a.clip).cmp(&(b.first_sample, b.clip_track, &b.clip)));
    }
    Ok(out)
}

/// Where the fades of every clip that has one land on the output samples, in clip order.
pub fn fade_timings(tl: &Timeline) -> Result<Vec<FadeTiming>> {
    let mut out = Vec::new();
    for c in tl.clips.iter().filter(|c| c.stream == Stream::Audio && !(c.fade_in.is_zero() && c.fade_out.is_zero())) {
        let t = clip_timing(tl, c)?;
        out.push(FadeTiming {
            clip: c.id.clone(),
            track: c.track,
            first_sample: t.first,
            end_sample: t.end_index,
            fade_in_samples: crate::audio::ramp_samples(c.fade_in, tl.audio_rate),
            fade_out_samples: crate::audio::ramp_samples(c.fade_out, tl.audio_rate),
        });
    }
    Ok(out)
}

/// Half-open runs of the indices where `hit` holds, offset by `first`.
pub fn runs(first: i64, hit: impl Iterator<Item = bool>) -> Vec<[i64; 2]> {
    let mut out: Vec<[i64; 2]> = Vec::new();
    for (i, h) in hit.enumerate() {
        let k = first + i as i64;
        match out.last_mut() {
            Some(last) if h && last[1] == k => last[1] = k + 1,
            _ if h => out.push([k, k + 1]),
            _ => {}
        }
    }
    out
}

/// `bare` gives the parts of a stretch without a clip, from one frame to before another, where nothing else shows.
pub fn warnings(tl: &Timeline, library: &Library, timings: &[ClipTiming], spans: &[VideoSpan], bare: impl Fn(i64, i64) -> Vec<(i64, i64)>) -> Vec<String> {
    let mut out = Vec::new();
    for t in timings.iter().filter(|t| !t.on_grid) {
        let unit = if t.stream == Stream::Video { "frames" } else { "samples" };
        out.push(format!("clip {:?} starts or ends between output {unit}; it covers {unit} {} .. {}", t.id, t.first, t.end_index));
    }
    for t in tl.audio_tracks.iter().filter(|t| t.solo) {
        out.push(format!("audio track {} holds a solo stored by an older Tomada; solo no longer changes any mix, render or export, so the track is heard unless it is muted. Clear it with set_track and solo false", t.track));
    }
    for (first, end) in spans.iter().filter(|s| s.clip.is_none()).flat_map(|s| bare(s.first_frame, s.end_frame)) {
        out.push(format!("the picture is empty in frames {first} .. {end}: no video clip and no layer shows there, so it is black"));
    }
    for c in tl.clips.iter().filter(|c| c.stream == Stream::Video) {
        if let Some(v) = library.get(&c.media).and_then(|m| m.info.video.as_ref()) {
            if v.frame_rate != tl.frame_rate && v.still.is_none() {
                out.push(format!("clip {:?} plays {} fps media on a {} fps timeline: source frames are repeated or skipped, never blended", c.id, v.frame_rate, tl.frame_rate));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    /// Less than a frame of sound makes no frame of its own. More of it, or sound without any picture, is part of the film.
    #[test]
    fn the_picture_decides_where_a_film_ends_when_its_sound_is_a_little_longer() {
        use super::end;
        let (rate, samples) = (Time::int(30), |n: i64| Time::new(n, 48_000).unwrap());
        let two = Time::int(2);
        // Twelve samples too many, one, and one short of a frame's 1600.
        for more in [12, 1, 1599] {
            assert_eq!(end(two, samples(96_000 + more), rate).unwrap(), two, "{more}");
        }
        for more in [1600, 1612, 48_000] {
            assert_eq!(end(two, samples(96_000 + more), rate).unwrap(), samples(96_000 + more), "{more}");
        }
        assert_eq!(end(two, samples(95_990), rate).unwrap(), two);
        assert_eq!(end(Time::ZERO, samples(12), rate).unwrap(), samples(12));
        // A picture that ends within a frame has that frame: a sound that ends in the same one changes nothing.
        let within = Time::new(201, 100).unwrap();
        assert_eq!(end(within, Time::new(202, 100).unwrap(), rate).unwrap(), Time::new(202, 100).unwrap());
        // And past the frame's end by less than a frame in all, it would be one more: it ends with that of the picture.
        assert_eq!(end(within, Time::new(204, 100).unwrap(), rate).unwrap(), Time::new(61, 30).unwrap());
        // At 29.97 no whole second is where a frame ends. Sound has the same samples then, with the picture or alone.
        let ntsc = Time::new(30_000, 1001).unwrap();
        assert_eq!(end(two, Time::new(2_033, 1000).unwrap(), ntsc).unwrap(), Time::int(60).over(ntsc).unwrap());
        assert_eq!(Time::int(60).over(ntsc).unwrap().times(Time::int(48_000)).unwrap(), Time::int(96_096));
        assert_eq!(end(two, Time::new(2_001, 1000).unwrap(), ntsc).unwrap(), Time::new(2_001, 1000).unwrap());
        // Fractions whose difference no time holds.
        let (picture, sound) = (Time::new(2 * 1_000_000_007 + 1, 1_000_000_007).unwrap(), Time::new(3 * 1_000_000_009 + 1, 1_000_000_009).unwrap());
        assert_eq!(end(picture, sound, rate).unwrap(), sound);
    }

    #[test]
    fn a_sound_that_ends_in_the_same_sample_as_the_picture_loses_nothing() {
        let clip = |id: &str, stream: &str, duration: Time| -> Clip { serde_json::from_value(serde_json::json!({ "id": id, "media": "m", "stream": stream, "track": 0, "start": 0, "source_in": 0, "duration": duration })).unwrap() };
        let film = |sound: Time| -> State { serde_json::from_value(serde_json::json!({ "canvas": { "width": 16, "height": 16 }, "layers": [], "timeline": { "frame_rate": "30000/1001", "audio_rate": 48_000, "clips": [clip("v", "video", t(61 * 1001, 30_000)), clip("a", "audio", sound)] } })).unwrap() };
        // 61 frames are 97,697.6 samples.
        assert_eq!((frames(&film(t(97_698, 48_000))).unwrap(), sound_cut(&film(t(97_698, 48_000)))), (61, None));
        assert!(sound_cut(&film(t(97_703, 48_000))).unwrap().contains("goes on for 5 samples"));
    }

    #[test]
    fn values_between_far_or_close_keys_are_finite() {
        use crate::contract::{KeyEase, KeyValue, Keyframe};
        let key = |at: Time, v: f64| Keyframe { at, value: KeyValue::Number(v), ease: KeyEase::Linear, on: None };
        let number = |v: KeyValue| match v {
            KeyValue::Number(n) => n,
            _ => panic!("a number"),
        };
        // Keys 9e18 s either side: exact arithmetic overflows; halfway is still halfway.
        let far = Time::new(9_000_000_000_000_000_000, 1).unwrap();
        let keys = [key(Time::ZERO.minus(far).unwrap(), 0.0), key(far, 1.0)];
        let v = number(value_at(&keys, Time::ZERO).unwrap());
        assert!(v.is_finite() && (v - 0.5).abs() < 1e-9, "{v}");
        let v = number(value_at(&keys, Time::new(1, 30).unwrap()).unwrap());
        assert!(v.is_finite() && (v - 0.5).abs() < 1e-9, "{v}");
        // Two keys near 1/2 s, one part in about 9.2e18 apart: a frame time against
        // them overflows, and floating point cannot tell them apart.
        let d = i64::MAX;
        let n = d / 2;
        let keys = [key(Time::new(n, d).unwrap(), 0.25), key(Time::new(n + 1, d).unwrap(), 0.75)];
        // 1/2 s lies strictly between them, and 1/2 - n/d = 1/(2d) does not fit.
        let half = Time::new(1, 2).unwrap();
        assert!(keys[0].at < half && half < keys[1].at && half.minus(keys[0].at).is_err(), "the case is the fallback");
        for at in [Time::ZERO, Time::new(1, 30).unwrap(), half, Time::new(2, 3).unwrap()] {
            let v = number(value_at(&keys, at).unwrap());
            assert!(v.is_finite() && (0.25..=0.75).contains(&v), "{v}");
        }
    }

    const CANVAS: Canvas = Canvas { width: 1920, height: 1080 };
    use super::*;

    fn t(n: i64, d: i64) -> Time {
        Time::new(n, d).unwrap()
    }

    fn library() -> Library {
        let video = |frames: i64, rate: Time, tb: Time, step: i64| Media {
            info: MediaInfo { hash: String::new(), name: String::new(), path: String::new(), bytes: 0, video: None, audio: None, warnings: vec![] },
            index: Arc::new(Index { time_base: Some(tb), pts: (0..frames).map(|i| i * step).collect(), matrix: None }),
        }
        .with_rate(rate);
        let mut l = Library::new();
        l.insert("film".into(), Arc::new(video(96, t(24000, 1001), t(1, 24000), 1001)));
        l.insert("screen".into(), Arc::new(video(240, Time::int(60), t(1, 60), 1)));
        let audio = AudioInfo { sample_rate: 48000, channels: 2, samples: 192_000, codec: String::new(), start: Time::ZERO, end: Time::int(4) };
        Arc::make_mut(l.get_mut("film").unwrap()).info.audio = Some(audio);
        l
    }

    impl Media {
        fn with_rate(mut self, rate: Time) -> Media {
            self.info.video = Some(VideoInfo { width: 2, height: 2, frames: self.index.pts.len() as u64, frame_rate: rate, codec: String::new(), still: None, clear: None, start: Time::ZERO, end: Time::ZERO });
            self
        }
    }

    fn clip(id: &str, media: &str, stream: Stream, track: u32, start: Time, source_in: Time, duration: Time) -> Clip {
        Clip { id: id.into(), media: media.into(), stream, track, start, source_in, duration, gain_db: 0.0, gains: vec![], resampler: None, fade_in: Time::ZERO, fade_out: Time::ZERO, transform: None, framing: None, effects: vec![], keyframes: vec![], mask: None, still: false, clear: false, link: None, speed: None, ramps: vec![], shutter: None, group: None, sound: None }
    }

    fn state(tl: &Timeline) -> State {
        State { name: None, canvas: CANVAS, background: None, layers: Vec::new(), timeline: Some(tl.clone()), layer_groups: Vec::new(), sequences: Vec::new(), moments: Vec::new() }
    }

    #[test]
    fn mixed_rates_resolve_on_the_output_grid() {
        let l = library();
        let mut tl = Timeline { frame_rate: Time::int(30), audio_rate: 48000, clips: vec![], audio_tracks: vec![], video_tracks: vec![], master_gain_db: 0.0, target_duration: None, transitions: Vec::new(), captions: None, around: Vec::new(), began: Vec::new(), placed: Vec::new(), scenes: Vec::new(), lasts: None };
        tl.clips.push(clip("talk", "film", Stream::Video, 0, Time::ZERO, Time::ZERO, Time::int(4)));
        tl.clips.push(clip("insert", "screen", Stream::Video, 1, t(3, 2), Time::int(1), Time::int(1)));
        tl.clips.push(clip("voice", "film", Stream::Audio, 0, Time::ZERO, Time::ZERO, Time::int(4)));
        assert_eq!((frames(&state(&tl)).unwrap(), duration(&state(&tl)).unwrap()), (120, Time::int(4)));
        let shown = video(&tl, &l, CANVAS, 0, 120).unwrap();
        // 23.976 fps under 30 fps: frame k shows floor(k / 30 * 24000 / 1001).
        for k in (0i64..45).chain(75..120) {
            assert_eq!(shown[k as usize], Some((0, (k * 24000).div_euclid(30 * 1001))), "frame {k}");
        }
        // 60 fps over 30 fps: every second source frame, starting at the in-point.
        for k in 45i64..75 {
            assert_eq!(shown[k as usize], Some((1, 60 + (k - 45) * 2)), "frame {k}");
        }
        let spans = video_spans(&tl, &stacks(&tl, &l, CANVAS, 0, shown.len() as i64).unwrap(), 0).unwrap();
        assert_eq!(spans.iter().map(|s| (s.first_frame, s.end_frame, s.clip.as_deref())).collect::<Vec<_>>(), [(0, 45, Some("talk")), (45, 75, Some("insert")), (75, 120, Some("talk"))]);
        assert_eq!((spans[1].source_first_frame, spans[1].source_last_frame, spans[1].source_time), (Some(60), Some(118), Some(Time::int(1))));
        let audio = audio_spans(&tl, &l, 0, 192_000).unwrap();
        assert_eq!((audio[0].first_sample, audio[0].end_sample, audio[0].source_first_sample), (0, 192_000, 0));

        // A range is the same frames as the whole.
        assert_eq!(video(&tl, &l, CANVAS, 40, 50).unwrap(), shown[40..50]);
        assert_eq!(frame_range(&state(&tl), Some(t(4, 3)), Some(t(5, 3))).unwrap(), (40, 50));
        assert_eq!(frame_range(&state(&tl), Some(t(401, 300)), Some(t(499, 300))).unwrap(), (40, 50), "widened to whole frames");
        assert!(frame_range(&state(&tl), Some(Time::int(9)), None).is_err());
    }

    #[test]
    fn ntsc_ranges_tile_the_sample_line() {
        let l = library();
        let mut tl = Timeline { frame_rate: t(30000, 1001), audio_rate: 48000, clips: vec![], audio_tracks: vec![], video_tracks: vec![], master_gain_db: 0.0, target_duration: None, transitions: Vec::new(), captions: None, around: Vec::new(), began: Vec::new(), placed: Vec::new(), scenes: Vec::new(), lasts: None };
        // Off the frame grid on purpose: half-open ownership decides each boundary frame.
        tl.clips.push(clip("talk", "film", Stream::Video, 0, t(1, 7), Time::ZERO, Time::int(2)));
        let timing = clip_timing(&tl, &tl.clips[0]).unwrap();
        assert_eq!((timing.first, timing.end_index, timing.on_grid), (5, 65, false));
        let mut total = 0;
        for k in 0..65 {
            let (a, b) = (sample_at_frame(&tl, k).unwrap(), sample_at_frame(&tl, k + 1).unwrap());
            assert!(b - a == 1601 || b - a == 1602);
            total += b - a;
        }
        assert_eq!(total, sample_at_frame(&tl, 65).unwrap());
        assert_eq!(runs(10, [true, true, false, true].into_iter()), [[10, 12], [13, 14]]);
        assert!(!warnings(&tl, &l, &[timing], &video_spans(&tl, &stacks(&tl, &l, CANVAS, 0, 65).unwrap(), 0).unwrap(), |a, b| vec![(a, b)]).is_empty());
    }
}
