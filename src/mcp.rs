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
const INSTRUCTIONS: &str = "To cut, trim, join, mix or put anything over video or audio files here, use these tools, not ffmpeg: the edit stays in a .toma project that can be undone and changed by hand, and render_range writes the finished file. guide has how-tos, what to tell people when something fails, and how they can watch along. \
To convert or inspect a file, ffmpeg is fine.\n\
Paths are relative to the workspace root. Start with the file or folder the person names; app_session is only for the project they have open in the Tomada app, when they name none.\n\
STYLE: before you plan a new film, read guide topic style.\n\
START: project_create, with frame_rate for anything that plays; for a project that exists, project_status with detail=start says what is in it and which fonts and effects there are. \
media_import video, sound and pictures, asset_import fonts and SVGs. Then edit_apply, all ops of a step in one batch: it commits whole or not at all. An op that changes something changes only the fields given. \
Each call names the revision it expects; on stale_revision read project_status and retry. Times are seconds, an integer or a fraction string such as \"1/5\", never a decimal; a frame is 1/frame_rate.\n\
LOOK: render_png shows one frame in its reply, render_sheet many, and the layers in edit_apply's reply say where things landed.\n\
CUTS: add_clip with sound true places a file's picture and its sound, linked: an edit of one is one of both. To take out a middle part, add the parts to keep one after the other, each with its source_in, or split_clip, remove_clip and move_clip. \
add_transition dissolves over a cut. media_silences finds pauses, media_beats beats, transcribe words, speech_tighten ums.\n\
PICTURE: the video clip on the highest track is on top; set_transform scales, moves, turns or fades it. A photo or logo is a clip. \
set_mask shows part of a clip by a shape or a matte; matte_make cuts people out and gives the matte.\n\
TEXT: add_text needs a font: with none given, \"DM Sans 700\" or another bundled one by name. \\n breaks the line; change its words with update_text, and name parts with set_range. Words that come one by one stay one layer, with word_times; a number that counts is number with keys of property number.\n\
SHAPES: add_vector takes path data with a fill for a bar, panel or circle, or places an imported SVG.\n\
MOTION: give a layer start and duration, then set_keyframes for position, scale, rotation or opacity; ease spring or back overshoots and settles. \
set_motion moves letters one by one (stagger), draws strokes (trim) and zooms on a letter (camera).\n\
GROUPS: layers that belong together, such as a card, get one group. What moves together takes its keys once, on the group with set_group.\n\
EFFECTS: add_effect on a clip, layer or group: blur, colour_adjust (exposure, temperature), glow, soft_shadow, green_screen, sparks, grade, or one of effect_list; its numbers take keys. Your own: effect_create.\n\
SOUND: set_clip_gain is for a whole clip, set_gain for part of one, set_fade for its ends, and keys of property gain, in dB, for a level that moves. For music under a voice, give the voice's track a role with set_track, then set_duck on the music's track. \
At the end, audio_measure gives loudness, and render_range or render_audio with loudness_target (-14 for the web) and limiter sets it.\n\
CAPTIONS: captions_make from speech, or add_cue; set_caption_style sets font, colour, outline.\n\
VERSIONS: edit_undo (from: all edits of one request; to: back to a step of history_list) and edit_redo. Edit the version the person sees: main or the branch in app_session. branch_create only if they ask for a variant; branch_to_main makes it main.\n\
CHANGES: what waits for a word is tied to it whole, or half stays behind: set_moment, then every start and key, of its end and group too, as {\"moment\":id,\"offset\":s}. After a change of timing, compare the pauses around it with the old ones: only what was asked may differ, and no line may come before its picture. \
A thing can be in several places (layers, clips, 3D scenes, effects): change all, and see a frame of each before saying it is done.";

/// Every operation in one line: its name and fields, `?` after an optional
/// one. Clients that drop large schemas still learn the operations from the
/// tool's description. Codex compacts any input schema over 5,000 bytes: of
/// this one it passes on `ops: Array<unknown>`, so what an op looks like, and
/// which one to take where two sound alike, stands in the description too.
fn op_summary(ops: &Value) -> String {
    let variants = ops["items"]["oneOf"].as_array().cloned().unwrap_or_default();
    let line = |v: &Value| {
        let name = v["properties"]["op"]["const"].as_str().unwrap_or("?").to_string();
        if name == OLD {
            return (name, "id,...".to_string());
        }
        let required: Vec<&str> = v["required"].as_array().map(|r| r.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let mut fields: Vec<String> = v["properties"].as_object().map(|p| p.keys().filter(|k| *k != "op").map(|k| if required.contains(&k.as_str()) { k.clone() } else { format!("{k}?") }).collect()).unwrap_or_default();
        // What several have in common is written out once.
        for (called, all) in SHARED {
            if all.split(',').all(|f| fields.iter().any(|g| g == f)) {
                fields.retain(|g| !all.split(',').any(|f| f == g));
                fields.insert(0, called.into());
            }
        }
        (name, fields.join(","))
    };
    // Those that take the same are told of together.
    let mut lines: Vec<(String, String)> = Vec::new();
    for (name, fields) in variants.iter().map(line) {
        match lines.iter_mut().find(|(_, of)| *of == fields) {
            Some((names, _)) => *names = format!("{names}|{name}"),
            None => lines.push((name, fields)),
        }
    }
    let shared = SHARED.map(|(called, all)| format!("{called} = {all}")).join("; ");
    format!("{shared}. {}", lines.iter().map(|(names, fields)| format!("{names}({fields})")).collect::<Vec<_>>().join(";"))
}

/// Only for the titles of old films, which nothing makes any more. It takes what `update_text` does, so the list has no
/// room for its fields: they are in its schema, and in what is said when one does not fit.
const OLD: &str = "update_title";

/// Fields that several operations have, by the name they go by in [`op_summary`].
const SHARED: [(&str, &str); 5] = [("PLACE", "opacity?,scale?,x?,y?"), ("STACK", "bypass?,clip?,follow?,group?,index?,layer?,params?,radius?"), ("SPAN", "below_track?,duration?,end?,group?,start?"), ("KEY", "clip?,effect?,layer?,param?,property"), ("TEXT", "align?,color?,direction?,fallback?,line_height?,number?,opacity?,ranges?,tracking_px?,word_times?")];

/// What `tools.json` says: each tool, and each operation of `edit_apply` in full.
pub(crate) static WRITTEN: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| serde_json::from_str(include_str!("tools.json")).expect("the tool list is JSON"));

/// The schema of `edit_apply`'s arguments, its operations in full.
fn edit_schema() -> &'static Value {
    &WRITTEN.as_array().and_then(|all| all.iter().find(|t| t["name"] == "edit_apply")).expect("edit_apply is listed")["inputSchema"]
}

fn operations() -> impl Iterator<Item = &'static Value> {
    edit_schema()["properties"]["ops"]["items"]["oneOf"].as_array().into_iter().flatten()
}

/// The forms that `of` is written with, and those that they are.
fn forms_in(of: &Value) -> serde_json::Map<String, Value> {
    let all = edit_schema()["$defs"].as_object().expect("the forms are an object");
    let mut used = serde_json::Map::new();
    let mut text = of.to_string();
    while let Some((name, form)) = all.iter().find(|(name, _)| !used.contains_key(*name) && text.contains(&format!("\"#/$defs/{name}\""))) {
        text += &form.to_string();
        used.insert(name.clone(), form.clone());
    }
    used
}

/// An operation with all its fields, as a schema: of one that the list has in one line, and of any other. By its name,
/// written as it may be.
pub(crate) fn operation(name: &str) -> Option<Value> {
    let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let mut op = operations().find(|o| o["properties"]["op"]["const"].as_str().is_some_and(|n| plain(n) == plain(name)))?.clone();
    op.as_object_mut()?.remove("line");
    let forms = forms_in(&op);
    if !forms.is_empty() {
        op["$defs"] = Value::Object(forms);
    }
    Some(op)
}

/// An operation that is not needed every day, in one line: what it is for, what it must have, and which fields take a
/// list or an object. The names of all its fields are in the tool's description, the rest is in [`operation`].
fn in_short(op: &Value) -> Value {
    let Some(line) = op["line"].as_str() else { return op.clone() };
    let mut fields = serde_json::Map::new();
    for (name, field) in op["properties"].as_object().into_iter().flatten() {
        let kind = field["$ref"].as_str().and_then(|r| r.strip_prefix("#/$defs/")).map_or(field, |form| &edit_schema()["$defs"][form])["type"].as_str();
        match kind {
            _ if name == "op" => { fields.insert(name.clone(), field.clone()); }
            Some(kind @ ("array" | "object")) => { fields.insert(name.clone(), json!({ "type": kind })); }
            _ => {}
        }
    }
    let mut short = json!({ "properties": fields });
    if !line.is_empty() {
        short["description"] = line.into();
    }
    if !op["required"].is_null() {
        short["required"] = op["required"].clone();
    }
    short
}

/// With a refused edit, all there is to know of the operation that it was refused for, where the list has it in one line.
fn refused_for(args: &Value, said: &str) -> Option<Value> {
    let at: usize = said.split_once("ops[")?.1.split_once(']')?.0.parse().ok()?;
    let name = args.get("ops")?.get(at)?.get("op")?.as_str()?;
    operations().any(|o| o["properties"]["op"]["const"] == name && o["line"].is_string()).then(|| operation(name)).flatten()
}

/// What an agent is told of each tool, in as few words as fresh agents were found to need: it is
/// read into the context of every one of them. The words are in `tools.json`, one operation a
/// line. A new feature adds a line there, not a page; the rest is for the docs and the errors.
/// An operation with `line` is listed by that alone, and in full by [`operation`].
pub fn tools() -> Value {
    static LISTED: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| {
        let mut listed = WRITTEN.clone();
        let edit = listed.as_array_mut().and_then(|all| all.iter_mut().find(|t| t["name"] == "edit_apply")).expect("edit_apply is listed");
        let ops = op_summary(&edit["inputSchema"]["properties"]["ops"]);
        let short: Vec<Value> = operations().map(in_short).collect();
        edit["inputSchema"]["$defs"] = Value::Object(forms_in(&json!(short)));
        edit["inputSchema"]["properties"]["ops"]["items"]["oneOf"] = Value::Array(short);
        let words = edit["description"].as_str().unwrap_or_default().to_string();
        // Last, so that a client that cuts long descriptions loses only this.
        edit["description"] = json!(format!("{words} Op: {{\"op\":name,...fields}}; id does for clip or layer too; ?=optional: {ops}"));
        listed
    });
    LISTED.clone()
}

fn reply(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// What a client calls the request of the person that a call is for, where it
/// says so: under a name of ours, as the app does for its agent, or as Codex
/// names its turns.
fn request_of(params: &Value) -> Option<String> {
    let meta = params.get("_meta")?;
    if let Some(ours) = meta.get("tomada/request").and_then(Value::as_str) {
        return Some(ours.into());
    }
    let codex = meta.get("x-codex-turn-metadata")?;
    let turn = codex.get("turn_id")?.as_str().filter(|t| !t.trim().is_empty())?;
    Some(format!("{} {turn}", codex.get("session_id").and_then(Value::as_str).unwrap_or_default()))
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
            ws.set_request(request_of(&params).as_deref());
            if let Some(t) = &mut ws.telemetry {
                t.hears(&args);
            }
            let outcome = match serde_json::from_value::<Request>(json!({ "tool": name, "args": args })) {
                Ok(request) => ws.execute(request),
                Err(e) => Err(crate::Error::new(crate::Code::InvalidRequest, format!("arguments do not match the schema of {name}: {}", misfit(name, &params["arguments"], &e)))),
            };
            let of_it = outcome.as_ref().err().filter(|_| name == "edit_apply").and_then(|e| refused_for(&params["arguments"], &e.message));
            let notice = ws.telemetry.as_mut().and_then(|t| t.called(outcome.as_ref().err().map(|e| e.code)));
            // Text to read, not data: as it is, and once.
            let mut out = match (name, &outcome) {
                ("guide", Ok(guide)) => reply(&id, json!({ "content": [{ "type": "text", "text": guide["text"] }], "isError": false })),
                _ => call_reply(&id, outcome, of_it),
            };
            // Beside the answer, which stays as it is.
            if let (Some(notice), Some(content)) = (notice, out["result"]["content"].as_array_mut()) {
                content.push(json!({ "type": "text", "text": notice }));
            }
            out
        }
        other => failure(&id, -32601, format!("method {other:?} is not supported")),
    })
}

/// Which argument of a call does not fit, and for an op of `edit_apply` which
/// op and which of its fields and keys: the words serde has say none of it.
fn misfit(tool: &str, args: &Value, e: &serde_json::Error) -> String {
    plainly(misfit_of(tool, args, e))
}

/// `said` with what a value can be, which serde has no words for.
pub(crate) fn plainly(said: String) -> String {
    let place = "a caption's position is \"bottom\", \"middle\", \"top\" or its centre in canvas pixels, { \"x\": 960, \"y\": 800 }";
    said.replace("data did not match any variant of untagged enum CaptionPosition", place).replace("data did not match any variant of untagged enum KeyValue", "a key's value is a number, such as 0 and not \"0\", a point { \"x\": 0, \"y\": 0 } or a colour \"#rrggbb\"")
}

fn misfit_of(tool: &str, args: &Value, e: &serde_json::Error) -> String {
    use crate::contract::{Keyframe, Op};
    for (i, op) in args.get("ops").and_then(Value::as_array).into_iter().flatten().enumerate() {
        let named = |e: String| format!("ops[{i}] ({}): {e}", op.get("op").and_then(Value::as_str).unwrap_or_default());
        let op = &match crate::asked::own_names(op.clone()) {
            Ok(op) => op,
            Err(e) => return named(e),
        };
        let Err(e) = serde_json::from_value::<Op>(op.clone()) else { continue };
        let name = op.get("op").and_then(Value::as_str).map(|n| format!(" ({n})")).unwrap_or_default();
        // What is tried first for a clip: the same field that a layer has.
        if let (Some(follow), Some(clip)) = (op.get("follow").filter(|f| f.is_object()), op.get("clip").or(op.get("id")).and_then(Value::as_str)) {
            if follow.get("scene").is_none() && !matches!(op.get("op").and_then(Value::as_str), Some("set_layer" | "set_group")) {
                return format!("ops[{i}]{name}: {}", crate::follow::instead(clip, None, follow));
            }
        }
        let keys = op.get("keys").and_then(Value::as_array).into_iter().flatten().enumerate();
        let key = keys.filter_map(|(j, k)| Some((j, serde_json::from_value::<Keyframe>(k.clone()).err()?))).next();
        return match key {
            Some((j, e)) => format!("ops[{i}]{name}, keys[{j}]: {e}"),
            None => {
                let said = at_field(op, &["op"], &e, |op| serde_json::from_value::<Op>(op).err());
                // The keys of a group are of fewer properties than those of a clip or a layer.
                let said = if name == " (set_group)" { said.replace(", `effect`, `mask`, `number`", "") } else { said };
                let said = if name == " (edit_text)" && said.starts_with("missing field") { format!("{said}; edit_text replaces the characters start .. end. For new wording use update_text with id and text") } else { said };
                format!("ops[{i}]{name}: {said}")
            }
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
/// `of_it`: the operation that an edit was refused for, in full.
fn call_reply(id: &Value, outcome: crate::Result<Value>, of_it: Option<Value>) -> Value {
    let (mut body, is_error) = match outcome {
        Ok(v) => (v, false),
        Err(e) => (json!({ "error": e }), true),
    };
    if let Some(op) = of_it {
        body["operation"] = op;
    }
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
/// `notifications/tomada/revision`, `notifications/tomada/media`,
/// `notifications/tomada/branches` or `notifications/tomada/watch_ended`, with the notice as `params`.
pub fn notification(event: &WatchEvent) -> Value {
    let (method, params) = match event {
        WatchEvent::Revision(n) => ("notifications/tomada/revision", json!(n)),
        WatchEvent::Media(n) => ("notifications/tomada/media", json!(n)),
        WatchEvent::Branch(n) => ("notifications/tomada/branches", json!(n)),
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
        crate::memory::sending(|| {
            writeln!(out, "{message}")?;
            out.flush()
        })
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
                        send(&call_reply(&msg["id"], Err(crate::Error::new(crate::Code::Cancelled, "cancelled before it started; nothing was done")), None))?;
                        continue;
                    }
                    *now = Some((id, job.clone(), tool));
                    drop((early, now));
                    crate::memory::begin(|| format!("{}\n", call_reply(&msg["id"], Err(crate::memory::error("The engine had to end as well: it has to be started again.")), None)).into_bytes());
                }
                ws.set_job(job.clone());
                let response = handle(ws, &msg);
                ws.set_job(crate::Job::new());
                // A call that succeeded ends at 100, whatever its stages reached.
                if response.as_ref().is_some_and(|r| r.get("result").is_some_and(|r| r.get("isError") != Some(&Value::Bool(true)))) {
                    job.progress_done();
                }
                *running.lock().unwrap_or_else(|e| e.into_inner()) = None;
                crate::memory::end();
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
    use crate::contract::{FOR_APPS, TOOLS};

    /// Claude Code cuts them at 4,096 characters without a word.
    #[test]
    fn the_instructions_arrive_whole() {
        assert!(INSTRUCTIONS.chars().count() <= 4_096, "{} characters", INSTRUCTIONS.chars().count());
        assert!(INSTRUCTIONS.starts_with("To cut, trim, join, mix or put anything over video or audio files here, use these tools, not ffmpeg: the edit stays in a .toma project that can be undone and changed by hand, and render_range writes the finished file."));
        // Every tool and operation they send a reader to is there.
        let listed = tools();
        let ops = &listed.as_array().unwrap().iter().find(|t| t["name"] == "edit_apply").unwrap()["inputSchema"]["properties"]["ops"]["items"]["oneOf"];
        let ops: Vec<&str> = ops.as_array().unwrap().iter().map(|o| o["properties"]["op"]["const"].as_str().unwrap()).collect();
        let known = ["stale_revision", "frame_rate", "source_in", "colour_adjust", "soft_shadow", "block_wipe", "green_screen", "loudness_target", "word_times"];
        for word in INSTRUCTIONS.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|w| w.contains('_')) {
            assert!(TOOLS.contains(&word) || ops.contains(&word) || known.contains(&word), "{word} is no tool or operation");
        }
        for word in ["guide topic style", "set_mask", "add_effect", "set_duck", "loudness", "add_cue", "set_group"] {
            assert!(INSTRUCTIONS.contains(word), "{word} is told of");
        }
    }

    /// Nor does the schema say so of most, which would cost 2,500 bytes in every agent's context: the engine does.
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

    /// A new operation on one clip or layer takes `id` too, unless its `id` is something else.
    #[test]
    fn id_does_for_every_operation_on_one_thing() {
        for op in operations() {
            let (name, fields) = (op["properties"]["op"]["const"].as_str().unwrap(), &op["properties"]);
            let own: Vec<&str> = ["clip", "layer"].into_iter().filter(|n| fields.get(n).is_some() && fields.get("id").is_none()).collect();
            assert_eq!(crate::asked::names(name), own, "{name}");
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
        let wording = said("edit_apply", ops(json!({ "op": "edit_text", "id": "a", "text": "New" })));
        assert_eq!(wording, "ops[1] (edit_text): missing field `start`; edit_text replaces the characters start .. end. For new wording use update_text with id and text");
        let track = json!({ "base": 0, "tracks": [{ "amount": 1, "start": 0, "duration": 1 }] });
        assert_eq!(said("edit_apply", ops(json!({ "op": "set_motion", "layer": "a", "motion": { "opacity": track } }))), "ops[1] (set_motion): motion: missing field `ease`");
        let key = said("edit_apply", ops(json!({ "op": "set_keyframes", "layer": "a", "property": "scale", "keys": [{ "at": 0, "value": 1 }, { "at": "x", "value": 1 }] })));
        assert!(key.starts_with("ops[1] (set_keyframes), keys[1]: "), "{key}");
        let group = said("edit_apply", ops(json!({ "op": "set_group", "group": "a", "keyframes": [{ "property": "blur", "keys": [] }] })));
        assert!(group.contains("unknown variant `blur`, expected one of `position`, `scale`, `rotation`, `opacity`") && !group.contains("mask"), "{group}");
        let quoted = said("edit_apply", ops(json!({ "op": "set_keyframes", "layer": "a", "property": "number", "keys": [{ "at": 0, "value": "0" }] })));
        assert!(quoted.starts_with("ops[1] (set_keyframes), keys[0]: a key's value is a number, such as 0 and not \"0\""), "{quoted}");
        let two = said("edit_apply", ops(json!({ "op": "set_layer", "id": "a", "layer": "b", "opacity": 1 })));
        assert_eq!(two, "ops[1] (set_layer): id \"a\" and layer \"b\" are two different things; give layer alone");
        assert!(said("edit_apply", ops(json!({ "op": "set_fade", "id": "a", "fade": 1 }))).starts_with("ops[1] (set_fade): unknown field `fade`"));
        // And of any other tool.
        assert_eq!(said("render_png", json!({ "project": "p", "frame": "ten" })), "frame: invalid type: string \"ten\", expected i64");
        assert_eq!(said("render_png", json!({ "frame": 1 })), "missing field `project`");
        assert!(said("edit_apply", json!({ "project": "p", "expected_revision": "head", "ops": [] })).starts_with("expected_revision: "));
    }

    /// tools/list is read into every agent's context, so it stays small.
    /// Codex compacts any input schema over 5,000 bytes, dropping every field
    /// description first, so every tool but edit_apply stays under that, and
    /// edit_apply names every operation in its own description, which Codex
    /// keeps. The motion schema is spelled out once, in set_motion. 108 runs
    /// with fresh agents did as well with 53,000 bytes as with 100,000.
    #[test]
    fn the_tool_list_stays_small() {
        let listed = tools();
        let size = |v: &Value| serde_json::to_string(v).unwrap().len();
        let total = size(&json!({ "tools": listed }));
        assert!(total <= 60_000, "tools/list is {total} bytes");
        for t in listed.as_array().unwrap() {
            let (name, schema) = (t["name"].as_str().unwrap(), size(&t["inputSchema"]));
            if name == "edit_apply" {
                assert!(schema <= 36_000, "edit_apply's schema is {schema} bytes");
                // The operation list comes last, after what every client needs, so a client
                // that cuts long descriptions loses only the end of a list its schema has.
                let description = t["description"].as_str().unwrap();
                assert!(description.chars().count() <= 3_200, "edit_apply's description is {} characters", description.chars().count());
                for op in operations() {
                    let name = op["properties"]["op"]["const"].as_str().unwrap();
                    // Beside others that take the same, or by itself.
                    let mut lines = description.split([';', ' ']).filter_map(|l| l.split_once('('));
                    let (_, fields) = lines.find(|(names, _)| names.split('|').any(|n| n == name)).unwrap_or_else(|| panic!("{name} is named in edit_apply's description"));
                    if name == OLD {
                        assert_eq!(fields.split_once(')').unwrap().0, "id,...");
                        continue;
                    }
                    // With all its fields, those written out once put back.
                    let mut told = fields.split_once(')').unwrap().0.to_string();
                    SHARED.iter().for_each(|(called, all)| told = told.replace(called, all));
                    let told: std::collections::BTreeSet<&str> = told.split(',').map(|f| f.trim_end_matches('?')).filter(|f| !f.is_empty()).collect();
                    let fields: std::collections::BTreeSet<&str> = op["properties"].as_object().unwrap().keys().map(String::as_str).filter(|k| *k != "op").collect();
                    assert_eq!(told, fields, "{name}");
                }
            } else {
                assert!(schema <= 5_000, "{name}'s schema is {schema} bytes");
            }
        }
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
        let mut set_motion = operation("set_motion").unwrap();
        strip(&mut set_motion);
        let ease = &set_motion["properties"]["motion"]["properties"]["blur"]["properties"]["tracks"]["items"]["properties"]["ease"]["oneOf"];
        let keys: Vec<String> = ease.as_array().unwrap().iter().map(|e| e.get("const").and_then(Value::as_str).map(String::from).or_else(|| e["required"][0].as_str().map(String::from)).unwrap()).collect();
        assert_eq!(keys, ["linear", "in", "out", "in_out", "wobble"]);
        assert_eq!((&ease[1]["properties"]["in"]["minimum"], &ease[1]["properties"]["in"]["maximum"]), (&json!(1), &json!(8)));
    }

    /// Whether a value fits a schema, as far as the tool list goes with them.
    fn fits(v: &Value, schema: &Value, forms: &Value) -> bool {
        if let Some(form) = schema["$ref"].as_str() {
            return fits(v, &forms[form.strip_prefix("#/$defs/").unwrap()], forms);
        }
        let is = |kind: &str| match kind {
            "string" => v.is_string(),
            "integer" => v.is_i64() || v.is_u64(),
            "number" => v.is_number(),
            "boolean" => v.is_boolean(),
            "array" => v.is_array(),
            "object" => v.is_object(),
            "null" => v.is_null(),
            _ => panic!("the kind {kind}"),
        };
        let kind = match &schema["type"] {
            Value::String(kind) => is(kind),
            Value::Array(kinds) => kinds.iter().any(|k| is(k.as_str().unwrap())),
            _ => true,
        };
        let fields = |o: &serde_json::Map<String, Value>| {
            o.iter().all(|(k, v)| schema["properties"].get(k).map_or(schema["additionalProperties"] != false, |s| fits(v, s, forms))) && schema["required"].as_array().into_iter().flatten().all(|k| o.contains_key(k.as_str().unwrap()))
        };
        kind && schema.get("const").is_none_or(|c| c == v)
            && schema["enum"].as_array().is_none_or(|all| all.contains(v))
            && schema["minimum"].as_f64().is_none_or(|m| v.as_f64().is_none_or(|v| v >= m))
            && schema["maximum"].as_f64().is_none_or(|m| v.as_f64().is_none_or(|v| v <= m))
            && v.as_object().is_none_or(fields)
            && v.as_array().is_none_or(|a| schema.get("items").is_none_or(|s| a.iter().all(|v| fits(v, s, forms))))
            && schema["oneOf"].as_array().is_none_or(|all| all.iter().filter(|s| fits(v, s, forms)).count() == 1)
    }

    /// A value that fits a schema, with every field there is.
    fn sample(schema: &Value, forms: &Value) -> Value {
        if let Some(form) = schema["$ref"].as_str() {
            return sample(&forms[form.strip_prefix("#/$defs/").unwrap()], forms);
        }
        if let Some(c) = schema.get("const").or(schema["enum"].get(0)) {
            return c.clone();
        }
        if let Some(first) = schema["oneOf"].get(0) {
            return sample(first, forms);
        }
        match schema["type"].as_str().or(schema["type"][0].as_str()) {
            Some("integer") => json!(schema["minimum"].as_i64().unwrap_or(1)),
            Some("number") => json!(schema["minimum"].as_f64().unwrap_or(1.0)),
            Some("boolean") => json!(true),
            Some("null") => Value::Null,
            Some("array") => Value::Array(schema.get("items").map(|s| sample(s, forms)).into_iter().collect()),
            Some("object") => Value::Object(schema["properties"].as_object().into_iter().flatten().map(|(k, s)| (k.clone(), sample(s, forms))).collect()),
            _ => json!("1"),
        }
    }

    /// A program that checks a call against the list lets through every field of every operation, also of those in one
    /// line and those that no schema has; and those in one line are told of in full elsewhere.
    #[test]
    fn what_the_list_has_in_short_takes_all_its_fields() {
        let listed = tools();
        let edit = &listed.as_array().unwrap().iter().find(|t| t["name"] == "edit_apply").unwrap()["inputSchema"];
        let (items, forms) = (&edit["properties"]["ops"]["items"], &edit["$defs"]);
        let mut short = 0;
        for op in operations() {
            let name = op["properties"]["op"]["const"].as_str().unwrap();
            let full = operation(name).unwrap();
            let mut all = sample(&json!({ "type": "object", "properties": op["properties"] }), &edit_schema()["$defs"]);
            assert!(fits(&all, &full, &full["$defs"]), "{name} in full: {all}");
            assert!(fits(&all, items, forms), "{name} as it is listed: {all}");
            // Every field that the engine takes, also one that is only told of in words.
            let refused = json!({ "op": name, "no_such_field": 1 });
            let e = serde_json::from_value::<crate::contract::Op>(refused).unwrap_err().to_string();
            let known: Vec<String> = e.split('`').skip(3).step_by(2).map(String::from).collect();
            assert!(!known.is_empty(), "{name}: {e}");
            for field in known.iter().filter(|f| all.get(*f).is_none()).cloned().collect::<Vec<_>>() {
                all[field] = json!([1, 2]);
            }
            assert!(fits(&all, items, forms), "{name} with every field there is: {all}");
            let Some(line) = op["line"].as_str() else { continue };
            short += 1;
            // As little as it must have is enough, and less is not.
            let must: Vec<&str> = op["required"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let least: serde_json::Map<String, Value> = all.as_object().unwrap().iter().filter(|(k, _)| *k == "op" || must.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
            assert!(fits(&json!(least), items, forms), "{name} with what it must have");
            for k in must.iter().filter(|k| **k != "op") {
                let mut fewer = least.clone();
                fewer.remove(*k);
                assert!(!fits(&json!(fewer), items, forms), "{name} without {k}");
            }
            let its = items["oneOf"].as_array().unwrap().iter().find(|o| o["properties"]["op"]["const"] == name).unwrap();
            assert_eq!(its["description"].as_str().unwrap_or_default(), line);
            // A list where one is taken.
            for (k, v) in all.as_object().unwrap() {
                let list = sample(&json!({ "type": "object", "properties": op["properties"] }), &edit_schema()["$defs"]).get(k).is_some_and(Value::is_array) && v.is_array();
                assert!(!list || its["properties"][k]["type"] == "array", "{name} says that {k} takes a list");
            }
            let told = crate::guide::read(Some(name)).unwrap();
            assert_eq!(told.topic.as_deref(), Some(name));
            assert_eq!(serde_json::from_str::<Value>(told.text.split_once('\n').unwrap().1).unwrap(), full);
        }
        assert_eq!(short, 45);
        // Every word that the engine takes where there is a choice is in the list too.
        let mut missing = Vec::new();
        for op in operations() {
            for (field, schema) in op["properties"].as_object().unwrap() {
                let choice = schema["$ref"].as_str().and_then(|r| r.strip_prefix("#/$defs/")).map_or(schema, |form| &edit_schema()["$defs"][form]);
                let Some(words) = choice["enum"].as_array().filter(|all| all.iter().all(Value::is_string)) else { continue };
                let mut one = sample(&json!({ "type": "object", "properties": op["properties"] }), &edit_schema()["$defs"]);
                one[field] = json!("no_such_word");
                let e = serde_json::from_value::<crate::contract::Op>(one).unwrap_err().to_string();
                let Some((_, known)) = e.split_once("unknown variant `no_such_word`, expected") else { continue };
                missing.extend(known.split('`').skip(1).step_by(2).filter(|w| !words.iter().any(|l| l == w)).map(|w| format!("{}.{field}: {w}", op["properties"]["op"]["const"])));
            }
        }
        assert_eq!(missing, Vec::<String>::new());
        assert_eq!(operation("Set Motion"), operation("set_motion"));
        assert!(operation("no_such_thing").is_none());
        // The rest is listed as it is written.
        let written = operations().filter(|o| o["line"].is_null());
        assert!(written.zip(items["oneOf"].as_array().unwrap().iter().filter(|o| operations().any(|w| w["line"].is_null() && w["properties"]["op"] == o["properties"]["op"]))).all(|(a, b)| a == b));
    }

    /// Refused for an operation that the list has in one line, an edit is told all of it; for any other, nothing more.
    #[test]
    fn a_refused_edit_is_told_all_of_an_operation_in_short() {
        let args = json!({ "ops": [{ "op": "remove_layer", "id": "a" }, { "op": "set_motion", "layer": "a" }, { "op": "set_duck", "track": 1 }] });
        assert_eq!(refused_for(&args, "arguments do not match the schema of edit_apply: ops[1] (set_motion): missing field `motion`"), operation("set_motion"));
        assert_eq!(refused_for(&args, "ops[1]: the layer \"a\" does not exist"), operation("set_motion"));
        for said in ["ops[2] (set_duck): missing field `by`", "ops[7]: no", "ops[x]: no", "stale"] {
            assert_eq!(refused_for(&args, said), None, "{said}");
        }
        let e = || crate::Error::new(crate::Code::InvalidOp, "no");
        let reply = call_reply(&json!(1), Err(e()), operation("remove_cue"));
        assert_eq!(reply["result"]["structuredContent"]["operation"], operation("remove_cue").unwrap());
        assert!(reply["result"]["content"][0]["text"].as_str().unwrap().contains("remove_cue"));
        assert!(call_reply(&json!(1), Err(e()), None)["result"]["structuredContent"].get("operation").is_none());
    }

    /// What an agent has no use for is taken all the same, as from an older script.
    #[test]
    fn an_operation_that_is_not_listed_is_still_taken() {
        let text = serde_json::to_string(&tools()).unwrap();
        for op in ["add_title", "restore_clip"] {
            assert!(!text.contains(op), "{op}");
        }
        let title = json!({ "op": "add_title", "text": "T", "font": "f", "size_px": 20, "x": 1, "y": 30 });
        assert!(serde_json::from_value::<Request>(json!({ "tool": "edit_apply", "args": { "project": "p", "expected_revision": 0, "ops": [title] } })).is_ok());
    }

    /// The service lists exactly the contract's operations, and every listed
    /// tool is a `Request` the SDK can execute.
    #[test]
    fn tools_and_requests_are_the_same_set() {
        let listed = tools();
        let names: Vec<&str> = listed.as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        let shown: Vec<&str> = TOOLS.iter().copied().filter(|t| !FOR_APPS.contains(t)).collect();
        assert_eq!(names, shown, "those for apps are served and not listed");
        assert!(FOR_APPS.iter().all(|t| TOOLS.contains(t)));
        for t in listed.as_array().unwrap() {
            // Arguments built from the schema alone must reach the typed request.
            let properties = t["inputSchema"]["properties"].as_object().unwrap();
            let mut args = serde_json::Map::new();
            for (key, schema) in properties {
                // A shape that is given once for the whole tool.
                let schema = match schema["$ref"].as_str() {
                    Some(at) => &t["inputSchema"]["$defs"][at.strip_prefix("#/$defs/").unwrap()],
                    None => schema,
                };
                let kind = schema["type"].as_array().map(|a| a[0].clone()).unwrap_or(schema["type"].clone());
                let value = match (kind.as_str(), key.as_str()) {
                    (_, "kind" | "do") => schema["enum"][0].clone(),
                    (_, "detail") => json!("full"),
                    (_, "moments") => json!("cuts"),
                    (_, "quality") => schema["enum"].as_array().and_then(|all| all.last()).unwrap().clone(),
                    (_, "region") => json!({ "x0": 0, "y0": 0, "x1": 1, "y1": 1 }),
                    (_, "format") => json!("array"),
                    (_, "ops") => json!([{ "op": "remove_clip", "id": "x" }]),
                    (_, "person") => json!({ "at": "1/2", "x": 1, "y": 2.5 }),
                    (_, "points") => json!([{ "at": 1, "x": 1, "y": 2.5, "belongs": true }]),
                    (_, "measure") => json!([{ "text": "a", "font": "f", "size_px": 20 }]),
                    (Some("integer"), _) => json!(1),
                    (Some("number"), _) => json!(-1.5),
                    (Some("array"), _) if schema["items"]["type"] == "string" => json!(["1"]),
                    (Some("array"), _) if schema["items"]["type"] == "object" => json!([{ "layer": "x" }]),
                    (Some("array"), _) => json!([1]),
                    (Some("boolean"), _) => json!(true),
                    (Some("object"), _) => json!({}),
                    _ => json!("1"),
                };
                args.insert(key.clone(), value);
            }
            let request = serde_json::from_value::<Request>(json!({ "tool": t["name"], "args": args }));
            assert!(request.is_ok(), "{}: every schema property is a request field: {:?}", t["name"], request.err());
            for required in t["inputSchema"]["required"].as_array().into_iter().flatten() {
                let mut fewer = args.clone();
                fewer.remove(required.as_str().unwrap());
                assert!(serde_json::from_value::<Request>(json!({ "tool": t["name"], "args": fewer })).is_err(), "{}: {required} is required", t["name"]);
            }
        }
    }
}
