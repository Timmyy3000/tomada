//! Export transpilers. Each reads one pinned revision and reports what the
//! target file keeps. The first is a cuts-only OpenTimelineIO timeline.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::contract::*;
use crate::timeline::{self, Library};

/// More hidden layers than this are reported by their number alone.
const MAX_HIDDEN_NOTES: usize = 12;

fn rational_time(value: f64, rate: f64) -> Value {
    json!({ "OTIO_SCHEMA": "RationalTime.1", "rate": rate, "value": value })
}

fn range(start: f64, duration: f64, rate: f64) -> Value {
    json!({ "OTIO_SCHEMA": "TimeRange.1", "start_time": rational_time(start, rate), "duration": rational_time(duration, rate) })
}

fn item(schema: &str, name: &str, source_range: Value, metadata: Value) -> Value {
    json!({ "OTIO_SCHEMA": schema, "name": name, "metadata": metadata, "source_range": source_range, "effects": [], "markers": [] })
}

/// Whether a clip is on a hidden video track, and so not in the file.
pub fn left_out(tl: &Timeline, c: &Clip) -> bool {
    c.stream == Stream::Video && tl.video_tracks.iter().any(|t| t.track == c.track && t.hidden)
}

/// A cuts-only OpenTimelineIO timeline: one track per video and audio track,
/// clips and gaps on the timeline's frame grid, media linked by URL. Every
/// boundary is the frame the engine itself cuts on. `url` maps a media record
/// to the link written into the file.
pub fn otio(name: &str, state: &State, library: &Library, url: &dyn Fn(&MediaInfo) -> String) -> Result<(Value, ExportReport)> {
    let tl = timeline::of(state)?;
    let fps = tl.frame_rate;
    let rate = fps.as_f64();
    let mut report = ExportReport::default();
    let note = |list: &mut Vec<ExportNote>, item: &str, text: String| list.push(ExportNote { item: item.to_string(), note: text });

    let mut tracks: BTreeMap<(Stream, u32), Vec<&Clip>> = BTreeMap::new();
    // The clips the file has. Of the others the report says only that their track is hidden.
    let written: Vec<&Clip> = tl.clips.iter().filter(|c| !left_out(tl, c)).collect();
    for c in &written {
        tracks.entry((c.stream, c.track)).or_default().push(c);
    }
    for t in tl.video_tracks.iter().filter(|t| t.hidden) {
        note(&mut report.dropped, &format!("video track {}", t.track), "hidden in the project, so its clips are not in the file; show it with set_track to export it".to_string());
    }
    let mut children = Vec::new();
    // What each audio track of the project is called in the exported file.
    let mut audio_labels: BTreeMap<u32, String> = BTreeMap::new();
    for ((stream, track), clips) in &tracks {
        let number = children.iter().filter(|t: &&Value| t["kind"] == if *stream == Stream::Video { "Video" } else { "Audio" }).count() + 1;
        let (kind, label) = if *stream == Stream::Video { ("Video", format!("V{number}")) } else { ("Audio", format!("A{number}")) };
        if *stream == Stream::Audio {
            audio_labels.insert(*track, label.clone());
        }
        let mut items = Vec::new();
        let mut cursor = 0i64;
        for c in clips {
            if let Some(made) = &c.sound {
                note(&mut report.dropped, &c.id, format!("the sound {:?} is made by the engine and has no file, so its place is empty; render_audio with tracks writes it as one", made.name));
                continue;
            }
            let media = library.get(&c.media).ok_or_else(|| Error::new(Code::NotFound, format!("clip {:?} uses media {} which is not imported in this project", c.id, c.media)))?;
            // The frames this clip owns, as the engine renders them: start <= k / fps < end.
            let first = c.start.times(fps)?.ceil();
            let end = c.start.plus(c.duration)?.times(fps)?.ceil();
            if end <= first {
                note(&mut report.dropped, &c.id, format!("covers no whole frame at {fps} fps, so it is not in the exported timeline"));
                continue;
            }
            if first > cursor {
                items.push(item("Gap.1", "", range(0.0, (first - cursor) as f64, rate), json!({})));
            }
            // Source position of the clip's first frame, expressed at the timeline rate.
            // Every place in a picture is the same one. Its clock is in the metadata alone.
            let source_in = if c.still { Time::ZERO } else { c.source_in };
            let into = Time::int(first).over(fps)?.minus(c.start)?;
            let source = if c.still { into } else if c.backwards() { timeline::source_range(tl, c)?.0 } else { c.source_at(into)? }.times(fps)?;
            let exact = c.start.times(fps)?.is_integer() && c.duration.times(fps)?.is_integer() && source.is_integer();
            let still = media.info.video.as_ref().is_some_and(|v| v.still.is_some());
            let available = match (&media.info.video, &media.info.audio) {
                _ if still => Value::Null,
                (Some(v), _) if v.frame_rate.is_positive() => {
                    let r = v.frame_rate;
                    range(v.start.times(r)?.as_f64(), v.end.minus(v.start)?.times(r)?.as_f64(), r.as_f64())
                }
                (_, Some(a)) => range(a.start.as_f64() * a.sample_rate as f64, a.samples as f64, a.sample_rate as f64),
                _ => Value::Null,
            };
            let mut clip = item(
                "Clip.1",
                &c.id,
                range(source.as_f64(), (end - first) as f64, rate),
                json!({ "tomada": { "id": c.id, "media_sha256": c.media, "start": c.start, "source_in": c.source_in, "duration": c.duration } }),
            );
            if c.holds() {
                clip["effects"] = json!([{ "OTIO_SCHEMA": "FreezeFrame.1", "name": "", "effect_name": "FreezeFrame", "time_scalar": 0.0, "metadata": {} }]);
            }
            // One that changes is written with what comes to the same part of its source: the speed it has on average.
            let even = match c.ramped() {
                true => Some(c.source_at(c.duration)?.minus(c.source_in)?.over(c.duration)?).filter(|s| c.ramps_inside() || *s != Time::int(1)),
                false => c.speed,
            };
            if let Some(speed) = even.filter(|_| !c.holds()) {
                clip["effects"] = json!([{ "OTIO_SCHEMA": "LinearTimeWarp.1", "name": "", "effect_name": "LinearTimeWarp", "time_scalar": speed.as_f64(), "metadata": {} }]);
            }
            clip["media_reference"] = json!({ "OTIO_SCHEMA": "ExternalReference.1", "name": media.info.name, "metadata": {}, "available_range": available, "target_url": url(&media.info) });
            items.push(clip);
            cursor = end;

            // How it goes through its source, which is said of every such clip.
            let (goes, written) = match even {
                Some(speed) if c.ramps_inside() => (format!(", with {} speed ramps", c.shown_ramps().count()), format!("; its speed ramps are not in the file, which has the average speed instead, {:.3}, as a time warp, and not every editor reads that", speed.as_f64())),
                Some(_) if c.holds() => (", held".into(), "; it is written as a freeze frame, which not every editor reads".into()),
                Some(speed) => (format!(", at speed {speed}"), "; the speed is written as a time warp, which not every editor reads".into()),
                None => (String::new(), String::new()),
            };
            let place = format!("{label} frames {first} .. {end}, source from {source_in} s{goes}");
            let mixed = *stream == Stream::Video && media.info.video.as_ref().is_some_and(|v| v.frame_rate != fps && v.still.is_none());
            if !exact {
                note(&mut report.approximated, &c.id, format!("{place}; its exact times fall between timeline frames, so the cut is written on the frames the engine renders and the exact values are kept in metadata.tomada{written}"));
            } else if even.is_some() {
                note(&mut report.approximated, &c.id, format!("{place}; cut points are exact{written}"));
            } else if still {
                note(&mut report.approximated, &c.id, format!("{label} frames {first} .. {end}, a picture that holds still; cut points are exact, and the receiving editor chooses how it holds a picture"));
            } else if mixed {
                let native = media.info.video.as_ref().map(|v| v.frame_rate).unwrap_or(Time::ZERO);
                note(&mut report.approximated, &c.id, format!("{place}; cut points are exact, but the media is {native} fps on a {fps} fps timeline and the receiving editor chooses which source frame fills each timeline frame"));
            } else {
                note(&mut report.survived, &c.id, format!("{place}; exact"));
            }
            // A clip framed fit or fill is not stretched; its framing has a note of its own.
            if let Some(v) = media.info.video.as_ref().filter(|v| *stream == Stream::Video && c.framing.is_none() && (v.width, v.height) != (state.canvas.width, state.canvas.height)) {
                note(&mut report.dropped, &c.id, format!("the engine stretches this {}x{} picture to the {}x{} canvas; the exported clip carries no scaling", v.width, v.height, state.canvas.width, state.canvas.height));
            }
        }
        let mut track = item("Track.1", &label, Value::Null, json!({}));
        track["kind"] = json!(kind);
        track["children"] = json!(items);
        children.push(track);
    }
    if children.is_empty() {
        return Err(Error::new(Code::InvalidRequest, "the timeline has no clips to export"));
    }
    for c in written.iter().filter(|c| !c.gains.is_empty()) {
        let count = c.gains.len();
        note(&mut report.dropped, &c.id, format!("{count} level change{} on this clip {} not part of a cuts-only export; the clip plays at its source level in the receiving editor", if count == 1 { "" } else { "s" }, if count == 1 { "is" } else { "are" }));
    }
    for c in written.iter().filter(|c| c.gain_db != 0.0) {
        note(&mut report.dropped, &c.id, format!("the level of this clip ({} dB) is not part of a cuts-only export; the clip plays at its source level in the receiving editor", c.gain_db));
    }
    for c in written.iter().filter(|c| c.transform.is_some()) {
        note(&mut report.dropped, &c.id, "the transform of this clip (its position, scale, rotation and opacity) is not part of a cuts-only export; the receiving editor places the clip its own way".to_string());
    }
    for c in written.iter().filter(|c| c.shutter.is_some()) {
        note(&mut report.dropped, &c.id, "the motion blur of this clip is not part of a cuts-only export".to_string());
    }
    for c in written.iter().filter(|c| c.framing.is_some()) {
        note(&mut report.dropped, &c.id, "the framing of this clip (fit or fill) is not part of a cuts-only export; the receiving editor sizes the picture its own way".to_string());
    }
    for c in written.iter().filter(|c| !c.effects.is_empty()) {
        let names: Vec<String> = c.effects.iter().map(|e| format!("{} {:?}{}", serde_json::to_value(e.effect).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default(), e.id, if e.bypass { " (bypassed)" } else { "" })).collect();
        note(&mut report.dropped, &c.id, format!("the effects of this clip ({}) are not part of a cuts-only export; the receiving editor {} without them", names.join(", "), if c.stream == Stream::Audio { "plays the sound" } else { "shows the picture" }));
    }
    for c in written.iter().filter(|c| c.stream == Stream::Audio && !c.keyframes.is_empty()) {
        note(&mut report.dropped, &c.id, "the level keys of this clip are not part of a cuts-only export; the clip plays at its source level in the receiving editor".to_string());
    }
    for c in written.iter().filter(|c| c.stream == Stream::Video && !c.keyframes.is_empty()) {
        let lanes: Vec<String> = c.keyframes.iter().map(|l| match &l.effect {
            Some(id) => format!("{id:?} {}", l.param.as_ref().map_or("", |p| p.as_str())),
            None if l.property == Animated::Mask => "mask".to_string(),
            None => serde_json::to_value(l.property).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default(),
        }).collect();
        note(&mut report.dropped, &c.id, format!("the keyframes of this clip ({}) are not part of a cuts-only export; the receiving editor shows the clip without the animation", lanes.join(", ")));
    }
    for c in written.iter().filter(|c| c.mask.is_some()) {
        note(&mut report.dropped, &c.id, "the mask of this clip is not part of a cuts-only export; the receiving editor shows its whole picture".to_string());
    }
    for c in written.iter().filter(|c| !(c.fade_in.is_zero() && c.fade_out.is_zero())) {
        note(&mut report.dropped, &c.id, "the fades of this clip are not part of a cuts-only export; it starts and ends at full level in the receiving editor".to_string());
    }
    for t in tl.transitions.iter().filter(|t| written.iter().any(|c| c.id == t.from)) {
        note(&mut report.dropped, &t.id, format!("the dissolve from \"{}\" to \"{}\" is not part of a cuts-only export; the receiving editor cuts straight between them", t.from, t.to));
    }
    if let Some(c) = tl.captions.as_ref().filter(|c| !c.cues.is_empty()) {
        note(&mut report.dropped, "captions", format!("the {} caption cue{} {} not part of a cuts-only export; write them with captions_export as .srt or .vtt", c.cues.len(), if c.cues.len() == 1 { "" } else { "s" }, if c.cues.len() == 1 { "is" } else { "are" }));
    }
    if tl.master_gain_db != 0.0 {
        note(&mut report.dropped, "master level", format!("the master level of the mix ({} dB) is not part of a cuts-only export; the receiving editor mixes at its own level", tl.master_gain_db));
    }
    for t in timeline::tracks(tl).iter().filter(|t| t.muted || t.solo || t.role != Role::Audio || t.gain_db != 0.0 || t.duck.is_some()) {
        let mut set = Vec::new();
        if t.role != Role::Audio {
            set.push("its role");
        }
        if t.muted {
            set.push("mute");
        }
        let level = format!("its level ({} dB)", t.gain_db);
        if t.gain_db != 0.0 {
            set.push(&level);
        }
        if t.solo {
            set.push("a solo an older Tomada stored");
        }
        if t.duck.is_some() {
            set.push("its duck");
        }
        // A track with a setting and no clips is not in the file and has no name there.
        let item = match audio_labels.get(&t.track) {
            Some(label) => format!("audio track {} ({label})", t.track),
            None => format!("audio track {}", t.track),
        };
        note(&mut report.dropped, &item, format!("{} {} not part of a cuts-only export; every exported track plays", set.join(" and "), if set.len() == 1 { "is" } else { "are" }));
    }
    // What a group does to its clips is said once for all of them.
    for g in state.layer_groups.iter().filter(|g| !g.hidden && written.iter().any(|c| c.group.as_deref().is_some_and(|p| crate::groups::within(p, &g.group)))) {
        let mut does = Vec::new();
        if !g.keyframes.is_empty() {
            does.push("its keyframes".to_string());
        }
        if !g.effects.is_empty() {
            does.push(format!("its effects ({})", g.effects.iter().map(|e| format!("{:?}", e.id)).collect::<Vec<_>>().join(", ")));
        }
        if g.shutter.is_some() {
            does.push("its motion blur".to_string());
        }
        if !does.is_empty() {
            note(&mut report.dropped, &format!("group {}", g.group), format!("{} are not part of a cuts-only export; the receiving editor shows the clips of the group without them", does.join(" and ")));
        }
    }
    // A hidden group is one note, whatever is in it.
    for g in state.layer_groups.iter().filter(|g| g.hidden) {
        note(&mut report.dropped, &format!("group {}", g.group), "hidden in the project, so what is in it is not in the file".to_string());
    }
    let hidden: Vec<&Layer> = state.layers.iter().filter(|l| l.staging().is_some_and(|s| s.hidden)).collect();
    if hidden.len() > MAX_HIDDEN_NOTES {
        note(&mut report.dropped, "hidden layers", format!("{} layers are hidden in the project and not in the file", hidden.len()));
    } else {
        hidden.iter().for_each(|l| note(&mut report.dropped, l.id(), "hidden in the project, so it is not in the file".to_string()));
    }
    for layer in state.layers.iter().filter(|l| !crate::order::hidden(state, l)) {
        let what = match layer {
            Layer::Title(t) => format!("title {:?}", t.text),
            Layer::Text(t) => format!("text {:?}", t.text),
            Layer::Vector(_) => "the vector layer".to_string(),
            Layer::Scene(_) => "the 3D scene".to_string(),
        };
        let moves = matches!(layer, Layer::Text(t) if t.motion.is_some()) || matches!(layer, Layer::Vector(v) if v.motion.is_some() || v.figure.is_some());
        note(&mut report.dropped, layer.id(), format!("{what}{} is not part of a cuts-only export", if moves { " and its motion" } else { "" }));
    }
    if state.background.is_some() {
        note(&mut report.dropped, "background", "the still background is not part of a cuts-only export".to_string());
    }
    note(&mut report.dropped, "canvas", format!("the {}x{} canvas size is not carried by OpenTimelineIO; set the timeline resolution in the receiving editor", state.canvas.width, state.canvas.height));

    let mut stack = item("Stack.1", "tracks", Value::Null, json!({}));
    stack["children"] = json!(children);
    let doc = json!({
        "OTIO_SCHEMA": "Timeline.1",
        "name": name,
        "metadata": { "tomada": { "contract": CONTRACT_VERSION, "frame_rate": fps, "audio_rate": tl.audio_rate, "canvas": state.canvas } },
        "global_start_time": rational_time(0.0, rate),
        "tracks": stack,
    });
    Ok((doc, report))
}
