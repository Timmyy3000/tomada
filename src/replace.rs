//! Another file in the place of a clip's: a new take, or a film made again.
//! The clip stays the clip it was, with its place, its length, its look, its
//! keys, its level, its group and what it is linked with. What came from the
//! same file and is linked with it, as its sound does, goes along.

use crate::contract::{Animated, Clip, Code, Error, Layer, MediaInfo, Op, Result, State, Stream, Time};
use crate::links::{end, partners, Step};
use crate::staging::Follow;
use crate::state::AssetCheck;
use crate::timeline;

fn invalid(m: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, m)
}

/// Where the part of a file that a clip can play ends. `None`: it has nothing for the clip.
fn ends(media: &MediaInfo, stream: Stream) -> Option<Time> {
    match stream {
        Stream::Video => media.video.as_ref().map(|v| v.end),
        Stream::Audio => media.audio.as_ref().map(|a| a.end),
    }
}

fn is_still(media: &MediaInfo) -> bool {
    media.video.as_ref().is_some_and(|v| v.still.is_some())
}

/// What `replace_media` comes to, and what to say of it.
pub(crate) fn spread(state: &State, op: &Op, check: &dyn AssetCheck) -> Result<(Vec<Step>, Vec<String>)> {
    let Op::ReplaceMedia { clip: id, media } = op else { return Err(invalid("not a replace_media")) };
    let tl = timeline::of(state)?;
    let clip = tl.clips.iter().find(|c| c.id == *id).ok_or_else(|| invalid(format!("no clip with id {id:?}")))?;
    if clip.media == *media {
        return Err(invalid("replace_media changes nothing"));
    }
    let new = check.media(media)?.ok_or_else(|| invalid(format!("media {media:?} is not imported; call media_import with the file first")))?;
    crate::state::no_recipe(&new)?;
    if ends(&new, clip.stream).is_none() {
        let what = if clip.stream == Stream::Video { "picture" } else { "sound" };
        return Err(invalid(format!("{:?} has no {what}, and clip {id:?} is {what}", new.name)));
    }
    let mut said = Vec::new();
    // The clip first: it says how far the others are cut.
    let mut group = vec![clip];
    for p in partners(tl, clip).filter(|p| p.media == clip.media) {
        match ends(&new, p.stream) {
            Some(_) => group.push(p),
            None => said.push(format!("{:?} has no {}, so clip {:?} still plays the old file: remove it if it is not wanted", new.name, if p.stream == Stream::Video { "picture" } else { "sound" }, p.id)),
        }
    }
    let mut made = Vec::with_capacity(group.len());
    for p in &group {
        // A sound that was made is a file's from now on.
        let mut now = Clip { media: media.clone(), resampler: None, clear: true, sound: None, ..(*p).clone() };
        if let Some(tie) = p.sound.as_ref().and_then(|s| s.start_on.as_ref()) {
            said.push(format!("clip {:?} plays a file now, so it stays where it is and no longer goes along with the moment {:?}", p.id, tie.moment));
        }
        if p.stream == Stream::Video {
            let still = is_still(&new);
            if still != p.still {
                (now.still, now.source_in, now.speed, now.ramps) = (still, Time::ZERO, None, Vec::new());
            }
            // A cutout belongs to the pictures it was made of.
            if p.mask.as_ref().is_some_and(|m| m.matte.is_some()) {
                now.mask = None;
                now.keyframes.retain(|l| l.property != Animated::Mask);
                said.push(format!("the cutout of clip {:?} was made of the old file and is gone: call matte_make with the clip, then set_mask", p.id));
            }
        }
        // A trim may have left a key at a finer time than a new one may have.
        for k in now.keyframes.iter_mut().flat_map(|l| &mut l.keys) {
            k.at = crate::speed::key_time(k.at)?;
        }
        made.push(now);
    }
    // Where the new file is over before a clip is, it ends there, and with it all that ended together.
    let mut ends_at: Vec<(Time, Time)> = Vec::new();
    for now in made.iter().filter(|c| !c.still && !c.holds()) {
        let last = ends(&new, now.stream).expect("looked at above");
        // Backwards it begins with the end of what it plays.
        let past = if now.backwards() { now.source_in > last } else { now.source_in >= last };
        if past {
            return Err(invalid(format!("clip {:?} begins at {} s of its file, and {:?} ends at {last} s: trim or place the clip first, or use a longer file", now.id, now.source_in, new.name)));
        }
        if !now.backwards() && now.source_at(now.duration)? > last {
            let (was, until) = (end(now)?, now.shows_at(last)?);
            match ends_at.iter_mut().find(|(w, _)| *w == was) {
                Some((_, u)) => *u = until.min(*u),
                None => ends_at.push((was, until)),
            }
        }
    }
    // A clip that played the old file to its end does not play a longer one to its.
    let old = check.media(&clip.media)?;
    for now in made.iter().filter(|c| !c.still && !c.holds() && !c.backwards()) {
        let (Some(had), Some(has)) = (old.as_ref().and_then(|m| ends(m, now.stream)), ends(&new, now.stream)) else { continue };
        let until = now.source_at(now.duration)?;
        // Up to a tenth of a second is how files of one length differ.
        let near = |at: Time| Ok::<_, Error>(at.minus(until)? <= Time::new(1, 10).expect("a time"));
        if near(had)? && !near(has)? {
            said.push(format!("{:?} goes on for {:.2} s after what clip {:?} plays of it: move the clip's end with trim_clip if that is wanted, once there is room", new.name, has.minus(until)?.as_f64(), now.id));
        }
    }
    for now in &mut made {
        let was = end(now)?;
        let Some((_, until)) = ends_at.iter().find(|(w, _)| *w == was).copied() else { continue };
        let long = until.minus(now.start)?;
        if !long.is_positive() {
            return Err(invalid(format!("{:?} is so short that nothing of clip {:?} would be left, which is linked with {id:?} and ends with it: trim them first, or use a longer file", new.name, now.id)));
        }
        now.gains.retain(|g| g.offset < long);
        crate::speed::shortened(now, until)?;
        said.push(format!("{:?} is shorter than what clip {:?} showed, so it ends at {until} s and not at {was} s. What comes after it stayed where it was", new.name, now.id));
    }
    let follows = |l: &&Layer| l.staging().and_then(|s| s.follow.as_ref()).is_some_and(|f| matches!(f, Follow::Clip(f) if group.iter().any(|g| g.id == f.clip))) && l.staging().is_some_and(|s| s.keyframes.iter().any(|k| k.property == Animated::Position));
    for l in state.layers.iter().filter(follows) {
        said.push(format!("layer {:?} follows a point of the old file and keeps those keys: clear_keyframes of its position, put it where it belongs, and send follow again", l.id()));
    }
    for g in state.layer_groups.iter().filter(|g| g.keyframes.iter().any(|k| k.property == Animated::Position) && g.follow.as_ref().is_some_and(|f| matches!(f, Follow::Clip(f) if group.iter().any(|c| c.id == f.clip)))) {
        said.push(format!("group {:?} follows a point of the old file and keeps those keys: clear its position keys, put it where it belongs, and send follow again", g.group));
    }
    for l in &state.layers {
        let Layer::Scene(s) = l else { continue };
        let parts: Vec<String> = s.scene.videos().filter(|(_, v)| v.media == clip.media).map(|(name, _)| format!("{name:?}")).collect();
        if !parts.is_empty() {
            said.push(format!("the 3D scene {:?} still shows the old file on {}: set_scene with the new media in its video changes that", s.id, parts.join(", ")));
        }
    }
    let others: Vec<String> = tl.clips.iter().filter(|c| c.media == clip.media && !group.iter().any(|g| g.id == c.id)).map(|c| format!("{:?}", c.id)).collect();
    if !others.is_empty() {
        said.push(format!("the old file is still played by {}{}", others[..others.len().min(6)].join(", "), if others.len() > 6 { " and more" } else { "" }));
    }
    Ok((vec![Step { op: Op::ReplaceClips { clips: made }, partner: None }], said))
}
