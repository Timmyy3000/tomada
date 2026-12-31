//! What is drawn over what: video tracks from the lowest up, each text or
//! vector layer just below the track it names or over every clip, then the
//! captions. Layers in one place keep their paint order.

use std::borrow::Cow;

use crate::contract::{DrawnItem, DrawnSpan, Layer, LayerGroup, Result, State};
use crate::motion::rig::Span;
use crate::pose;
use crate::timeline::{self, Library, Stack};

/// Whether a layer is left out of every picture, by itself or with a group it is in.
pub use crate::groups::hidden;

/// The state as it is drawn: without its hidden layers and what is hidden with its group.
pub fn shown(state: &State) -> Cow<'_, State> {
    // What is beside the timeline is there already in a film kept open, and only groups with clips need it.
    let ready = state.timeline.as_ref().is_none_or(|tl| !tl.around.is_empty());
    let asks = |g: &LayerGroup| !ready && crate::whole::changes_clips(g) && crate::footage::clips_in(state, &g.group).next().is_some();
    if !state.layer_groups.iter().any(|g| g.hidden || asks(g)) && !state.layers.iter().any(|l| hidden(state, l)) {
        return Cow::Borrowed(state);
    }
    let mut out = crate::footage::shown(state.clone());
    out.layers.retain(|l| !hidden(state, l));
    Cow::Owned(out)
}

/// A layer by what decides its picture: a lock and the name of its group change nothing about that.
pub fn pictured(layer: &Layer) -> Layer {
    let mut layer = layer.clone();
    layer.staging_mut().into_iter().for_each(|s| (s.locked, s.group) = (false, None));
    layer
}

/// How many pictures of `stack` lie below `layer`, or `None` when it is hidden,
/// or behind a clip that fills the canvas. `covered` says the lowest picture of the stack
/// is such a clip; the stack holds nothing below one.
fn seat(state: &State, layer: &Layer, tl: &crate::contract::Timeline, stack: &Stack, covered: bool) -> Option<usize> {
    if hidden(state, layer) {
        return None;
    }
    let Some(track) = layer.staging().and_then(|s| s.below_track) else {
        return Some(stack.len());
    };
    let below = stack.iter().filter(|(clip, _)| tl.clips[*clip].track < track).count();
    (below > 0 || !covered).then_some(below)
}

/// Whether the lowest picture of `stack` at output frame `k` fills the canvas.
pub fn covered(state: &State, library: &Library, stack: &Stack, k: i64) -> Result<bool> {
    let tl = timeline::of(state)?;
    match stack.first() {
        // What an effect file makes of two clips can be see-through anywhere.
        Some((clip, _)) if timeline::joined(tl, *clip, k)?.is_some() => Ok(false),
        Some((clip, _)) => Ok(timeline::placed_at_frame(tl, *clip, library, state.canvas, k)?.covers(state.canvas)),
        None => Ok(false),
    }
}

/// The seat of every layer, in paint order, at output frame `k`.
pub fn seats(state: &State, library: &Library, stack: &Stack, k: i64) -> Result<Vec<Option<usize>>> {
    let tl = timeline::of(state)?;
    if state.layers.iter().all(|l| l.staging().is_none_or(|s| s.below_track.is_none())) {
        return Ok(state.layers.iter().map(|l| (!hidden(state, l)).then_some(stack.len())).collect());
    }
    let covered = covered(state, library, stack, k)?;
    Ok(state.layers.iter().map(|l| seat(state, l, tl, stack, covered)).collect())
}

/// Runs of output frames with one drawing order, lowest first: the clips that
/// show and the layers that are on screen and not hidden behind one of them.
pub fn spans(state: &State, library: &Library, stacks: &[Stack], first: i64) -> Result<Vec<DrawnSpan>> {
    let tl = timeline::of(state)?;
    let times: Vec<Option<Span>> = state.layers.iter().map(|l| pose::span(l, tl.frame_rate)).collect::<Result<_>>()?;
    let mut out: Vec<DrawnSpan> = Vec::new();
    for (offset, stack) in stacks.iter().enumerate() {
        let k = first + offset as i64;
        let seats = seats(state, library, stack, k)?;
        let mut order = Vec::new();
        for place in 0..=stack.len() {
            let here = |((_, time), seat): &((&Layer, &Option<Span>), &Option<usize>)| **seat == Some(place) && time.is_none_or(|t| t.covers(k));
            let mut layers: Vec<&Layer> = state.layers.iter().zip(&times).zip(&seats).filter(here).map(|((l, _), _)| l).collect();
            if !tl.placed.is_empty() {
                // Stable: layers in one place stay in paint order.
                layers.sort_by_key(|l| crate::placed::tier(tl.placed.iter(), crate::placed::of(tl, l.id()).map(|p| &**p), l.staging().and_then(|s| s.below_track), k));
            }
            order.extend(layers.into_iter().map(|l| DrawnItem::Layer(l.id().to_string())));
            order.extend(stack.get(place).map(|(clip, _)| DrawnItem::Clip(tl.clips[*clip].id.clone())));
        }
        match out.last_mut() {
            Some(last) if last.order == order => last.end_frame = k + 1,
            _ => out.push(DrawnSpan {
                first_frame: k,
                end_frame: k + 1,
                order,
            }),
        }
    }
    Ok(out)
}
