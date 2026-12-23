//! MCP over stdio: newline-delimited JSON-RPC 2.0. Tools map one to one onto
//! [`Request`] variants, so the service can do nothing the SDK cannot.

use std::io::{BufRead, Write};

use serde_json::{json, Value};

use crate::contract::{Request, WatchEvent, CONTRACT_VERSION};
use crate::Workspace;

const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

/// What a client is told once, when it connects. Claude Code cuts this at
/// 4,096 characters, so what matters most comes first, and what a tool or an
/// operation says of itself is not said here.
const INSTRUCTIONS: &str = "To cut, trim, join, mix or put anything over video or audio files here, use these tools, not ffmpeg: the edit stays in a .toma project that can be undone and changed by hand, and render_range writes the finished file. \
Only converting a file, or reading its details, needs no project: ffmpeg is fine for that.\n\
Paths are relative to the workspace root. When the person names a file or folder, start with that: app_session is only for the project they have open in the Tomada app, when they name none.\n\
START: project_create, with frame_rate for anything that plays; for a project that exists, project_status with detail=start says what is in it and which fonts and effects there are. \
media_import video, sound and pictures, asset_import fonts and SVGs. Then edit_apply, all ops of a step in one batch: it commits whole or not at all. An op that changes something changes only the fields given. \
Each call names the revision it expects; on stale_revision read project_status and retry. Times are exact seconds, 2 or \"3/2\"; a frame is 1/frame_rate.\n\
LOOK: render_png shows one frame in its reply, render_sheet many at once, and the layers in edit_apply's reply say where things landed. render_range to .mp4 is the finished film. After an edit only changed frames are drawn again.\n\
CUTS: add_clip places picture and sound as separate clips: add both to keep the sound. To take out a middle part, add the parts to keep one after the other, each with its source_in, or split_clip, remove_clip and move_clip. \
add_transition dissolves over a cut, or opens it in blocks (block_wipe). media_silences and media_peaks find pauses and speech; timeline_inspect lists exact frames, samples and warnings.\n\
PICTURE: the video clip on the highest track is on top; set_transform scales, moves, turns or fades it, so the tracks below show (picture in picture). A photo or logo (PNG, JPEG, WebP) is a clip as long as you like: the logo on a higher track, small with set_transform. \
set_mask shows part of a clip by a shape or a matte; matte_make cuts people out and gives the matte.\n\
TEXT: add_text needs a font: with none given, asset_import path \"DM Sans\", kind font. It is one line; change its words with edit_text, and name parts with set_range.\n\
SHAPES: add_vector takes path data with a fill for a bar, panel or circle of your own, or places an imported SVG; update_path changes one path.\n\
MOTION: give a layer start and duration, then set_keyframes for position, scale, rotation or opacity, as for a clip; ease spring or back overshoots and settles. \
set_motion moves letters one by one (stagger), draws strokes (trim) and zooms on a letter (camera).\n\
GROUPS: layers that belong together, such as a card or a line set word by word, get one group (add_text, add_vector or set_layer). What moves together takes its keys once, on the group with set_group, not on every layer: so does a camera over a page.\n\
EFFECTS: add_effect on a clip or layer: blur, colour_adjust (exposure, warmth, contrast, saturation), glow, soft_shadow, or one from effect_list; its numbers take keys. For a new look, effect_read template, then effect_create and effect_test.\n\
SOUND: all tracks are summed. set_clip_gain is for a whole clip, set_gain for part of one, such as a word, set_fade for its ends. For music under a voice, give the voice's track a role with set_track, then set_duck on the music's track. \
At the end, audio_measure gives loudness and render_audio with loudness_target sets it.\n\
CAPTIONS: add_cue and set_caption_style burn them in; captions_export writes .srt or .vtt.\n\
VERSIONS: edit_undo and edit_redo; edit_undo with to goes back to a step of history_list. branch_create tries an alternative beside the original, and render_compare compares two. \
timeline_export hands a cut to another editor.";

/// Every operation in one line: its name and fields, `?` after an optional
/// one. Clients that drop large schemas still learn the operations from the
/// tool's description (Codex compacts any input schema over 5,000 bytes).
fn op_summary(ops: &Value) -> String {
    let variants = ops["items"]["oneOf"].as_array().cloned().unwrap_or_default();
    let line = |v: &Value| {
        let name = v["properties"]["op"]["const"].as_str().unwrap_or("?").to_string();
        let required: Vec<&str> = v["required"].as_array().map(|r| r.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let fields: Vec<String> = v["properties"].as_object().map(|p| p.keys().filter(|k| *k != "op").map(|k| if required.contains(&k.as_str()) { k.clone() } else { format!("{k}?") }).collect()).unwrap_or_default();
        format!("{name}({})", fields.join(","))
    };
    variants.iter().map(line).collect::<Vec<_>>().join("; ")
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": { "type": "object", "properties": properties, "required": required, "additionalProperties": false }
    })
}

pub fn tools() -> Value {
    let project = json!({ "type": "string", "description": "The project's .toma file" });
    let revision = json!({ "type": "integer", "description": "Default: the head" });
    let expected = json!({ "type": "integer", "description": "The head revision this edit was planned against. The edit is refused if the head has moved." });
    let time = |what: &str| json!({ "type": ["string", "integer"], "description": format!("{what}. Seconds, 2 or \"3/2\"") });
    let branch = json!({ "type": "string", "description": "Branch to edit. Default main. Create others with branch_create." });
    let render_branch = json!({ "type": "string", "description": "Render the tip of this branch, read once when the call starts. Not with revision. Default: main's tip." });
    let range_start = time("Start, widened to a whole frame. Default 0");
    let range_end = time("End (exclusive), widened to a whole frame. Default the end");
    let region = json!({ "type": "object", "description": "Part of the canvas to look at, in its pixels", "properties": { "x0": { "type": "integer" }, "y0": { "type": "integer" }, "x1": { "type": "integer" }, "y1": { "type": "integer" } }, "required": ["x0", "y0", "x1", "y1"] });
    let drawn_item = json!({ "type": "object" });
    let clean = json!({ "type": "boolean", "description": "Draw without the frame cache" });
    let tracks = json!({ "type": "array", "items": { "type": "integer", "minimum": 0, "maximum": 63 }, "description": "Mix only the clips on these audio tracks. Default every track." });
    let master = json!({ "type": "number", "minimum": -120, "maximum": 24, "description": "A fixed level for the whole mix, in decibels. Default 0." });
    let sound_clean = json!({ "type": "boolean", "description": "Decode every source for this mix: cached decoded sound is neither read nor written. Default false." });
    let title_fields = json!({
        "text": { "type": "string", "description": "One line, 1 to 512 characters, with no kerning, accents, joining or right-to-left text: use add_text for those" },
        "font": { "type": "string", "description": "hash of an imported font asset" },
        "size_px": { "type": "number", "description": "Font size (em) in canvas pixels" },
        "x": { "type": "number", "description": "Anchor x in canvas pixels from the left" },
        "y": { "type": "number", "description": "Baseline y in canvas pixels from the top" },
        "align": { "enum": ["left", "center", "right"], "description": "Which point of the advance line sits at x. Default left." },
        "color": { "type": "string", "description": "#rrggbb. Default #ffffff." },
        "opacity": { "type": "number", "minimum": 0, "maximum": 1 },
        "tracking_px": { "type": "number", "description": "Extra space between letters" }
    });
    let with = |extra: Value, op: &str, required: &[&str]| {
        let mut p = title_fields.as_object().unwrap().clone();
        p.extend(extra.as_object().unwrap().clone());
        p.insert("op".into(), json!({ "const": op }));
        json!({ "type": "object", "properties": p, "required": required, "additionalProperties": false })
    };
    let text_fields = json!({
        "text": { "type": "string", "description": "One line, 1 to 512 characters, any script and direction. Every character needs a glyph in font or a fallback." },
        "font": { "type": "string", "description": "hash of an imported font asset, tried first for every character" },
        "fallback": { "type": "array", "maxItems": 8, "items": { "type": "string" }, "description": "hashes of more font assets, tried in order for characters font cannot draw, such as Arabic beside a Latin font" },
        "size_px": { "type": "number", "description": "Font size (em) in canvas pixels" },
        "x": { "type": "number", "description": "Anchor x in canvas pixels from the left" },
        "y": { "type": "number", "description": "Baseline y in canvas pixels from the top" },
        "align": { "enum": ["left", "center", "right"], "description": "Which point of the line sits at x, in any direction. Default left" },
        "direction": { "enum": ["auto", "ltr", "rtl"], "description": "Base direction. Default auto: from the first strongly directional character." },
        "color": { "type": "string", "description": "#rrggbb. Default #ffffff." },
        "opacity": { "type": "number", "minimum": 0, "maximum": 1 },
        "tracking_px": { "type": "number", "description": "Extra space between clusters. Any value other than 0 turns optional ligatures off." },
        "ranges": { "type": "array", "maxItems": 64, "description": "Named character ranges. In update_text this replaces every range.",
            "items": { "type": "object", "properties": {
                "id": { "type": "string", "description": "1 to 64 characters of a-z, A-Z, 0-9, '-' or '_'" },
                "start": { "type": "integer", "minimum": 0, "description": "First character, counted in Unicode code points from 0" },
                "end": { "type": "integer", "minimum": 1, "description": "One past the last character" } },
              "required": ["id", "start", "end"], "additionalProperties": false } }
    });
    let with_text = |extra: Value, op: &str, description: &str, required: &[&str]| {
        let mut p = text_fields.as_object().unwrap().clone();
        p.extend(extra.as_object().unwrap().clone());
        p.insert("op".into(), json!({ "const": op }));
        json!({ "type": "object", "description": description, "properties": p, "required": required, "additionalProperties": false })
    };
    let layer_id = |what: &str| json!({ "type": "string", "description": what });
    // A channel is described once, in the motion's description.
    let exact = json!({ "type": ["string", "integer"] });
    // The shape of an ease stays in the schema itself: a client that drops descriptions still sees it.
    let power = json!({ "type": "integer", "minimum": 1, "maximum": 8 });
    let one = |key: &str, value: &Value| json!({ "type": "object", "properties": { key: value }, "required": [key], "additionalProperties": false });
    let ease = json!({ "oneOf": [ { "const": "linear" }, one("in", &power), one("out", &power), one("in_out", &power),
        one("wobble", &json!({ "type": "object", "properties": { "cycles": { "type": "number" } }, "required": ["cycles"], "additionalProperties": false })) ] });
    let channel = |what: &str| json!({
        "type": "object", "description": what,
        "properties": {
            "base": { "type": "number" },
            "tracks": { "type": "array", "maxItems": 16,
                "items": { "type": "object", "properties": {
                    "amount": { "type": "number" }, "start": exact, "duration": exact, "stagger": exact,
                    "ease": ease },
                  "required": ["amount", "start", "duration", "ease"], "additionalProperties": false } } },
        "required": ["base"], "additionalProperties": false });
    // The shape is written out once, for blur, which every layer takes.
    let like_blur = |what: &str| json!({ "type": "object", "description": format!("{what} Shaped as blur is"), "properties": { "base": {}, "tracks": {} }, "required": ["base"], "additionalProperties": false });
    let motion = json!({
        "type": ["object", "null"],
        "description": "How the layer moves. The layer is on screen only for start..start+duration. Text layers take depth, opacity, squash, tracking, projection and camera; vector layers take trim; both take blur. A channel left out keeps its resting value. null removes the motion. \
Every channel is {base, tracks}: base is the value before any track starts, and each track adds amount * ease(progress) over start..start+duration, on the motion's clock (0 is the motion's start), in order, up to 16. stagger (default 0, may be negative) delays a track for each next cluster from the left or each stroked path; tracking and camera scale ignore it. \
ease is \"linear\", {\"in\": n} (starts slowly, progress to the power n), {\"out\": n} (ends slowly), {\"in_out\": n} (both), n from 1 to 8, or {\"wobble\": {\"cycles\": c}} (swings by amount and settles back). Times are exact seconds: an integer or a fraction string such as \"3/2\".",
        "properties": {
            "start": time("Timeline time at which the layer appears and the motion's clock reads 0. Default 0"),
            "duration": time("How long the layer stays (end exclusive). Left out: to the end of the timeline"),
            "depth": like_blur("Text: pixels behind the picture plane, per cluster. A cluster shrinks toward the vanishing point by focal / (focal + depth). Rest is 0."),
            "opacity": like_blur("Text: per cluster, clamped to 0..1, multiplied by the layer's opacity. Rest is 1."),
            "squash": like_blur("Text: vertical scale of each cluster about the middle of its advance on the baseline. Rest is 1."),
            "tracking": like_blur("Text: extra pixels between clusters, added to tracking_px. The line stays aligned as it widens, and optional ligatures are off. Rest is 0."),
            "projection": { "type": "object", "description": "Text: where depth recedes to. Default: the centre of the canvas, focal 1000.",
                "properties": { "vanish_x": { "type": "number" }, "vanish_y": { "type": "number" }, "focal": { "type": "number", "exclusiveMinimum": 0 } },
                "required": ["vanish_x", "vanish_y", "focal"], "additionalProperties": false },
            "camera": { "type": "object", "description": "Text: zoom the whole line about the centre of one cluster's resting ink. That point never moves, so a zoom into a letter with an opening passes through it.",
                "properties": {
                    "scale": like_blur("1 is no zoom. Must stay above 0."),
                    "target": { "type": "object", "description": "Exactly one of range, text and cluster.",
                        "properties": {
                            "range": { "type": "string", "description": "A named range covering one cluster. Follows the letter through edits to the wording." },
                            "text": { "type": "string", "description": "The cluster with exactly this text." },
                            "nth": { "type": "integer", "minimum": 0, "description": "With text: which match, from 0, from the left. Default 0." },
                            "cluster": { "type": "integer", "minimum": 0, "description": "Position in the line from the left, from 0." } },
                        "additionalProperties": false } },
                "required": ["scale", "target"], "additionalProperties": false },
            "trim": like_blur("Vector: the fraction of each stroked path's length that is drawn, from its start, clamped to 0..1. Rest is 1. Fills are not trimmed."),
            "blur": channel("Text and vector: a Gaussian blur of the whole layer, as its standard deviation in canvas pixels, 0 to 64. Ink spreads about three times that far. Rest is 0, which draws the layer exactly as without a blur. Stagger does not apply.")
        },
        "additionalProperties": false });
    let key_shape = json!({ "oneOf": [ { "type": "number" }, { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } }, "required": ["x", "y"], "additionalProperties": false }, { "type": "string" } ] });
    let key_ease_shape = json!({ "oneOf": [ { "enum": ["linear", "ease_in", "ease_out", "smooth", "back", "spring"] }, one("cubic_bezier", &json!({ "type": "array", "items": { "type": "number" }, "minItems": 4, "maxItems": 4 })) ] });
    let describe = |shape: &Value, text: &str| {
        let mut v = shape.clone();
        v["description"] = json!(text);
        v
    };
    let key_value = describe(&key_shape, "A number, or { x, y } for position and point params; a layer's scale takes either; \"#rrggbb\" for color params. The same range as the static value; a layer's scale is 0 to 100");
    let key_ease = describe(&key_ease_shape, "How the value moves into this key from the one before: p, p², 1-(1-p)², 3p²-2p³; back runs a tenth past the value and returns; spring swings past it by a sixth, back, and settles; {\"cubic_bezier\": [x1, y1, x2, y2]} is the CSS curve, x from 0 to 1. Default linear for a new key");
    let key_time = json!({ "type": ["integer", "string"], "description": "Exact seconds, an integer or a fraction such as \"59/15\", from the clip's first frame or from the moment the layer appears" });
    // The keyframe ops share their target; it is described once, in set_keyframe.
    let keyed = |extra: Value, op: &str, required: &[&str], description: &str| {
        let first = op == "set_keyframe";
        let mut p = serde_json::Map::new();
        p.insert("op".into(), json!({ "const": op }));
        let mut put = |name: &str, mut schema: Value, text: &str| {
            if first {
                schema["description"] = json!(text);
            }
            p.insert(name.into(), schema);
        };
        put("clip", json!({ "type": "string" }), "A video clip. Give clip or layer, not both");
        put("layer", json!({ "type": "string" }), "A text or vector layer");
        put("property", json!({ "enum": ["position", "scale", "rotation", "opacity", "effect", "mask"] }), "Clip: position is { x, y } canvas pixels from the canvas centre; scale 1 is the framed size. Layer: position is { x, y } as the layer's own x and y, so keys end where the layer would be placed; scale 1 is the size it is placed at, a number or { x, y }; both scale and rotation are about its anchor (set_layer). Rotation is degrees clockwise, opacity 0 to 1. effect is a parameter of one of its effects, named by effect and param. mask, clips only, is a parameter of the clip's mask, named by param");
        put("effect", json!({ "type": "string" }), "property effect only: the effect's id");
        put("param", json!({ "type": "string" }), "effect: radius of a blur, or a number, color or point param of an effect file. mask: feather and grow, and for svg and path masks position ({ x, y } as the mask's x and y), scale (1 is the size it is given at; a number or { x, y }) and rotation, both about its middle");
        p.extend(extra.as_object().unwrap().clone());
        let required: Vec<&str> = ["op", "property"].iter().chain(required).copied().collect();
        json!({ "type": "object", "description": description, "properties": p, "required": required, "additionalProperties": false })
    };
    let layer_start = json!({ "type": ["string", "integer"], "description": "When the layer appears; its keys and motion count from there. Default 0" });
    let layer_duration = json!({ "type": ["string", "integer"], "description": "How long it stays. Default: to the end of the timeline" });
    let layer_below = json!({ "type": "integer", "minimum": 0, "maximum": 63, "description": "Draw it below this video track. Default: over every clip. See set_layer" });
    let motion_ref = json!({ "type": ["object", "null"], "description": "As set_motion takes it" });
    let position = json!({ "type": "integer", "minimum": 0, "description": "Character offset in code points, not inside an accented letter" });
    let effect_params = json!({ "type": "object", "description": "Effect files only: values by param name: a number, \"#rrggbb\", { x, y }, true or false, or a choice. One left out has its default", "additionalProperties": true });
    let group_name = json!({ "type": "string", "description": "Its group, such as page, or page/card for one inside another. Naming it makes it" });
    let group_path = json!({ "type": "string" });
    let mut ops = json!({
        "type": "array",
        "minItems": 1,
        "description": "Operations applied in order as one revision.",
        "items": { "oneOf": [
            { "type": "object", "description": "Use an imported image as the still, stretched to the canvas. null clears it.",
              "properties": { "op": { "const": "set_background" }, "asset": { "type": ["string", "null"], "description": "hash of an imported image asset" } },
              "required": ["op", "asset"], "additionalProperties": false },
            with(json!({ "id": { "type": "string", "description": "Assigned when omitted" },
                         "index": { "type": "integer", "minimum": 0, "description": "Paint order. Default top" } }),
                 "add_title", &["op", "text", "font", "size_px", "x", "y"]),
            with(json!({ "id": { "type": "string", "description": "Layer to change." } }), "update_title", &["op", "id"]),
            { "type": "object", "properties": { "op": { "const": "remove_layer" }, "id": { "type": "string" } }, "required": ["op", "id"], "additionalProperties": false },
            { "type": "object", "description": "Place one stream of an imported media file on the timeline. It occupies start .. start + duration (end exclusive) and plays the source from source_in. Picture and sound are separate clips. A photo or logo is a video clip too, as long as you like, transparent where it is: put it on a higher track, then set_transform. Sound must be mono or stereo; at another rate than the timeline's (8000 to 192000 Hz) it is resampled, and the clip then carries a resampler field: never send that field.",
              "properties": { "op": { "const": "add_clip" },
                "id": { "type": "string", "description": "Optional clip id. Assigned and returned when omitted." },
                "media": { "type": "string", "description": "hash of an imported media file" },
                "stream": { "enum": ["video", "audio"] },
                "track": { "type": "integer", "minimum": 0, "maximum": 63, "description": "Default 0. Video: the highest track with a clip at a given time is on top, and hides the tracks below unless set_transform or a fit framing lets them show. Audio: all heard tracks are summed (see set_track; timeline_inspect lists which are heard). Clips on one track cannot overlap." },
                "start": time("Timeline position"),
                "source_in": time("Where in the source the clip begins. Default 0"),
                "duration": time("Length of the clip"),
                "framing": { "enum": ["fit", "fill", "stretch"], "description": "Video clips: how the source is sized to the canvas. stretch (default for video) scales each direction to the canvas and distorts a source of another shape. fit is the default for a picture. fit shows the whole picture, centred, with bars where the tracks below show. fill covers the canvas, centred, with the overflow outside it. Change it later with set_transform." },
                "gains": { "type": "array", "description": "Audio clips: level changes the clip starts with, as set_gain stores them.",
                  "items": { "type": "object", "properties": { "id": { "type": "string" }, "offset": time("Seconds from the start of the clip"), "duration": time("Length of the change"),
                      "gain_db": { "type": "number", "minimum": -120, "maximum": 24 }, "ramp": time("Length of each ramp. Default 0") },
                    "required": ["id", "offset", "duration", "gain_db"], "additionalProperties": false } } },
              "required": ["op", "media", "stream", "start", "duration"], "additionalProperties": false },
            { "type": "object", "description": "Set the level of part of an audio clip, such as one word, or replace the level change that has this id. Give the interval as start and end on the timeline, or as offset and duration on the clip; never a mix. It is stored on the clip and moves with it. Changes on one clip cannot overlap.",
              "properties": { "op": { "const": "set_gain" },
                "clip": { "type": "string", "description": "An audio clip" },
                "id": { "type": "string", "description": "Optional id of the level change. Assigned and returned when omitted. An existing id is replaced." },
                "start": time("Start of the interval on the timeline"),
                "end": time("End of the interval on the timeline (exclusive)"),
                "offset": time("Start of the interval in seconds from the start of the clip"),
                "duration": time("Length of the interval"),
                "gain_db": { "type": "number", "minimum": -120, "maximum": 24, "description": "Decibels. Every sample of the clip inside is multiplied by 10^(gain_db / 20): -6.0206 halves it, 0 changes nothing." },
                "ramp": time("Default 0, a step at both ends. Otherwise the level moves in a straight line of amplitude over this long at the start and back over this long at the end, both inside the interval") },
              "required": ["op", "clip", "gain_db"], "additionalProperties": false },
            { "type": "object", "description": "Set the volume of a whole audio clip in decibels. It stays with the clip through trims, moves and cuts; 0 is the source level. For part of a clip, such as one word, use set_gain. The clip's level, fades, level changes and its track's duck multiply.",
              "properties": { "op": { "const": "set_clip_gain" }, "clip": { "type": "string", "description": "An audio clip" },
                "gain_db": { "type": "number", "minimum": -120, "maximum": 24, "description": "Decibels. Negative is quieter; -6 is about half the amplitude" } },
              "required": ["op", "clip", "gain_db"], "additionalProperties": false },
            { "type": "object", "description": "Fade an audio clip up from silence at its start (fade_in) and down to silence at its end (fade_out). 0 removes a fade. A fade is a straight line of amplitude inside the clip, and the two must fit in it. For a crossfade, overlap two clips on different tracks, one fading out under the other fading in.",
              "properties": { "op": { "const": "set_fade" }, "clip": { "type": "string", "description": "An audio clip" },
                "fade_in": time("Length of the fade at the start of the clip"), "fade_out": time("Length of the fade at the end of the clip") },
              "required": ["op", "clip"], "additionalProperties": false },
            { "type": "object", "description": "Cut a clip in two at a time on the timeline: give one of at and frame. Together the two play exactly what the one played. The first keeps the id and the fade in; the second takes new_id and the fade out. A level change stays on its side, or is divided at the cut. Refused if the cut is not inside the clip or is inside a fade. To cut a picture and its sound together, put one split_clip for each in the same batch.",
              "properties": { "op": { "const": "split_clip" }, "id": { "type": "string" },
                "at": time("Where to cut, strictly inside the clip"),
                "frame": { "type": "integer", "description": "Where to cut, as a timeline frame number, instead of at" },
                "new_id": { "type": "string", "description": "Id for the second clip. Default: generated." } },
              "required": ["op", "id"], "additionalProperties": false },
            { "type": "object", "description": "Heal a cut: make one clip of two. next must start where id ends, on the same track, from the same media, going on in the source where id stops, with no fade at the cut. The result keeps id, the fade in of id, the fade out of next and every level change; nothing seen or heard changes.",
              "properties": { "op": { "const": "join_clips" }, "id": { "type": "string", "description": "The earlier clip; its id is kept" }, "next": { "type": "string", "description": "The clip that follows it" } },
              "required": ["op", "id", "next"], "additionalProperties": false },
            { "type": "object", "description": "Set what an audio track is for, mute it, or set its level; or hide a video track. Lock either. A role is a label and never changes the sound. A muted track is left out of every mix; a hidden one is left out of every picture and export and covers nothing, and the film keeps its length. A locked track refuses every edit to it and its clips; mute, hide and lock can always be changed. To hear some tracks alone, pass tracks to a render instead.",
              "properties": { "op": { "const": "set_track" }, "stream": { "enum": ["audio", "video"], "description": "Which kind of track. Default audio" },
                "track": { "type": "integer", "minimum": 0, "maximum": 63, "description": "It needs no clips." },
                "role": { "enum": ["dialogue", "voiceover", "music", "effects", "audio"], "description": "Audio. audio is the default: nothing in particular." },
                "muted": { "type": "boolean", "description": "Audio" },
                "gain_db": { "type": "number", "minimum": -120, "maximum": 24, "description": "Audio: decibels; negative is quieter, 0 the source level" },
                "hidden": { "type": "boolean", "description": "Video" },
                "locked": { "type": "boolean" },
                "solo": { "type": "boolean", "description": "Only false, to clear a solo an older Tomada stored" } },
              "required": ["op", "track"], "additionalProperties": false },
            { "type": "object", "description": "Set the level of the whole mix in decibels, stored in the project. It applies to every mix, render and export; 0 puts it back. render_audio's own master_gain_db is for that one render, on top.",
              "properties": { "op": { "const": "set_master_gain" },
                "gain_db": { "type": "number", "minimum": -120, "maximum": 24, "description": "Decibels. Negative is quieter" } },
              "required": ["op", "gain_db"], "additionalProperties": false },
            { "type": "object", "description": "Move a track to another place among the tracks of its kind, as a list is reordered: those between shift by one. Its clips and settings go with it. A higher video track is drawn on top, so this changes what covers what; for audio only the numbers change.",
              "properties": { "op": { "const": "move_track" }, "stream": { "enum": ["video", "audio"] },
                "from": { "type": "integer", "minimum": 0, "maximum": 63, "description": "The track to move" },
                "to": { "type": "integer", "minimum": 0, "maximum": 63, "description": "Where it goes" } },
              "required": ["op", "stream", "from", "to"], "additionalProperties": false },
            { "type": "object", "description": "Change the canvas size. Video clips are framed afresh, and their transforms, measured from the centre, stay. Titles, text and vector layers keep their size in pixels and their offset from the centre.",
              "properties": { "op": { "const": "set_canvas" },
                "width": { "type": "integer", "minimum": 16, "maximum": 4096 },
                "height": { "type": "integer", "minimum": 16, "maximum": 4096 } },
              "required": ["op", "width", "height"], "additionalProperties": false },
            { "type": "object", "description": "Change the timeline's frame rate, audio rate or both. No time is moved: all times are exact seconds. Refused, naming the clip, if a clip would no longer hold a whole frame or sample.",
              "properties": { "op": { "const": "set_timeline_rates" },
                "frame_rate": { "type": ["string", "integer"], "description": "Frames per second, 1 to 240, exact: 30, or a fraction string such as \"30000/1001\"" },
                "audio_rate": { "type": "integer", "minimum": 8000, "maximum": 192000, "description": "Samples per second" } },
              "required": ["op"], "additionalProperties": false },
            { "type": "object", "description": "Set how long the finished piece should be, as duration or frames; give neither to clear it. A goal to read in project_status: it changes nothing drawn or heard.",
              "properties": { "op": { "const": "set_target_duration" },
                "duration": time("The target length, more than 0 and at most 86400 s"),
                "frames": { "type": "integer", "minimum": 1, "description": "The target length in frames at the timeline's frame rate. Not with duration" } },
              "required": ["op"], "additionalProperties": false },
            { "type": "object", "description": "Set the project's display name, shown by the app and returned by project_status as name; leave name out to clear it. The .toma file is not renamed.",
              "properties": { "op": { "const": "set_project_name" },
                "name": { "type": "string", "minLength": 1, "maxLength": 200, "description": "1 to 200 characters, no control characters or space at either end" } },
              "required": ["op"], "additionalProperties": false },
            { "type": "object", "description": "Make an audio track quieter while clips on other tracks play: music under a voice. It ducks under every clip, now or added later, on another heard audio track whose role is in by (set roles with set_track): down over the attack before each clip starts, depth_db down while it lasts, back over the recovery. Where the clips are counts, not what they sound like. To lower music under one chosen clip only, use set_gain. Setting it again replaces it.",
              "properties": { "op": { "const": "set_duck" }, "track": { "type": "integer", "minimum": 0, "maximum": 63, "description": "The audio track that ducks" },
                "by": { "type": "array", "minItems": 1, "items": { "enum": ["dialogue", "voiceover", "music", "effects", "audio"] }, "description": "Roles of the tracks to duck under, for example [\"voiceover\", \"dialogue\"]" },
                "depth_db": { "type": "number", "minimum": -120, "exclusiveMaximum": 0, "description": "How far down, for example -12" },
                "attack": time("How long the fall takes, ending where the clip starts. Default 1/5"), "recovery": time("How long the return takes, starting where the clip ends. Default 1/2") },
              "required": ["op", "track", "by", "depth_db"], "additionalProperties": false },
            { "type": "object", "description": "Stop an audio track ducking.",
              "properties": { "op": { "const": "remove_duck" }, "track": { "type": "integer", "minimum": 0, "maximum": 63 } }, "required": ["op", "track"], "additionalProperties": false },
            { "type": "object", "description": "Put a clip back exactly as it was. This is what undo stores for remove_clip; use add_clip to make a clip.",
              "properties": { "op": { "const": "restore_clip" }, "clip": { "type": "object" } }, "required": ["op", "clip"], "additionalProperties": false },
            { "type": "object", "description": "Remove one level change from an audio clip.",
              "properties": { "op": { "const": "remove_gain" }, "clip": { "type": "string" }, "id": { "type": "string" } }, "required": ["op", "clip", "id"], "additionalProperties": false },
            { "type": "object", "description": "Move a clip in time (start or delta_frames), to another track of its kind (track), or both. It keeps its id, source_in, duration, level changes and fades. Where it lands must be free, or nothing moves.",
              "properties": { "op": { "const": "move_clip" }, "id": { "type": "string" },
                "start": time("New timeline position"),
                "delta_frames": { "type": "integer", "description": "Timeline frames to move by. Negative is earlier: -6 moves the clip six frames earlier." },
                "track": { "type": "integer", "minimum": 0, "maximum": 63, "description": "The track to move to: a video track for a video clip, an audio track for an audio clip. Leave out to stay on the same track." } },
              "required": ["op", "id"], "additionalProperties": false },
            { "type": "object", "description": "Set where a video clip's picture is drawn and how strongly. Without a transform it sits centred at the size its framing gives, and a clip that covers the canvas hides the video tracks below. With one, the picture is scaled and turned about its centre, put x, y pixels from the centre of the canvas, and mixed over what is below by opacity. For picture in picture, put the inset on a higher track with a scale and a position. Only the canvas edge cuts it off. It starts from x 0, y 0, scale 1, rotation 0, opacity 1, framing stretch.",
              "properties": { "op": { "const": "set_transform" }, "clip": { "type": "string", "description": "A video clip" },
                "x": { "type": "number", "minimum": -65536, "maximum": 65536, "description": "Canvas pixels the clip's centre is to the right of the canvas centre; negative is left" },
                "y": { "type": "number", "minimum": -65536, "maximum": 65536, "description": "Canvas pixels the clip's centre is below the canvas centre; negative is up" },
                "scale": { "type": "number", "minimum": 0.01, "maximum": 100, "description": "Size, the same in both directions. 1 is the size the framing gives; 0.5 is half as wide and half as high" },
                "rotation": { "type": "number", "minimum": -36000, "maximum": 36000, "description": "Degrees clockwise about the clip's centre. Kept as given: 720 is stored as 720 and draws as 0" },
                "opacity": { "type": "number", "minimum": 0, "maximum": 1, "description": "0 is not drawn, 1 hides what the clip covers" },
                "framing": { "enum": ["fit", "fill", "stretch"], "description": "How the source is sized to the canvas. Default stretch." } },
              "required": ["op", "clip"], "additionalProperties": false },
            { "type": "object", "description": "Add an effect to a video clip, or to a text or vector layer: blur with a radius, colour_adjust or another effect with params (see effect_list). Effects apply in order. On a clip the picture is the one its framing gives, before the transform; on a layer it is the layer's own box, empty round the ink, and the layer's opacity comes last. Both scale and turn with what they are on. blur is a Gaussian with sigma radius/3; neighbouring blurs draw as one.",
              "properties": { "op": { "const": "add_effect" }, "clip": { "type": "string", "description": "A video clip. Give clip or layer, not both" }, "layer": { "type": "string", "description": "A text or vector layer" },
                "effect": { "type": "string", "description": "blur, or an effect file by name (the version stored last) or hash. The clip keeps that exact version" },
                "radius": { "type": "number", "minimum": 0, "maximum": 100, "description": "blur only, required: canvas pixels at the clip's framed size (transform scale 1). 0 changes nothing" },
                "params": effect_params,
                "id": { "type": "string", "description": "Assigned when omitted" },
                "index": { "type": "integer", "minimum": 0, "description": "Place in the stack; default the end, which applies last" },
                "bypass": { "type": "boolean", "description": "Keep it and skip it when drawing. Default false" } },
              "required": ["op", "effect"], "additionalProperties": false },
            { "type": "object", "description": "Change an effect of a clip or layer: its radius or params, its version, its bypass or its place in the stack.",
              "properties": { "op": { "const": "update_effect" }, "clip": { "type": "string" }, "layer": { "type": "string" }, "id": { "type": "string", "description": "The effect" },
                "effect": { "type": "string", "description": "Take another version of the same effect file: its name for the one stored last, or a hash. Values and keys are kept" },
                "radius": { "type": "number", "minimum": 0, "maximum": 100 },
                "params": { "type": "object" },
                "bypass": { "type": "boolean" },
                "index": { "type": "integer", "minimum": 0, "description": "Its new place in the stack" } },
              "required": ["op", "id"], "additionalProperties": false },
            { "type": "object", "description": "Remove an effect from a clip or layer, with its keys.",
              "properties": { "op": { "const": "remove_effect" }, "clip": { "type": "string" }, "layer": { "type": "string" }, "id": { "type": "string" } },
              "required": ["op", "id"], "additionalProperties": false },
            { "type": "object", "description": "Show only part of a video clip's picture: a shape, or a matte. What it hides lets the tracks and layers below show. Give exactly one of svg, path and matte. It applies after the clip's effects and before its transform, so it moves with the clip. A shape is in canvas pixels as the clip lies without a transform. To keep one part sharp over a soft background, put the same clip on two tracks at one start and source_in: blur the lower, mask the upper; a layer with below_track goes between. Animate it with set_keyframes, property mask. null removes the mask and its keys.",
              "properties": { "op": { "const": "set_mask" }, "clip": { "type": "string", "description": "A video clip" },
                "mask": { "type": ["object", "null"], "properties": {
                    "svg": { "type": "string", "description": "hash of an imported SVG asset. Whatever it paints shows, whatever its colour" },
                    "path": { "type": "string", "description": "SVG path data, filled, for example an ellipse of two arcs" },
                    "matte": { "type": "string", "description": "hash of an imported video as large as the source picture: white shows, black hides. It stays locked to the source through trims, cuts and moves" },
                    "matte_start": time("Source time of the matte's first instant, for a matte of part of the source. Default 0"),
                    "x": { "type": "number", "description": "svg and path: canvas x of the viewBox's left edge, or of the path's 0. Default 0" }, "y": { "type": "number" },
                    "scale": { "type": "number", "exclusiveMinimum": 0, "description": "svg and path: canvas pixels per unit. Default 1" },
                    "invert": { "type": "boolean" },
                    "feather": { "type": "number", "minimum": 0, "maximum": 100, "description": "Softens the edge, in pixels" },
                    "grow": { "type": "number", "minimum": -100, "maximum": 100, "description": "Moves the edge outward, or inward when negative, before it is softened" } },
                  "additionalProperties": false } },
              "required": ["op", "clip", "mask"], "additionalProperties": false },
            { "type": "object", "description": "Put a transition on a cut: video clip from ends exactly where video clip to starts, on the same track. Over cut - before to cut + after, dissolve draws to over from with opacity rising linearly from 0 to 1. The cut, both clips' timing and the sound stay as they are; past the cut each plays on in its source, or holds its last or first frame where there is none. Refused when either side is negative or both are 0, when a side is longer than its clip, or when the cut already has one. An edit that separates the clips removes it and one that shortens them shortens it, with a note; in a batch each op counts on its own, so add it again at the end.",
              "properties": { "op": { "const": "add_transition" }, "transition": { "type": "string", "description": "dissolve, block_wipe (the next picture opens in blocks) or an effect of kind transition" },
                "params": { "type": "object", "description": "Values by param name; see effect_list. Not for dissolve" },
                "from": { "type": "string", "description": "The video clip before the cut" },
                "to": { "type": "string", "description": "The video clip after the cut, on the same track" },
                "before": time("Seconds before the cut, on from"),
                "after": time("Seconds after the cut, on to"),
                "id": { "type": "string", "description": "Assigned when omitted" } },
              "required": ["op", "transition", "from", "to", "before", "after"], "additionalProperties": false },
            { "type": "object", "description": "Change one or both sides of a transition, or its params. The same refusals as add_transition.",
              "properties": { "op": { "const": "update_transition" }, "id": { "type": "string" },
                "params": { "type": "object" },
                "before": time("Seconds before the cut, on from"),
                "after": time("Seconds after the cut, on to") },
              "required": ["op", "id"], "additionalProperties": false },
            { "type": "object", "description": "Remove a transition; the cut is a straight cut again.",
              "properties": { "op": { "const": "remove_transition" }, "id": { "type": "string" } },
              "required": ["op", "id"], "additionalProperties": false },
            { "type": "object", "description": "Replace the caption track whole, or remove it with null. A track is cues in time order that never overlap, a style, hidden and locked. Cues are burned over everything else in renders and previews unless the track is hidden. Refused while locked, or when cues overlap, a cue has nothing visible or a blank line, or a font lacks a character of it (the refusal names it).",
              "properties": { "op": { "const": "set_captions" },
                "captions": { "type": ["object", "null"], "properties": {
                  "cues": { "type": "array", "description": "Any order; stored in time order. A cue without an id takes one", "items": { "type": "object", "properties": { "id": { "type": "string" }, "start": time("Shown from"), "end": time("Shown until, not including"), "text": { "type": "string" }, "heard": { "type": "string", "description": "What recognition heard, kept apart from corrections. Never shown" }, "style": { "type": "object", "description": "Over the track's, with the fields of set_caption_style; null inherits", "properties": { "font": { "type": ["string", "null"] },
                "weight": { "enum": [400, 500, 600, 700, null] },
                "size": { "type": ["number", "null"], "minimum": 8, "maximum": 400 },
                "position": { "enum": ["bottom", "middle", "top", null] },
                "background": { "enum": ["none", "box", null] } }, "additionalProperties": false } }, "required": ["start", "end", "text"], "additionalProperties": false } },
                  "style": { "type": "object", "properties": { "font": { "type": "string" },
                "weight": { "enum": [400, 500, 600, 700] },
                "size": { "type": "number", "minimum": 8, "maximum": 400 },
                "position": { "enum": ["bottom", "middle", "top"] },
                "background": { "enum": ["none", "box"] } }, "additionalProperties": false, "description": "The fields of set_caption_style. Default DM Sans 600, 72 px, bottom, no box" },
                  "hidden": { "type": "boolean" }, "locked": { "type": "boolean" },
                  "source": { "type": "object", "properties": { "track": { "type": "integer" }, "stamp": { "type": "string" } }, "required": ["track", "stamp"], "additionalProperties": false } },
                  "additionalProperties": false } },
              "required": ["op", "captions"], "additionalProperties": false },
            { "type": "object", "description": "Add a caption cue on timeline time, and the caption track in the default style when there is none. Refused as set_captions is.",
              "properties": { "op": { "const": "add_cue" }, "start": time("Shown from"), "end": time("Shown until, not including"),
                "text": { "type": "string", "description": "Line breaks (\\n) are kept; long lines wrap at 90% of the canvas width" },
                "id": { "type": "string", "description": "Assigned when omitted" } },
              "required": ["op", "start", "end", "text"], "additionalProperties": false },
            { "type": "object", "description": "Change a cue's times or text. The same refusals as add_cue.",
              "properties": { "op": { "const": "update_cue" }, "id": { "type": "string" }, "start": time("Shown from"), "end": time("Shown until, not including"), "text": { "type": "string" } },
              "required": ["op", "id"], "additionalProperties": false },
            { "type": "object", "description": "Remove a cue; it leaves a gap. Refused while locked.",
              "properties": { "op": { "const": "remove_cue" }, "id": { "type": "string" } },
              "required": ["op", "id"], "additionalProperties": false },
            { "type": "object", "description": "Set style fields for every cue, or with cue for that cue alone over the track's style. null clears a field (as clear does), and reset all of them: a cue then has the track's, the track the defaults. Refused while locked or when a font lacks a character of a cue it applies to.",
              "properties": { "op": { "const": "set_caption_style" }, "cue": { "type": "string" },
                "font": { "type": ["string", "null"], "description": "An imported font's media hash. Every character of the affected cues must be in it" },
                "weight": { "enum": [400, 500, 600, 700, null], "description": "Weight of the bundled DM Sans; an imported font is drawn as it is" },
                "size": { "type": ["number", "null"], "minimum": 8, "maximum": 400, "description": "Text size in canvas pixels" },
                "position": { "enum": ["bottom", "middle", "top", null] },
                "background": { "enum": ["none", "box", null], "description": "none: a soft shadow under the text. box: a dark backing" },
                "clear": { "type": "array", "items": { "enum": ["font", "weight", "size", "position", "background"] } },
                "reset": { "type": "boolean" } },
              "required": ["op"], "additionalProperties": false },
            { "type": "object", "description": "Hide or lock the caption track. A hidden track is left out of renders and kept in subtitle files. A locked track refuses every other caption op. Works while locked.",
              "properties": { "op": { "const": "set_caption_track" }, "hidden": { "type": "boolean" }, "locked": { "type": "boolean" } },
              "required": ["op"], "additionalProperties": false },
            keyed(json!({ "at": key_time, "value": key_value, "ease": key_ease }), "set_keyframe", &["at"],
                 "Add a key to a property of a video clip, or of a text or vector layer, or change the key already at that time. While a property has keys its static value is not used: before the first key it holds the first key's value, after the last the last's, and between two keys the later key's ease carries it from one to the other. Each frame takes the value at its own time. A clip's keys stay on their pictures when it moves or is trimmed; a layer's keys count from the moment it appears and move with its start."),
            keyed(json!({ "from": exact, "to": exact }), "move_keyframe", &["from", "to"], "Move a key to another time, keeping its value and ease."),
            keyed(json!({ "at": exact }), "remove_keyframe", &["at"], "Remove one key."),
            keyed(json!({}), "clear_keyframes", &[], "Remove every key of one property; its static value is used again."),
            keyed(json!({ "keys": { "type": "array", "items": { "type": "object", "properties": { "at": exact, "value": key_shape, "ease": key_ease_shape }, "required": ["at", "value"], "additionalProperties": false } } }), "set_keyframes", &["keys"],
                 "Replace every key of one property at once, each as set_keyframe takes it (ease defaults to linear); an empty list clears it. The way to write a whole move, such as a zoom of a clip or a card that slides in: one set_keyframes per property, all in one edit_apply."),
            { "type": "object", "description": "Move one edge of a clip; what it still plays stays at the same timeline time. Give one of to and delta_frames. A level change the new edge cuts into, and fades that no longer fit, are shortened, and notes list them. Refused if the trim would leave no clip, reach before the timeline or outside the source, or overlap another clip. To trim a picture and its sound together, put one trim_clip for each in the same batch.",
              "properties": { "op": { "const": "trim_clip" }, "id": { "type": "string" },
                "edge": { "enum": ["start", "end"], "description": "start: start and source_in move together, duration changes the other way. end: only duration changes." },
                "to": time("Where the edge goes on the timeline"),
                "delta_frames": { "type": "integer", "description": "Timeline frames to move the edge by. Negative is earlier." } },
              "required": ["op", "id", "edge"], "additionalProperties": false },
            { "type": "object", "properties": { "op": { "const": "remove_clip" }, "id": { "type": "string" } }, "required": ["op", "id"], "additionalProperties": false },
            with_text(json!({ "id": { "type": "string", "description": "Assigned when omitted" },
                              "index": { "type": "integer", "minimum": 0, "description": "Paint order. Default top" },
                              "start": layer_start, "duration": layer_duration, "below_track": layer_below, "group": group_name, "motion": motion_ref }),
                 "add_text", "Add one line of shaped text: bidirectional order, joining scripts, ligatures, kerning and accents, with font fallback.",
                 &["op", "text", "font", "size_px", "x", "y"]),
            with_text(json!({ "id": layer_id("Text layer to change.") }),
                 "update_text", "Change a text layer. A new text is applied as the smallest replacement between old and new, and named ranges follow as for edit_text; if that would cut through a range the edit is refused unless ranges is given too.",
                 &["op", "id"]),
            { "type": "object", "description": "Replace characters start..end of a text layer (end exclusive). start == end inserts; an empty text deletes. Ranges before the span keep their numbers, ranges after it shift by the change in length, a range containing the span grows or shrinks. Refused if it would cut through a range or empty one.",
              "properties": { "op": { "const": "edit_text" }, "id": layer_id("Text layer"), "start": position, "end": position, "text": { "type": "string", "description": "What to put there" } },
              "required": ["op", "id", "start", "end", "text"], "additionalProperties": false },
            { "type": "object", "description": "Name characters start..end of a text layer, or move an existing range. Ranges are stable selectors for later edits and for layer_inspect.",
              "properties": { "op": { "const": "set_range" }, "layer": layer_id("Text layer"), "range": layer_id("Range id"), "start": position, "end": position },
              "required": ["op", "layer", "range", "start", "end"], "additionalProperties": false },
            { "type": "object", "properties": { "op": { "const": "remove_range" }, "layer": layer_id("Text layer"), "range": layer_id("Range id") },
              "required": ["op", "layer", "range"], "additionalProperties": false },
            { "type": "object", "description": "Place an imported SVG (svg), or a shape of your own (path with fill). Its paths become selectable by id: the path's own id attribute, or path-N by document order; a shape's is path.",
              "properties": { "op": { "const": "add_vector" },
                "id": { "type": "string", "description": "Assigned when omitted" },
                "index": { "type": "integer", "minimum": 0, "description": "Paint order. Default top" },
                "svg": { "type": "string", "description": "hash of an imported SVG asset" },
                "path": { "type": "string", "description": "Instead of svg: SVG path data in canvas pixels. A bar is M0 0H400V80H0Z, a circle M200 100A50 50 0 1 1 100 100A50 50 0 1 1 200 100Z" },
                "fill": { "type": "string", "description": "Of path: #rrggbb. Default white" },
                "x": { "type": "number", "description": "Canvas x of the left edge of the SVG's viewBox; with path, how far to move it. Default 0" },
                "y": { "type": "number", "description": "The same for y and the top edge" },
                "scale": { "type": "number", "exclusiveMinimum": 0, "description": "Canvas pixels per viewBox unit. Default 1." },
                "opacity": { "type": "number", "minimum": 0, "maximum": 1 },
                "paths": { "type": "array", "description": "Path edits to start with. Normally omitted; update_path is the way to edit.",
                    "items": { "type": "object", "properties": { "path": { "type": "string" }, "d": { "type": "string" }, "fill": { "type": "string" }, "opacity": { "type": "number" } },
                               "required": ["path"], "additionalProperties": false } },
                "start": layer_start, "duration": layer_duration, "below_track": layer_below, "group": group_name, "motion": motion_ref },
              "required": ["op"], "additionalProperties": false },
            { "type": "object", "description": "Set when a text or vector layer is on screen, which clips it is drawn below, and the point it scales and turns about; hide or lock it. A layer without start and duration is there for the whole timeline. Its keys and its motion's clock count from its start, so changing start moves everything it does. If its motion had a start or duration, they become the layer's; from then on leave them out of the motion.",
              "properties": { "op": { "const": "set_layer" }, "layer": layer_id("Text or vector layer"),
                "start": time("When it appears on the timeline"),
                "duration": { "type": ["string", "integer", "null"], "description": "How long it stays (end exclusive), in exact seconds. null: to the end of the timeline" },
                "below_track": { "type": ["integer", "null"], "minimum": 0, "maximum": 63, "description": "The video track to be below: with 1 the layer is over clips on track 0 and under clips on track 1 and up. A clip that fills the canvas hides what is below it, unless it has a transform or bars. null: over every clip. timeline_inspect lists the drawing order" },
                "group": { "type": ["string", "null"], "description": "The group it is in, as in add_text. null: none" },
                "hidden": { "type": "boolean", "description": "Leave it out of every picture and export, and keep it in the project" },
                "locked": { "type": "boolean", "description": "Refuse every edit to it until it is unlocked. Hide and lock can always be changed; anything else goes in an op after the one that unlocks it" },
                "anchor": { "type": ["object", "null"], "description": "Fractions of the layer's line_box in layer_inspect: { x: 0, y: 0 } is its top left corner, { x: 0.5, y: 1 } the middle of its bottom edge. null or { x: 0.5, y: 0.5 }: its middle, the default",
                    "properties": { "x": { "type": "number" }, "y": { "type": "number" } }, "required": ["x", "y"], "additionalProperties": false } },
              "required": ["op", "layer"], "additionalProperties": false },
            { "type": "object", "description": "Treat every layer of a group as one: hide it, lock it, or move, scale, turn and fade it with keyframes, on top of what each layer does itself and drawn afresh at every size, so words stay sharp in a push. A camera over a page is a group of the page's layers with scale and position keys.",
              "properties": { "op": { "const": "set_group" }, "group": group_path, "hidden": { "type": "boolean" }, "locked": { "type": "boolean" },
                "anchor": { "type": ["object", "null"], "description": "The point it scales and turns about, in canvas pixels from the middle of the canvas (x right, y down). null: the middle", "properties": { "x": { "type": "number" }, "y": { "type": "number" } } },
                "keyframes": { "type": "array", "description": "One entry for each property to set; it replaces that property's keys, and an empty keys clears them. at is in timeline seconds. position is how far the group is moved, { x, y } in pixels, 0, 0 at rest; scale and opacity rest at 1, rotation at 0; opacity multiplies each layer's",
                  "items": { "type": "object", "properties": { "property": { "enum": ["position", "scale", "rotation", "opacity"] }, "keys": { "type": "array", "description": "As in set_keyframes", "items": { "type": "object" } } }, "required": ["property", "keys"], "additionalProperties": false } } },
              "required": ["op", "group"], "additionalProperties": false },
            { "type": "object", "description": "Move every layer of a group: by dx, dy canvas pixels, and in time by seconds (by) or delta_frames. The group's own keys go along.",
              "properties": { "op": { "const": "move_group" }, "group": group_path, "dx": { "type": "number" }, "dy": { "type": "number" }, "by": exact, "delta_frames": { "type": "integer" } },
              "required": ["op", "group"], "additionalProperties": false },
            { "type": "object", "description": "Move one end of a group in time, to a timeline second or by delta_frames. Layers past the new end are cut there; when it grows, those at the old end follow. Refused if a layer would be gone. A layer whose start moves takes its animation with it.",
              "properties": { "op": { "const": "trim_group" }, "group": group_path, "edge": { "enum": ["start", "end"] }, "to": exact, "delta_frames": { "type": "integer" } },
              "required": ["op", "group", "edge"], "additionalProperties": false },
            { "type": "object", "description": "Rename a group, or move it into another with a longer path. to null ungroups: its layers stay, in the group around it if there is one.",
              "properties": { "op": { "const": "rename_group" }, "group": group_path, "to": { "type": ["string", "null"] } },
              "required": ["op", "group", "to"], "additionalProperties": false },
            { "type": "object", "description": "Remove a group and every layer in it.",
              "properties": { "op": { "const": "remove_group" }, "group": group_path }, "required": ["op", "group"], "additionalProperties": false },
            { "type": "object", "description": "Give a text or vector layer a motion, replace the one it has, or remove it with null. The whole motion is replaced: read it from project_status with detail=full, change it and send it back. Needs a project created with frame_rate.",
              "properties": { "op": { "const": "set_motion" }, "layer": layer_id("Text or vector layer"), "motion": motion },
              "required": ["op", "layer", "motion"], "additionalProperties": false },
            { "type": "object", "description": "Move, scale or fade a vector layer.",
              "properties": { "op": { "const": "update_vector" }, "id": layer_id("Vector layer"), "x": { "type": "number" }, "y": { "type": "number" },
                "scale": { "type": "number", "exclusiveMinimum": 0 }, "opacity": { "type": "number", "minimum": 0, "maximum": 1 } },
              "required": ["op", "id"], "additionalProperties": false },
            { "type": "object", "description": "Edit one path of a vector layer and nothing else. A value replaces the SVG's own; null returns that field to the SVG's own; a field left out is not changed.",
              "properties": { "op": { "const": "update_path" }, "layer": layer_id("Vector layer"), "path": layer_id("Path id from layer_inspect"),
                "d": { "type": ["string", "null"], "description": "SVG path data in the path's own coordinates (before its transform), any path command. At most 65536 bytes." },
                "fill": { "type": ["string", "null"], "description": "#rrggbb or none" },
                "opacity": { "type": ["number", "null"], "minimum": 0, "maximum": 1 } },
              "required": ["op", "layer", "path"], "additionalProperties": false }
        ] }
    });
    // Said of every operation, that it takes no other field would be two thousand bytes. The engine
    // refuses one that is not there by its name.
    for op in ops["items"]["oneOf"].as_array_mut().into_iter().flatten() {
        op.as_object_mut().map(|o| o.remove("additionalProperties"));
    }
    json!([
        tool("project_create", "Create an empty project with a fixed canvas size. Give frame_rate to get a timeline for video and audio clips. Fails if the file exists. Returns revision 0.",
            json!({ "project": project, "width": { "type": "integer", "minimum": 16, "maximum": 4096 }, "height": { "type": "integer", "minimum": 16, "maximum": 4096 },
                    "frame_rate": { "type": ["string", "integer"], "description": "Output frames per second, exact: 30, 24, or a fraction string such as \"30000/1001\". Fixed for the project." },
                    "audio_rate": { "type": "integer", "description": "Output samples per second. Default 48000. Only with frame_rate." } }),
            &["project", "width", "height"]),
        tool("project_status", "Before a first edit, call it with detail=start: revision, canvas, clips, layers, files, fonts and effects in short, in one reply. Without detail: revision, hash, canvas, counts, timeline settings and what undo and redo would do. detail=full has the whole state at a revision (background, layers in paint order, clips), every branch with its tip, embedded assets and linked media. A layer without a kind is a plain title. head_revision is the tip of main.",
            json!({ "project": project, "revision": revision,
                    "detail": { "enum": ["start", "full"] } }), &["project"]),
        tool("asset_import", "Embed a PNG, an OTF/TTF font or an SVG from the workspace. For a font, path can name a bundled one, DM Sans or Noto Sans (Greek, Cyrillic, Vietnamese), with a weight (400, 500, 600, 700): DM Sans 700. Returns its hash, which edits refer to. Not an edit. An SVG must be paths only (path and g, viewBox, transforms, fill, fill-rule, opacities, and stroke with stroke-width, butt caps and mitre joins); anything else, such as a gradient, dash, round cap, rect or text, is refused.",
            json!({ "project": project, "path": { "type": "string", "description": "Path from the workspace root, or a bundled font's name" }, "kind": { "enum": ["image", "font", "svg"] } }),
            &["project", "path", "kind"]),
        tool("edit_apply", &format!("Commit ops as one revision, all or none. Returns stored ops (with ids), notes on what changed unasked or was left out, and the box of each changed layer, settled, with the canvas edges it leaves. A repeated batch_id gives the first result. Each op is {{\"op\": name, ...fields}}, ? = optional: {}", op_summary(&ops)),
            json!({ "project": project, "expected_revision": expected, "ops": ops,
                    "batch_id": { "type": "string", "description": "Optional retry key, unique per intended edit" },
                    "label": { "type": "string", "description": "Optional short note on why the edit was made" },
                    "branch": branch }),
            &["project", "expected_revision", "ops"]),
        tool("edit_undo", "Undo the newest edit that has not been undone, whole batch at once, as a new revision. edit_redo takes it back. With to, everything is made as it was at that earlier revision instead, as one new edit that can be undone; later work stays in the history.",
            json!({ "project": project, "expected_revision": expected, "branch": branch, "to": { "type": "integer", "minimum": 0 }, "batch_id": { "type": "string", "description": "With to: optional retry key" } }), &["project", "expected_revision"]),
        tool("edit_redo", "Make again the edit that the newest undo took back, as a new revision. After several undos, call it once for each. After a new edit it fails with nothing_to_redo.",
            json!({ "project": project, "expected_revision": expected, "branch": branch }), &["project", "expected_revision"]),
        tool("history_list", "The steps of a project. With limit: that many of a branch, newest first, each with parent, kind, label, author, batch_id, at (UTC; absent when the file does not say) and changes, how many clips, layers and cues it added, removed and changed; one without a label has did, its first ops and what they were for. undoes, redoes and restores name the revision an undo, a redo or a step back is about; undone marks work taken back and not there now. next goes in before for more. Without: every revision with all its operations, which can be megabytes.",
            json!({ "project": project, "limit": { "type": "integer", "minimum": 1, "maximum": 500 }, "before": { "type": "integer" }, "branch": branch }), &["project"]),
        tool("render_png", "See a revision: the picture comes back in the reply, so there is no file to read. It is halved until its longer side is at most 1000 pixels; for small print or fine edges give region, which comes at full size. picture in the reply says the scale. With output, a full-size PNG is written instead. Without frame: the still background with every layer at rest, whatever its motion. With frame: that output frame of the timeline, the video under it and every layer as its motion has it then, the same pixels as in render_range. Returns their hash too.",
            json!({ "project": project, "output": { "type": "string", "description": "Only to keep a file: a path in the workspace ending in .png. Its directory must exist." },
                    "picture": { "type": "boolean", "description": "true: the picture in the reply too when output is given" },
                    "region": region,
                    "scale": { "type": "number", "description": "Size of the picture in the reply; 1 is every pixel" },
                    "revision": revision, "overwrite": { "type": "boolean", "description": "Replace an existing PNG at that path. Default false." },
                    "frame": { "type": "integer", "minimum": 0, "description": "Output frame to render: frame k is the instant k / frame_rate. Frames past the last clip show the layers over the still background or black." },
                    "only": { "type": "array", "items": drawn_item, "description": "Just these, each { \"layer\": id } or { \"clip\": id }, on a transparent background and cut to what shows; region is where that lies on the canvas" },
                    "without": { "type": "array", "items": drawn_item, "description": "Everything but these" },
                    "clean": clean }),
            &["project"]),
        tool("render_sheet", "See many frames in one call: small pictures on one sheet, each with its time and frame number, in the reply as in render_png. Use it to look over a cut or an animation, and render_png for one frame larger. Give frames, or start, end and every in seconds, or moments for the frames that matter, each with why; without any, 12 frames spread over the timeline. At most 60.",
            json!({ "project": project, "frames": { "type": "array", "items": { "type": "integer", "minimum": 0 }, "description": "Output frames, in the order to show" },
                    "start": time("From"), "end": time("To"), "every": time("One frame every so many"),
                    "moments": { "enum": ["cuts", "keys", "all"], "description": "cuts: the frames on both sides of each cut and the middle of each transition. keys: where keys and motions begin and end" }, "of": { "type": "string", "description": "Only the moments of this layer, clip or group" }, "region": region, "revision": revision,
                    "output": { "type": "string", "description": "Only to keep a file, as in render_png" }, "picture": { "type": "boolean" }, "overwrite": { "type": "boolean" }, "clean": clean }),
            &["project"]),
        tool("layer_inspect", "Measure a layer as rendered: ink_bounds is the tight pixel box round its ink (drawn alone at full opacity, x1 and y1 exclusive), with outline bounds, line box and whether the canvas cuts it. To centre visible ink, shift x and y by how far the middle of these bounds is off. A text layer also returns its clusters and named ranges with their boxes; a vector layer its paths with id, path data, fill, stroke and ink. With frame, it is measured as its motion, keyframes and groups have it then: pose gives position, scale, rotation, opacity and anchor, motion every channel's value, and order everything drawn, lowest first.",
            json!({ "project": project, "layer": { "type": "string", "description": "Layer id. Leave out for the box of everything that shows, topmost first: bounds is upright, corners follow the turn" }, "revision": revision,
                    "range": { "type": "string", "description": "Text layers: measure only this named range." },
                    "path": { "type": "string", "description": "Vector layers: measure only this path and return its full path data." },
                    "frame": { "type": "integer", "minimum": 0, "description": "Measure the layer at this output frame of the timeline instead of at rest. Not with range or path." } }), &["project"]),
        tool("project_replay", "Rebuild the project from its stored operations alone and verify every revision's state hash on every branch.", json!({ "project": project }), &["project"]),
        tool("media_import", "Link a video, sound or picture file (PNG, JPEG, WebP) from the workspace and index it. The file stays where it is. Returns the hash clips refer to, plus size, rates and source duration; a file with no audio field has no sound to place. Not an edit. Importing a moved file again relinks it.",
            json!({ "project": project, "path": { "type": "string", "description": "File path relative to the workspace root (mp4, mov, mkv, webm, wav, png, jpg and similar)" } }),
            &["project", "path"]),
        tool("media_import_many", "media_import for many files in one call: several are read at once, so it takes a fraction of the time. Each path is imported or refused on its own; results lists every path in the order given, with media (what media_import returns) or error. A cancel keeps nothing.",
            json!({ "project": project, "paths": { "type": "array", "minItems": 1, "maxItems": 500, "items": { "type": "string" }, "description": "File paths relative to the workspace root" } }),
            &["project", "paths"]),
        tool("media_verify", "Read the whole of each media file and check it is the content that was imported. Ordinary use checks quickly, by size, time and a sample; this is the full check. Returns per media ok, missing or changed (with the SHA-256 it has now). Reads only. About a second per few hundred MB.",
            json!({ "project": project, "media": { "type": "array", "items": { "type": "string" }, "description": "Media hashes to check. Default every media of the project." } }),
            &["project"]),
        tool("media_peaks", "See a media file's sound as peak levels, for a waveform or to find where the sound is. Each value is the largest absolute sample of one millisecond, from 0 to 32767: 20*log10(v/32767) is dBFS. Give start_s and end_s for part of it, and columns for fewer values: 200 gives an outline of the whole file. A time t here is source time source_start + t. A file with no sound returns has_audio false. Reads only.",
            json!({ "project": project, "media": { "type": "string", "description": "The media's SHA-256 from media_import, or its file name when only one media has it" },
                    "start_s": { "type": "number", "minimum": 0, "description": "Start of the range in seconds from the sound's first sample. Default 0" },
                    "end_s": { "type": "number", "minimum": 0, "description": "End of the range (exclusive) in seconds. Default the end of the sound" },
                    "columns": { "type": "integer", "minimum": 1, "description": "Return this many values, each the largest level of an even share of the range. Default one per millisecond" },
                    "format": { "type": "string", "enum": ["base64", "array"], "description": "base64 (default): peaks as base64 16-bit little-endian integers. array: values as a JSON list, at most 10000" } }),
            &["project", "media"]),
        tool("media_silences", "Find the quiet stretches of a media file's sound, such as pauses between sentences: at or under threshold_db (default -40 dBFS) for at least min_duration_s (default 0.3). Returns each as start_s and end_s, seconds from the sound's first sample, with their count, total and longest. To cut at a pause, a source time is source_start + t; as a fraction, 12.345 s is \"12345/1000\". Reads only.",
            json!({ "project": project, "media": { "type": "string", "description": "The media's SHA-256 from media_import, or its file name when only one media has it" },
                    "start_s": { "type": "number", "minimum": 0, "description": "Look only from here, in seconds from the sound's first sample. Default 0" },
                    "end_s": { "type": "number", "minimum": 0, "description": "Look only up to here (exclusive). Default the end of the sound" },
                    "threshold_db": { "type": "number", "minimum": -120, "maximum": 0, "description": "A millisecond whose peak is at or under this level in dBFS is quiet. Default -40" },
                    "min_duration_s": { "type": "number", "minimum": 0.001, "maximum": 3600, "description": "The shortest quiet stretch to report, in seconds. Default 0.3" } }),
            &["project", "media"]),
        tool("matte_make", "Cut people out of a video, for words or a blurred background behind them: makes a matte (white where the person is) on this machine and links it to the project. Give clip, for the part of its source it plays, or media with start and end. Everyone is cut out, unless person gives a point on one of them. Then look at sheet.path: the cutout over bright green, the frames most likely to be wrong first, each marked with its source time. To correct it call again with the same arguments and points added: a point on something missing with belongs true, on something extra with belongs false; a point also mends the frames near it. For wall or writing left along the hair, put one false point on the plain wall beside it, not on the ink. A place (px, py) in a sheet cell is x = shows.x0 + px * (shows.x1 - shows.x0) / cell_width in the source, and y likewise. When it is right, set_mask with the returned mask on any clip of that source. people lists who was found, each with a point to ask for them by. The same request again returns the matte already made. At most 3600 frames. The first use is refused with the size of the models it needs; once the user agrees, repeat it with download true. Reports progress and can be cancelled.",
            json!({ "project": project,
                    "clip": { "type": "string", "description": "A video clip" },
                    "media": { "type": "string", "description": "Or a media file: its SHA-256, or its file name when only one media has it" },
                    "revision": revision,
                    "start": time("Start in the source. Default the clip's or the file's"), "end": time("End in the source, exclusive"),
                    "person": { "type": "object", "description": "The one person wanted: a point on their face or chest, in pixels of the source picture, at a source time in the range",
                        "properties": { "at": exact, "x": { "type": "number" }, "y": { "type": "number" } }, "required": ["at", "x", "y"], "additionalProperties": false },
                    "points": { "type": "array", "description": "Corrections, in the same pixels",
                        "items": { "type": "object", "properties": { "at": exact, "x": { "type": "number" }, "y": { "type": "number" }, "belongs": { "type": "boolean" } }, "required": ["at", "x", "y", "belongs"], "additionalProperties": false } },
                    "download": { "type": "boolean", "description": "The user agreed to download the models. Default false" } }),
            &["project"]),
        tool("branch_create", "Start a named version at any saved revision, so it can be edited without changing the others. Then pass the name as branch to edit_apply.",
            json!({ "project": project, "name": { "type": "string", "description": "1 to 64 characters of a-z, A-Z, 0-9, '-' or '_'" },
                    "revision": { "type": "integer", "description": "The revision the new version starts from" } }),
            &["project", "name", "revision"]),
        tool("timeline_inspect", "Resolve a revision's timeline without rendering: where each clip lands on the output grid (first frame or sample, exclusive end), what each run of output frames shows, the source samples each audio clip plays, what is drawn over what (order: clips and layers, lowest first; captions are over all), the groups of layers, what is hidden or locked, and warnings such as gaps or cuts between frames.",
            json!({ "project": project, "revision": revision, "start": range_start, "end": range_end }), &["project"]),
        tool("render_range", "Render a time range of a revision to a video file with sound, inside the workspace. .mkv is lossless (FFV1 and float PCM) and decodes to exactly the hashed frames and samples; .mp4 is H.264 and AAC for viewing. Returns the frame and sample range rendered, hashes of the frames and the mix, what each run of frames showed, and in reuse which came from the frame cache.",
            json!({ "project": project, "output": { "type": "string", "description": "Output path relative to the workspace root, ending in .mkv or .mp4. Its directory must exist." },
                    "revision": revision, "branch": render_branch, "start": range_start, "end": range_end,
                    "overwrite": { "type": "boolean", "description": "Replace an existing file of the same type at that path. Default false." },
                    "frame_hashes": { "type": "boolean", "description": "Also return one hash per frame. Default false." },
                    "clean": clean }),
            &["project", "output"]),
        tool("render_compare", "Render two revisions over the same range and compare them. differing_frames have other pixels; affected_frames show other sources or layers; unexpected_frames differ without being affected and should be empty. Audio is compared sample by sample. Frame ranges are [first, end) pairs.",
            json!({ "project": project, "a": { "type": "integer", "description": "First revision" }, "b": { "type": "integer", "description": "Second revision" }, "start": range_start, "end": range_end, "clean": clean }),
            &["project", "a", "b"]),
        tool("timeline_export", "Write a revision as a cuts-only OpenTimelineIO (.otio) timeline that another editor can open: tracks, clips, gaps and links to the original media. Returns a report listing what survived exactly, what was approximated, what was baked and what was dropped. The project is not changed.",
            json!({ "project": project, "output": { "type": "string", "description": "Output path relative to the workspace root, ending in .otio. Its directory must exist." },
                    "revision": revision,
                    "overwrite": { "type": "boolean", "description": "Replace an existing .otio at that path. Default false." },
                    "absolute_media_paths": { "type": "boolean", "description": "Link media by absolute file URL instead of a path relative to the exported file. Default false. Media on another disk than the exported file is linked by absolute URL either way." } }),
            &["project", "output"]),
        tool("captions_export", "Write the caption track of a revision as a subtitle file, .srt or .vtt by the extension of output. Cue times round outward to whole milliseconds and never overlap; styles are not carried, and a hidden track is written all the same. Returns a report like timeline_export. The project is not changed.",
            json!({ "project": project, "output": { "type": "string", "description": "Output path relative to the workspace root, ending in .srt or .vtt. Its directory must exist." },
                    "revision": revision,
                    "overwrite": { "type": "boolean", "description": "Replace an existing subtitle file at that path. Default false." } }),
            &["project", "output"]),
        tool("project_export", "Copy a project and its original media into a new folder that can be moved, sent and edited elsewhere: <folder>.toma with the whole history, and media/ with every original it uses, checked against its SHA-256. One in use that is missing or changed refuses the export and is named; one in use nowhere is listed in left_out. For another editor, use timeline_export instead.",
            json!({ "project": project, "output": { "type": "string", "description": "The new folder, relative to the workspace root. Its parent must exist and nothing may be at that path." } }),
            &["project", "output"]),
        tool("render_verify", "Check incremental rendering: render the range once with cached frames and once from the project alone, and compare. identical is true when all pixels match; mismatched_frames lists any that do not, and their cache entries are deleted. Writes no file.",
            json!({ "project": project, "revision": revision, "start": range_start, "end": range_end }),
            &["project"]),
        tool("cache_status", "The frame cache of this workspace: whether it is on, its directory, its size limit and what it holds.",
            json!({}), &[]),
        tool("cache_clear", "Delete every cached frame, decoded sound and peak level. Projects, media and rendered files are not touched.",
            json!({}), &[]),
        tool("render_audio", "Mix a range of a revision's sound to a 32-bit float stereo .wav, cut at exact samples. One level multiplies the whole mix: master_gain_db (default 0), or with loudness_target the one that brings the whole programme to that integrated loudness, or as near as peak_ceiling lets it (limited_by_ceiling). Nothing is compressed or limited. Returns the sample range, a hash of the samples, and the clips and level changes in it.",
            json!({ "project": project, "output": { "type": "string", "description": "Output path relative to the workspace root, ending in .wav. Its directory must exist." },
                    "revision": revision, "branch": render_branch,
                    "start": time("Start of the range. The first sample at or after it. Default 0"),
                    "end": time("End of the range (exclusive). Default the end of the timeline"),
                    "tracks": tracks, "master_gain_db": master,
                    "loudness_target": { "type": "number", "minimum": -70, "maximum": 0, "description": "Integrated loudness to bring the whole programme to, in LUFS, such as -14 or -23. Not with master_gain_db." },
                    "peak_ceiling": { "type": "number", "minimum": -60, "maximum": 0, "description": "With loudness_target: the true peak the result stays at or under, in dBTP. Default -1." },
                    "overwrite": { "type": "boolean", "description": "Replace an existing .wav at that path. Default false." },
                    "clean": sound_clean }),
            &["project", "output"]),
        tool("audio_measure", "Measure a range of a revision's mix without writing a file: integrated loudness in LUFS (BS.1770-4, gated), true peak in dBTP and sample peak in dBFS. Each is absent for silence, and loudness for less than 400 ms. Measure the whole programme for a loudness figure.",
            json!({ "project": project, "revision": revision,
                    "start": time("Start of the range. Default 0"), "end": time("End of the range (exclusive). Default the end of the timeline"),
                    "tracks": tracks, "master_gain_db": master, "clean": sound_clean }),
            &["project"]),
        tool("render_pcm_window", "For a player, not an agent: use render_audio. A window of a pinned revision's mix, at most a second, as base64 of interleaved 32-bit floats. See docs/audio.md.",
            json!({ "project": project,
                    "revision": { "type": "integer", "description": "The revision to mix. Required, so every window of a playback comes from the same state." },
                    "start_sample": { "type": "integer", "minimum": 0, "description": "The first output sample of the window, counted from 0 at the timeline's audio rate. A sample is one stereo frame." },
                    "n_samples": { "type": "integer", "minimum": 1, "description": "How many samples: 1 up to one second at the timeline's rate." },
                    "tracks": tracks, "master_gain_db": master, "clean": sound_clean }),
            &["project", "revision", "start_sample", "n_samples"]),
        tool("audio_prewarm", "For a player, not an agent. Decodes up to 30 seconds of a pinned revision's sound into the cache. A render_pcm_window sent while it runs makes it stop and answer with yielded true and the end_sample it reached: send it again from there.",
            json!({ "project": project,
                    "revision": { "type": "integer", "description": "The revision whose sound to decode, the one the player is pinned to." },
                    "start_sample": { "type": "integer", "minimum": 0, "description": "The first output sample, counted from 0 at the timeline's audio rate." },
                    "n_samples": { "type": "integer", "minimum": 1, "description": "How many samples: 1 up to 30 seconds at the timeline's rate." },
                    "tracks": tracks }),
            &["project", "revision", "start_sample", "n_samples"]),
        tool("effect_create", "Check an effect file, compile it and store it in the project under its hash. Not an edit: add_effect gives it to clips, and those with an older version keep that until update_effect. Give the whole file as source, or the path of a .wgsl file. The file is WGSL that starts with /* tomada effect { manifest } */ and has fn effect(uv: vec2f) -> vec4f, returning the pixel at uv (0..1 from the top left) in sRGB with straight alpha. Keep the alpha of sample(uv) unless the effect is to show where the picture is empty: on a text or vector layer uv runs over the layer's box and everything round the ink is empty. The manifest is JSON: name, version, description, use_when, fails_when, derived_from (optional), kind (\"filter\", or \"transition\" with before(uv), after(uv) and progress 0 to 1), inputs ([\"picture\"], and \"time\" or \"seed\" if used), and params, each { name, type, label, default } with type number, point, color, toggle or choice. Optional: reach, how many pixels from the ink it draws and reads (a number, a param or a list added up), much faster on layers; soft, the radius of a smooth blur read with soft(uv). Start from effect_read template: a commented file with every kind of param, every value and function the code can use, and what is not allowed. The code may not declare bindings. An error names the line in your file.",
            json!({ "project": project, "source": { "type": "string", "description": "The whole file" }, "path": { "type": "string", "description": "A .wgsl file in the workspace, instead of source" } }), &["project"]),
        tool("effect_test", "See and measure an effect of the project before using it. Writes one PNG sheet: before and after at the defaults, across time, and each param low, at its default and high. Look at it. Returns the mean change, blank or clipped pixels, the milliseconds a 1080p frame takes, and warnings to look at first.",
            json!({ "project": project, "effect": { "type": "string", "description": "Its name, for the version stored last, or its hash" },
                    "output": { "type": "string", "description": "Output path ending in .png" },
                    "clip": { "type": "string", "description": "A video clip whose own picture to try it on, at five moments. Default a test picture" },
                    "layer": { "type": "string", "description": "Or a text or vector layer to try it on, drawn alone. Do this for an effect meant for words" },
                    "overwrite": { "type": "boolean", "description": "Default false." } }), &["project", "effect", "output"]),
        tool("effect_list", "The effects there are: built in, in the workspace's effects folder (library: put one in the project with effect_create and its path), and in the project. Each with what it is for, when it fails, its params with ranges and defaults, and for the project's the clips that use it and whether this computer draws it.",
            json!({ "project": { "type": "string", "description": "Also list the effects in this project" } }), &[]),
        tool("effect_read", "One effect with its source, to learn from or to copy, change, rename and store with effect_create. template is a commented example that uses every kind of param.",
            json!({ "effect": { "type": "string", "description": "A name, a hash, or template" }, "project": { "type": "string", "description": "Look in this project first" } }), &["effect"]),
        tool("effect_allow", "Let this computer draw effect files that came with a project from someone else. Until then a render that needs one is refused with effect_not_allowed. Call it only once the person using this computer has said they trust the project. Effects made here with effect_create are already allowed.",
            json!({ "project": project, "effect": { "type": "string", "description": "One effect, by name or hash. Default all the project has" } }), &["project"]),
        tool("asset_read", "Read back a file embedded in the project by its hash: an SVG as text; a font or image as base64 in data, up to 16 MB, meant for an app.",
            json!({ "project": project, "asset": { "type": "string", "description": "Its hash" } }), &["project", "asset"]),
        tool("app_session", "What the Tomada desktop app has open, and where this server may read and write. Call it first when the user means the project they have open and gives no path. apps lists each running app's open projects: project and branch are what to pass to every other tool, revision what to pass as expected_revision, shown_revision what the app last showed. With no apps, ask the user for the project. roots lists every folder a path may be in, relative paths starting at the first; files lists single files that may be read besides.",
            json!({}), &[]),
        tool("project_watch", "For an app, not an agent. From this call on the server sends a notification each time the tip of the branch moves, media is linked, or the file can no longer be read. Returns the tip now. See docs/engine-process.md.",
            json!({ "project": project, "branch": { "type": "string", "description": "The branch to watch. Default main" } }),
            &["project"]),
        tool("project_unwatch", "Stop the notifications project_watch started for a project.",
            json!({ "project": project }), &["project"]),
        tool("timeline_diff", "What differs between two revisions, for a view that need not read everything again: whole clips added and changed, ids removed, audio track settings, the highest track of each kind, and in sections the other parts to read again with full project_status. If from_revision is not in the file the result has reset: true and nothing else.",
            json!({ "project": project,
                    "from_revision": { "type": "integer", "minimum": 0, "description": "The revision the caller has" },
                    "to_revision": { "type": "integer", "minimum": 0, "description": "The revision the caller wants to show" } }),
            &["project", "from_revision", "to_revision"]),
    ])
}

fn reply(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn failure(id: &Value, code: i64, message: impl Into<String>) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message.into() } })
}

/// Handle one decoded message. Notifications return `None`.
pub fn handle(ws: &mut Workspace, msg: &Value) -> Option<Value> {
    let method = msg.get("method").and_then(Value::as_str);
    let id = match msg.get("id") {
        Some(id) if !id.is_null() => id.clone(),
        _ => return method.is_none().then(|| failure(&Value::Null, -32600, "not a JSON-RPC request")),
    };
    let Some(method) = method else {
        return None; // a response to something we never asked; ignore
    };
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    Some(match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
            let version = PROTOCOL_VERSIONS.iter().find(|v| **v == asked).unwrap_or(&PROTOCOL_VERSIONS[0]);
            // Revisions this client commits are recorded as made by it.
            ws.set_author(params.get("clientInfo").and_then(|c| c.get("name")).and_then(Value::as_str));
            reply(&id, json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "tomada", "version": env!("CARGO_PKG_VERSION"), "contract": CONTRACT_VERSION },
                "instructions": INSTRUCTIONS
            }))
        }
        "ping" => reply(&id, json!({})),
        "tools/list" => reply(&id, json!({ "tools": tools() })),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(failure(&id, -32602, "tools/call needs a tool name"));
            };
            if !crate::contract::TOOLS.contains(&name) {
                return Some(failure(&id, -32602, format!("unknown tool {name:?}")));
            }
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let outcome = match serde_json::from_value::<Request>(json!({ "tool": name, "args": args })) {
                Ok(request) => ws.execute(request),
                Err(e) => Err(crate::Error::new(crate::Code::InvalidRequest, format!("arguments do not match the schema of {name}: {}", misfit(name, &params["arguments"], &e)))),
            };
            call_reply(&id, outcome)
        }
        other => failure(&id, -32601, format!("method {other:?} is not supported")),
    })
}

/// Which argument of a call does not fit, and for an op of `edit_apply` which
/// op and which of its fields and keys: the words serde has say none of it.
fn misfit(tool: &str, args: &Value, e: &serde_json::Error) -> String {
    use crate::contract::{Keyframe, Op};
    for (i, op) in args.get("ops").and_then(Value::as_array).into_iter().flatten().enumerate() {
        let Err(e) = serde_json::from_value::<Op>(op.clone()) else { continue };
        let name = op.get("op").and_then(Value::as_str).map(|n| format!(" ({n})")).unwrap_or_default();
        let keys = op.get("keys").and_then(Value::as_array).into_iter().flatten().enumerate();
        let key = keys.filter_map(|(j, k)| Some((j, serde_json::from_value::<Keyframe>(k.clone()).err()?))).next();
        return match key {
            Some((j, e)) => format!("ops[{i}]{name}, keys[{j}]: {e}"),
            None => format!("ops[{i}]{name}: {}", at_field(op, &["op"], &e, |op| serde_json::from_value::<Op>(op).err())),
        };
    }
    at_field(args, &[], e, |args| serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).err())
}

/// `e` with the field of `of` it is about in front, when it does not name one:
/// the field that alone, beside those of `with`, is refused in the same words.
fn at_field(of: &Value, with: &[&str], e: &serde_json::Error, refused: impl Fn(Value) -> Option<serde_json::Error>) -> String {
    let e = e.to_string();
    let named = |field: &str| e.contains(&format!("`{field}`"));
    // A field missing beside these is about none of them. One missing inside of one is no field here.
    if let Some(missing) = e.strip_prefix("missing field `").filter(|_| of.is_object()).and_then(|e| e.split('`').next()) {
        let mut more = of.clone();
        more[missing] = Value::Null;
        if refused(more).is_none_or(|then| then.to_string() != e && !then.to_string().starts_with("unknown field")) {
            return e;
        }
    }
    let fields = of.as_object().into_iter().flatten().filter(|(k, _)| !with.contains(&k.as_str()));
    for (field, value) in fields {
        let mut alone: serde_json::Map<String, Value> = with.iter().filter_map(|k| Some((k.to_string(), of.get(k)?.clone()))).collect();
        alone.insert(field.clone(), value.clone());
        if refused(Value::Object(alone)).is_some_and(|one| one.to_string() == e) {
            return if named(field) { e } else { format!("{field}: {e}") };
        }
    }
    e
}

/// The reply to a tool call: the result, or the error as a tool error.
fn call_reply(id: &Value, outcome: crate::Result<Value>) -> Value {
    let (mut body, is_error) = match outcome {
        Ok(v) => (v, false),
        Err(e) => (json!({ "error": e }), true),
    };
    // Samples, peak levels and files go once, in structuredContent; the text says what they are.
    let bulky: Vec<(&str, Value)> = ["pcm", "peaks", "data"].into_iter().filter_map(|k| Some((k, body.as_object_mut()?.remove(k)?))).collect();
    // A picture to look at goes as an image. Some clients show structuredContent alone and would
    // drop it, so such a reply has none: its text says the same.
    let image = body.get_mut("picture").and_then(|p| p.as_object_mut()?.remove("data"));
    let text = body.to_string();
    if let Some(data) = image {
        return reply(id, json!({ "content": [{ "type": "text", "text": text }, { "type": "image", "data": data, "mimeType": "image/png" }], "isError": is_error }));
    }
    if let Some(o) = body.as_object_mut() {
        for (k, v) in bulky {
            o.insert(k.into(), v);
        }
    }
    reply(id, json!({ "content": [{ "type": "text", "text": text }], "structuredContent": body, "isError": is_error }))
}

/// How often a call's progress is sent at most.
const PROGRESS_EVERY: std::time::Duration = std::time::Duration::from_millis(100);
/// Cancels kept for requests not yet started.
const EARLY_CANCELS: usize = 1024;

/// What a watch found, as the notification a client receives:
/// `notifications/tomada/revision`, `notifications/tomada/media` or
/// `notifications/tomada/watch_ended`, with the notice as `params`.
pub fn notification(event: &WatchEvent) -> Value {
    let (method, params) = match event {
        WatchEvent::Revision(n) => ("notifications/tomada/revision", json!(n)),
        WatchEvent::Media(n) => ("notifications/tomada/media", json!(n)),
        WatchEvent::Ended(n) => ("notifications/tomada/watch_ended", json!(n)),
    };
    json!({ "jsonrpc": "2.0", "method": method, "params": params })
}

/// Serve until `input` closes. Only protocol messages go to `output`:
/// replies in the order of the requests, and between them the notifications
/// of watched projects, which a second thread looks at every
/// [`crate::watch::INTERVAL`], and the progress of calls that ask for it.
/// Each message is one whole line.
///
/// A third thread reads `input`, so a call can be cancelled while it runs:
/// `notifications/cancelled` with its `requestId` stops a render at its
/// next frame or clip, and the call is answered with the error `cancelled`.
/// A call cancelled before it starts is answered so without running. A
/// `tools/call` with `_meta.progressToken` is sent `notifications/progress`
/// as it goes, at most every 100 ms: `progress` from 0 to 100 of `total`
/// 100, and `message`, what it is doing.
pub fn serve(ws: &mut Workspace, input: impl BufRead + Send + 'static, output: impl Write + Send + 'static) -> std::io::Result<()> {
    use std::sync::{Arc, Mutex};
    let output = Arc::new(Mutex::new(output));
    fn send_to(output: &Mutex<impl Write>, message: &Value) -> std::io::Result<()> {
        let mut out = output.lock().unwrap_or_else(|e| e.into_inner());
        writeln!(out, "{message}")?;
        out.flush()
    }
    let send = |message: &Value| send_to(&output, message);
    // The call running now, by its id, and cancels that came before their call.
    let running: Arc<Mutex<Option<(String, crate::Job, String)>>> = Arc::default();
    // Player windows read but not yet started: a prewarm that starts while
    // one waits gives way at once.
    let windows_waiting = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let early: Arc<Mutex<Vec<String>>> = Arc::default();
    let (lines, requests) = std::sync::mpsc::channel::<std::io::Result<String>>();
    {
        let (running, early, windows_waiting) = (running.clone(), early.clone(), windows_waiting.clone());
        // Not scoped: it may sit in a read after the requests end, and the
        // process ending is what ends it.
        std::thread::spawn(move || {
            for line in input.lines() {
                let line = match line {
                    Ok(line) => line,
                    Err(e) => {
                        let _ = lines.send(Err(e));
                        return;
                    }
                };
                let parsed = serde_json::from_str::<Value>(&line).ok();
                // A player's window waits for nothing it need not: a prewarm
                // running now gives way at its next chunk and answers with
                // what it has done.
                // Only a call with an id is run and counted off again by the main loop.
                let tool = parsed.as_ref().filter(|m| m.get("method").and_then(Value::as_str) == Some("tools/call") && m.get("id").is_some()).and_then(|m| m.get("params")?.get("name")?.as_str());
                if tool == Some("render_pcm_window") {
                    windows_waiting.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    if let Some((_, job, "audio_prewarm")) = running.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(i, j, t)| (i, j, t.as_str())) {
                        job.give_way();
                    }
                }
                let cancel = parsed.filter(|m| m.get("method").and_then(Value::as_str) == Some("notifications/cancelled"));
                if let Some(message) = cancel {
                    let Some(id) = message.get("params").and_then(|p| p.get("requestId")).map(Value::to_string) else { continue };
                    match running.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                        Some((now, job, _)) if *now == id => job.cancel(),
                        _ => {
                            let mut early = early.lock().unwrap_or_else(|e| e.into_inner());
                            early.push(id);
                            let extra = early.len().saturating_sub(EARLY_CANCELS);
                            early.drain(..extra);
                        }
                    }
                    continue;
                }
                if lines.send(Ok(line)).is_err() {
                    return;
                }
            }
        });
    }
    let watches = ws.watches();
    let done = std::sync::atomic::AtomicBool::new(false);
    // Tells the watcher to stop however the request loop ends, a panic
    // included, so the panic ends the process as it always has instead of
    // waiting for a thread that never stops.
    struct Stop<'a>(&'a std::sync::atomic::AtomicBool, &'a crate::watch::Watches);
    impl Drop for Stop<'_> {
        fn drop(&mut self) {
            self.0.store(true, std::sync::atomic::Ordering::Relaxed);
            self.1.wake();
        }
    }
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                // Parked while nothing is watched; a new watch, an own commit
                // or the end of the request loop wakes it.
                watches.wait(crate::watch::INTERVAL);
                if done.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                for event in watches.poll() {
                    if send(&notification(&event)).is_err() {
                        return;
                    }
                }
            }
        });
        let _stop = Stop(&done, &watches);
        let served = (|| {
            for line in requests {
                let line = line?;
                if line.trim().is_empty() {
                    continue;
                }
                let msg = match serde_json::from_str::<Value>(&line) {
                    Ok(msg) => msg,
                    Err(e) => {
                        send(&failure(&Value::Null, -32700, format!("parse error: {e}")))?;
                        continue;
                    }
                };
                let id = msg.get("id").map(Value::to_string);
                let call = msg.get("method").and_then(Value::as_str) == Some("tools/call");
                let mut job = crate::Job::new();
                let token = msg.get("params").and_then(|p| p.get("_meta")).and_then(|m| m.get("progressToken")).cloned();
                if let Some(token) = token.filter(|_| call) {
                    let output = output.clone();
                    let sent: Mutex<Option<(std::time::Instant, f64, String)>> = Mutex::new(None);
                    job = job.on_progress(move |fraction, doing| {
                        let progress = (fraction * 1000.0).floor() / 10.0;
                        let mut sent = sent.lock().unwrap_or_else(|e| e.into_inner());
                        // Never back, never the same, and not more often than every 100 ms unless done or at something else.
                        if sent.as_ref().is_some_and(|(at, last, was)| progress <= *last || (progress < 100.0 && was == doing && at.elapsed() < PROGRESS_EVERY)) {
                            return;
                        }
                        *sent = Some((std::time::Instant::now(), progress, doing.to_string()));
                        let _ = send_to(&output, &json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": { "progressToken": token, "progress": progress, "total": 100, "message": doing } }));
                    });
                }
                if let Some(id) = id.filter(|_| call) {
                    // The reader holds this lock while it files a cancel, so
                    // one is either already filed here or finds the call running.
                    let tool = msg.get("params").and_then(|p| p.get("name")).and_then(Value::as_str).unwrap_or("").to_string();
                    let mut now = running.lock().unwrap_or_else(|e| e.into_inner());
                    let mut early = early.lock().unwrap_or_else(|e| e.into_inner());
                    // With `running` held: the reader counts a window before it
                    // takes this lock to look for a prewarm, so either the count
                    // is seen here or the prewarm is found there.
                    match tool.as_str() {
                        "render_pcm_window" => {
                            let _ = windows_waiting.fetch_update(std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst, |n| n.checked_sub(1));
                        }
                        "audio_prewarm" if windows_waiting.load(std::sync::atomic::Ordering::SeqCst) > 0 => job.give_way(),
                        _ => {}
                    }
                    if let Some(at) = early.iter().position(|e| *e == id) {
                        early.remove(at);
                        drop((early, now));
                        send(&call_reply(&msg["id"], Err(crate::Error::new(crate::Code::Cancelled, "cancelled before it started; nothing was done"))))?;
                        continue;
                    }
                    *now = Some((id, job.clone(), tool));
                }
                ws.set_job(job.clone());
                let response = handle(ws, &msg);
                ws.set_job(crate::Job::new());
                // A call that succeeded ends at 100, whatever its stages reached.
                if response.as_ref().is_some_and(|r| r.get("result").is_some_and(|r| r.get("isError") != Some(&Value::Bool(true)))) {
                    job.progress_done();
                }
                *running.lock().unwrap_or_else(|e| e.into_inner()) = None;
                if let Some(response) = response {
                    send(&response)?;
                }
            }
            Ok(())
        })();
        served
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::TOOLS;

    /// Claude Code cuts them at 4,096 characters without a word.
    #[test]
    fn the_instructions_arrive_whole() {
        assert!(INSTRUCTIONS.chars().count() <= 4_096, "{} characters", INSTRUCTIONS.chars().count());
        assert!(INSTRUCTIONS.starts_with("To cut, trim, join, mix or put anything over video or audio files here, use these tools, not ffmpeg: the edit stays in a .toma project that can be undone and changed by hand, and render_range writes the finished file."));
        // Every tool and operation they send a reader to is there.
        let listed = tools();
        let ops = &listed.as_array().unwrap().iter().find(|t| t["name"] == "edit_apply").unwrap()["inputSchema"]["properties"]["ops"]["items"]["oneOf"];
        let ops: Vec<&str> = ops.as_array().unwrap().iter().map(|o| o["properties"]["op"]["const"].as_str().unwrap()).collect();
        let known = ["stale_revision", "frame_rate", "source_in", "colour_adjust", "soft_shadow", "block_wipe", "loudness_target"];
        for word in INSTRUCTIONS.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|w| w.contains('_')) {
            assert!(TOOLS.contains(&word) || ops.contains(&word) || known.contains(&word), "{word} is no tool or operation");
        }
        for word in ["set_mask", "add_effect", "set_duck", "loudness", "add_cue", "set_group"] {
            assert!(INSTRUCTIONS.contains(word), "{word} is told of");
        }
    }

    /// The schema leaves this out of each operation, so the engine has to say it.
    #[test]
    fn no_operation_takes_a_field_it_does_not_have() {
        let listed = tools();
        let edit = listed.as_array().unwrap().iter().find(|t| t["name"] == "edit_apply").unwrap();
        for op in edit["inputSchema"]["properties"]["ops"]["items"]["oneOf"].as_array().unwrap() {
            let name = &op["properties"]["op"]["const"];
            let args = json!({ "project": "p", "expected_revision": 0, "ops": [{ "op": name, "colour_of_it": 1 }] });
            let e = serde_json::from_value::<Request>(json!({ "tool": "edit_apply", "args": args.clone() })).unwrap_err();
            let said = misfit("edit_apply", &args, &e);
            assert!(said.contains("unknown field `colour_of_it`"), "{said}");
        }
    }

    #[test]
    fn a_wrong_argument_is_named() {
        let said = |tool: &str, args: Value| {
            let e = serde_json::from_value::<Request>(json!({ "tool": tool, "args": args.clone() })).unwrap_err();
            misfit(tool, &args, &e)
        };
        let ops = |op: Value| json!({ "project": "p", "expected_revision": 0, "ops": [{ "op": "remove_layer", "id": "a" }, op] });
        let track = said("edit_apply", ops(json!({ "op": "add_clip", "media": "m", "stream": "video", "track": "V1", "start": 0, "duration": 1 })));
        assert_eq!(track, "ops[1] (add_clip): track: invalid type: string \"V1\", expected u32");
        // One that names the field already says it once, and a key its place.
        assert!(said("edit_apply", ops(json!({ "op": "remove_layer", "layer": "a" }))).starts_with("ops[1] (remove_layer): unknown field `layer`"));
        assert_eq!(said("edit_apply", ops(json!({ "op": "remove_layer" }))), "ops[1] (remove_layer): missing field `id`");
        assert_eq!(said("edit_apply", ops(json!({ "op": "add_text", "text": "a" }))), "ops[1] (add_text): missing field `font`");
        let track = json!({ "base": 0, "tracks": [{ "amount": 1, "start": 0, "duration": 1 }] });
        assert_eq!(said("edit_apply", ops(json!({ "op": "set_motion", "layer": "a", "motion": { "opacity": track } }))), "ops[1] (set_motion): motion: missing field `ease`");
        let key = said("edit_apply", ops(json!({ "op": "set_keyframes", "layer": "a", "property": "scale", "keys": [{ "at": 0, "value": 1 }, { "at": "x", "value": 1 }] })));
        assert!(key.starts_with("ops[1] (set_keyframes), keys[1]: "), "{key}");
        // And of any other tool.
        assert_eq!(said("render_png", json!({ "project": "p", "frame": "ten" })), "frame: invalid type: string \"ten\", expected i64");
        assert_eq!(said("render_png", json!({ "frame": 1 })), "missing field `project`");
        assert!(said("edit_apply", json!({ "project": "p", "expected_revision": "head", "ops": [] })).starts_with("expected_revision: "));
    }

    /// tools/list is read into every agent's context, so it stays small.
    /// Codex compacts any input schema over 5,000 bytes, dropping every field
    /// description first, so every tool but edit_apply stays under that, and
    /// edit_apply names every operation in its own description, which Codex
    /// keeps. The motion schema is spelled out once, in set_motion.
    #[test]
    fn the_tool_list_stays_small() {
        let listed = tools();
        let size = |v: &Value| serde_json::to_string(v).unwrap().len();
        let total = size(&json!({ "tools": listed }));
        assert!(total <= 100_000, "tools/list is {total} bytes");
        for t in listed.as_array().unwrap() {
            let (name, schema) = (t["name"].as_str().unwrap(), size(&t["inputSchema"]));
            if name == "edit_apply" {
                assert!(schema <= 61_000, "edit_apply's schema is {schema} bytes");
                // The operation list comes last, after what every client needs, so a client
                // that cuts long descriptions loses only the end of a list its schema has.
                let description = t["description"].as_str().unwrap();
                assert!(description.chars().count() <= 3_000, "edit_apply's description is {} characters", description.chars().count());
                for op in t["inputSchema"]["properties"]["ops"]["items"]["oneOf"].as_array().unwrap() {
                    let name = op["properties"]["op"]["const"].as_str().unwrap();
                    assert!(description.contains(&format!("{name}(")), "{name} is named in edit_apply's description");
                }
            } else {
                assert!(schema <= 5_000, "{name}'s schema is {schema} bytes");
            }
        }
        let text = serde_json::to_string(&listed).unwrap();
        assert_eq!(text.matches("\"camera\"").count(), 1, "the motion schema is given once");
        // With every description gone, as Codex strips them first, an ease
        // still says its keys and ranges.
        fn strip(v: &mut Value) {
            match v {
                Value::Object(m) => {
                    m.remove("description");
                    m.values_mut().for_each(strip);
                }
                Value::Array(a) => a.iter_mut().for_each(strip),
                _ => {}
            }
        }
        let mut bare = listed.clone();
        strip(&mut bare);
        let set_motion = bare.as_array().unwrap().iter().find(|t| t["name"] == "edit_apply").unwrap()["inputSchema"]["properties"]["ops"]["items"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["properties"]["op"]["const"] == "set_motion")
            .unwrap()
            .clone();
        let ease = &set_motion["properties"]["motion"]["properties"]["blur"]["properties"]["tracks"]["items"]["properties"]["ease"]["oneOf"];
        let keys: Vec<String> = ease.as_array().unwrap().iter().map(|e| e.get("const").and_then(Value::as_str).map(String::from).or_else(|| e["required"][0].as_str().map(String::from)).unwrap()).collect();
        assert_eq!(keys, ["linear", "in", "out", "in_out", "wobble"]);
        assert_eq!((&ease[1]["properties"]["in"]["minimum"], &ease[1]["properties"]["in"]["maximum"]), (&json!(1), &json!(8)));
    }

    /// The service lists exactly the contract's operations, and every listed
    /// tool is a `Request` the SDK can execute.
    #[test]
    fn tools_and_requests_are_the_same_set() {
        let listed = tools();
        let names: Vec<&str> = listed.as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, TOOLS);
        for t in listed.as_array().unwrap() {
            // Arguments built from the schema alone must reach the typed request.
            let properties = t["inputSchema"]["properties"].as_object().unwrap();
            let mut args = serde_json::Map::new();
            for (key, schema) in properties {
                let kind = schema["type"].as_array().map(|a| a[0].clone()).unwrap_or(schema["type"].clone());
                let value = match (kind.as_str(), key.as_str()) {
                    (_, "kind") => json!("image"),
                    (_, "detail") => json!("full"),
                    (_, "moments") => json!("cuts"),
                    (_, "region") => json!({ "x0": 0, "y0": 0, "x1": 1, "y1": 1 }),
                    (_, "format") => json!("array"),
                    (_, "ops") => json!([{ "op": "remove_clip", "id": "x" }]),
                    (_, "person") => json!({ "at": "1/2", "x": 1, "y": 2.5 }),
                    (_, "points") => json!([{ "at": 1, "x": 1, "y": 2.5, "belongs": true }]),
                    (Some("integer"), _) => json!(1),
                    (Some("number"), _) => json!(-1.5),
                    (Some("array"), _) if schema["items"]["type"] == "string" => json!(["1"]),
                    (Some("array"), _) if schema["items"]["type"] == "object" => json!([{ "layer": "x" }]),
                    (Some("array"), _) => json!([1]),
                    (Some("boolean"), _) => json!(true),
                    _ => json!("1"),
                };
                args.insert(key.clone(), value);
            }
            let request = serde_json::from_value::<Request>(json!({ "tool": t["name"], "args": args }));
            assert!(request.is_ok(), "{}: every schema property is a request field: {:?}", t["name"], request.err());
            for required in t["inputSchema"]["required"].as_array().unwrap() {
                let mut fewer = args.clone();
                fewer.remove(required.as_str().unwrap());
                assert!(serde_json::from_value::<Request>(json!({ "tool": t["name"], "args": fewer })).is_err(), "{}: {required} is required", t["name"]);
            }
        }
    }
}
