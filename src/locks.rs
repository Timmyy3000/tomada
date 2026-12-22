//! Hide and lock. A hidden video track or layer is left out of every picture
//! and kept in the project; a locked track or layer refuses edits.
//!
//! What a lock holds is judged by comparing the state before and after a new
//! edit, so it holds whichever operation would change it. Undo, redo and
//! replay are not new edits: they go back to states that were there before.

use crate::contract::{Clip, Code, Error, Op, Result, State, Stream, Timeline, Transition, VideoTrack};

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

/// What is set on a video track, or what one with nothing set has.
pub fn video_track(tl: &Timeline, track: u32) -> VideoTrack {
    tl.video_tracks.iter().find(|t| t.track == track).cloned().unwrap_or(VideoTrack {
        track,
        hidden: false,
        locked: false,
    })
}

/// Store what is set on a video track. One with nothing set has no entry.
pub(crate) fn put_video_track(tl: &mut Timeline, after: VideoTrack) {
    tl.video_tracks.retain(|t| t.track != after.track);
    if after.hidden || after.locked {
        tl.video_tracks.push(after);
        tl.video_tracks.sort_by_key(|t| t.track);
    }
}

/// Apply `set_track` for a video track.
pub(crate) fn set_video_track(tl: &mut Timeline, track: u32, hidden: Option<bool>, locked: Option<bool>) -> Result<(Op, Op)> {
    if hidden.is_none() && locked.is_none() {
        return Err(invalid(
            "set_track on a video track needs hidden or locked; role, muted, gain_db and solo are for audio tracks",
        ));
    }
    let before = video_track(tl, track);
    let after = VideoTrack {
        track,
        hidden: hidden.unwrap_or(before.hidden),
        locked: locked.unwrap_or(before.locked),
    };
    if after == before {
        return Err(invalid("set_track changes nothing"));
    }
    let whole = |t: &VideoTrack| Op::SetTrack {
        stream: Some(Stream::Video),
        track,
        role: None,
        muted: None,
        gain_db: None,
        solo: None,
        hidden: Some(t.hidden),
        locked: Some(t.locked),
    };
    let ops = (whole(&after), whole(&before));
    put_video_track(tl, after);
    Ok(ops)
}

/// The locked tracks, video first.
fn locked_tracks(tl: &Timeline) -> impl Iterator<Item = (Stream, u32)> + '_ {
    let video = tl.video_tracks.iter().filter(|t| t.locked).map(|t| (Stream::Video, t.track));
    video.chain(tl.audio_tracks.iter().filter(|t| t.locked).map(|t| (Stream::Audio, t.track)))
}

/// Whether anything in the state is locked, the caption track aside.
pub fn any(state: &State) -> bool {
    state.timeline.as_ref().is_some_and(|tl| locked_tracks(tl).next().is_some()) || state.layers.iter().any(|l| l.staging().is_some_and(|s| s.locked))
}

fn on(tl: &Timeline, stream: Stream, track: u32) -> (Vec<&Clip>, Vec<&Transition>) {
    let clips: Vec<&Clip> = tl.clips.iter().filter(|c| (c.stream, c.track) == (stream, track)).collect();
    let transitions = tl.transitions.iter().filter(|t| clips.iter().any(|c| c.id == t.from || c.id == t.to)).collect();
    (clips, transitions)
}

/// Refuse `op` when it changed something that was locked before it.
pub(crate) fn check(op: &Op, before: &State, after: &State) -> Result<()> {
    let track_locked = |stream: Stream, track: u32| {
        let kind = if stream == Stream::Video { "video" } else { "audio" };
        invalid(format!(
            "{kind} track {track} is locked; unlock it first with set_track, stream {kind}, track {track}, locked false"
        ))
    };
    match op {
        // A project's size and rates are the whole project's: everything goes along, locked or not.
        Op::SetCanvas { .. } | Op::SetTimelineRates { .. } => return Ok(()),
        // A locked track is not taken from its place. One that others pass only gets another number.
        Op::MoveTrack { stream, from, .. } => {
            let held = before.timeline.iter().flat_map(locked_tracks).any(|t| t == (*stream, *from));
            return if held { Err(track_locked(*stream, *from)) } else { Ok(()) };
        }
        _ => {}
    }
    if let (Some(a), Some(b)) = (&before.timeline, &after.timeline) {
        for (stream, track) in locked_tracks(a) {
            // Everything set on an audio track but its lock and its mute, which is how it is left out.
            let settings = |tl: &Timeline| {
                tl.audio_tracks
                    .iter()
                    .find(|t| t.track == track)
                    .map(|t| (t.role, t.solo, t.gain_db, t.duck.clone()))
                    .unwrap_or_default()
            };
            if on(a, stream, track) != on(b, stream, track) || (stream == Stream::Audio && settings(a) != settings(b)) {
                return Err(track_locked(stream, track));
            }
        }
    }
    for layer in before.layers.iter().filter(|l| l.staging().is_some_and(|s| s.locked)) {
        let mut now = after.layers.iter().find(|l| l.id() == layer.id()).cloned();
        if let (Some(now), Some(was)) = (now.as_mut().and_then(|l| l.staging_mut()), layer.staging()) {
            (now.hidden, now.locked) = (was.hidden, was.locked);
        }
        if now.as_ref() != Some(layer) {
            return Err(invalid(format!(
                "layer {:?} is locked; unlock it first with set_layer, locked false, in an op of its own",
                layer.id()
            )));
        }
    }
    Ok(())
}
