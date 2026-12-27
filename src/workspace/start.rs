//! What an agent needs to know of a project before its first edit, in one
//! short reply: what is in it and when, and what there is to use, by name.

use serde_json::{json, Value};

use super::Workspace;
use crate::contract::*;
use crate::{groups, order, timeline};

/// Most clips, layers, files and assets each that are listed. The rest is counted.
const MOST: usize = 40;
/// Most characters of a text that are given.
const WORDS: usize = 80;

fn listed<T>(all: &[T], out: impl Fn(&T) -> Value) -> (Vec<Value>, usize) {
    (all.iter().take(MOST).map(out).collect(), all.len().saturating_sub(MOST))
}

/// The beginning of what an effect says it is for, to the end of a word.
fn short(text: &str) -> String {
    if text.chars().count() <= WORDS {
        return text.to_string();
    }
    let cut: String = text.chars().take(WORDS).collect();
    format!("{} …", cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head).trim_end_matches([',', ':', '.']))
}

/// A hidden layer or a turned-off thing says so; what is as usual is not said.
fn tidy(mut v: Value) -> Value {
    if let Some(o) = v.as_object_mut() {
        o.retain(|_, v| !v.is_null() && *v != json!(false));
    }
    v
}

impl Workspace {
    pub(super) fn status_to_start(&mut self, project: &str, branch: Option<&str>, revision: Option<i64>) -> Result<Value> {
        let mut out = self.status_summary(project, branch, revision)?;
        let revision = out["revision"].as_i64();
        let status = self.project_status(project, revision)?;
        let (state, media, assets) = (&status.state, &status.media, &status.assets);
        let file = |hash: &str| media.iter().find(|m| m.hash == hash).map(|m| m.name.clone());
        let mut more = serde_json::Map::new();
        let mut put = |out: &mut Value, name: &str, (list, left): (Vec<Value>, usize)| {
            out[name] = json!(list);
            if left > 0 {
                more.insert(name.into(), json!(left));
            }
        };

        if let Some(tl) = &state.timeline {
            out["timeline"]["duration"] = json!(timeline::duration(state)?);
            out["timeline"]["frames"] = json!(timeline::frames(state)?);
            let mut clips: Vec<&Clip> = tl.clips.iter().collect();
            clips.sort_by(|a, b| (a.start, a.stream == Stream::Audio, a.track).cmp(&(b.start, b.stream == Stream::Audio, b.track)));
            put(&mut out, "clips", listed(&clips, |c| {
                let with: Vec<&String> = tl.clips.iter().filter(|o| c.link.is_some() && o.link == c.link && o.id != c.id).map(|o| &o.id).collect();
                let linked = (!with.is_empty()).then_some(with);
                tidy(json!({ "id": c.id, "stream": c.stream, "track": c.track, "start": c.start, "duration": c.duration, "source_in": c.source_in, "speed": if c.ramped() { Some(c.opens()).filter(|s| *s != Time::int(1)) } else { c.speed }, "ramps": c.ramps_inside().then(|| c.shown_ramps().map(|r| json!({ "at": c.start.plus(r.at).ok(), "duration": r.duration, "to": r.to })).collect::<Vec<_>>()), "file": file(&c.media), "linked": linked, "group": c.group }))
            }));
            if let Some(track) = tl.captions.as_ref().filter(|t| !t.cues.is_empty()) {
                out["counts"]["cues"] = json!(track.cues.len());
            }
        }
        put(&mut out, "layers", listed(&state.layers, |l| {
            let text = match l {
                Layer::Title(t) => Some(&t.text),
                Layer::Text(t) => Some(&t.text),
                Layer::Vector(_) | Layer::Scene(_) => None,
            };
            let svg = if let Layer::Vector(v) = l { assets.iter().find(|a| a.hash == v.svg).map(|a| a.name.clone()) } else { None };
            let time = l.time();
            tidy(json!({
                "id": l.id(), "kind": l.kind(), "text": text.map(|t| t.chars().take(WORDS).collect::<String>()), "svg": svg,
                "start": time.map(|t| t.0), "duration": time.map(|t| t.1), "group": groups::of(l), "hidden": order::hidden(state, l),
            }))
        }));
        if !state.moments.is_empty() {
            put(&mut out, "moments", listed(&state.moments, |m| {
                let follows = m.follows.as_ref().map(|f| match f {
                    Follows::Word { text, clip, edge, .. } => format!("the {} of the word {text:?} in clip {clip:?}", if *edge == Edge::Start { "start" } else { "end" }),
                    Follows::Source { clip, source, .. } => format!("{source} s in the file of clip {clip:?}"),
                    Follows::Cut { clip, edge } => format!("the {} of clip {clip:?}", if *edge == Edge::Start { "start" } else { "end" }),
                });
                tidy(json!({ "id": m.id, "at": m.at, "follows": follows, "hang_on_it": crate::moments::count(state, &m.id), "lost": m.lost }))
            }));
        }
        put(&mut out, "media", listed(media, |m| {
            let video = m.video.as_ref();
            let time = video.map(|v| (v.start, v.end)).or(m.audio.as_ref().map(|a| (a.start, a.end)));
            tidy(json!({
                "name": m.name, "hash": m.hash, "width": video.map(|v| v.width), "height": video.map(|v| v.height),
                "start": time.map(|t| t.0), "end": time.map(|t| t.1), "sound": m.audio.is_some(), "picture": video.is_some_and(|v| v.still.is_some()),
            }))
        }));
        put(&mut out, "assets", listed(assets, |a| json!({ "name": a.name, "kind": a.kind, "hash": a.hash })));
        if !more.is_empty() {
            out["more"] = Value::Object(more);
        }

        out["bundled_fonts"] = json!(["DM Sans", "Noto Sans"].map(|name| format!("{name} 400, 500, 600 or 700")));
        // One of a name, the one a name stands for: the project's newest before Tomada's own before
        // one in the effects folder. Not one that would be refused.
        let mut effects = self.effect_list(Some(project))?.effects;
        effects.sort_by_key(|e| match e.origin {
            Origin::Project => 0,
            Origin::BuiltIn => 1,
            _ => 2,
        });
        let mut named = std::collections::HashSet::new();
        effects.retain(|e| named.insert(e.name.clone()) && e.problem.is_none() && e.allowed != Some(false));
        effects.truncate(MOST);
        let usable = effects.iter();
        out["effects"] = usable.map(|e| tidy(json!({ "name": e.name, "use_when": e.use_when.as_deref().map(short), "transition": e.kind == Some(crate::effects::file::Kind::Transition), "file": e.path }))).collect();
        out["hint"] = json!("Edit with expected_revision = head_revision. assets has the hashes edits take; add_text takes a font by name, bundled ones too. detail=full has every setting, effect_list every effect's params.");
        Ok(out)
    }
}
