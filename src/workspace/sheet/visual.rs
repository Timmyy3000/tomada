//! Measure final RGB pixels before sheet scaling or labels.
use super::{Moments, Workspace, APART};
use crate::contract::*;
use crate::picture::Look;
use crate::{order, pose, store, timeline, workspace::parts};
use std::collections::HashSet;
use std::sync::Arc;

// Keep only one prior frame for motion. A target comparison additionally
// retains a bounded batch of originals while rendering the alternate scene.
const BATCH_BYTES: usize = 64 * 1024 * 1024;

fn difference(a: &Arc<Vec<u8>>, b: &Arc<Vec<u8>>, width: u32, region: PixelRect) -> PixelChange {
    let mut out = PixelChange {
        changed_pixels: 0,
        peak_channel_delta: 0,
        mean_max_delta: 0.,
        percent_at_least_16: 0.,
        bounds: None,
    };
    if Arc::ptr_eq(a, b) {
        return out;
    }
    let (mut sum, mut strong) = (0u64, 0u64);
    let mut bounds = PixelRect {
        x0: region.x1,
        y0: region.y1,
        x1: 0,
        y1: 0,
    };
    for y in region.y0..region.y1 {
        let start = (y as usize * width as usize + region.x0 as usize) * 3;
        let end = start + (region.x1 - region.x0) as usize * 3;
        let (left, right) = (&a[start..end], &b[start..end]);
        if left == right {
            continue;
        }

        for (i, (p, q)) in left.chunks_exact(3).zip(right.chunks_exact(3)).enumerate() {
            if p == q {
                continue;
            }
            out.changed_pixels += 1;
            let peak = p[0].abs_diff(q[0]).max(p[1].abs_diff(q[1])).max(p[2].abs_diff(q[2]));
            out.peak_channel_delta = out.peak_channel_delta.max(peak);
            sum += u64::from(peak);
            if peak >= 16 {
                strong += 1;
                let x = region.x0 + i as u32;
                bounds.x0 = bounds.x0.min(x);
                bounds.x1 = bounds.x1.max(x + 1);
                bounds.y0 = bounds.y0.min(y);
                bounds.y1 = y + 1;
            }
        }
    }
    let area = f64::from(region.x1 - region.x0) * f64::from(region.y1 - region.y0);
    // Keep reports compact without rounding a tiny contribution away.
    let concise = |value: f64| if value < 0.001 { value } else { (value * 1000.).round() / 1000. };
    out.mean_max_delta = concise(sum as f64 / area);
    out.percent_at_least_16 = concise(100. * strong as f64 / area);
    out.bounds = (strong > 0).then_some(bounds);
    out
}

impl Workspace {
    /// Compare successive sampled frames and optionally measure the pixel
    /// contribution of the layer or video clip named by `moments.of`.
    pub fn visual_review(&mut self, project: &str, revision: Option<i64>, moments: &Moments, region: Option<PixelRect>, clean: bool) -> Result<VisualReview> {
        let result = self.visual_staged(project, revision, moments, region, clean);
        self.job.stage(0., 1.);
        result
    }

    fn visual_staged(&mut self, project: &str, revision: Option<i64>, moments: &Moments, region: Option<PixelRect>, clean: bool) -> Result<VisualReview> {
        let conn = self.open(project)?;
        let (revision, state, state_hash) = store::replay(&conn, revision)?;
        let tl = timeline::of(&state)?;
        let rate = tl.frame_rate;
        let Canvas { width, height } = state.canvas;
        let region = Look { region, scale: None }.part(width, height)?;
        let total = timeline::frames(&state)?;
        let mut schedule = None;
        let mut target_hidden = None;
        let mut target = None;
        if let Some(id) = &moments.of {
            let layer = state.layers.iter().find(|l| l.id() == id);
            let video = tl.clips.iter().find(|c| c.stream == Stream::Video && c.id == *id);
            let (item, hidden, span) = match (layer, video) {
                (Some(l), None) => {
                    let span = pose::span(l, rate)?.map_or(0..total, |s| s.first..s.end.unwrap_or(total).min(total));
                    (DrawnItem::Layer(id.clone()), order::hidden(&state, l), span)
                }
                (None, Some(c)) => {
                    let (start, end) = timeline::plays(tl, c)?;
                    let at = |time: Time| timeline::frame_at_or_after(tl, c.start.plus(time.minus(c.source_in)?)?);
                    (
                        DrawnItem::Clip(id.clone()),
                        tl.video_tracks.iter().any(|t| t.track == c.track && t.hidden),
                        at(start)?.max(0)..at(end)?.min(total),
                    )
                }
                (Some(_), Some(_)) => {
                    return Err(Error::new(
                        Code::InvalidRequest,
                        format!("{id:?} names both a layer and a clip. Give them distinct names"),
                    ))
                }
                _ => {
                    return Err(Error::new(
                        Code::NotFound,
                        format!("visual needs a layer or video clip, none named {id:?} at this revision"),
                    ))
                }
            };
            target = Some(item);
            schedule = Some(span);
            target_hidden = Some(hidden);
        }
        let alternate = target.as_ref().map(|item| parts::without(&state, std::slice::from_ref(item))).transpose()?;
        let mut why = std::collections::BTreeMap::new();
        let (mut wanted, next) = if moments.of_kind.is_some() {
            let chosen = moments.chosen(&state)?;
            why = chosen.why;
            (chosen.frames, chosen.next)
        } else if let Some(span) = schedule
            .as_ref()
            .filter(|_| moments.frames.is_none() && moments.start.is_none() && moments.end.is_none())
        {
            if span.is_empty() {
                return Err(Error::new(
                    Code::InvalidRequest,
                    "the target has no scheduled frames. Give explicit frames to inspect the timeline",
                ));
            }
            let mut selected = moments.clone();
            selected.start = Some(Time::int(span.start).over(rate)?);
            selected.end = Some(Time::int(span.end).over(rate)?);
            (selected.listed(&state)?, None)
        } else {
            (moments.listed(&state)?, None)
        };
        wanted.sort_unstable();
        wanted.dedup();
        let library = self.library(&conn)?;
        let mut frames = Vec::with_capacity(wanted.len());
        let mut previous: Option<Arc<Vec<u8>>> = None;
        let batch = if alternate.is_some() {
            (BATCH_BYTES / (width as usize * height as usize * 3)).max(1)
        } else {
            super::MOST
        };
        for run in wanted.chunk_by(|a, b| b - a <= APART) {
            for ks in run.chunks(batch) {
                let first = ks[0];
                let end = ks[ks.len() - 1] + 1;
                let these: HashSet<_> = ks.iter().copied().collect();
                let base = frames.len();
                let progress = |n: usize| n as f64 / wanted.len() as f64;
                let (lo, hi) = (progress(base), progress(base + ks.len()));
                let split = if alternate.is_some() { (lo + hi) * 0.5 } else { hi };
                self.job.stage(lo, split);
                let mut originals = Vec::new();
                self.frames_of(&conn, &state, &library, first, end, clean, Some(&these), |k, rgb| {
                    frames.push(VisualSample {
                        frame: k,
                        why: why.remove(&k).unwrap_or_default(),
                        target_scheduled: schedule.as_ref().map(|s| s.contains(&k)),
                        time: Time::int(k).over(rate)?,
                        change_from_previous: previous.as_ref().map(|p| difference(p, rgb, width, region)),
                        target_contribution: None,
                    });
                    previous = Some(rgb.clone());
                    if alternate.is_some() {
                        originals.push(rgb.clone())
                    }
                    Ok(())
                })?;
                if let Some(other) = &alternate {
                    self.job.stage(split, hi);
                    let mut i = 0;
                    self.frames_of(&conn, other, &library, first, end, clean, Some(&these), |k, rgb| {
                        debug_assert_eq!(frames[base + i].frame, k);
                        frames[base + i].target_contribution = Some(difference(&originals[i], rgb, width, region));
                        i += 1;
                        Ok(())
                    })?;
                }
            }
        }
        Ok(VisualReview {
            revision,
            state_hash,
            frame_rate: rate,
            region,
            target,
            target_hidden,
            frames,
            next_start: next.map(|k| Time::int(k).over(rate)).transpose()?,
            note: concat!(
                "Sorted samples only. Change compares samples. Contribution compares with the target removed. ",
                "Mean and percent use the largest RGB channel delta per pixel (0–255). Bounds include deltas >=16. ",
                "Zero contribution can mean covered, transparent, offscreen or matching the background. Readability unknown."
            )
            .into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn small_changes_do_not_expand_the_strong_bounds() {
        let a = Arc::new(vec![0; 12]);
        let b = Arc::new(vec![1, 0, 0, 0, 15, 0, 0, 0, 16, 0, 0, 0]);
        let change = difference(&a, &b, 2, PixelRect { x0: 0, y0: 0, x1: 2, y1: 2 });
        assert_eq!(change.changed_pixels, 3);
        assert_eq!(change.mean_max_delta, 8.);
        assert_eq!(change.percent_at_least_16, 25.);
        assert_eq!(change.bounds, Some(PixelRect { x0: 0, y0: 1, x1: 1, y1: 2 }));
    }
}
