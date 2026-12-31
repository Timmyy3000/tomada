//! A whole timeline that somebody else made, held to what an edit is held to.
//!
//! The history of a file says how it came to be, and its hashes only that it is as somebody wrote it.
//! A project that is opened is taken at its word there. One that is brought into another film is not:
//! each layer, clip and cue has to be one that an edit could make now, with the files that came with it.

use std::collections::BTreeSet;

use super::*;

/// `state` as it may be stored, or the first thing in it that no edit could have made.
pub(crate) fn anew(state: &State, check: &dyn AssetCheck) -> Result<State> {
    let from = crate::timeline::of(state)?;
    let empty = State { name: None, canvas: state.canvas, background: None, layers: Vec::new(), timeline: Some(Timeline { frame_rate: from.frame_rate, audio_rate: from.audio_rate, clips: Vec::new(), audio_tracks: Vec::new(), video_tracks: Vec::new(), master_gain_db: 0.0, target_duration: None, transitions: Vec::new(), captions: None, around: Vec::new(), began: Vec::new(), placed: Vec::new(), scenes: Vec::new(), lasts: None }), layer_groups: Vec::new(), moments: Vec::new(), sequences: Vec::new() };
    let mut out = empty.clone();
    for m in &state.moments {
        crate::moments::apply(&mut out, &crate::moments::put(m.clone()))?;
    }
    if out.moments != state.moments {
        return Err(invalid("its moments have to be in order, each id once"));
    }
    let known: BTreeSet<&str> = state.moments.iter().map(|m| m.id.as_str()).collect();
    let tied = |what: &str, tie: Option<&crate::moments::Tie>| match tie {
        Some(t) if !known.contains(t.moment.as_str()) => Err(invalid(format!("{what} hangs on the moment {:?}, and there is none", t.moment))),
        _ => Ok(()),
    };
    // An edit stores how large it is there, so that it stays so.
    let holds = |what: &str, point: Option<&staging::ScenePoint>| match point {
        Some(p) if p.unit.is_none() => Err(invalid(format!("{what} holds on to a point of {:?} without the unit that says how large it is there", p.scene))),
        Some(p) => crate::hold::valid(p).map_err(|e| of(what, e)),
        None => Ok(()),
    };
    let keys = |what: &str, lanes: &[Keyframes]| {
        lanes.iter().flat_map(|l| &l.keys).try_for_each(|k| valid_key_time(k.at).and_then(|()| tied(what, k.on.as_ref())))
    };

    for layer in &state.layers {
        let what = format!("layer {:?}", layer.id());
        let layer = one_layer(&out, layer, check).map_err(|e| of(&what, e))?;
        if let Some(s) = layer.staging() {
            tied(&what, s.start_on.as_ref())?;
            tied(&what, s.end_on.as_ref())?;
            keys(&what, &s.keyframes)?;
            holds(&what, crate::hold::of_layer(&layer))?;
            stored::checked(&s.effects, &s.keyframes, check).map_err(|e| of(&what, e))?;
        }
        if let Layer::Vector(Vector { figure: Some(f), .. }) = &layer {
            f.lanes().try_for_each(|(_, lane)| keys(&what, std::slice::from_ref(lane)))?;
        }
        out.layers.push(layer);
    }
    groups::anew(&mut out, &state.layer_groups, check)?;
    for g in &out.layer_groups {
        let what = format!("group {:?}", g.group);
        keys(&what, &g.keyframes)?;
        holds(&what, crate::hold::of_group(g))?;
    }

    let tl = timeline(&mut out)?;
    let mut ids = BTreeSet::new();
    for c in &from.clips {
        let what = format!("clip {:?}", c.id);
        if !valid_id(&c.id) || !ids.insert(&c.id) {
            return Err(invalid(format!("{what}: a clip's id is 1 to 64 characters of a-z, A-Z, 0-9, '-' or '_', and no other clip has it")));
        }
        if c.link.as_ref().is_some_and(|l| !valid_id(l)) {
            return Err(invalid(format!("{what} has a link that is no name")));
        }
        if c.sequence().is_some() {
            return Err(invalid(format!("{what} shows a scene, and a scene can't hold another scene")));
        }
        crate::shutter::valid(c.shutter).map_err(|e| of(&what, e))?;
        tied(&what, c.sound.as_ref().and_then(|s| s.start_on.as_ref()))?;
        keys(&what, &c.keyframes)?;
        let whole = whole_clip(tl, c, Some(check)).map_err(|e| of(&what, e))?;
        place_clip(tl, whole).map_err(|e| of(&what, e))?;
    }
    for t in &from.audio_tracks {
        if t.track > MAX_TRACK || tl.audio_tracks.last().is_some_and(|last| last.track >= t.track) {
            return Err(invalid(format!("audio tracks are in order, each once, 0 to {MAX_TRACK}")));
        }
        // Solo is for listening and no part of a film; an old Tomada stored it.
        tl.audio_tracks.push(AudioTrack { gain_db: valid_level(t.gain_db)?, solo: false, duck: t.duck.clone().map(valid_duck).transpose()?, ..t.clone() });
    }
    for t in &from.video_tracks {
        if t.track > MAX_TRACK || tl.video_tracks.last().is_some_and(|last| last.track >= t.track) {
            return Err(invalid(format!("video tracks are in order, each once, 0 to {MAX_TRACK}")));
        }
        tl.video_tracks.push(t.clone());
    }
    for t in &from.transitions {
        let (transition, hash, params) = stored::transition(t.transition, t.hash.as_ref(), Some(&t.params), Some(check)).map_err(|e| of(&format!("transition {:?}", t.id), e))?;
        tl.transitions.push(Transition { transition, hash, params, ..t.clone() });
    }
    sort_transitions(tl);
    valid_transitions(tl)?;
    if let Some(captions) = &from.captions {
        let mut captions = captions.clone();
        crate::captions::valid(&mut captions, valid_id, |_| true)?;
        captions.cues.iter().filter(|q| !q.words.is_empty()).try_for_each(crate::spoken::given)?;
        crate::captions::check_glyphs(&captions, |_| true, check)?;
        tl.captions = Some(captions);
    }

    // What the engine says of a layer, whatever the file did.
    staging::count_keys(&mut out);
    groups::judge_layers(&out, out.layers.iter(), check)?;
    crate::captions::apart(&out)?;
    crate::footage::settled(&out)?;
    crate::whole::judge(&empty, &out)?;
    stored::followed(&out)?;
    crate::hold::settled(&out)?;
    Ok(out)
}

/// What is wrong, with the thing it is about, unless it says that already.
fn of(what: &str, e: Error) -> Error {
    if e.message.contains(what) { e } else { Error::new(e.code, format!("{what}: {}", e.message)) }
}

fn one_layer(before: &State, layer: &Layer, check: &dyn AssetCheck) -> Result<Layer> {
    new_layer_id(before, &Some(layer.id().to_string()), "", 0, 0, &None)?;
    let mut layer = layer.clone();
    match &mut layer {
        Layer::Title(t) => validate_title(t, Some(check))?,
        Layer::Text(t) => {
            validate_motion(before, &t.motion, LayerKind::Text)?;
            validate_text(t, Some(check))?;
        }
        Layer::Vector(v) => {
            validate_motion(before, &v.motion, LayerKind::Vector)?;
            validate_vector(v, Some(check))?;
        }
        // A word that lacks a letter was made before that was refused: it is drawn as it was, as in a project of its own.
        Layer::Scene(s) => s.scene = checked_scene(before, s.scene.clone(), &s.scene, Some(check))?,
    }
    staging::check(&layer)?;
    Ok(layer)
}
