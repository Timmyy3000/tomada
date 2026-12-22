//! Where the layers an edit changed came to lie, so that nobody has to ask.

use super::{Assets, Workspace};
use crate::contract::*;
use crate::store::BeforeAfter;
use crate::{groups, order, store, timeline};

/// Most layers told of one edit.
const MOST: usize = 20;
/// At how many frames of its time a moving layer is looked at to find where it settles.
const LOOKS: i64 = 13;

/// The layers of `now` that are new or not as they were in `was`.
fn changed<'a>(was: &State, now: &'a State) -> Vec<&'a Layer> {
    let before: std::collections::HashMap<&str, &Layer> = was.layers.iter().map(|l| (l.id(), l)).collect();
    let around = |s: &State, l: &Layer| groups::around(s, groups::of(l)).cloned().collect::<Vec<_>>();
    let same = |l: &Layer| before.get(l.id()).is_some_and(|old| *old == l && (was.layer_groups == now.layer_groups || around(was, l) == around(now, l)));
    now.layers.iter().filter(|l| was.canvas != now.canvas || !same(l)).collect()
}

/// The middle of the longest time through which nothing changes, by looks at
/// even distances: where a layer rests between coming and going. Without such
/// a time, the last look at which it shows.
fn settled<T>(looks: &[Option<T>], same: impl Fn(&T, &T) -> bool) -> Option<usize> {
    let mut best: Option<(usize, usize)> = None;
    let mut from = 0;
    for i in 0..looks.len() {
        let holds = i > 0 && matches!((&looks[i - 1], &looks[i]), (Some(a), Some(b)) if same(a, b));
        if !holds {
            from = i;
        }
        if holds && best.is_none_or(|(a, b)| i - from > b - a) {
            best = Some((from, i));
        }
    }
    best.map(|(a, b)| (a + b) / 2).or_else(|| looks.iter().rposition(Option::is_some))
}

impl Workspace {
    /// Where each layer that `commit` changed lies once it has settled, and how
    /// many more there are than are told. The edit is made already: what
    /// cannot be said is left out and is no error.
    pub(super) fn where_landed(&mut self, project: &str, commit: &Commit, states: Option<BeforeAfter>) -> (Vec<LandedLayer>, usize) {
        self.landed_in(project, commit, states).unwrap_or_default()
    }

    fn landed_in(&mut self, project: &str, commit: &Commit, states: Option<BeforeAfter>) -> Result<(Vec<LandedLayer>, usize)> {
        let conn = self.open(project)?;
        let (was, now) = match states {
            Some(states) => states,
            None => (store::replay(&conn, Some(commit.parent))?.1, store::replay(&conn, Some(commit.revision))?.1),
        };
        let mut layers = changed(&was, &now);
        let more = layers.len().saturating_sub(MOST);
        layers.truncate(MOST);
        let rate = now.timeline.as_ref().map(|tl| tl.frame_rate);
        let total = if rate.is_some() { timeline::frames(&now)? } else { 0 };
        let mut fonts = std::mem::take(&mut self.fonts);
        let mut assets = Assets::new(&conn, &mut fonts);
        let told = layers.into_iter().filter_map(|layer| self.landed_layer(&mut assets, &now, layer, rate, total).ok()).collect();
        self.fonts = fonts;
        Ok((told, more))
    }

    fn landed_layer(&mut self, assets: &mut Assets, state: &State, layer: &Layer, rate: Option<Time>, total: i64) -> Result<LandedLayer> {
        let mut out = LandedLayer { layer: layer.id().to_string(), frame: None, bounds: None, leaves: Vec::new(), outside: false };
        if order::hidden(state, layer) {
            return Ok(out);
        }
        let drawn = self.laid_layer(assets, layer, state, rate)?;
        let (first, end) = drawn.span.map_or((0, total), |s| (s.first, s.end.unwrap_or(total)));
        let moves = drawn.rig.is_some() || drawn.poser.as_ref().is_some_and(|p| p.keyed());
        let bounds = if moves && end > first {
            let frames: Vec<i64> = (0..LOOKS.min(end - first)).map(|i| first + i * (end - 1 - first) / (LOOKS - 1).min(end - 1 - first).max(1)).collect();
            let looks = frames
                .iter()
                .map(|k| Ok(Self::box_of(&drawn, layer, state, Some(*k))?.map(|b| (b.bounds, drawn.pose(*k).ok().flatten().map_or(1.0, |p| p.opacity)))))
                .collect::<Result<Vec<_>>>()?;
            let near = |a: f64, b: f64, by: f64| (a - b).abs() < by;
            let same = |(a, p): &(Rect, f64), (b, q): &(Rect, f64)| near(a.x0, b.x0, 0.5) && near(a.y0, b.y0, 0.5) && near(a.x1, b.x1, 0.5) && near(a.y1, b.y1, 0.5) && near(*p, *q, 0.01);
            let at = settled(&looks, same);
            out.frame = at.map(|i| frames[i]);
            at.and_then(|i| looks[i].as_ref().map(|l| l.0))
        } else {
            Self::box_of(&drawn, layer, state, None)?.map(|b| b.bounds)
        };
        let Some(b) = bounds else { return Ok(out) };
        let (width, height) = (state.canvas.width as f64, state.canvas.height as f64);
        // An outline may touch the edge, or pass it by less than shows.
        let past = [("left", -b.x0), ("top", -b.y0), ("right", b.x1 - width), ("bottom", b.y1 - height)];
        out.leaves = past.iter().filter(|(_, by)| *by > 0.5).map(|(side, _)| side.to_string()).collect();
        out.outside = b.x1 <= 0.0 || b.y1 <= 0.0 || b.x0 >= width || b.y0 >= height;
        let tenth = |v: f64| (v * 10.0).round() / 10.0;
        out.bounds = Some(Rect { x0: tenth(b.x0), y0: tenth(b.y0), x1: tenth(b.x1), y1: tenth(b.y1) });
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layer_settles_where_it_stays_longest() {
        let at = |looks: &[i32]| settled(&looks.iter().map(|v| (*v >= 0).then_some(*v)).collect::<Vec<_>>(), |a, b| a == b);
        assert_eq!(at(&[1, 2, 3, 5, 5, 5, 5, 5, 2, 1]), Some(5), "in, rest, out");
        assert_eq!(at(&[0, 0, 3, 5, 5, 5]), Some(4), "the longer rest");
        assert_eq!(at(&[1, 2, 3, 4]), Some(3), "never at rest: as it ends");
        assert_eq!(at(&[1, 2, 3, -1, -1]), Some(2), "and still shows");
        assert_eq!((at(&[-1, -1]), at(&[]), at(&[7])), (None, None, Some(0)));
    }
}
