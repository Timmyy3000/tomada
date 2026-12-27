//! Redo: an edit that was undone is made again as a new revision, with the
//! same operations and the same state, for as long as nothing else has been
//! edited since.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::{json, Value};
use tomada::{Code, MixOptions, Op, RevisionKind, Stream, Time, Workspace};

const P: &str = "redo.toma";

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-redo-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "aevalsrc=0.2*sin(2*PI*(220+20*sin(2*PI*0.3*t))*t):s=48000:d=4", "-c:a", "pcm_f32le", "-ac", "2"])
            .arg(dir.join("a.wav"))
            .status()
            .expect("run ffmpeg");
        assert!(status.success());
        Root(dir.canonicalize().unwrap())
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn t(n: i64, d: i64) -> Time {
    Time::new(n, d).unwrap()
}

fn state(ws: &mut Workspace) -> (i64, String) {
    let status = ws.project_status(P, None).unwrap();
    (status.revision, status.state_hash)
}

/// A clip placed without an id, so the engine names it.
fn place(media: &str, track: u32, start: Time) -> Op {
    Op::AddClip { id: None, media: media.into(), stream: Stream::Audio, track: Some(track), start, source_in: Time::ZERO, duration: Time::int(3), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None }
}

/// What a branch says undo and redo would do: whether each can, and the label of the edit it would act on.
fn offers(ws: &mut Workspace, branch: &str) -> (bool, Option<String>, bool, Option<String>) {
    let b = ws.branch_list(P).unwrap().into_iter().find(|b| b.name == branch).unwrap();
    let again = ws.project_status(P, None).unwrap().branches.into_iter().find(|b| b.name == branch).unwrap();
    assert_eq!(b, again, "project_status and the branch list agree");
    (b.can_undo, b.undo_label, b.can_redo, b.redo_label)
}

fn label(text: &str) -> Option<String> {
    Some(text.to_string())
}

fn nothing(ws: &mut Workspace, head: i64, what: &str) {
    assert!(!offers(ws, "main").2, "{what}: the branch says there is nothing to redo");
    let e = ws.edit_redo(P, head).unwrap_err();
    assert_eq!(e.code, Code::NothingToRedo, "{what}: {}", e.message);
    assert_eq!(state(ws).0, head, "{what}: a refused redo adds no revision");
}

fn sound(ws: &mut Workspace) -> Vec<u8> {
    let made = ws.render_audio(P, "mix.wav", &MixOptions { overwrite: true, ..MixOptions::default() }).unwrap();
    std::fs::read(made.path).unwrap()
}

/// Three edits whose stored operations hold ids the engine made up: a clip,
/// a level change on it, and a cut whose second half is then moved.
fn three_edits(ws: &mut Workspace) -> [tomada::Commit; 3] {
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(48000)).unwrap();
    let a = ws.media_import(P, "a.wav").unwrap().hash;
    let one = ws.edit_apply(P, 0, &[place(&a, 0, Time::ZERO)], None, Some("Place the voice")).unwrap();
    let two = ws
        .edit_apply(P, 1, &[Op::SetGain { clip: "clip-1-0".into(), id: None, start: Some(Time::int(1)), end: Some(Time::int(2)), offset: None, duration: None, gain_db: -6.0, ramp: Time::ZERO }], None, Some("Lower one word"))
        .unwrap();
    let three = ws
        .edit_apply(
            P,
            2,
            &[Op::SplitClip { id: "clip-1-0".into(), at: Some(t(5, 2)), frame: None, new_id: None, source_in: None, alone: false, links: None }, Op::MoveClip { id: "clip-3-0".into(), start: None, delta_frames: Some(30), track: None, alone: false }],
            Some("cut-and-move"),
            Some("Open a gap"),
        )
        .unwrap();
    assert_eq!([one.revision, two.revision, three.revision], [1, 2, 3]);
    [one, two, three]
}

#[test]
fn undone_edits_are_made_again_in_the_order_they_were_made() {
    let root = Root::new("sdk");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    nothing_before_a_project(&mut ws);
    let [one, two, three] = three_edits(&mut ws);
    let heard = sound(&mut ws);
    nothing(&mut ws, 3, "with nothing undone");
    assert_eq!(offers(&mut ws, "main"), (true, label("Open a gap"), false, None));
    let stale = ws.edit_redo(P, 2).unwrap_err();
    assert_eq!(stale.code, Code::StaleRevision);

    // Three undos, then three redos: each redo is a new revision with the edit's operations and its state.
    for (back, to) in [(3, &two.state_hash), (2, &one.state_hash)] {
        let head = state(&mut ws).0;
        let undone = ws.edit_undo(P, head).unwrap();
        assert_eq!((undone.undone_revision, &undone.state_hash), (back, to));
    }
    assert_eq!(offers(&mut ws, "main"), (true, label("Place the voice"), true, label("Lower one word")));
    assert_eq!(ws.edit_undo(P, 5).unwrap().undone_revision, 1);
    assert_eq!(offers(&mut ws, "main"), (false, None, true, label("Place the voice")), "every edit undone");
    for (edit, n) in [&one, &two, &three].into_iter().zip(1..) {
        let redone = ws.edit_redo(P, 5 + n).unwrap();
        assert_eq!((redone.revision, redone.redone_revision, &redone.state_hash), (6 + n, n, &edit.state_hash), "redo {n}");
        let next = [label("Lower one word"), label("Open a gap"), None][n as usize - 1].clone();
        assert_eq!(offers(&mut ws, "main"), (true, history_label(&mut ws, n), next.is_some(), next), "after redo {n}");
    }
    assert_eq!(sound(&mut ws), heard, "the same state is the same sound");
    nothing(&mut ws, 9, "with every undo taken back");
    let history = ws.history_list(P).unwrap();
    assert_eq!(history.iter().map(|r| r.kind).collect::<Vec<_>>(), [RevisionKind::Create, RevisionKind::Edit, RevisionKind::Edit, RevisionKind::Edit, RevisionKind::Undo, RevisionKind::Undo, RevisionKind::Undo, RevisionKind::Redo, RevisionKind::Redo, RevisionKind::Redo]);
    for (redo, (undo, edit)) in [(7, (6, 1)), (8, (5, 2)), (9, (4, 3))] {
        let (r, e) = (&history[redo], &history[edit]);
        assert_eq!((r.redoes, r.undoes, &r.ops, &r.label, &r.state_hash), (Some(undo as i64), None, &e.ops, &e.label, &e.state_hash), "revision {redo}");
        assert_eq!(r.batch_id, None, "a batch id names one request, and the redo is not that request");
    }

    // A redone edit is undone like any edit, and that undo can be taken back too.
    let undone = ws.edit_undo(P, 9).unwrap();
    assert_eq!((undone.undone_revision, &undone.state_hash), (9, &two.state_hash));
    let redone = ws.edit_redo(P, 10).unwrap();
    assert_eq!((redone.redone_revision, &redone.state_hash), (9, &three.state_hash));
    nothing(&mut ws, 11, "after undo and redo of a redo");
    // Undo walks back through redone edits in order: 3, then 2.
    assert_eq!(ws.edit_undo(P, 11).unwrap().undone_revision, 11);
    let second = ws.edit_undo(P, 12).unwrap();
    assert_eq!((second.undone_revision, &second.state_hash), (8, &one.state_hash));

    // One redo, then a new edit: the undo still waiting can no longer be taken back.
    assert_eq!(ws.edit_redo(P, 13).unwrap().state_hash, two.state_hash);
    let a = ws.project_status(P, None).unwrap().media[0].hash.clone();
    assert_eq!(offers(&mut ws, "main"), (true, label("Lower one word"), true, label("Open a gap")));
    let fresh = ws.edit_apply(P, 14, &[place(&a, 1, Time::ZERO)], None, None).unwrap();
    nothing(&mut ws, fresh.revision, "after a new edit");
    assert_eq!(offers(&mut ws, "main"), (true, None, false, None), "an edit without a label can be undone and has no label to show");
    // The new edit has its own undo and redo.
    assert_eq!(ws.edit_undo(P, fresh.revision).unwrap().state_hash, two.state_hash);
    let again = ws.edit_redo(P, fresh.revision + 1).unwrap();
    assert_eq!((again.redone_revision, &again.state_hash), (fresh.revision, &fresh.state_hash));
    nothing(&mut ws, again.revision, "the older undo stays behind the new edit");

    // A new process: the history replays, and an undo made before the restart is redone after it.
    let undone = ws.edit_undo(P, again.revision).unwrap();
    drop(ws);
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    assert_eq!(ws.project_replay(P).unwrap().revisions_verified, undone.revision + 1);
    assert_eq!(ws.edit_redo(P, undone.revision).unwrap().state_hash, fresh.state_hash);

    // In the file a redo is a row of kind 'redo' that names its undo; nothing else about the file changes.
    let db = rusqlite::Connection::open(root.0.join(P)).unwrap();
    let rows: Vec<(i64, i64)> = db.prepare("SELECT id, undoes FROM revisions WHERE kind = 'redo' ORDER BY id").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|r| r.unwrap()).collect();
    assert_eq!(&rows[..3], [(7, 6), (8, 5), (9, 4)]);
}

fn history_label(ws: &mut Workspace, revision: i64) -> Option<String> {
    ws.history_list(P).unwrap()[revision as usize].label.clone()
}

fn nothing_before_a_project(ws: &mut Workspace) {
    assert_eq!(ws.edit_redo(P, 0).unwrap_err().code, Code::NotFound);
}

#[test]
fn each_branch_has_its_own_undos_and_redos() {
    let root = Root::new("branches");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    let [one, two, three] = three_edits(&mut ws);
    let a = ws.project_status(P, None).unwrap().media[0].hash.clone();
    ws.branch_create(P, "alt", 3).unwrap();

    // An undo on main is nothing to redo on alt.
    let undone = ws.edit_undo(P, 3).unwrap();
    let e = ws.edit_redo_on(P, "alt", 3).unwrap_err();
    assert_eq!(e.code, Code::NothingToRedo);
    assert_eq!(offers(&mut ws, "main"), (true, label("Lower one word"), true, label("Open a gap")));
    assert_eq!(offers(&mut ws, "alt"), (true, label("Open a gap"), false, None));
    // alt edits and undoes; main's redo is still main's.
    let other = ws.edit_apply_on(P, "alt", 3, &[place(&a, 2, Time::ZERO)], None, None).unwrap();
    let other_undone = ws.edit_undo_on(P, "alt", other.revision).unwrap();
    assert_eq!(other_undone.state_hash, three.state_hash);
    let redone = ws.edit_redo(P, undone.revision).unwrap();
    assert_eq!((redone.redone_revision, &redone.state_hash), (3, &three.state_hash));
    let other_redone = ws.edit_redo_on(P, "alt", other_undone.revision).unwrap();
    assert_eq!((other_redone.redone_revision, &other_redone.state_hash), (other.revision, &other.state_hash));
    assert_eq!(ws.edit_redo(P, redone.revision).unwrap_err().code, Code::NothingToRedo);
    assert_eq!(ws.edit_redo_on(P, "alt", other_redone.revision).unwrap_err().code, Code::NothingToRedo);

    // A branch started at an undo has that undo behind it, and can take it back without touching main.
    let back = ws.edit_undo(P, redone.revision).unwrap();
    assert_eq!(back.state_hash, two.state_hash);
    ws.branch_create(P, "from-undo", back.revision).unwrap();
    let there = ws.edit_redo_on(P, "from-undo", back.revision).unwrap();
    assert_eq!(there.state_hash, three.state_hash);
    assert_eq!(state(&mut ws), (back.revision, two.state_hash.clone()), "main has not moved");
    let here = ws.edit_redo(P, back.revision).unwrap();
    assert_eq!(here.state_hash, three.state_hash);
    // The redo on the other branch is refused against a tip that is not that branch's.
    assert_eq!(ws.edit_redo_on(P, "from-undo", here.revision).unwrap_err().code, Code::StaleRevision);
    assert_eq!(ws.edit_redo_on(P, "nowhere", 0).unwrap_err().code, Code::NotFound);

    // Many undos and redos, past the point where the file keeps snapshots: a new process agrees on every tip.
    let mut head = here.revision;
    for round in 0..40 {
        head = if round % 2 == 0 { ws.edit_undo(P, head).unwrap().revision } else { ws.edit_redo(P, head).unwrap().revision };
    }
    let tips: Vec<(String, i64, String)> = ws.branch_list(P).unwrap().into_iter().map(|b| (b.name, b.tip, b.state_hash)).collect();
    assert_eq!(state(&mut ws).1, three.state_hash);
    drop(ws);
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    assert_eq!(ws.branch_list(P).unwrap().into_iter().map(|b| (b.name, b.tip, b.state_hash)).collect::<Vec<_>>(), tips);
    assert_eq!(state(&mut ws), (head, three.state_hash.clone()));
    assert_eq!(ws.project_replay(P).unwrap().head_revision, head);
    // Every undo back to the empty project, and every redo forward again.
    for want in [&two.state_hash, &one.state_hash] {
        let undone = ws.edit_undo(P, head).unwrap();
        assert_eq!(&undone.state_hash, want);
        head = undone.revision;
    }
    head = ws.edit_undo(P, head).unwrap().revision;
    assert_eq!(ws.edit_undo(P, head).unwrap_err().code, Code::NothingToUndo);
    for want in [&one.state_hash, &two.state_hash, &three.state_hash] {
        let redone = ws.edit_redo(P, head).unwrap();
        assert_eq!(&redone.state_hash, want);
        head = redone.revision;
    }
    assert_eq!(ws.edit_redo(P, head).unwrap_err().code, Code::NothingToRedo);
}

#[test]
fn redo_through_the_mcp_server() {
    let root = Root::new("mcp");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    let [_, two, three] = three_edits(&mut ws);
    drop(ws);

    type Server = (std::process::Child, std::process::ChildStdin, BufReader<std::process::ChildStdout>, i64);
    let start = || -> Server {
        let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp")).arg("--root").arg(&root.0).arg("--no-cache").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("start tomada-mcp");
        let (stdin, stdout) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        let mut server = (child, stdin, stdout, 0);
        request(&mut server, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "redo", "version": "0" } }));
        writeln!(server.1, "{}", json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).unwrap();
        server
    };
    fn request(server: &mut Server, method: &str, params: Value) -> Value {
        server.3 += 1;
        writeln!(server.1, "{}", json!({ "jsonrpc": "2.0", "id": server.3, "method": method, "params": params })).unwrap();
        server.1.flush().unwrap();
        let mut line = String::new();
        server.2.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
    fn call(server: &mut Server, tool: &str, args: Value) -> (Value, bool) {
        let reply = request(server, "tools/call", json!({ "name": tool, "arguments": args }));
        (reply["result"]["structuredContent"].clone(), reply["result"]["isError"].as_bool().unwrap())
    }

    let mut server = start();
    assert!(serde_json::to_string(&request(&mut server, "tools/list", json!({}))).unwrap().contains("edit_redo"));
    let (refused, failed) = call(&mut server, "edit_redo", json!({ "project": P, "expected_revision": 3 }));
    assert!(failed && refused["error"]["code"] == "nothing_to_redo", "{refused}");
    let (undone, failed) = call(&mut server, "edit_undo", json!({ "project": P, "expected_revision": 3 }));
    assert!(!failed && undone["state_hash"] == json!(two.state_hash), "{undone}");
    let (stale, failed) = call(&mut server, "edit_redo", json!({ "project": P, "expected_revision": 3 }));
    assert!(failed && stale["error"]["code"] == "stale_revision" && stale["error"]["head_revision"] == 4, "{stale}");
    let (bad, failed) = call(&mut server, "edit_redo", json!({ "project": P }));
    assert!(failed && bad["error"]["code"] == "invalid_request", "{bad}");

    // The undo is taken back by a new server process.
    drop(server.1);
    assert!(server.0.wait().unwrap().success());
    let mut server = start();
    let (redone, failed) = call(&mut server, "edit_redo", json!({ "project": P, "expected_revision": 4 }));
    assert!(!failed, "{redone}");
    assert_eq!(redone, json!({ "revision": 5, "redone_revision": 3, "state_hash": three.state_hash, "label": "Open a gap", "changes": { "audio_clips": { "added": 1, "changed": 1 } } }));
    let (history, _) = call(&mut server, "history_list", json!({ "project": P }));
    let last = &history["revisions"][5];
    assert_eq!((&last["kind"], &last["redoes"], &last["label"], &last["ops"]), (&json!("redo"), &json!(4), &json!("Open a gap"), &history["revisions"][3]["ops"]));
    assert!(last.get("undoes").is_none() && last.get("batch_id").is_none());
    let (replayed, failed) = call(&mut server, "project_replay", json!({ "project": P }));
    assert!(!failed && replayed["revisions_verified"] == 6, "{replayed}");
    let _ = server.0.kill();
}

#[test]
fn a_file_from_a_newer_engine_is_not_called_corrupt() {
    let root = Root::new("newer");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    three_edits(&mut ws);
    let undone = ws.edit_undo(P, 3).unwrap();
    ws.edit_redo(P, undone.revision).unwrap();
    let db = rusqlite::Connection::open(root.0.join(P)).unwrap();
    let written_by = |db: &rusqlite::Connection| -> String { db.query_row("SELECT value FROM meta WHERE key = 'written_by'", [], |r| r.get(0)).unwrap() };
    assert_eq!(written_by(&db), tomada::CONTRACT_VERSION, "every engine that commits leaves its contract, when it is the newest so far");

    // A revision of a kind this engine has never heard of, in a file no newer engine has written: damage.
    db.execute("UPDATE revisions SET kind = 'warp' WHERE id = 5", []).unwrap();
    let e = ws.project_status(P, None).unwrap_err();
    assert!(e.code == Code::Corrupt && e.message.contains("\"warp\""), "{}", e.message);
    // The same in a file a newer engine has written: not damage, and the message says what to do.
    db.execute("UPDATE meta SET value = '9.4.0' WHERE key = 'written_by'", []).unwrap();
    for e in [ws.project_status(P, None).unwrap_err(), ws.history_list(P).unwrap_err(), ws.project_replay(P).unwrap_err(), ws.edit_undo(P, 5).unwrap_err(), ws.edit_redo(P, 5).unwrap_err()] {
        assert!(e.code == Code::NewerFormat && e.message.contains("contract 9.4.0") && e.message.contains("Update Tomada") && e.message.contains("start the agent again"), "{:?}: {}", e.code, e.message);
    }
    // So is an operation it cannot read.
    db.execute("UPDATE revisions SET kind = 'redo' WHERE id = 5", []).unwrap();
    assert_eq!(ws.project_replay(P).unwrap().revisions_verified, 6);
    db.execute("UPDATE revisions SET ops = '[{\"op\":\"teleport_clip\",\"id\":\"x\"}]' WHERE id = 2", []).unwrap();
    let e = ws.history_list(P).unwrap_err();
    assert!(e.code == Code::NewerFormat && e.message.contains("revision 2"), "{}", e.message);
    // And an operation it reads but refuses, as an older engine refuses a cut a newer one allows.
    db.execute("UPDATE revisions SET ops = '[{\"op\":\"remove_clip\",\"id\":\"nobody\"}]' WHERE id = 2", []).unwrap();
    let e = ws.project_status(P, None).unwrap_err();
    assert!(e.code == Code::NewerFormat && e.message.contains("revision 2 does not replay"), "{:?}: {}", e.code, e.message);
    drop(db);

    // A newer project format number is the same story.
    let root = Root::new("newer-format");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    three_edits(&mut ws);
    let db = rusqlite::Connection::open(root.0.join(P)).unwrap();
    db.execute("UPDATE meta SET value = '9.4.0' WHERE key = 'written_by'", []).unwrap();
    let undone = ws.edit_undo(P, 3).unwrap();
    assert_eq!(written_by(&db), "9.4.0", "an older engine's commit does not lower the mark");
    assert_eq!(ws.edit_redo(P, undone.revision).unwrap().revision, 5);
    db.execute_batch("PRAGMA user_version = 7").unwrap();
    let e = ws.project_status(P, None).unwrap_err();
    assert!(e.code == Code::NewerFormat && e.message.contains("project format 7"), "{}", e.message);
}
