//! `id` for the clip or layer an operation acts on, whatever the operation
//! calls it: understood, and stored as it always was.

use std::path::PathBuf;

use serde_json::{json, Value};
use tomada::{Request, Time, Workspace};

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn root(name: &str) -> Root {
    let dir = std::env::temp_dir().join(format!("tomada-names-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let args = ["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=64x36:rate=30:duration=4", "-f", "lavfi", "-i", "sine=frequency=330:sample_rate=48000:duration=4", "-c:v", "ffv1", "film.mkv"];
    assert!(std::process::Command::new("ffmpeg").current_dir(&dir).args(args).status().expect("run ffmpeg").success());
    Root(dir.canonicalize().unwrap())
}

fn call(ws: &mut Workspace, tool: &str, mut args: Value) -> Result<Value, String> {
    args["project"] = json!("p.toma");
    let request: Request = serde_json::from_value(json!({ "tool": tool, "args": args })).map_err(|e| e.to_string())?;
    ws.execute(request).map_err(|e| e.message)
}

/// A clip `v`, its sound `s` and a text `t`.
fn project(root: &Root) -> Workspace {
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline("p.toma", 64, 36, Time::int(30), None).unwrap();
    let film = call(&mut ws, "media_import", json!({ "path": "film.mkv" })).unwrap()["hash"].clone();
    let font = call(&mut ws, "asset_import", json!({ "path": "DM Sans", "kind": "font" })).unwrap()["hash"].clone();
    let clip = |id: &str, stream: &str| json!({ "op": "add_clip", "id": id, "media": film, "stream": stream, "start": 0, "duration": 4 });
    let ops = json!([clip("v", "video"), clip("s", "audio"), { "op": "add_text", "id": "t", "text": "Hello", "font": font, "size_px": 12, "x": 4, "y": 20, "start": 0, "duration": 4 }]);
    call(&mut ws, "edit_apply", json!({ "expected_revision": 0, "ops": ops })).unwrap();
    ws
}

/// Each operation with the name it has for what it acts on.
fn operations() -> Vec<(&'static str, Value)> {
    let key = |value: Value| json!([{ "at": 0, "value": value }, { "at": 1, "value": value }]);
    vec![
        ("layer", json!({ "op": "set_layer", "layer": "t", "duration": 3 })),
        ("layer", json!({ "op": "set_range", "layer": "t", "range": "r", "start": 0, "end": 2 })),
        ("layer", json!({ "op": "remove_range", "layer": "t", "range": "r" })),
        ("clip", json!({ "op": "set_clip_gain", "clip": "s", "gain_db": -6 })),
        ("clip", json!({ "op": "set_fade", "clip": "s", "fade_in": 1 })),
        ("clip", json!({ "op": "set_transform", "clip": "v", "scale": 0.5 })),
        ("clip", json!({ "op": "set_mask", "clip": "v", "mask": { "path": "M0 0H20V20Z" } })),
        ("clip", json!({ "op": "set_keyframes", "clip": "v", "property": "scale", "keys": key(json!(0.5)) })),
        ("layer", json!({ "op": "set_keyframes", "layer": "t", "property": "position", "keys": key(json!({ "x": 4, "y": 20 })) })),
        ("layer", json!({ "op": "set_keyframe", "layer": "t", "property": "opacity", "at": 1, "value": 1 })),
        ("clip", json!({ "op": "move_keyframe", "clip": "v", "property": "scale", "from": 1, "to": 2 })),
        ("clip", json!({ "op": "remove_keyframe", "clip": "v", "property": "scale", "at": 2 })),
        ("layer", json!({ "op": "clear_keyframes", "layer": "t", "property": "position" })),
        ("layer", json!({ "op": "set_motion", "layer": "t", "motion": { "blur": { "base": 1 } } })),
    ]
}

#[test]
fn id_is_understood_and_stored_as_the_name_the_operation_has() {
    let root = root("same");
    let mut ws = project(&root);
    std::fs::copy(root.0.join("p.toma"), root.0.join("before.toma")).unwrap();
    let mut run = |ws: &mut Workspace, write: &dyn Fn(&str, Value) -> Value| -> Vec<(Value, Value)> {
        let done = operations().into_iter().enumerate().map(|(i, (name, op))| {
            let done = call(ws, "edit_apply", json!({ "expected_revision": i + 1, "ops": [write(name, op)] })).unwrap_or_else(|e| panic!("{e}"));
            (done["ops"].clone(), done["state_hash"].clone())
        });
        done.collect()
    };
    let own = run(&mut ws, &|_, op| op);
    drop(ws);
    // The same project from the same place, with `id` in every one.
    let again = |write: &dyn Fn(&str, Value) -> Value, run: &mut dyn FnMut(&mut Workspace, &dyn Fn(&str, Value) -> Value) -> Vec<(Value, Value)>| {
        let mut ws = Workspace::without_cache(&root.0).unwrap();
        for ending in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(root.0.join(format!("p.toma{ending}")));
        }
        std::fs::copy(root.0.join("before.toma"), root.0.join("p.toma")).unwrap();
        let done = run(&mut ws, write);
        call(&mut ws, "project_replay", json!({})).unwrap();
        done
    };
    let by_id = |name: &str, mut op: Value| {
        let id = op.as_object_mut().unwrap().remove(name).unwrap();
        op["id"] = id;
        op
    };
    let both = |name: &str, mut op: Value| {
        op["id"] = op[name].clone();
        op
    };
    assert_eq!(again(&by_id, &mut run), own);
    assert_eq!(again(&both, &mut run), own);
}

#[test]
fn two_names_for_two_things_are_refused() {
    let root = root("refused");
    let mut ws = project(&root);
    let mut no = |op: Value| call(&mut ws, "edit_apply", json!({ "expected_revision": 1, "ops": [op] })).unwrap_err();
    for (name, mut op) in operations() {
        op["id"] = json!("other");
        let said = no(op);
        assert!(said.contains("id \"other\" and ") && said.contains(&format!("give {name} alone")), "{said}");
    }
    assert!(no(json!({ "op": "clear_keyframes", "id": "gone", "property": "scale" })).contains("no clip or layer with id \"gone\""));
    // What `id` is of its own stays that: here the level change.
    assert!(no(json!({ "op": "set_gain", "id": "s", "start": 0, "end": 1, "gain_db": -3 })).contains("clip"));
    // A clip and a layer of one name are told apart by the operation's own.
    call(&mut ws, "edit_apply", json!({ "expected_revision": 1, "ops": [{ "op": "add_vector", "id": "v", "path": "M0 0H9V9Z" }] })).unwrap();
    let keys = json!([{ "at": 0, "value": 0.5 }]);
    let said = call(&mut ws, "edit_apply", json!({ "expected_revision": 2, "ops": [{ "op": "set_keyframes", "id": "v", "property": "opacity", "keys": keys }] })).unwrap_err();
    assert!(said.contains("a clip and a layer are both called \"v\""), "{said}");
    call(&mut ws, "edit_apply", json!({ "expected_revision": 2, "ops": [{ "op": "set_keyframes", "layer": "v", "property": "opacity", "keys": keys }] })).unwrap();
}
