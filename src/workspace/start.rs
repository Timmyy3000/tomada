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

/// A hidden layer or a turned-off thing says so; what is as usual is not said.
fn tidy(mut v: Value) -> Value {
    if let Some(o) = v.as_object_mut() {
        o.retain(|_, v| !v.is_null() && *v != json!(false));
    }
    v
}

impl Workspace {
    pub(super) fn status_to_start(&mut self, project: &str, revision: Option<i64>) -> Result<Value> {
        let mut out = self.status_summary(project, revision)?;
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
                tidy(json!({ "id": c.id, "stream": c.stream, "track": c.track, "start": c.start, "duration": c.duration, "source_in": c.source_in, "file": file(&c.media) }))
            }));
            if let Some(track) = tl.captions.as_ref().filter(|t| !t.cues.is_empty()) {
                out["counts"]["cues"] = json!(track.cues.len());
            }
        }
        put(&mut out, "layers", listed(&state.layers, |l| {
            let text = match l {
                Layer::Title(t) => Some(&t.text),
                Layer::Text(t) => Some(&t.text),
                Layer::Vector(_) => None,
            };
            let svg = if let Layer::Vector(v) = l { assets.iter().find(|a| a.hash == v.svg).map(|a| a.name.clone()) } else { None };
            let time = l.time();
            tidy(json!({
                "id": l.id(), "kind": l.kind(), "text": text.map(|t| t.chars().take(WORDS).collect::<String>()), "svg": svg,
                "start": time.map(|t| t.0), "duration": time.map(|t| t.1), "group": groups::of(l), "hidden": order::hidden(state, l),
            }))
        }));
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
        let effects = self.effect_list(Some(project))?.effects;
        let usable = effects.iter().filter(|e| e.problem.is_none());
        out["effects"] = usable.map(|e| tidy(json!({ "name": e.name, "use_when": e.use_when, "transition": e.kind == Some(crate::effects::file::Kind::Transition), "file": e.path, "not_allowed": e.allowed == Some(false) }))).collect();
        out["hint"] = json!("Edit with expected_revision = head_revision. assets has the hashes edits take; a bundled font needs asset_import first. detail=full has every setting, effect_list every effect's params.");
        Ok(out)
    }
}
