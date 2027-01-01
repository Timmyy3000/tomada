//! A part of the film made into a scene, and a scene taken apart into the film.
//!
//! Neither changes a picture or a sample. What would is refused, with the names of what is in the way.
//! Both work out the whole film as it is afterwards; what is stored is what differs.

use std::collections::{BTreeSet, HashMap};

use super::{find, invalid, opened, put, Sequence, Shared, MEDIA, MOST};
use crate::contract::{AudioTrack, Captions, Clip, Code, Cue, Edge, Effect, Error, Keyframes, Layer, LayerGroup, Op, Result, Role, State, Stream, Tie, Time, Timeline, VideoTrack};
use crate::moments::Follows;
use crate::staging::Follow;
use crate::state::{audio_track, place_clip, put_audio_track, AssetCheck, MAX_TRACK};
use crate::{footage, groups, locks, placed, timeline};

/// What is to become a scene, by id.
pub(crate) struct Chosen<'a> {
    pub layers: &'a [String],
    pub clips: &'a [String],
    pub cues: &'a [String],
    pub group: Option<&'a str>,
    /// What the clip is called that shows it.
    pub clip: Option<&'a str>,
}

impl Chosen<'_> {
    pub fn is_empty(&self) -> bool {
        self.layers.is_empty() && self.clips.is_empty() && self.cues.is_empty() && self.group.is_none() && self.clip.is_none()
    }
}

/// Where something lies in the order of drawing: clips by their track, layers under the track they name or over all.
type Order = (u32, bool, usize);

/// Something that is seen, and when.
struct Seen<'a> {
    name: String,
    order: Order,
    start: Time,
    end: Time,
    hidden: bool,
    what: What<'a>,
}

#[derive(Clone, Copy, PartialEq)]
enum What<'a> {
    Clip(&'a Clip),
    Layer(&'a Layer),
    Cue(&'a Cue),
}

const TOP: u32 = u32::MAX;

fn below(l: &Layer) -> u32 {
    l.staging().and_then(|s| s.below_track).unwrap_or(TOP)
}

fn cues(tl: &Timeline) -> &[Cue] {
    tl.captions.as_ref().map_or(&[], |c| &c.cues)
}

/// All that is seen of a film. What has no end stays to `until`.
fn seen(state: &State, until: Time) -> Result<Vec<Seen<'_>>> {
    let tl = timeline::of(state)?;
    let mut out = Vec::new();
    for c in tl.clips.iter().filter(|c| c.stream == Stream::Video) {
        let (mut start, mut end) = (c.start, footage::end(c)?);
        for t in &tl.transitions {
            if t.to == c.id {
                start = start.min(c.start.minus(t.before)?);
            } else if t.from == c.id {
                end = end.max(footage::end(c)?.plus(t.after)?);
            }
        }
        out.push(Seen { name: format!("clip {:?}", c.id), order: (c.track, true, 0), start, end, hidden: footage::hidden(state, &c.group) || locks::video_track(tl, c.track).hidden, what: What::Clip(c) });
    }
    for (i, l) in state.layers.iter().enumerate() {
        let (start, end) = groups::times(l)?;
        out.push(Seen { name: format!("layer {:?}", l.id()), order: (below(l), false, i), start, end: end.unwrap_or(until.max(start)), hidden: groups::hidden(state, l), what: What::Layer(l) });
    }
    for (i, q) in cues(tl).iter().enumerate() {
        out.push(Seen { name: format!("caption {:?}", q.id), order: (TOP, true, i), start: q.start, end: q.end, hidden: false, what: What::Cue(q) });
    }
    Ok(out)
}

/// What is there from `at` on until something comes or goes: with all of it in the film, and with some of it in a scene.
struct Stretch<'a> {
    at: Time,
    film: Vec<&'a Seen<'a>>,
    rest: Vec<&'a Seen<'a>>,
    scene: Vec<&'a Seen<'a>>,
}

/// The stretches of `span`, once with what is hidden and, if anything is, once without: showing it again must not
/// change the order either.
fn stretches<'a>(film: &[&'a Seen<'a>], rest: &[&'a Seen<'a>], scene: &[&'a Seen<'a>], span: (Time, Time)) -> Vec<Stretch<'a>> {
    let changes: BTreeSet<Time> = film.iter().flat_map(|s| [s.start, s.end]).chain([span.0]).filter(|t| (span.0..span.1).contains(t)).collect();
    let mut out = Vec::new();
    for hidden in [true, false] {
        if !hidden && !film.iter().any(|s| s.hidden) {
            break;
        }
        for at in &changes {
            let there = |all: &[&'a Seen<'a>]| all.iter().filter(|s| s.start <= *at && *at < s.end && (hidden || !s.hidden)).copied().collect::<Vec<_>>();
            out.push(Stretch { at: *at, film: there(film), rest: there(rest), scene: there(scene) });
        }
    }
    out
}

/// In the order they are drawn. A layer lies over the clips below its track that are there now, so two layers with none
/// between them keep the order of the list, whatever tracks they name.
fn drawn<'a>(mut all: Vec<&'a Seen<'a>>, scene: Option<u32>) -> Vec<&'a Seen<'a>> {
    let mut tracks: Vec<u32> = all.iter().filter(|s| matches!(s.what, What::Clip(_))).map(|s| s.order.0).chain(scene).collect();
    tracks.sort_unstable();
    all.sort_by_key(|s| match s.what {
        What::Cue(_) => (usize::MAX, true, s.order.2),
        _ => (tracks.partition_point(|t| *t < s.order.0), s.order.1, s.order.2),
    });
    all
}

impl<'a> Stretch<'a> {
    /// Two things, the lower one first, that change places between the film and the film with a scene on `track`: two
    /// that are in no scene, if there are such.
    fn swapped(&self, track: u32) -> Option<(&'a Seen<'a>, &'a Seen<'a>)> {
        let film = drawn(self.film.clone(), None);
        let mut then = drawn(self.rest.clone(), Some(track));
        // Of the rest nothing is on that track now.
        let over = |s: &Seen| s.order.0 > track || matches!(s.what, What::Cue(_));
        let at = then.iter().position(|s| over(s)).unwrap_or(then.len());
        then.splice(at..at, drawn(self.scene.clone(), None));
        if film.iter().map(|s| &s.name).eq(then.iter().map(|s| &s.name)) {
            return None;
        }
        let place: HashMap<&str, usize> = then.iter().enumerate().map(|(i, s)| (s.name.as_str(), i)).collect();
        let cue = |s: &Seen| matches!(s.what, What::Cue(_));
        let rest: BTreeSet<&str> = self.rest.iter().map(|s| s.name.as_str()).collect();
        let outside = |s: &Seen| rest.contains(s.name.as_str());
        let first = |both_outside: bool| {
            film.iter().enumerate().filter(|(_, low)| !both_outside || outside(low)).find_map(|(i, low)| {
                let high = film[i + 1..].iter().find(|high| (!both_outside || outside(high)) && !(cue(low) && cue(high)) && place.get(low.name.as_str()) > place.get(high.name.as_str()))?;
                Some((*low, *high))
            })
        };
        first(true).or_else(|| first(false))
    }
}

/// From when on both are there, if they ever are.
fn both(a: (Time, Time), b: (Time, Time)) -> Option<Time> {
    let start = a.0.max(b.0);
    (start < a.1.min(b.1)).then_some(start)
}

fn frames(tl: &Timeline, t: Time) -> Result<(i64, i64)> {
    let n = t.times(tl.frame_rate)?;
    Ok((n.floor(), n.ceil()))
}

/// Everything in `state` later by `by`: what counts from the start of the timeline, and not from that of a layer or clip.
fn move_all(state: &mut State, by: Time) -> Result<()> {
    for s in state.layers.iter_mut().filter_map(Layer::staging_mut) {
        s.start = s.start.plus(by)?;
    }
    for g in &mut state.layer_groups {
        placed::later(&mut g.keyframes, by)?;
    }
    for m in &mut state.moments {
        m.at = m.at.plus(by)?;
        if m.at.is_negative() {
            return Err(invalid(format!("moment {:?} is before the start of it", m.id)));
        }
    }
    if let Some(tl) = &mut state.timeline {
        for c in &mut tl.clips {
            c.start = c.start.plus(by)?;
        }
        for q in tl.captions.iter_mut().flat_map(|c| &mut c.cues) {
            *q = footage::later(q, by)?;
        }
    }
    Ok(())
}

/// Every tie to a moment, with what hangs on it.
fn ties(state: &mut State, mut each: impl FnMut(&str, &mut Tie)) {
    for l in &mut state.layers {
        let name = format!("layer {:?}", l.id());
        if let Some(s) = l.staging_mut() {
            s.start_on.iter_mut().chain(&mut s.end_on).for_each(|t| each(&name, t));
            keys_on(&mut s.keyframes, &name, &mut each);
        }
        if let Layer::Vector(crate::contract::Vector { figure: Some(f), .. }) = l {
            keys_on(&mut f.keyframes, &name, &mut each);
            f.parts.values_mut().for_each(|p| keys_on(&mut p.keyframes, &name, &mut each));
        }
    }
    for c in state.timeline.iter_mut().flat_map(|tl| &mut tl.clips) {
        let name = format!("clip {:?}", c.id);
        c.sound.iter_mut().filter_map(|s| s.start_on.as_mut()).for_each(|t| each(&name, t));
        keys_on(&mut c.keyframes, &name, &mut each);
    }
    for g in &mut state.layer_groups {
        let name = format!("group {:?}", g.group);
        keys_on(&mut g.keyframes, &name, &mut each);
    }
}

fn keys_on(lanes: &mut [Keyframes], name: &str, each: &mut impl FnMut(&str, &mut Tie)) {
    lanes.iter_mut().flat_map(|l| &mut l.keys).filter_map(|k| k.on.as_mut()).for_each(|t| each(name, t));
}

/// The clip that a moment goes by.
fn carrier(f: &mut Follows) -> &mut String {
    let (Follows::Word { clip, .. } | Follows::Source { clip, .. } | Follows::Cut { clip, .. }) = f;
    clip
}

/// Every name in `state` that means a layer (true) or a clip of it: what an effect takes its camera from, the clip that a
/// layer or group follows, and the 3D scene it holds on to.
fn meant(state: &mut State, mut each: impl FnMut(&str, bool, &mut String)) {
    let camera = |name: &str, effects: &mut [Effect], each: &mut dyn FnMut(&str, bool, &mut String)| effects.iter_mut().filter_map(|e| e.follow.as_mut()).for_each(|f| each(name, true, f));
    let held = |name: &str, follow: &mut Option<Follow>, each: &mut dyn FnMut(&str, bool, &mut String)| match follow {
        Some(Follow::Clip(f)) => each(name, false, &mut f.clip),
        Some(Follow::Scene(p)) => each(name, true, &mut p.scene),
        None => {}
    };
    for l in &mut state.layers {
        let name = format!("layer {:?}", l.id());
        if let Some(s) = l.staging_mut() {
            camera(&name, &mut s.effects, &mut each);
            held(&name, &mut s.follow, &mut each);
        }
    }
    for g in &mut state.layer_groups {
        let name = format!("group {:?}", g.group);
        camera(&name, &mut g.effects, &mut each);
        held(&name, &mut g.follow, &mut each);
    }
    for c in state.timeline.iter_mut().flat_map(|tl| &mut tl.clips) {
        let name = format!("clip {:?}", c.id);
        camera(&name, &mut c.effects, &mut each);
    }
}

fn some(names: &[String]) -> String {
    let more = if names.len() > 5 { format!(" and {} more", names.len() - 5) } else { String::new() };
    format!("{}{more}", names.iter().take(5).cloned().collect::<Vec<_>>().join(", "))
}

/// A clip that shows a scene, or plays it.
fn shows(id: &str, scene: &str, stream: Stream, track: u32, start: Time, duration: Time, link: Option<String>) -> Clip {
    Clip { id: id.into(), media: format!("{MEDIA}{scene}"), stream, track, start, source_in: Time::ZERO, duration, gain_db: 0.0, gains: Vec::new(), fade_in: Time::ZERO, fade_out: Time::ZERO, resampler: None, transform: None, framing: None, effects: Vec::new(), keyframes: Vec::new(), mask: None, still: false, clear: stream == Stream::Video, link, speed: None, ramps: Vec::new(), shutter: None, group: None, sound: None }
}

/// The film with what was `chosen` in a scene of its own, and a clip in its place.
pub(crate) fn taken_in(film: &State, id: &str, name: &str, chosen: &Chosen) -> Result<State> {
    let tl = timeline::of(film)?;
    if film.sequences.len() >= MOST {
        return Err(invalid(format!("a film has at most {MOST} scenes")));
    }
    let named = |kind: &str, asked: &[String], there: &dyn Fn(&str) -> bool| match asked.iter().find(|a| !there(a)) {
        Some(none) => Err(invalid(format!("there is no {kind} {none:?} in the film to put in the scene"))),
        None => Ok(()),
    };
    named("layer", chosen.layers, &|a| film.layers.iter().any(|l| l.id() == a))?;
    named("clip", chosen.clips, &|a| tl.clips.iter().any(|c| c.id == a))?;
    named("caption", chosen.cues, &|a| cues(tl).iter().any(|q| q.id == a))?;
    let grouped = |path: Option<&str>| path.zip(chosen.group).is_some_and(|(p, g)| groups::within(p, g));
    let layer = |l: &Layer| chosen.layers.iter().any(|a| a == l.id()) || grouped(groups::of(l));
    let clip = |c: &Clip| chosen.clips.contains(&c.id) || grouped(c.group.as_deref());
    let cue = |q: &Cue| chosen.cues.contains(&q.id) || grouped(q.group.as_deref());
    let has = |id: &str| tl.clips.iter().any(|c| c.id == id && clip(c));
    let picked = |s: &Seen| match s.what {
        What::Clip(c) => clip(c),
        What::Layer(l) => layer(l),
        What::Cue(q) => cue(q),
    };
    if let Some(c) = tl.clips.iter().find(|c| clip(c) && c.sequence().is_some()) {
        return Err(invalid(format!("clip {:?} shows a scene, and a scene can't hold another scene. Leave it out", c.id)));
    }

    if let Some(q) = cues(tl).iter().find(|q| cue(q)).filter(|_| tl.captions.as_ref().is_some_and(|c| c.locked)) {
        return Err(invalid(format!("caption {:?} would go into the scene, and the caption track is locked; unlock it with set_caption_track first", q.id)));
    }

    // From when to when, on whole frames of the film.
    let last = frames(tl, timeline::duration(film)?)?.1;
    let until = Time::int(last).over(tl.frame_rate)?;
    let all = seen(film, until)?;
    let (ours, others): (Vec<&Seen>, Vec<&Seen>) = all.iter().partition(|s| picked(s));
    let heard: Vec<&Clip> = tl.clips.iter().filter(|c| c.stream == Stream::Audio && clip(c)).collect();
    if ours.is_empty() && heard.is_empty() {
        return Err(invalid(match chosen.group {
            Some(g) => format!("nothing is in a group {g:?} to make a scene of"),
            None => "name what goes into the scene: clips, layers, cues or group".into(),
        }));
    }
    let endless = |s: &&&Seen| matches!(s.what, What::Layer(l) if groups::times(l).is_ok_and(|t| t.1.is_none()));
    let mut times: Vec<(Time, Time)> = ours.iter().filter(|s| !endless(s)).map(|s| match s.what {
        // Not what a transition takes of it before and after.
        What::Clip(c) => Ok((c.start, footage::end(c)?)),
        _ => Ok((s.start, s.end)),
    }).collect::<Result<_>>()?;
    for c in &heard {
        times.push((c.start, footage::end(c)?));
    }
    let end = times.iter().map(|t| t.1).max().unwrap_or(until);
    let start = times.iter().map(|t| t.0).chain(ours.iter().filter(endless).map(|s| s.start)).min().unwrap_or(Time::ZERO);
    // A sound can go on for less than a frame after the film.
    let (first, end) = (frames(tl, start)?.0, frames(tl, end)?.1.min(last));
    if let Some(s) = ours.iter().find(endless).filter(|_| end < last) {
        return Err(invalid(format!("{} has no end, so it stays to the end of the film, and in the scene it would end at {} s with it. Give it a duration with set_layer first, or leave it out", s.name, Time::int(end).over(tl.frame_rate)?)));
    }
    let start = Time::int(first).over(tl.frame_rate)?;
    let duration = Time::int((end - first).max(1)).over(tl.frame_rate)?;
    let span = (start, start.plus(duration)?);

    // What is set on a group is set on all of it.
    for g in &film.layer_groups {
        let (mut within, mut without) = (None, None);
        let paths = film.layers.iter().filter_map(|l| Some((groups::of(l)?, layer(l), format!("layer {:?}", l.id()))));
        let clips = tl.clips.iter().filter_map(|c| Some((c.group.as_deref()?, clip(c), format!("clip {:?}", c.id))));
        let lines = cues(tl).iter().filter_map(|q| Some((q.group.as_deref()?, cue(q), format!("caption {:?}", q.id))));
        for (_, ours, name) in paths.chain(clips).chain(lines).filter(|(p, ..)| groups::within(p, &g.group)) {
            (if ours { &mut within } else { &mut without }).get_or_insert(name);
        }
        if let (Some(a), Some(b)) = (within, without) {
            return Err(invalid(format!("group {:?} has something set on it, and {a} of it would go into the scene and {b} not. Put all of the group in the scene, or none", g.group)));
        }
    }
    let ours_too = |path: &str| {
        let in_it = |p: Option<&str>| p.is_some_and(|p| groups::within(p, path));
        film.layers.iter().any(|l| layer(l) && in_it(groups::of(l))) || tl.clips.iter().any(|c| clip(c) && in_it(c.group.as_deref())) || cues(tl).iter().any(|q| cue(q) && in_it(q.group.as_deref()))
    };
    for t in &tl.transitions {
        if has(&t.from) != has(&t.to) {
            let (a, b) = if has(&t.from) { (&t.from, &t.to) } else { (&t.to, &t.from) };
            return Err(invalid(format!("transition {:?} goes from clip {:?} to clip {:?}, and only {a:?} would go into the scene. Name {b:?} too, or remove the transition first", t.id, t.from, t.to)));
        }
    }

    let mut inner = State { timeline: Some(Timeline { captions: None, ..tl.clone() }), sequences: Vec::new(), moments: Vec::new(), ..film.clone() };
    let mut outer = film.clone();
    inner.layers.retain(|l| layer(l));
    outer.layers.retain(|l| !layer(l));
    inner.layer_groups.retain(|g| ours_too(&g.group));
    outer.layer_groups.retain(|g| !ours_too(&g.group));
    let (own, rest) = (inner.timeline.as_mut().expect("it was just given"), outer.timeline.as_mut().expect("it was looked at"));
    own.clips.retain(|c| clip(c));
    rest.clips.retain(|c| !clip(c));
    own.transitions.retain(|t| has(&t.from));
    rest.transitions.retain(|t| !has(&t.from));
    if let Some(captions) = tl.captions.as_ref().filter(|c| c.cues.iter().any(&cue)) {
        own.captions = Some(Captions { cues: captions.cues.iter().filter(|q| cue(q)).cloned().collect(), source: None, locked: false, ..captions.clone() });
        rest.captions.iter_mut().for_each(|c| c.cues.retain(|q| !cue(q)));
    }

    // A moment goes with its clip, or with all that hangs on it. Then nothing outside may.
    let mut on: [BTreeSet<(String, String)>; 2] = Default::default();
    ties(&mut inner, |name, t| {
        on[0].insert((t.moment.clone(), name.into()));
    });
    ties(&mut outer, |name, t| {
        on[1].insert((t.moment.clone(), name.into()));
    });
    for m in &film.moments {
        let hangs = |i: usize| on[i].iter().find(|(moment, _)| *moment == m.id).map(|(_, name)| name);
        let carried = m.follows.clone().map(|mut f| carrier(&mut f).clone());
        let goes = carried.as_deref().map_or(hangs(0).is_some(), has);
        let torn = if goes { hangs(1) } else { hangs(0) };
        if let Some(name) = torn {
            let with = carried.map_or("which stays with the rest of what hangs on it".to_string(), |c| format!("which follows clip {c:?}"));
            let (where_, there) = if goes { ("stays in the film", "goes into the scene") } else { ("goes into the scene", "stays in the film") };
            return Err(invalid(format!("{name} {where_} and hangs on the moment {:?}, {with} and {there}. Name both, or neither, or let go of the moment first", m.id)));
        }
        if goes {
            inner.moments.push(m.clone());
            outer.moments.retain(|o| o.id != m.id);
        }
    }
    for (state, into) in [(&mut inner, "goes into the scene"), (&mut outer, "stays in the film")] {
        let layers: BTreeSet<String> = state.layers.iter().map(|l| l.id().to_string()).collect();
        let clips: BTreeSet<String> = state.timeline.iter().flat_map(|tl| &tl.clips).map(|c| c.id.clone()).collect();
        let mut torn = None;
        meant(state, |name, of_layer, to| {
            // What names nothing at all was so before.
            let known = if of_layer { film.layers.iter().any(|l| l.id() == to) } else { tl.clips.iter().any(|c| c.id == *to) };
            if known && !(if of_layer { &layers } else { &clips }).contains(to) {
                torn.get_or_insert(format!("{name} {into} and follows {} {to:?}, which does not. Name both, or neither", if of_layer { "layer" } else { "clip" }));
            }
        });
        if let Some(torn) = torn {
            return Err(invalid(torn));
        }
    }
    same_ducks(film, &heard)?;

    // On which track it lies as all of it did.
    let shut = |t: u32| tl.video_tracks.iter().any(|v| v.track == t && (v.locked || v.hidden));
    let parts = stretches(&all.iter().collect::<Vec<_>>(), &others, &ours, span);
    let seated = |t: u32| -> Option<String> {
        for x in &others {
            let there = both((x.start, x.end), span);
            if let (What::Clip(c), Some(at)) = (x.what, there.filter(|_| matches!(x.what, What::Clip(c) if c.track == t))) {
                return Some(format!("clip {:?} lies on video track {t} at {at} s, where the scene would. Name it too, or take it to another track with move_clip", c.id));
            }
        }
        for part in &parts {
            let Some((low, high)) = part.swapped(t) else { continue };
            let at = part.at;
            let (x, s, above) = match (picked(low), picked(high)) {
                (false, true) => (low, high, true),
                (true, false) => (high, low, false),
                _ => return Some(format!("{} is drawn under {} at {at} s, and would be over it with the scene between them. Give both the same below_track with set_layer first", low.name, high.name)),
            };
            let does = match (x.what, above) {
                (What::Layer(_), true) => format!("Name it too, or give it below_track {t} with set_layer"),
                (What::Clip(_), true) => format!("Name it too, or take it below video track {t} with move_clip"),
                _ => "Name it too, or take it over all of the scene".into(),
            };
            return Some(format!("{} is drawn {} {} at {at} s, and would be {} the whole scene. {does}", x.name, if above { "under" } else { "over" }, s.name, if above { "over" } else { "under" }));
        }
        None
    };
    let lowest = ours.iter().filter_map(|s| if let What::Clip(c) = s.what { Some(c.track) } else { None }).min();
    let over = others.iter().filter_map(|s| if let What::Clip(c) = s.what { Some(c.track + 1) } else { None }).max().unwrap_or(0).min(MAX_TRACK);
    let mut why = None;
    let track = lowest.into_iter().chain([over]).chain(0..=MAX_TRACK).find(|t| {
        !shut(*t) && match seated(*t) {
            None => true,
            Some(said) => {
                why.get_or_insert(said);
                false
            }
        }
    });
    let Some(track) = track else {
        return Err(invalid(why.unwrap_or_else(|| "every video track is hidden or locked".into())));
    };

    // Its own tracks count from the lowest that is used.
    let base = ours.iter().map(|s| s.order.0).min().filter(|b| *b != TOP).unwrap_or(0);
    let used: BTreeSet<u32> = own_tracks(&inner, Stream::Video);
    let spoken: BTreeSet<u32> = own_tracks(&inner, Stream::Audio);
    for s in inner.layers.iter_mut().filter_map(Layer::staging_mut) {
        s.below_track = s.below_track.map(|t| t - base);
    }
    let own = inner.timeline.as_mut().expect("it has one");
    own.clips.iter_mut().filter(|c| c.stream == Stream::Video).for_each(|c| c.track -= base);
    own.video_tracks = tl.video_tracks.iter().filter(|t| used.contains(&t.track)).map(|t| VideoTrack { track: t.track - base, ..t.clone() }).collect();
    own.audio_tracks = tl.audio_tracks.iter().filter(|t| spoken.contains(&t.track)).map(|t| AudioTrack { solo: false, ..t.clone() }).collect();
    move_all(&mut inner, Time::ZERO.minus(start)?)?;
    whole(film, &inner)?;

    // The clips that show and play it.
    let rest = outer.timeline.as_mut().expect("it has one");
    let link = (!ours.is_empty() && !heard.is_empty()).then(|| free(id, |l| rest.clips.iter().any(|c| c.link.as_deref() == Some(l))));
    let called = match chosen.clip {
        Some(c) if !crate::state::valid_id(c) || rest.clips.iter().any(|o| o.id == c) => return Err(invalid(format!("clip {c:?} can't be the clip that shows the scene: another has that id, or it is none"))),
        Some(c) => c.to_string(),
        None => free(id, |n| rest.clips.iter().any(|c| c.id == n)),
    };
    let mut sound = called.clone();
    if !ours.is_empty() {
        place_clip(rest, shows(&called, id, Stream::Video, track, start, duration, link.clone()))?;
        sound = free(&format!("{}-sound", called.chars().take(56).collect::<String>()), |n| rest.clips.iter().any(|c| c.id == n));
    }
    if !heard.is_empty() {
        let empty = |t: &u32| audio_track(rest, *t) == AudioTrack { track: *t, role: Role::Audio, muted: false, solo: false, gain_db: 0.0, duck: None, locked: false };
        let quiet = |t: &u32| !rest.clips.iter().any(|c| (c.stream, c.track) == (Stream::Audio, *t) && footage::end(c).is_ok_and(|e| both((c.start, e), span).is_some()));
        let on = heard.iter().map(|c| c.track).chain(0..=MAX_TRACK).find(|t| empty(t) && quiet(t)).ok_or_else(|| invalid("every audio track has something set on it or a clip there, and the sound of the scene needs one without"))?;
        place_clip(rest, shows(&sound, id, Stream::Audio, on, start, duration, link))?;
    }
    outer.sequences.push(Shared::new(Sequence { id: id.into(), name: name.into(), ..Default::default() }));
    put(&mut outer, id, bare(inner))?;
    Ok(outer)
}

/// Without what a scene has none of.
fn bare(mut state: State) -> State {
    (state.name, state.background) = (None, None);
    if let Some(tl) = &mut state.timeline {
        (tl.master_gain_db, tl.target_duration) = (0.0, None);
    }
    state
}

fn own_tracks(state: &State, stream: Stream) -> BTreeSet<u32> {
    state.timeline.iter().flat_map(|tl| &tl.clips).filter(|c| c.stream == stream).map(|c| c.track).collect()
}

/// The rules at the end of an edit, for a state that was put together here.
fn whole(before: &State, state: &State) -> Result<()> {
    state.layers.iter().try_for_each(crate::staging::check)?;
    crate::captions::apart(state)?;
    footage::settled(state)?;
    crate::hold::settled(state)?;
    crate::whole::judge(before, state)
}

/// `wanted`, or the same with a number.
fn free(wanted: &str, used: impl Fn(&str) -> bool) -> String {
    let short: String = wanted.chars().take(58).collect();
    std::iter::once(wanted.to_string()).chain((2..).map(|n| format!("{short}-{n}"))).find(|n| !used(n)).expect("one is free")
}

/// Refuse to part a sound from one it is turned down under: a scene hears only itself.
fn same_ducks(film: &State, chosen: &[&Clip]) -> Result<()> {
    let ducked = |t: &AudioTrack| t.duck.is_some() && chosen.iter().any(|c| c.track == t.track);
    if !timeline::of(film)?.audio_tracks.iter().any(ducked) {
        return Ok(());
    }
    let drawn = placed::seen(film.clone())?;
    let tl = timeline::of(&drawn)?;
    for d in timeline::duck_timings(tl)?.iter().filter(|d| !chosen.iter().any(|c| c.id == d.clip)) {
        for c in chosen.iter().filter(|c| c.track == d.track) {
            let at = timeline::clip_timing(tl, c)?;
            if at.first < d.end_sample + d.recovery_samples && d.first_sample - d.attack_samples < at.end_index {
                return Err(invalid(format!("clip {:?} is turned down under clip {:?}, and a scene hears only its own sound. Name both, or leave {:?} in the film", c.id, d.clip, c.id)));
            }
        }
    }
    Ok(())
}

/// The film with what is in the scene `id` in the place of the clips that show it.
pub(crate) fn taken_apart(film: &State, id: &str, check: &dyn AssetCheck) -> Result<State> {
    let tl = timeline::of(film)?;
    let scene = find(film, id)?;
    let of = |stream: Stream| tl.clips.iter().filter(|c| c.stream == stream && c.sequence() == Some(id)).collect::<Vec<_>>();
    let (video, audio) = (of(Stream::Video), of(Stream::Audio));
    let shown = |list: &[&Clip]| some(&list.iter().map(|c| format!("{:?}", c.id)).collect::<Vec<_>>());
    if video.is_empty() && audio.is_empty() {
        return Err(invalid(format!("sequence {id:?} is not in the film, so there is no place to take it apart in: place it with add_clip first, or leave out apart to remove it")));
    }
    for list in [&video, &audio] {
        if list.len() > 1 {
            return Err(invalid(format!("sequence {id:?} is shown more than once, by clips {}: all of them change with an edit in it. Remove all but one first", shown(list))));
        }
    }
    let (video, audio) = (video.first().copied(), audio.first().copied());
    if let (Some(v), Some(a)) = (video, audio) {
        if (v.start, v.source_in, v.duration) != (a.start, a.source_in, a.duration) {
            return Err(invalid(format!("clip {:?} and clip {:?} show and play different parts of sequence {id:?}, and in the film each thing has one place. Give both the same start and end first", v.id, a.id)));
        }
    }
    let shows = video.or(audio).expect("one was found");
    let mut inner = opened(film, Sequence::clone(scene))?;
    let hears = own_tracks(&inner, Stream::Audio);
    let sees = !inner.layers.is_empty() || inner.timeline.iter().any(|tl| tl.clips.iter().any(|c| c.stream == Stream::Video) || !cues(tl).is_empty());
    if video.is_none() && sees {
        return Err(invalid(format!("only the sound of sequence {id:?} is in the film, with clip {:?}, and its picture would come with it. Add a clip of its picture first", shows.id)));
    }
    if let Some(t) = timeline::of(&inner)?.video_tracks.iter().find(|t| t.hidden || t.locked) {
        return Err(invalid(format!("video track {} of sequence {id:?} is hidden or locked. Change that first with set_track, in the scene", t.track)));
    }
    if let Some(v) = video.filter(|v| locks::video_track(tl, v.track).hidden || footage::hidden(film, &v.group)) {
        return Err(invalid(format!("clip {:?}, which shows the scene, is hidden: show it first", v.id)));
    }
    cut(&mut inner, id, shows, audio, check)?;
    let by = shows.start.minus(shows.source_in)?;
    let until = footage::end(shows)?;

    let mut out = film.clone();
    out.sequences.retain(|s| s.id != id);
    out.timeline.as_mut().expect("it has one").clips.retain(|c| c.sequence() != Some(id));

    ends(&mut inner, film, shows, id)?;
    move_all(&mut inner, by)?;
    let name = renamed(&mut inner, &out, &scene.name, shows.group.as_deref())?;
    let in_scene = inner.clone();
    if let Some(v) = video {
        seat(&mut inner, &mut out, v, until)?;
    }
    if !hears.is_empty() {
        tune(&mut inner, &mut out, audio, id)?;
    }

    let State { layers, layer_groups, moments, timeline: own, .. } = inner;
    let own = own.expect("it has one");
    let into = out.timeline.as_mut().expect("it has one");
    let ids: BTreeSet<String> = own.clips.iter().map(|c| c.id.clone()).collect();
    for c in own.clips {
        place_clip(into, c)?;
    }
    into.transitions.extend(own.transitions);
    crate::state::sort_transitions(into);
    if let Some(captions) = own.captions.filter(|c| !c.cues.is_empty()) {
        if captions.locked {
            return Err(invalid(format!("the caption track of sequence {id:?} is locked, and its captions would come into the film; unlock it with set_caption_track first, in the scene")));
        }
        if into.captions.as_ref().is_some_and(|c| c.locked) {
            return Err(invalid(format!("the captions of sequence {id:?} would come into the film, whose caption track is locked; unlock it with set_caption_track first")));
        }
        match &mut into.captions {
            Some(there) if !there.cues.is_empty() => {
                if (&there.style, there.hidden) != (&captions.style, captions.hidden) {
                    return Err(invalid(format!("the captions of sequence {id:?} look different from those of the film, and the film has one look for all. Make them the same with set_caption_style first")));
                }
                there.cues.extend(captions.cues);
                there.cues.sort_by(|a, b| (a.start, &a.id).cmp(&(b.start, &b.id)));
            }
            there => *there = Some(captions),
        }
    }
    // Over what the scene was over, and under the rest.
    let at = video.and_then(|v| film.layers.iter().position(|l| below(l) > v.track)).unwrap_or(out.layers.len());
    let rest = std::mem::take(&mut out.layers);
    let mut why = None;
    for at in [at, rest.len(), 0] {
        out.layers = rest.clone();
        out.layers.splice(at..at, layers.iter().cloned());
        let Some(v) = video else { break };
        let ends = timeline::duration(&out)?.max(until);
        let (now, was, own) = (seen(&out, ends)?, seen(film, ends)?, seen(&in_scene, ends)?);
        let was: Vec<&Seen> = was.iter().filter(|s| !matches!(s.what, What::Clip(c) if c.id == v.id)).collect();
        let parts = stretches(&now.iter().collect::<Vec<_>>(), &was, &own.iter().collect::<Vec<_>>(), (v.start, until));
        // Here the film is what comes of it, so the two are the other way round.
        let Some((high, low, when)) = parts.iter().find_map(|p| p.swapped(v.track).map(|(a, b)| (a, b, p.at))) else {
            why = None;
            break;
        };
        why.get_or_insert(format!("{} is drawn under {} at {when} s, and would be over it without the scene between them. First put the layers of the film that lie under the scene before those that lie over it, with index in set_layer", low.name, high.name));
    }
    if let Some(why) = why {
        return Err(invalid(why));
    }
    out.layer_groups.extend(layer_groups);
    out.layer_groups.sort_by(|a, b| a.group.split('/').cmp(b.group.split('/')));
    out.moments.extend(moments);
    out.moments.sort_by(|a, b| a.id.cmp(&b.id));
    groups::check_all(&out.layer_groups)?;
    whole(film, &out)?;

    // What was in the film already must not turn it down, now that it can hear it.
    let drawn = placed::seen(out.clone())?;
    let heard = timeline::of(&drawn)?;
    let own_track = |t: u32| heard.clips.iter().any(|c| c.stream == Stream::Audio && c.track == t && ids.contains(&c.id));
    for d in timeline::duck_timings(heard)?.iter().filter(|d| own_track(d.track) && !ids.contains(&d.clip)) {
        for c in heard.clips.iter().filter(|c| c.stream == Stream::Audio && c.track == d.track && ids.contains(&c.id)) {
            let at = timeline::clip_timing(heard, c)?;
            if at.first < d.end_sample + d.recovery_samples && d.first_sample - d.attack_samples < at.end_index {
                return Err(invalid(format!("clip {:?} in group {name:?} would be turned down under clip {:?} of the film, which it doesn't hear in the scene. Take the duck off first with remove_duck, in the scene, or give the other clip's track another role", c.id, d.clip)));
            }
        }
    }
    Ok(out)
}

/// Take away what the film doesn't show of the scene, whose clip has cut it off at the start or the end.
fn cut(inner: &mut State, id: &str, shows: &Clip, audio: Option<&Clip>, check: &dyn AssetCheck) -> Result<()> {
    let (from, until) = (shows.source_in, shows.source_in.plus(shows.duration)?);
    let refused = |what: &str, why: &str| Err(invalid(format!("the film shows sequence {id:?} from {from} s to {until} s of it, and {what} {why}. Let clip {:?} show all of it with trim_clip first, or change it in the scene", shows.id)));
    let tl = timeline::of(inner)?.clone();
    let mut gone = BTreeSet::new();
    for c in &tl.clips {
        let end = footage::end(c)?;
        let joined = tl.transitions.iter().find(|t| t.from == c.id || t.to == c.id);
        if both((c.start, end), (from, until)).is_none() {
            if joined.is_some_and(|t| ![&t.from, &t.to].iter().all(|o| tl.clips.iter().any(|c| c.id == **o && footage::end(c).is_ok_and(|e| both((c.start, e), (from, until)).is_none())))) {
                return refused(&format!("clip {:?}", c.id), "is left out there and in a transition with one that is not");
            }
            gone.insert(c.id.clone());
            continue;
        }
        for (edge, to, cuts) in [(Edge::Start, from, c.start < from), (Edge::End, until, end > until)] {
            if !cuts {
                continue;
            }
            let what = format!("clip {:?} is cut there", c.id);
            if joined.is_some_and(|t| if edge == Edge::Start { t.to == c.id } else { t.from == c.id }) {
                return refused(&what, "in a transition");
            }
            if if edge == Edge::Start { !c.fade_in.is_zero() } else { !c.fade_out.is_zero() } {
                return refused(&what, "in its fade");
            }
            let trim = Op::TrimClip { id: c.id.clone(), edge, to: Some(to), delta_frames: None, restore: None, shortens: false, source_in: None, alone: true };
            crate::state::apply(inner, &trim, 0, 0, Some(check)).map(drop).or_else(|e| refused(&what, &format!("and can't be: {}", e.message)))?;
        }
    }
    let kept = timeline::of(inner)?.transitions.len();
    if kept != tl.transitions.len() {
        return refused("a transition of it", "is cut there");
    }
    let of = inner.timeline.as_mut().expect("it has one");
    of.clips.retain(|c| !gone.contains(&c.id));
    of.transitions.retain(|t| !gone.contains(&t.from));
    if let Some(captions) = &mut of.captions {
        captions.cues.retain(|q| both((q.start, q.end), (from, until)).is_some());
        for q in captions.cues.iter_mut().filter(|q| q.start < from || q.end > until) {
            if !q.words.is_empty() {
                return refused(&format!("caption {:?}", q.id), "is cut there and lights up word by word");
            }
            (q.start, q.end) = (q.start.max(from), q.end.min(until));
        }
    }
    inner.layers.retain(|l| groups::times(l).is_ok_and(|(start, end)| both((start, end.unwrap_or(until.max(start))), (from, until)).is_some()));
    for l in &mut inner.layers {
        let (start, end) = groups::times(l)?;
        let name = format!("layer {:?}", l.id());
        let moves = l.motion().is_some();
        let figure = matches!(l, Layer::Vector(v) if v.figure.is_some());
        let counts = matches!(l, Layer::Text(t) if !t.word_times.is_empty() || t.number.is_some()) || matches!(l, Layer::Scene(_));
        let Some(s) = l.staging_mut() else {
            if start < from { return refused(&name, "begins before that") } else { continue };
        };
        if start < from {
            if moves || figure || counts || !s.keyframes.is_empty() || !s.effects.is_empty() || s.start_on.is_some() {
                return refused(&name, "begins before that and moves, so its start can't be cut off");
            }
            s.duration = s.duration.map(|d| d.minus(from.minus(start)?)).transpose()?;
            s.start = from;
        }
        if end.is_some_and(|e| e > until) {
            if moves || s.end_on.is_some() {
                return refused(&name, "ends after that with a motion of its own, so its end can't be cut off");
            }
            s.duration = Some(until.minus(s.start)?);
        }
    }
    let there: BTreeSet<String> = inner.timeline.iter().flat_map(|tl| &tl.clips).map(|c| c.id.clone()).collect();
    let mut hangs = BTreeSet::new();
    ties(inner, |name, t| {
        hangs.insert((t.moment.clone(), name.to_string()));
    });
    let mut lost = None;
    inner.moments.retain_mut(|m| {
        let goes = m.at < from || m.at > until || m.follows.as_mut().is_some_and(|f| !there.contains(carrier(f)));
        if let Some((_, name)) = hangs.iter().find(|(moment, _)| goes && *moment == m.id) {
            lost.get_or_insert(format!("{name} hangs on the moment {:?}", m.id));
        }
        !goes
    });
    if let Some(lost) = lost {
        return refused(&lost, "outside of that");
    }
    // The fades of the whole sound, on the one clip that has it.
    if let Some(a) = audio.filter(|a| !a.gains.is_empty() || !a.fade_in.is_zero() || !a.fade_out.is_zero()) {
        let clips = &mut inner.timeline.as_mut().expect("it has one").clips;
        let mut sounds: Vec<&mut Clip> = clips.iter_mut().filter(|c| c.stream == Stream::Audio).collect();
        let plain = |c: &Clip| c.fade_in.is_zero() && c.fade_out.is_zero() && c.gains.is_empty() && c.start == from && footage::end(c).is_ok_and(|e| e == until);
        match sounds.as_mut_slice() {
            [] => {}
            [one] if plain(one) => (one.gains, one.fade_in, one.fade_out) = (a.gains.clone(), a.fade_in, a.fade_out),
            several => {
                let names: Vec<String> = several.iter().map(|c| format!("{:?}", c.id)).collect();
                return Err(invalid(format!("clip {:?}, the sound of the scene, has a fade or a level that changes, and it would have to be shared by clips {}. Take it off first with set_fade or remove_gain, and make it in the scene", a.id, some(&names))));
            }
        }
    }
    Ok(())
}

/// A layer without a time of its own is there as long as its scene: in the film it has to say so.
fn ends(inner: &mut State, film: &State, shows: &Clip, id: &str) -> Result<()> {
    let tl = timeline::of(film)?;
    let (first, last) = (shows.start, footage::end(shows)?);
    let to_the_end = frames(tl, last)?.1 >= frames(tl, timeline::duration(film)?)?.1;
    let until = shows.source_in.plus(shows.duration)?;
    for l in &mut inner.layers {
        let (start, end) = groups::times(l)?;
        let name = l.id().to_string();
        let refused = |why: &str| Err(invalid(format!("layer {name:?} in sequence {id:?} {why}. Give it a start and a duration with set_layer first, in the scene")));
        let moved = !first.is_zero() || !shows.source_in.is_zero();
        if l.staging().is_none() {
            if moved || !to_the_end {
                return refused("is a title, which is there for a whole film");
            }
            continue;
        }
        let untimed = !l.staging().is_some_and(|s| s.timed());
        if l.motion().is_some() && (end.is_none() && !to_the_end || untimed && moved) {
            return refused("moves in a time that it takes from the scene");
        }
        if end.is_none() && !to_the_end {
            l.staging_mut().expect("it has one").duration = Some(until.minus(start)?);
        }
    }
    Ok(())
}

/// Give what is in the scene names that the film has not, and put it in a group called as the scene is.
fn renamed(inner: &mut State, film: &State, scene: &str, around: Option<&str>) -> Result<String> {
    let tl = timeline::of(film)?;
    let there = groups::all(film);
    let plain: String = scene.chars().map(|c| if c == '/' { ' ' } else { c }).take(56).collect();
    let mut name = plain.trim().to_string();
    if let Some(outer) = around {
        name = format!("{outer}/{name}");
    }
    let name = std::iter::once(name.clone()).chain((2..).map(|n| format!("{name} {n}"))).find(|n| !there.contains(n)).expect("one is free");
    let grouped = |path: &Option<String>| Some(path.as_ref().map_or_else(|| name.clone(), |p| format!("{name}/{p}")));

    // New names, each unlike those of the film and those in the scene.
    let fresh = |own: Vec<String>, used: &dyn Fn(&str) -> bool| -> HashMap<String, String> {
        let mut taken: BTreeSet<String> = own.iter().cloned().collect();
        let clash: Vec<String> = own.into_iter().filter(|n| used(n)).collect();
        clash.into_iter().map(|old| {
            let new = free(&old, |n| used(n) || taken.contains(n));
            taken.insert(new.clone());
            (old, new)
        }).collect()
    };
    let own = timeline::of(inner)?;
    let mut layers = fresh(inner.layers.iter().map(|l| l.id().to_string()).collect(), &|n| film.layers.iter().any(|l| l.id() == n));
    graphs_named(&inner.layers, &film.layers, &mut layers);
    let clips = fresh(own.clips.iter().map(|c| c.id.clone()).collect(), &|n| tl.clips.iter().any(|c| c.id == n));
    let links = fresh(own.clips.iter().filter_map(|c| c.link.clone()).collect::<BTreeSet<_>>().into_iter().collect(), &|n| tl.clips.iter().any(|c| c.link.as_deref() == Some(n)));
    let lines = fresh(cues(own).iter().map(|q| q.id.clone()).collect(), &|n| cues(tl).iter().any(|q| q.id == n));
    let mixes = fresh(own.transitions.iter().map(|t| t.id.clone()).collect(), &|n| tl.transitions.iter().any(|t| t.id == n));
    let moments = fresh(inner.moments.iter().map(|m| m.id.clone()).collect(), &|n| film.moments.iter().any(|m| m.id == n));
    let to = |new: &HashMap<String, String>, id: &mut String| new.get(id).into_iter().for_each(|n| id.clone_from(n));

    meant(inner, |_, of_layer, id| to(if of_layer { &layers } else { &clips }, id));
    ties(inner, |_, t| to(&moments, &mut t.moment));
    for m in &mut inner.moments {
        to(&moments, &mut m.id);
        m.follows.iter_mut().for_each(|f| to(&clips, carrier(f)));
    }
    for l in &mut inner.layers {
        match l {
            Layer::Title(t) => to(&layers, &mut t.id),
            Layer::Text(t) => to(&layers, &mut t.id),
            Layer::Vector(v) => to(&layers, &mut v.id),
            Layer::Scene(s) => to(&layers, &mut s.id),
        }
        l.staging_mut().into_iter().for_each(|s| s.group = grouped(&s.group));
    }
    inner.layer_groups.iter_mut().for_each(|g: &mut LayerGroup| g.group = format!("{name}/{}", g.group));
    let own = inner.timeline.as_mut().expect("it has one");
    for c in &mut own.clips {
        to(&clips, &mut c.id);
        c.link.iter_mut().for_each(|l| to(&links, l));
        c.group = grouped(&c.group);
    }
    for t in &mut own.transitions {
        to(&mixes, &mut t.id);
        to(&clips, &mut t.from);
        to(&clips, &mut t.to);
    }
    for q in own.captions.iter_mut().flat_map(|c| &mut c.cues) {
        to(&lines, &mut q.id);
        q.group = grouped(&q.group);
    }
    Ok(name)
}

/// A graph is known by the ends of its layers' ids, so `g-curve-2` would be none any more: where one of its names is
/// taken, all of its layers are called after another graph, `g-2-curve` and so on.
fn graphs_named(inner: &[Layer], film: &[Layer], new: &mut HashMap<String, String>) {
    for l in inner {
        let Layer::Vector(v) = l else { continue };
        let Some(name) = v.id.strip_suffix("-curve").filter(|n| !n.is_empty() && !v.svg.is_empty()) else { continue };
        let parts: Vec<&str> = inner.iter().map(Layer::id).filter(|id| crate::plot::own(id, name, &[])).collect();
        if !parts.iter().any(|id| new.contains_key(*id)) {
            continue;
        }
        // No longer than set_plot takes a name.
        let short: String = name.chars().take(34).collect();
        let used = |id: &str| inner.iter().chain(film).any(|l| l.id() == id) || new.values().any(|n| n == id);
        let to = |n: u32| -> Vec<String> { parts.iter().map(|id| format!("{short}-{n}{}", &id[name.len()..])).collect() };
        let names = (2..).map(to).find(|ids| !ids.iter().any(|id| used(id))).expect("one is free");
        new.extend(parts.into_iter().map(str::to_string).zip(names));
    }
}

/// Give its video tracks and layers their place in the film: where the scene was, over and under the same.
fn seat(inner: &mut State, out: &mut State, v: &Clip, until: Time) -> Result<()> {
    let top = v.track;
    let most = own_tracks(inner, Stream::Video).last().map_or(1, |t| t + 1);
    let span = (v.start, until);
    let film_ends = timeline::duration(out)?.max(until);
    let tl = timeline::of(out)?;
    let free = |t: u32| !tl.clips.iter().any(|c| (c.stream, c.track) == (Stream::Video, t) && footage::end(c).is_ok_and(|e| both((c.start, e), span).is_some())) && !tl.video_tracks.iter().any(|v| v.track == t && (v.hidden || v.locked));
    let mut between = false;
    for l in &out.layers {
        let (start, end) = groups::times(l)?;
        between |= (top + 1..top + most).contains(&below(l)) && both((start, end.unwrap_or(film_ends.max(start))), span).is_some();
    }
    // Where there is no room over its track, what lies above goes up.
    if between || (top + 1..top + most).any(|t| !free(t)) {
        let up = |t: &mut u32| if *t > top { *t += most - 1 };
        let tl = out.timeline.as_mut().expect("it has one");
        tl.clips.iter_mut().filter(|c| c.stream == Stream::Video).for_each(|c| up(&mut c.track));
        tl.video_tracks.iter_mut().for_each(|t| up(&mut t.track));
        out.layers.iter_mut().filter_map(Layer::staging_mut).filter_map(|s| s.below_track.as_mut()).for_each(up);
    }
    // Captions of the film lie over everything, and in a scene under what is over that.
    let state: &State = out;
    let over: Vec<Seen> = seen(state, film_ends)?.into_iter().filter(|s| !matches!(s.what, What::Cue(_)) && s.order.0 > top).collect();
    for q in cues(timeline::of(inner)?) {
        if let Some(x) = over.iter().find(|x| both((x.start, x.end), (q.start, q.end)).is_some()) {
            return Err(invalid(format!("{} is drawn over the scene and its caption {:?}, and captions of the film lie over everything. Take one of them away first, or make the caption a text", x.name, q.id)));
        }
    }
    let covered = over.iter().any(|x| matches!(x.what, What::Clip(_)) || x.order.0 != TOP);
    if top + most > MAX_TRACK {
        return Err(Error::new(Code::InvalidOp, format!("the film would need more than {} video tracks", MAX_TRACK + 1)));
    }
    for s in inner.layers.iter_mut().filter_map(Layer::staging_mut) {
        s.below_track = match s.below_track {
            Some(t) if t < most => Some(t + top),
            _ => covered.then_some(top + most),
        };
    }
    let own = inner.timeline.as_mut().expect("it has one");
    own.clips.iter_mut().filter(|c| c.stream == Stream::Video).for_each(|c| c.track += top);
    own.video_tracks.clear();
    Ok(())
}

/// Give its sound tracks of the film that are set as its own, with the level of the clip that played it.
fn tune(inner: &mut State, out: &mut State, plays: Option<&Clip>, id: &str) -> Result<()> {
    let tl = out.timeline.as_mut().expect("it has one");
    let on = plays.map(|c| audio_track(tl, c.track));
    if on.as_ref().is_some_and(|t| t.duck.is_some() || t.locked) {
        return Err(invalid(format!("audio track {} is locked, or turned down under other sound, and with it the sound of sequence {id:?}. Take that off first, with remove_duck or set_track, or move clip {:?} to another track", on.expect("just asked").track, plays.expect("it is on it").id)));
    }
    // Nobody hears it when no clip plays it.
    let muted = on.as_ref().is_none_or(|t| t.muted);
    let level = on.as_ref().map_or(0.0, |t| t.gain_db) + plays.map_or(0.0, |c| c.gain_db);
    let own = inner.timeline.as_mut().expect("it has one");
    let mut given: HashMap<u32, u32> = HashMap::new();
    for n in own.clips.iter().filter(|c| c.stream == Stream::Audio).map(|c| c.track).collect::<BTreeSet<_>>() {
        let was = audio_track(own, n);
        if was.locked {
            return Err(invalid(format!("audio track {n} of sequence {id:?} is locked. Unlock it first with set_track, in the scene")));
        }
        let set = AudioTrack { muted: was.muted || muted, solo: false, gain_db: crate::state::valid_level(was.gain_db + level)?, ..was };
        let alike = |t: u32| audio_track(tl, t) == AudioTrack { track: t, ..set.clone() };
        let ours: Vec<(Time, Time)> = own.clips.iter().filter(|c| (c.stream, c.track) == (Stream::Audio, n)).map(|c| Ok((c.start, footage::end(c)?))).collect::<Result<_>>()?;
        let used = |t: u32| tl.clips.iter().filter(move |c| (c.stream, c.track) == (Stream::Audio, t));
        let room = |t: u32| !used(t).any(|c| footage::end(c).is_ok_and(|e| ours.iter().any(|o| both((c.start, e), *o).is_some())));
        let open = |t: &u32| !given.values().any(|g| g == t);
        let same = std::iter::once(n).chain(0..=MAX_TRACK).filter(open).find(|t| alike(*t) && room(*t));
        let unused = |t: &u32| used(*t).next().is_none() && !tl.audio_tracks.iter().any(|a| a.track == *t);
        let to = same.or_else(|| (0..=MAX_TRACK).filter(open).find(unused)).ok_or_else(|| invalid("the film has no audio track left for the sound of the scene"))?;
        given.insert(n, to);
        put_audio_track(tl, AudioTrack { track: to, ..set });
    }
    own.clips.iter_mut().filter(|c| c.stream == Stream::Audio).for_each(|c| c.track = given[&c.track]);
    own.audio_tracks.clear();
    Ok(())
}
