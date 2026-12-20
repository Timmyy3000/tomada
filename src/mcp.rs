//! MCP over stdio: newline-delimited JSON-RPC 2.0. Tools map one to one onto
//! [`Request`] variants, so the service can do nothing the SDK cannot.

use std::io::{BufRead, Write};

use serde_json::{json, Value};

use crate::contract::{Request, CONTRACT_VERSION};
use crate::Workspace;

const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Tomada edits stills and cuts video in a .toma project file. All paths are relative to the workspace root. \
Every edit names the revision it expects; on stale_revision read project_status and retry. A batch commits completely or not at all, and repeating a batch_id returns the saved result instead of editing twice. \
Stills: project_create, asset_import (a PNG and an OTF/TTF font), edit_apply with set_background and add_title, render_png, then layer_inspect to check where the ink landed. \
Video: project_create with frame_rate, media_import each file, edit_apply with add_clip (picture and sound are separate clips; leave out the audio clip for a muted insert), \
timeline_inspect to read the exact frame and sample boundaries, render_range to preview a range with sound. \
Times are exact seconds, written as an integer or a fraction string such as \"3/2\"; a frame is 1/frame_rate seconds. \
To try an alternative, branch_create from any revision and edit_apply with that branch; other versions are untouched. render_compare checks two revisions frame by frame and sample by sample. \
timeline_export writes a cuts-only timeline for another editor and reports what survived, what was approximated and what was dropped.";

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": { "type": "object", "properties": properties, "required": required, "additionalProperties": false }
    })
}

pub fn tools() -> Value {
    let project = json!({ "type": "string", "description": "Project file path relative to the workspace root, ending in .toma" });
    let revision = json!({ "type": "integer", "description": "Revision to read. Defaults to the head." });
    let expected = json!({ "type": "integer", "description": "The head revision this edit was planned against. The edit is refused if the head has moved." });
    let time = |what: &str| json!({ "type": ["string", "integer"], "description": format!("{what}. Exact seconds: an integer or a fraction string such as \"3/2\" or \"1001/30000\".") });
    let branch = json!({ "type": "string", "description": "Branch to edit. Default main. Create others with branch_create." });
    let range_start = time("Start of the range, widened to a whole frame. Default 0");
    let range_end = time("End of the range (exclusive), widened to a whole frame. Default the end of the timeline");
    let title_fields = json!({
        "text": { "type": "string", "description": "One line, 1 to 512 characters. Every character needs a glyph in the font." },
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
    let ops = json!({
        "type": "array",
        "minItems": 1,
        "description": "Operations applied in order as one revision.",
        "items": { "oneOf": [
            { "type": "object", "description": "Use an imported image as the still, stretched to the canvas. null clears it.",
              "properties": { "op": { "const": "set_background" }, "asset": { "type": ["string", "null"], "description": "hash of an imported image asset" } },
              "required": ["op", "asset"], "additionalProperties": false },
            with(json!({ "id": { "type": "string", "description": "Optional layer id. Assigned and returned when omitted." },
                         "index": { "type": "integer", "minimum": 0, "description": "Paint order position. Top when omitted." } }),
                 "add_title", &["op", "text", "font", "size_px", "x", "y"]),
            with(json!({ "id": { "type": "string", "description": "Layer to change. Only the fields given are changed." } }), "update_title", &["op", "id"]),
            { "type": "object", "properties": { "op": { "const": "remove_layer" }, "id": { "type": "string" } }, "required": ["op", "id"], "additionalProperties": false },
            { "type": "object", "description": "Place one stream of an imported media file on the timeline. It occupies start .. start + duration (end exclusive) and plays the source from source_in. Picture and sound are separate clips.",
              "properties": { "op": { "const": "add_clip" },
                "id": { "type": "string", "description": "Optional clip id. Assigned and returned when omitted." },
                "media": { "type": "string", "description": "hash of an imported media file" },
                "stream": { "enum": ["video", "audio"] },
                "track": { "type": "integer", "minimum": 0, "maximum": 63, "description": "Default 0. Video: the highest track with a clip at a given time fills the canvas. Audio: all tracks are summed. Clips on one track cannot overlap." },
                "start": time("Timeline position"),
                "source_in": time("Where in the source the clip begins. Default 0"),
                "duration": time("Length of the clip") },
              "required": ["op", "media", "stream", "start", "duration"], "additionalProperties": false },
            { "type": "object", "description": "Move a clip in time. Its source_in and duration stay the same. Give exactly one of start and delta_frames.",
              "properties": { "op": { "const": "move_clip" }, "id": { "type": "string" },
                "start": time("New timeline position"),
                "delta_frames": { "type": "integer", "description": "Timeline frames to move by. Negative is earlier: -6 moves the clip six frames earlier." } },
              "required": ["op", "id"], "additionalProperties": false },
            { "type": "object", "properties": { "op": { "const": "remove_clip" }, "id": { "type": "string" } }, "required": ["op", "id"], "additionalProperties": false }
        ] }
    });
    json!([
        tool("project_create", "Create an empty project with a fixed canvas size. Give frame_rate to get a timeline for video and audio clips. Fails if the file exists. Returns revision 0.",
            json!({ "project": project, "width": { "type": "integer", "minimum": 16, "maximum": 4096 }, "height": { "type": "integer", "minimum": 16, "maximum": 4096 },
                    "frame_rate": { "type": ["string", "integer"], "description": "Output frames per second, exact: 30, 24, or a fraction string such as \"30000/1001\". Fixed for the project." },
                    "audio_rate": { "type": "integer", "description": "Output samples per second. Default 48000. Only with frame_rate." } }),
            &["project", "width", "height"]),
        tool("project_status", "Read a project: the state at a revision (background, titles in paint order, timeline clips), its hash, every branch with its tip, embedded assets and linked media. head_revision is the tip of main.",
            json!({ "project": project, "revision": revision }), &["project"]),
        tool("asset_import", "Embed a PNG still or an OTF/TTF font from the workspace into the project. Returns its hash, which edits use to refer to it. Not an edit: the revision does not change.",
            json!({ "project": project, "path": { "type": "string", "description": "File path relative to the workspace root" }, "kind": { "enum": ["image", "font"] } }),
            &["project", "path", "kind"]),
        tool("edit_apply", "Commit a batch of operations as one new revision. All of them apply or none do. Returns the new revision and the operations as stored, including assigned layer ids. Repeating a call with the same batch_id returns the first result instead of editing twice.",
            json!({ "project": project, "expected_revision": expected, "ops": ops,
                    "batch_id": { "type": "string", "description": "Optional retry key, unique per intended edit" },
                    "label": { "type": "string", "description": "Optional short note on why the edit was made" },
                    "branch": branch }),
            &["project", "expected_revision", "ops"]),
        tool("edit_undo", "Undo the newest edit that has not been undone, whole batch at once, as a new revision. History is kept.",
            json!({ "project": project, "expected_revision": expected, "branch": branch }), &["project", "expected_revision"]),
        tool("history_list", "List every revision with its parent, stored operations and state hash, and every branch with its tip.", json!({ "project": project }), &["project"]),
        tool("render_png", "Render a revision to a PNG file inside the workspace. Returns the absolute path, pixel hash and the graphics adapter used.",
            json!({ "project": project, "output": { "type": "string", "description": "Output path relative to the workspace root, ending in .png. Its directory must exist." },
                    "revision": revision, "overwrite": { "type": "boolean", "description": "Replace an existing PNG at that path. Default false." } }),
            &["project", "output"]),
        tool("layer_inspect", "Measure a title as rendered: ink_bounds is the tight pixel box around the ink actually rasterised (the layer drawn alone at full opacity), with outline bounds, the advance line box and whether the title is clipped by the canvas. Ink bounds include x0 and y0 and exclude x1 and y1. To center visible ink, shift x and baseline y by the difference between the desired center and the midpoint of these bounds.",
            json!({ "project": project, "layer": { "type": "string", "description": "Layer id" }, "revision": revision }), &["project", "layer"]),
        tool("project_replay", "Rebuild the project from its stored operations alone and verify every revision's state hash on every branch.", json!({ "project": project }), &["project"]),
        tool("media_import", "Link a video or audio file from the workspace and index it. The file stays where it is: the project keeps its SHA-256, where it was seen, and its exact frame times and sample count. Returns the hash clips refer to, plus size, rates and source duration. Not an edit: the revision does not change. Importing a moved file again relinks it.",
            json!({ "project": project, "path": { "type": "string", "description": "File path relative to the workspace root (mp4, mov, mkv, webm, wav and similar)" } }),
            &["project", "path"]),
        tool("branch_create", "Start a named version at any saved revision, so it can be edited without changing the others. Then pass the name as branch to edit_apply with expected_revision set to the branch tip. Repeating the call is harmless.",
            json!({ "project": project, "name": { "type": "string", "description": "1 to 64 characters of a-z, A-Z, 0-9, '-' or '_'" },
                    "revision": { "type": "integer", "description": "The revision the new version starts from" } }),
            &["project", "name", "revision"]),
        tool("timeline_inspect", "Resolve a revision's timeline without rendering. Returns where each clip lands on the output grid (first frame or sample, exclusive end), the runs of output frames with the clip and source frames each shows, the source samples each audio clip plays, and warnings such as gaps or cuts that fall between frames.",
            json!({ "project": project, "revision": revision, "start": range_start, "end": range_end }), &["project"]),
        tool("render_range", "Render a time range of a revision to a video file with sound, inside the workspace. .mkv is lossless (FFV1 and float PCM) and decodes to exactly the hashed frames and samples; .mp4 is H.264 and AAC for viewing. Returns the frame and sample range rendered, hashes of the frames and the mix, and what each run of frames showed.",
            json!({ "project": project, "output": { "type": "string", "description": "Output path relative to the workspace root, ending in .mkv or .mp4. Its directory must exist." },
                    "revision": revision, "start": range_start, "end": range_end,
                    "overwrite": { "type": "boolean", "description": "Replace an existing file of the same type at that path. Default false." },
                    "frame_hashes": { "type": "boolean", "description": "Also return one hash per frame. Default false." } }),
            &["project", "output"]),
        tool("render_compare", "Render two revisions over the same range and compare them. differing_frames are frames whose pixels differ; affected_frames are frames the two timelines resolve to different sources; unexpected_frames differ without being affected and should be empty after a clean move. Audio is compared sample by sample. Frame ranges are [first, end) pairs.",
            json!({ "project": project, "a": { "type": "integer", "description": "First revision" }, "b": { "type": "integer", "description": "Second revision" }, "start": range_start, "end": range_end }),
            &["project", "a", "b"]),
        tool("timeline_export", "Write a revision as a cuts-only OpenTimelineIO (.otio) timeline that another editor can open: tracks, clips, gaps and links to the original media. Returns a report listing what survived exactly, what was approximated, what was baked and what was dropped. The project is not changed.",
            json!({ "project": project, "output": { "type": "string", "description": "Output path relative to the workspace root, ending in .otio. Its directory must exist." },
                    "revision": revision,
                    "overwrite": { "type": "boolean", "description": "Replace an existing .otio at that path. Default false." },
                    "absolute_media_paths": { "type": "boolean", "description": "Link media by absolute file URL instead of a path relative to the exported file. Default false." } }),
            &["project", "output"]),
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
            if !tools().as_array().unwrap().iter().any(|t| t["name"] == name) {
                return Some(failure(&id, -32602, format!("unknown tool {name:?}")));
            }
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let outcome = match serde_json::from_value::<Request>(json!({ "tool": name, "args": args })) {
                Ok(request) => ws.execute(request),
                Err(e) => Err(crate::Error::new(crate::Code::InvalidRequest, format!("arguments do not match the schema of {name}: {e}"))),
            };
            let (body, is_error) = match outcome {
                Ok(v) => (v, false),
                Err(e) => (json!({ "error": e }), true),
            };
            reply(&id, json!({ "content": [{ "type": "text", "text": body.to_string() }], "structuredContent": body, "isError": is_error }))
        }
        other => failure(&id, -32601, format!("method {other:?} is not supported")),
    })
}

/// Serve until stdin closes. Only protocol messages go to `output`.
pub fn serve(ws: &mut Workspace, input: impl BufRead, mut output: impl Write) -> std::io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(ws, &msg),
            Err(e) => Some(failure(&Value::Null, -32700, format!("parse error: {e}"))),
        };
        if let Some(response) = response {
            writeln!(output, "{response}")?;
            output.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::TOOLS;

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
                    (_, "ops") => json!([{ "op": "remove_clip", "id": "x" }]),
                    (Some("integer"), _) => json!(1),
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
