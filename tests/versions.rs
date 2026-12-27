//! Versions of a film, which are branches: reading each like the film itself,
//! and hearing of them. Every call goes in as the JSON a client sends. Needs
//! ffmpeg and a graphics adapter.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::{Code, Request, WatchEvent, Workspace};

const P: &str = "film.toma";

struct Studio {
    ws: Workspace,
    root: PathBuf,
    film: String,
}

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Studio {
    /// A project of ten frames a second and a file of 8 s with picture and sound.
    fn new(name: &str) -> Studio {
        let dir = std::env::temp_dir().join(format!("tomada-versions-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let (picture, sound) = ("testsrc2=size=64x36:rate=10:duration=8", "sine=frequency=330:sample_rate=48000:duration=8");
        let made = Command::new("ffmpeg").current_dir(&root).args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", picture, "-f", "lavfi", "-i", sound, "-c:v", "ffv1", "-pix_fmt", "bgr0", "-c:a", "pcm_s16le", "film.mkv"]).status().expect("run ffmpeg");
        assert!(made.success());
        let ws = Workspace::without_cache(&root).unwrap();
        let mut s = Studio { ws, root, film: String::new() };
        s.call("project_create", json!({ "width": 64, "height": 36, "frame_rate": 10 })).unwrap();
        s.film = s.call("media_import", json!({ "path": "film.mkv" })).unwrap()["hash"].as_str().unwrap().to_string();
        s
    }

    /// Another program at the same file.
    fn other(&self) -> Workspace {
        Workspace::without_cache(&self.root).unwrap()
    }

    fn call(&mut self, tool: &str, args: Value) -> tomada::Result<Value> {
        call(&mut self.ws, tool, args)
    }

    fn tip(&mut self, branch: &str) -> i64 {
        self.call("project_status", json!({ "branch": branch })).unwrap()["head_revision"].as_i64().unwrap()
    }

    fn edit(&mut self, branch: &str, ops: Value) -> i64 {
        let tip = self.tip(branch);
        self.call("edit_apply", json!({ "branch": branch, "expected_revision": tip, "ops": ops })).unwrap_or_else(|e| panic!("{e}: {ops}"))["revision"].as_i64().unwrap()
    }

    /// `main` with a clip, and `alt` that went on from there with a louder,
    /// longer film, a title, a caption and one more sound.
    fn two(name: &str) -> Studio {
        let mut s = Studio::new(name);
        let film = s.film.clone();
        let from = s.edit("main", json!([{ "op": "add_clip", "id": "shot", "media": film, "stream": "video", "start": 0, "duration": 1, "sound": true }]));
        s.call("branch_create", json!({ "name": "alt", "revision": from })).unwrap();
        s.edit(
            "alt",
            json!([
                { "op": "add_clip", "id": "more", "media": film, "stream": "video", "start": 1, "duration": 1, "source_in": 4 },
                { "op": "add_clip", "id": "voice", "media": film, "stream": "audio", "track": 3, "start": 0, "duration": 2 },
                { "op": "add_text", "id": "card", "text": "Alt", "font": "DM Sans", "size_px": 20, "x": 5, "y": 25, "color": "#ff0000" },
                { "op": "set_captions", "captions": { "style": { "size": 12, "color": "#ffffff" }, "cues": [{ "id": "a", "start": 0, "end": 1, "text": "Only here" }] } },
            ]),
        );
        s.edit("main", json!([{ "op": "set_project_name", "name": "The film" }]));
        s
    }
}

fn call(ws: &mut Workspace, tool: &str, mut args: Value) -> tomada::Result<Value> {
    args["project"] = json!(P);
    ws.execute(serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).expect("a call a client may send"))
}

#[test]
fn a_status_is_of_the_branch_it_names() {
    let mut s = Studio::two("status");
    let (main, alt) = (s.tip("main"), s.tip("alt"));
    assert!(main != alt);
    s.call("edit_undo", json!({ "branch": "alt", "expected_revision": alt })).unwrap();
    let alt = alt.max(main) + 1;
    for detail in [json!(null), json!("start"), json!("full")] {
        let of = |s: &mut Studio, mut args: Value| {
            if !detail.is_null() {
                args["detail"] = detail.clone();
            }
            s.call("project_status", args)
        };
        let seen = of(&mut s, json!({ "branch": "alt" })).unwrap();
        assert_eq!((&seen["revision"], &seen["head_revision"]), (&json!(alt), &json!(alt)), "{detail}");
        let b = &seen["branch"];
        assert_eq!((&b["name"], &b["tip"], &b["can_undo"], &b["can_redo"]), (&json!("alt"), &json!(alt), &json!(true), &json!(true)), "{detail}");
        assert_eq!(seen["state_hash"], b["state_hash"]);

        // One further back on that branch, before it left `main` too; the tip to edit stays the branch's.
        let back = of(&mut s, json!({ "branch": "alt", "revision": 1 })).unwrap();
        assert_eq!((&back["revision"], &back["head_revision"]), (&json!(1), &json!(alt)));
        // One of another branch is not guessed at.
        let e = of(&mut s, json!({ "branch": "alt", "revision": main })).unwrap_err();
        assert!(e.code == Code::InvalidRequest && e.message.contains("not in the history of branch \"alt\""), "{e}");
        assert!(of(&mut s, json!({ "branch": "alt", "revision": 99 })).is_err());
        assert_eq!(of(&mut s, json!({ "branch": "nowhere" })).unwrap_err().code, Code::NotFound);

        // Without one all is as it was: `main`, and nothing new in the reply.
        let plain = of(&mut s, json!({})).unwrap();
        assert_eq!((&plain["revision"], &plain["head_revision"], plain.get("branch")), (&json!(main), &json!(main), None));
        let named = of(&mut s, json!({ "branch": "main" })).unwrap();
        assert_eq!((&named["revision"], &named["branch"]["name"]), (&json!(main), &json!("main")));
        // A revision alone may be of any branch.
        assert_eq!(of(&mut s, json!({ "revision": alt })).unwrap()["revision"], json!(alt));
    }
}

/// Each tool that reads a film gives for a branch what it gives for the
/// revision at its tip, and without either what is on `main`.
#[test]
fn every_tool_that_reads_a_film_reads_a_branch() {
    let mut s = Studio::two("reads");
    let (main, alt) = (s.tip("main"), s.tip("alt"));
    let tools = [
        ("render_png", json!({ "output": "a.png", "overwrite": true, "frame": 5 })),
        ("render_sheet", json!({ "output": "s.png", "overwrite": true })),
        ("layer_inspect", json!({})),
        ("timeline_inspect", json!({})),
        ("timeline_export", json!({ "output": "a.otio", "overwrite": true })),
        ("audio_measure", json!({})),
        ("render_verify", json!({})),
        ("render_audio", json!({ "output": "a.wav", "overwrite": true })),
        ("render_range", json!({ "output": "a.mkv", "overwrite": true })),
    ];
    for (tool, args) in tools {
        let with = |more: Value| {
            let mut args = args.clone();
            args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            args
        };
        let on = s.call(tool, with(json!({ "branch": "alt" }))).unwrap_or_else(|e| panic!("{tool}: {e}"));
        assert_eq!(on["revision"], json!(alt), "{tool}");
        let both = s.call(tool, with(json!({ "branch": "alt", "revision": 1 }))).unwrap_or_else(|e| panic!("{tool}: {e}"));
        assert_eq!(both["revision"], json!(1), "{tool}");
        let plain = s.call(tool, args.clone()).unwrap();
        assert_eq!(plain["revision"], json!(main), "{tool}");
        let e = s.call(tool, with(json!({ "branch": "alt", "revision": main }))).unwrap_err();
        assert!(e.code == Code::InvalidRequest && e.message.contains("not in the history"), "{tool}: {e}");
        assert_eq!(s.call(tool, with(json!({ "branch": "none" }))).unwrap_err().code, Code::NotFound, "{tool}");
    }

    // Captions, a layer, a clip that only the branch has.
    s.call("captions_export", json!({ "output": "a.srt", "branch": "alt" })).unwrap();
    assert!(std::fs::read_to_string(s.root.join("a.srt")).unwrap().contains("Only here"));
    assert!(s.call("captions_export", json!({ "output": "b.srt" })).is_err());
    let test = |branch: Value| json!({ "effect": "glow", "output": "glow.png", "layer": "card", "overwrite": true, "branch": branch });
    s.call("effect_test", test(json!("alt"))).unwrap();
    assert!(s.call("effect_test", test(json!(null))).is_err());
    let gone = |e: tomada::Error| e.message.contains("no clip \"voice\"");
    assert!(gone(s.call("matte_make", json!({ "clip": "voice" })).unwrap_err()));
    let e = s.call("matte_make", json!({ "clip": "voice", "branch": "alt" })).unwrap_err();
    assert!(e.message.contains("is sound"), "it found the clip: {e}");
    assert!(gone(s.call("transcribe", json!({ "clip": "voice" })).unwrap_err()));
    let heard = s.call("transcribe", json!({ "clip": "voice", "branch": "alt" }));
    assert!(heard.as_ref().err().is_none_or(|e| !e.message.contains("no clip")), "{heard:?}");
}

/// An agent sees `branch` wherever the engine takes it.
#[test]
fn the_tool_list_says_where_a_branch_goes() {
    let mut ws = Workspace::without_cache(std::env::temp_dir()).unwrap();
    let list = tomada::mcp::handle(&mut ws, &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).unwrap();
    let mut with = Vec::new();
    for tool in list["result"]["tools"].as_array().unwrap() {
        let (name, takes) = (tool["name"].as_str().unwrap(), tool["inputSchema"]["properties"].as_object().unwrap());
        if takes.contains_key("branch") {
            with.push(name.to_string());
        }
        assert!(!takes.contains_key("revision") || takes.contains_key("branch") || name == "branch_create", "{name} takes a revision and no branch");
    }
    for name in ["captions_make", "speech_tighten", "effect_test", "transcribe", "edit_apply", "history_list"] {
        assert!(with.iter().any(|n| n == name), "{name}");
    }
}

#[test]
fn a_watch_tells_of_every_branch_when_asked() {
    let mut s = Studio::two("watch");
    let mut agent = s.other();
    agent.set_author(Some("an agent"));
    let (main, alt) = (s.tip("main"), s.tip("alt"));
    let branches = |ws: &Workspace| -> Vec<Value> {
        let mut out = Vec::new();
        for e in ws.poll_watches() {
            if let WatchEvent::Branch(_) = &e {
                let sent = tomada::mcp::notification(&e);
                assert_eq!(sent["method"], "notifications/tomada/branches");
                out.push(sent["params"].clone());
            }
        }
        out
    };
    let rename = |name: &str| json!([{ "op": "set_project_name", "name": name }]);

    // A watch that did not ask is told of its own branch alone, as before.
    s.call("project_watch", json!({})).unwrap();
    call(&mut agent, "edit_apply", json!({ "branch": "alt", "expected_revision": alt, "ops": rename("one") })).unwrap();
    assert!(s.ws.poll_watches().is_empty());
    let alt = s.tip("alt");

    s.call("project_watch", json!({ "branches": true })).unwrap();
    assert!(s.ws.poll_watches().is_empty(), "nothing has happened yet");
    // Moved by someone else, on a branch that is not the one watched.
    let moved = call(&mut agent, "edit_apply", json!({ "branch": "alt", "expected_revision": alt, "ops": rename("two") })).unwrap()["revision"].clone();
    assert_eq!(branches(&s.ws), [json!({ "project": P, "name": "alt", "tip": moved, "origin": 1, "author": "an agent", "own": false })]);
    assert!(s.ws.poll_watches().is_empty(), "told once");
    // Made by someone else, then made here.
    call(&mut agent, "branch_create", json!({ "name": "theirs", "revision": main })).unwrap();
    let told = branches(&s.ws);
    assert_eq!((told.len(), &told[0]["name"], &told[0]["tip"], &told[0]["own"]), (1, &json!("theirs"), &json!(main), &json!(false)));
    s.call("branch_create", json!({ "name": "ours", "revision": main })).unwrap();
    let told = branches(&s.ws);
    assert_eq!((told.len(), &told[0]["name"], &told[0]["own"]), (1, &json!("ours"), &json!(true)));
    // The branch watched is one of them: both notices, the revision first.
    s.call("edit_apply", json!({ "expected_revision": main, "ops": rename("three") })).unwrap();
    let events = s.ws.poll_watches();
    assert!(matches!(&events[..], [WatchEvent::Revision(r), WatchEvent::Branch(b)] if r.own && b.own && b.name == "main" && b.tip == r.revision), "{events:?}");
    // The same call again makes nothing, and says nothing.
    s.call("branch_create", json!({ "name": "ours", "revision": main })).unwrap();
    assert!(s.ws.poll_watches().is_empty());
}
