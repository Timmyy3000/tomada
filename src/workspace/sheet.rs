//! Many frames of a timeline on one sheet, to look at in one call.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use super::{How, Look, Workspace};
use crate::contract::*;
use crate::effects::strip::{Sheet, PAPER};
use crate::image::{self, Rgba};
use crate::state::sha256_hex;
use crate::{picture, store, timeline};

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
}

impl Moments {
    fn of(&self, state: &State) -> Result<Vec<i64>> {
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
        let rate = timeline::of(&state)?.frame_rate;
        let library = self.library(&conn)?;
        let frames = moments.of(&state)?;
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
            shown.push(SheetFrame { frame: *k, time });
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
