//! Many frames of a timeline on one sheet, to look at in one call.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use super::{How, Look, Workspace};
use crate::contract::*;
use crate::effects::strip::{Sheet, PAPER};
use crate::image::{self, Rgba};
use crate::state::sha256_hex;
use crate::{groups, order, picture, pose, store, timeline};

/// Most frames on one sheet: more would be too small to see anything in.
const MOST: usize = 60;
/// How many frames are shown when nobody says.
const FEW: i64 = 12;
/// The sheet's sides stay within this, whatever is on it.
const SIDE: u32 = 1500;
/// No picture on it is wider, and none is narrower than its words.
const WIDEST: u32 = 640;
const NARROWEST: u32 = 110;
const GAP: u32 = 8;
const LABEL: u32 = 20;
/// Frames further apart than this are each read with a decoder of their own:
/// starting one costs about as much as decoding this many it need not give.
const APART: i64 = 300;

/// Which frames of a timeline to show.
#[derive(Clone, Debug, Default)]
pub struct Moments {
    /// These, in this order.
    pub frames: Option<Vec<i64>>,
    /// Or those of a range of the timeline, in seconds; default all of it,
    pub start: Option<Time>,
    pub end: Option<Time>,
    /// one every so many seconds. Default 12 frames, evenly spread.
    pub every: Option<Time>,
    /// Or those of the range at which something of this kind happens,
    pub of_kind: Option<MomentsOf>,
    /// to this layer, clip or group.
    pub of: Option<String>,
}

/// The frames to show, why each, and where the rest begins.
#[derive(Default)]
struct Chosen {
    frames: Vec<i64>,
    why: BTreeMap<i64, Vec<String>>,
    next: Option<i64>,
}

/// What happens at which frames, inside a range of them.
struct Happens {
    first: i64,
    end: i64,
    at: BTreeMap<i64, Vec<String>>,
}

impl Happens {
    fn note(&mut self, frame: i64, why: String) {
        if (self.first..self.end).contains(&frame) {
            let all = self.at.entry(frame).or_default();
            if !all.contains(&why) {
                all.push(why);
            }
        }
    }
}

/// The times at which a motion's tracks begin and end, on its own clock. The
/// last of `parts` letters or paths ends last.
fn turns(m: &Motion, parts: usize) -> Result<Vec<Time>> {
    let camera = m.camera.as_ref().map(|c| &c.scale);
    let channels = [&m.depth, &m.opacity, &m.squash, &m.tracking, &m.trim, &m.blur].into_iter().flatten().chain(camera);
    let mut out = Vec::new();
    for t in channels.flat_map(|c| &c.tracks) {
        let late = t.stagger.times(Time::int(parts.saturating_sub(1) as i64))?;
        let (one, other) = (t.start, t.start.plus(late)?);
        out.extend([one.min(other), one.max(other).plus(t.duration)?]);
    }
    Ok(out)
}

impl Moments {
    fn chosen(&self, state: &State) -> Result<Chosen> {
        if self.of_kind.is_none() && self.of.is_none() {
            return Ok(Chosen { frames: self.listed(state)?, ..Default::default() });
        }
        if self.frames.is_some() || self.every.is_some() {
            return Err(Error::new(Code::InvalidRequest, "moments chooses the frames itself: give it start and end, and neither frames nor every"));
        }
        let (first, end) = timeline::frame_range(state, self.start, self.end)?;
        let mut happens = Happens { first, end, at: BTreeMap::new() };
        let kind = self.of_kind.unwrap_or(MomentsOf::All);
        if kind != MomentsOf::Keys {
            cuts(state, self.of.as_deref(), &mut happens)?;
        }
        if kind != MomentsOf::Cuts {
            keys(state, self.of.as_deref(), &mut happens)?;
        }
        if happens.at.is_empty() {
            let of = self.of.as_ref().map(|of| format!(" to {of:?}")).unwrap_or_default();
            let known = |of: &String| state.layers.iter().any(|l| l.id() == of) || timeline::of(state).is_ok_and(|tl| tl.clips.iter().any(|c| c.id == *of)) || groups::all(state).contains(of);
            if let Some(of) = self.of.as_ref().filter(|of| !known(of)) {
                return Err(Error::new(Code::NotFound, format!("no layer, clip or group {of:?}")));
            }
            return Err(Error::new(Code::InvalidRequest, format!("nothing of that kind happens{of} in this range; give every, or no choice at all for 12 frames spread over it")));
        }
        let mut frames: Vec<i64> = happens.at.keys().copied().collect();
        let next = frames.get(MOST).copied();
        frames.truncate(MOST);
        Ok(Chosen { frames, why: happens.at, next })
    }

    fn listed(&self, state: &State) -> Result<Vec<i64>> {
        let invalid = |m: String| Error::new(Code::InvalidRequest, m);
        if let Some(frames) = &self.frames {
            if self.start.is_some() || self.end.is_some() || self.every.is_some() {
                return Err(invalid("give frames, or start, end and every, not both".into()));
            }
            if frames.is_empty() || frames.len() > MOST {
                return Err(invalid(format!("a sheet has 1 to {MOST} frames, and frames names {}", frames.len())));
            }
            frames.iter().try_for_each(|k| Workspace::on_timeline(state, *k))?;
            return Ok(frames.clone());
        }
        let (first, end) = timeline::frame_range(state, self.start, self.end)?;
        let Some(every) = self.every else {
            let n = FEW.min(end - first);
            return Ok((0..n).map(|i| first + i * (end - first) / n).collect());
        };
        let step = every.times(timeline::of(state)?.frame_rate)?;
        if step.as_f64() < 1.0 {
            return Err(invalid("every is shorter than a frame".into()));
        }
        let mut out = Vec::new();
        let mut at = Time::int(first);
        while at.floor() < end {
            out.push(at.floor());
            if out.len() > MOST {
                let least = (end - first) as f64 / step.as_f64() * every.as_f64() / MOST as f64;
                return Err(invalid(format!("that is more than {MOST} frames, the most a sheet has: ask for every {} seconds or more, or a shorter range", (least * 10.0).ceil() / 10.0)));
            }
            at = at.plus(step)?;
        }
        Ok(out)
    }
}

/// The edges of the video clips that show, and their transitions.
fn cuts(state: &State, of: Option<&str>, out: &mut Happens) -> Result<()> {
    let tl = timeline::of(state)?;
    let ours = |id: &str| of.is_none_or(|of| of == id);
    let hidden = |track: u32| tl.video_tracks.iter().any(|t| t.track == track && t.hidden);
    let clips: Vec<&Clip> = tl.clips.iter().filter(|c| c.stream == Stream::Video && !hidden(c.track)).collect();
    let mut dissolved = HashSet::new();
    // Of a group, those of every clip in it.
    let ours = |id: &str| ours(id) || clips.iter().any(|c| c.id == id && of.zip(c.group.as_deref()).is_some_and(|(of, path)| groups::within(path, of)));
    for t in &tl.transitions {
        let Some(from) = clips.iter().find(|c| c.id == t.from) else { continue };
        let cut = from.start.plus(from.duration)?;
        let (a, b) = (timeline::frame_at_or_after(tl, cut.minus(t.before)?)?, timeline::frame_at_or_after(tl, cut.plus(t.after)?)?);
        dissolved.extend([(t.from.as_str(), false), (t.to.as_str(), true)]);
        if ours(&t.id) || ours(&t.from) || ours(&t.to) {
            out.note(a - 1, format!("before {}", t.id));
            out.note((a + b) / 2, format!("middle of {}", t.id));
            out.note(b, format!("after {}", t.id));
        }
    }
    for c in clips.iter().filter(|c| ours(&c.id)) {
        let (first, end) = (timeline::frame_at_or_after(tl, c.start)?, timeline::frame_at_or_after(tl, c.start.plus(c.duration)?)?);
        if !dissolved.contains(&(c.id.as_str(), true)) {
            out.note(first - 1, format!("before {}", c.id));
            out.note(first, format!("first of {}", c.id));
        }
        if !dissolved.contains(&(c.id.as_str(), false)) {
            out.note(end - 1, format!("last of {}", c.id));
            out.note(end, format!("after {}", c.id));
        }
    }
    Ok(())
}

/// Where what moves appears, turns and goes.
fn keys(state: &State, of: Option<&str>, out: &mut Happens) -> Result<()> {
    let tl = timeline::of(state)?;
    let frame = |t: Time| timeline::frame_at_or_after(tl, t);
    let named = |k: &Keyframes| serde_json::to_value(k.property).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
    let lanes = |id: &str, from: Time, lanes: &[Keyframes], out: &mut Happens| -> Result<()> {
        for lane in lanes {
            for key in &lane.keys {
                out.note(frame(from.plus(key.at)?)?, format!("{} key of {id}", named(lane)));
            }
        }
        Ok(())
    };
    let moving: Vec<&LayerGroup> = state.layer_groups.iter().filter(|g| !g.keyframes.is_empty() && !g.hidden).collect();
    let in_group = |path: Option<&str>, group: &str| path.is_some_and(|p| p == group || p.strip_prefix(group).is_some_and(|rest| rest.starts_with('/')));
    for l in state.layers.iter().filter(|l| !order::hidden(state, l)) {
        // A group stands for all in it, and a layer moves with the groups it is in.
        if !of.is_none_or(|of| of == l.id() || in_group(groups::of(l), of)) {
            continue;
        }
        let staged = l.staging().map(|s| &s.keyframes[..]).unwrap_or_default();
        let words = if let Layer::Text(t) = l { &t.word_times[..] } else { &[] };
        if of.is_none() && staged.is_empty() && l.motion().is_none() && words.is_empty() {
            continue;
        }
        let Some(span) = pose::span(l, tl.frame_rate)? else { continue };
        let last = span.end.unwrap_or(timeline::frames(state)?) - 1;
        // Beyond its own time on screen nothing of it is to be seen.
        let mut own = Happens { first: out.first.max(span.first), end: out.end.min(last + 1), at: BTreeMap::new() };
        own.note(span.first, format!("first of {}", l.id()));
        own.note(last, format!("last of {}", l.id()));
        let start = l.time().map_or(Time::ZERO, |t| t.0);
        lanes(l.id(), start, staged, &mut own)?;
        for (i, at) in words.iter().enumerate() {
            // When it shows whole.
            own.note(frame(start.plus(*at)?.plus(crate::telling::fade())?)?, format!("word {} of {}", i + 1, l.id()));
        }
        if let Some(m) = l.motion() {
            let parts = match l {
                Layer::Text(t) => t.text.chars().filter(|c| !c.is_whitespace()).count(),
                _ => 1,
            };
            for t in turns(m, parts)? {
                own.note(frame(start.plus(t)?)?, format!("motion of {}", l.id()));
            }
        }
        for (k, why) in own.at {
            why.into_iter().for_each(|w| out.note(k, w));
        }
    }
    for g in moving {
        let around = |of: &str| in_group(Some(&g.group), of) || in_group(Some(of), &g.group) || state.layers.iter().any(|l| l.id() == of && in_group(groups::of(l), &g.group));
        if of.is_none_or(around) {
            lanes(&g.group, Time::ZERO, &g.keyframes, out)?;
        }
    }
    let hidden = |track: u32| tl.video_tracks.iter().any(|t| t.track == track && t.hidden);
    for c in tl.clips.iter().filter(|c| c.stream == Stream::Video && !hidden(c.track) && of.is_none_or(|of| of == c.id || c.group.as_deref().is_some_and(|path| groups::within(path, of)))) {
        let mut own = Happens { first: out.first.max(frame(c.start)?), end: out.end.min(frame(c.start.plus(c.duration)?)?), at: BTreeMap::new() };
        if !c.keyframes.is_empty() {
            own.note(own.first, format!("first of {}", c.id));
            own.note(own.end - 1, format!("last of {}", c.id));
        }
        lanes(&c.id, c.start, &c.keyframes, &mut own)?;
        for (k, why) in own.at {
            why.into_iter().for_each(|w| out.note(k, w));
        }
    }
    Ok(())
}

/// How many columns, and the size of a picture on the sheet: as large as fits.
fn laid(n: u32, width: u32, height: u32) -> (u32, u32, u32) {
    let shape = height as f64 / width as f64;
    let mut best = (1, 1, 1);
    for columns in 1..=n {
        let rows = n.div_ceil(columns);
        let wide = (SIDE - GAP).saturating_sub(columns * GAP) / columns;
        // Narrower than the words under it, it would take their room all the same.
        if wide < NARROWEST {
            break;
        }
        let high = (SIDE - GAP).saturating_sub(rows * (GAP + LABEL)) / rows;
        let w = wide.min((high as f64 / shape) as u32).min(width).min(WIDEST);
        if w > best.1 {
            best = (columns, w, ((w as f64 * shape).round() as u32).max(1));
        }
    }
    best
}

impl Workspace {
    /// Frames of a timeline as small pictures on one sheet, each with its
    /// time. The pixels are those of [`Workspace::render_png`], made smaller.
    /// Frames near each other are read in one pass of the decoder.
    #[allow(clippy::too_many_arguments)]
    pub fn render_sheet(
        &mut self,
        project: &str,
        output: Option<&str>,
        look: bool,
        revision: Option<i64>,
        moments: &Moments,
        region: Option<PixelRect>,
        overwrite: bool,
        clean: bool,
    ) -> Result<FrameSheet> {
        let out = self.sheet_staged(project, output, look, revision, moments, region, overwrite, clean);
        self.job.stage(0.0, 1.0);
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn sheet_staged(
        &mut self,
        project: &str,
        output: Option<&str>,
        look: bool,
        revision: Option<i64>,
        moments: &Moments,
        region: Option<PixelRect>,
        overwrite: bool,
        clean: bool,
    ) -> Result<FrameSheet> {
        let conn = self.open(project)?;
        let (revision, state, state_hash) = store::replay(&conn, revision)?;
        let state = crate::footage::shown(state);
        let rate = timeline::of(&state)?.frame_rate;
        let library = self.library(&conn)?;
        let Chosen { frames, why, next } = moments.chosen(&state)?;
        let Canvas { width, height } = state.canvas;
        let part = Look { region, scale: None }.part(width, height)?;
        let (columns, cw, ch) = laid(frames.len() as u32, part.x1 - part.x0, part.y1 - part.y0);

        // Each frame once, in order. A long gap ends a run.
        let mut wanted = frames.clone();
        wanted.sort_unstable();
        wanted.dedup();
        let runs: Vec<&[i64]> = wanted.chunk_by(|a, b| b - a <= APART).collect();
        let mut small: BTreeMap<i64, Vec<u8>> = BTreeMap::new();
        let mut reuse = SheetReuse { mode: self.mode(clean), reused: 0, rendered: 0, direct: 0 };
        let mut done = 0;
        for run in runs {
            let (first, last) = (run[0], run[run.len() - 1]);
            self.job.stage(done as f64 / wanted.len() as f64 * 0.95, (done + run.len()) as f64 / wanted.len() as f64 * 0.95);
            let these: HashSet<i64> = run.iter().copied().collect();
            let mut kept: Option<(Arc<Vec<u8>>, i64)> = None;
            let pass = self.frames_of(&conn, &state, &library, first, last + 1, clean, Some(&these), |k, rgb| {
                // Frames that show the same thing are handed over as one picture.
                let made = match &kept {
                    Some((held, of)) if Arc::ptr_eq(held, rgb) => small[of].clone(),
                    _ => picture::sized(width, rgb, 3, part, (cw, ch)),
                };
                small.insert(k, made);
                kept = Some((rgb.clone(), k));
                Ok(())
            })?;
            for k in run {
                match pass.how[(k - first) as usize] {
                    How::Direct => reuse.direct += 1,
                    How::Rendered => reuse.rendered += 1,
                    How::Reused => reuse.reused += 1,
                }
            }
            done += run.len();
        }

        let rows = (frames.len() as u32).div_ceil(columns);
        let (sheet_width, sheet_height) = (GAP + columns * (cw.max(NARROWEST) + GAP), GAP + rows * (ch + LABEL + GAP));
        let mut paper = [PAPER[0], PAPER[1], PAPER[2], 255].repeat(sheet_width as usize * sheet_height as usize);
        let mut words = Vec::new();
        let mut shown = Vec::new();
        for (i, k) in frames.iter().enumerate() {
            let (column, row) = (i as u32 % columns, i as u32 / columns);
            let (left, top) = (GAP + column * (cw.max(NARROWEST) + GAP), GAP + row * (ch + LABEL + GAP));
            for (y, line) in small[k].chunks_exact(cw as usize * 3).enumerate() {
                let to = ((top as usize + y) * sheet_width as usize + left as usize) * 4;
                paper[to..to + cw as usize * 4].copy_from_slice(&image::rgba_of(line));
            }
            let time = Time::int(*k).over(rate)?;
            words.push(Title {
                id: String::new(),
                text: format!("{:.2} s  #{k}", time.as_f64()),
                font: String::new(),
                size_px: 13.0,
                x: left as f64,
                y: (top + ch + 14) as f64,
                align: Align::Left,
                color: "#d5d8de".into(),
                opacity: 1.0,
                tracking_px: 0.0,
            });
            shown.push(SheetFrame { frame: *k, time, why: why.get(k).cloned().unwrap_or_default() });
        }
        let paper = Rgba {
            width: sheet_width,
            height: sheet_height,
            data: Arc::new(paper),
        };
        let rgb = self.printed(&Sheet { paper, words })?;
        let seen = Look { region: None, scale: Some(1.0) };
        let picture = look.then(|| picture::of(sheet_width, sheet_height, &rgb, &seen)).transpose()?;
        let path = match output {
            Some(output) => {
                let png = image::encode_png(sheet_width, sheet_height, &rgb, true)?;
                self.root.write_png(output, &png, overwrite, &self.kept(&conn, project)?)?.to_string_lossy().into_owned()
            }
            None => String::new(),
        };
        Ok(FrameSheet {
            path,
            revision,
            state_hash,
            width: sheet_width,
            height: sheet_height,
            pixels_sha256: sha256_hex(&rgb),
            columns,
            cell_width: cw,
            cell_height: ch,
            scale: cw as f64 / (part.x1 - part.x0) as f64,
            region: region.map(|_| part),
            frames: shown,
            next_start: next.map(|k| Time::int(k).over(rate)).transpose()?,
            picture,
            reuse,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_as_large_as_the_sheet_allows() {
        for (n, w, h) in [(1, 1920, 1080), (12, 1920, 1080), (60, 1920, 1080), (7, 1080, 1920), (60, 1080, 1920), (3, 100, 50), (60, 4000, 100)] {
            let (columns, cw, ch) = laid(n, w, h);
            let rows = n.div_ceil(columns);
            assert!(GAP + columns * (cw + GAP) <= SIDE && GAP + rows * (ch + LABEL + GAP) <= SIDE, "{n} of {w}x{h}: {columns} of {cw}x{ch}");
            assert!(cw <= w && cw <= WIDEST && (cw as f64 / ch as f64 / (w as f64 / h as f64) - 1.0).abs() < 0.05);
        }
        assert_eq!(laid(12, 1920, 1080), (3, 489, 275));
    }
}
