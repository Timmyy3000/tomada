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

/// Most entries that say what a 3D scene is made of.
const PARTS: usize = 20;
/// Most characters of a part's name, which is all that one may have.
const NAME: usize = 40;

/// The parts of a 3D scene by name, and how many more there are. Those called by a word come
/// first; three and more that only a number tells apart are one entry, `r0 … r8 (9)`. A project
/// can come from anybody: of a name that no edit would have taken only the shape is told.
fn parts<'a>(names: impl Iterator<Item = &'a String>) -> (Vec<String>, usize) {
    let told = |name: &str| {
        let safe: String = name.chars().take(NAME).map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') { c } else { '?' }).collect();
        if name.chars().nth(NAME).is_some() { format!("{safe}…") } else { safe }
    };
    let mut rows: std::collections::BTreeMap<(bool, &str), Vec<&str>> = Default::default();
    for name in names {
        let word = name.trim_end_matches(|c: char| c.is_ascii_digit());
        rows.entry((word.len() < name.len(), word)).or_default().push(name);
    }
    let mut entries: Vec<(String, usize)> = Vec::new();
    for ((numbered, _), mut row) in rows {
        // 2 before 10.
        row.sort_by_key(|n| (n.len(), *n));
        match row[..] {
            [first, .., last] if numbered && row.len() > 2 => entries.push((format!("{} … {} ({})", told(first), told(last), row.len()), row.len())),
            _ => entries.extend(row.iter().map(|n| (told(n), 1))),
        }
    }
    let more = entries.iter().skip(PARTS).map(|e| e.1).sum();
    (entries.into_iter().take(PARTS).map(|e| e.0).collect(), more)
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
            let (parts, more_parts) = if let Layer::Scene(s) = l { parts(s.scene.parts.keys()) } else { Default::default() };
            tidy(json!({
                "parts": (!parts.is_empty()).then_some(parts), "more_parts": (more_parts > 0).then_some(more_parts),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn told(names: &[&str]) -> (Vec<String>, usize) {
        let mut names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
        names.sort();
        parts(names.iter())
    }

    #[test]
    fn a_word_is_seen_behind_rows_of_numbers() {
        // Of a real film: `wall` was the last of 28.
        let mut names: Vec<String> = [("c", 11), ("k", 4), ("r", 9), ("s", 2)].iter().flat_map(|(w, n)| (0..*n).map(move |i| format!("{w}{i}"))).collect();
        names.push("wall".into());
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        assert_eq!(told(&names), (["wall", "c0 … c10 (11)", "k0 … k3 (4)", "r0 … r8 (9)", "s0", "s1"].map(String::from).to_vec(), 0));
        assert_eq!(told(&["7", "8", "9", "cup-2"]).0, ["7 … 9 (3)", "cup-2"]);
    }

    #[test]
    fn many_are_counted() {
        let names: Vec<String> = (0..30u8).map(|i| format!("part-{}", (b'a' + i % 26) as char).repeat(1 + i as usize / 26)).chain((0..5).map(|i| format!("z{i}"))).collect();
        let (shown, more) = told(&names.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!((shown.len(), more), (20, 15), "a row counts as all that are in it");
    }

    #[test]
    fn a_name_that_no_edit_takes_is_not_passed_on() {
        let long = "x".repeat(500);
        let (shown, _) = told(&["a\n\u{1b}[31mb", "\u{202e}wall", "say \"yes\": é", &long]);
        assert_eq!(shown.len(), 4);
        assert!(shown.iter().all(|n| n.chars().count() <= NAME + 1 && n.chars().all(|c| c.is_ascii_alphanumeric() || "-_?…".contains(c))), "{shown:?}");
    }
}
