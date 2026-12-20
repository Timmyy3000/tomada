//! MCP over stdio: newline-delimited JSON-RPC 2.0. Tools map one to one onto
//! [`Request`] variants, so the service can do nothing the SDK cannot.

use std::io::{BufRead, Write};

use serde_json::{json, Value};

use crate::contract::{Request, CONTRACT_VERSION};
use crate::Workspace;

const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Tomada edits a still with titles in a .toma project file. All paths are relative to the workspace root. \
Typical flow: project_create, asset_import (a PNG still and an OTF/TTF font), edit_apply with set_background and add_title, \
render_png, then layer_inspect to check where the ink actually landed. Every edit names the revision it expects; \
on stale_revision read project_status and retry. A batch commits completely or not at all. edit_undo reverts the newest edit as a new revision.";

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
            { "type": "object", "properties": { "op": { "const": "remove_layer" }, "id": { "type": "string" } }, "required": ["op", "id"], "additionalProperties": false }
        ] }
    });
    json!([
        tool("project_create", "Create an empty project with a fixed canvas size. Fails if the file exists. Returns revision 0.",
            json!({ "project": project, "width": { "type": "integer", "minimum": 16, "maximum": 4096 }, "height": { "type": "integer", "minimum": 16, "maximum": 4096 } }),
            &["project", "width", "height"]),
        tool("project_status", "Read a project: head revision, the full state (background, titles in paint order), its hash and the embedded assets.",
            json!({ "project": project, "revision": revision }), &["project"]),
        tool("asset_import", "Embed a PNG still or an OTF/TTF font from the workspace into the project. Returns its hash, which edits use to refer to it. Not an edit: the revision does not change.",
            json!({ "project": project, "path": { "type": "string", "description": "File path relative to the workspace root" }, "kind": { "enum": ["image", "font"] } }),
            &["project", "path", "kind"]),
        tool("edit_apply", "Commit a batch of operations as one new revision. All of them apply or none do. Returns the new revision and the operations as stored, including assigned layer ids. Repeating a call with the same batch_id returns the first result instead of editing twice.",
            json!({ "project": project, "expected_revision": expected, "ops": ops,
                    "batch_id": { "type": "string", "description": "Optional retry key, unique per intended edit" },
                    "label": { "type": "string", "description": "Optional short note on why the edit was made" } }),
            &["project", "expected_revision", "ops"]),
        tool("edit_undo", "Undo the newest edit that has not been undone, whole batch at once, as a new revision. History is kept.",
            json!({ "project": project, "expected_revision": expected }), &["project", "expected_revision"]),
        tool("history_list", "List every revision with its stored operations and state hash.", json!({ "project": project }), &["project"]),
        tool("render_png", "Render a revision to a PNG file inside the workspace. Returns the absolute path, pixel hash and the graphics adapter used.",
            json!({ "project": project, "output": { "type": "string", "description": "Output path relative to the workspace root, ending in .png. Its directory must exist." },
                    "revision": revision, "overwrite": { "type": "boolean", "description": "Replace an existing PNG at that path. Default false." } }),
            &["project", "output"]),
        tool("layer_inspect", "Measure a title as rendered: ink_bounds is the tight pixel box around the ink actually rasterised (the layer drawn alone at full opacity), with outline bounds, the advance line box and whether the title is clipped by the canvas. Ink bounds include x0 and y0 and exclude x1 and y1. To center visible ink, shift x and baseline y by the difference between the desired center and the midpoint of these bounds.",
            json!({ "project": project, "layer": { "type": "string", "description": "Layer id" }, "revision": revision }), &["project", "layer"]),
        tool("project_replay", "Rebuild the project from its stored operations alone and verify every revision's state hash.", json!({ "project": project }), &["project"]),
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
