//! Live refresh: a workspace that watches a project is told when anyone
//! commits to it, itself included, and `timeline_diff` says what to change
//! in a view. Two workspaces, and then two servers, share one project file.
//! Needs ffmpeg for the sound file.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tomada::{Code, Op, Time, WatchEvent, Workspace};

const P: &str = "shared.toma";

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-live-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for file in ["a.wav", "b.wav"] {
            let tone = format!("sine=frequency={}:sample_rate=48000:duration=4", if file == "a.wav" { 220 } else { 330 });
            let status = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", &tone, "-c:a", "pcm_s16le"]).arg(dir.join(file)).status().expect("run ffmpeg");
            assert!(status.success());
        }
        Root(dir.canonicalize().unwrap())
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn op(value: Value) -> Op {
    serde_json::from_value(value).unwrap()
}

fn clip(id: &str, media: &str, track: u32, start: i64) -> Op {
    op(json!({ "op": "add_clip", "id": id, "media": media, "stream": "audio", "track": track, "start": start, "duration": 1 }))
}

fn revision(event: &WatchEvent) -> &tomada::RevisionNotice {
    match event {
        WatchEvent::Revision(n) => n,
        other => panic!("not a revision notice: {other:?}"),
    }
}

#[test]
fn a_watch_reports_every_commit_whoever_made_it() {
    let root = Root::new("sdk");
    let (mut app, mut agent) = (Workspace::without_cache(&root.0).unwrap(), Workspace::without_cache(&root.0).unwrap());
    agent.set_author(Some("  the agent  "));
    app.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    let a = app.media_import(P, "a.wav").unwrap().hash;

    let watching = app.project_watch(P, None).unwrap();
    assert_eq!((watching.project.as_str(), watching.branch.as_str(), watching.revision), (P, "main", 0));
    assert!(app.poll_watches().is_empty(), "nothing has happened yet");

    // Someone else commits: one notice, not ours, with who and what undo would do.
    let first = agent.edit_apply(P, 0, &[clip("one", &a, 0, 0)], None, Some("Place the voice")).unwrap();
    let events = app.poll_watches();
    assert_eq!(events.len(), 1, "{events:?}");
    let n = revision(&events[0]);
    assert_eq!((n.project.as_str(), n.branch.as_str(), n.revision, n.previous_revision, &n.state_hash), (P, "main", 1, 0, &first.state_hash));
    assert_eq!((n.own, n.author.as_deref(), n.can_undo, n.can_redo, n.undo_label.as_deref()), (false, Some("the agent"), true, false, Some("Place the voice")));
    assert!(app.poll_watches().is_empty(), "a commit is reported once");

    // Our own commit comes the same way, marked ours; no author was set here.
    let second = app.edit_apply(P, 1, &[clip("two", &a, 1, 0)], None, None).unwrap();
    let events = app.poll_watches();
    let n = revision(&events[0]);
    assert_eq!((events.len(), n.revision, n.previous_revision, n.own, &n.author), (1, second.revision, 1, true, &None));

    // Several commits between two looks are one notice from the last one reported.
    let third = agent.edit_apply(P, 2, &[clip("three", &a, 2, 0)], None, None).unwrap();
    let undone = agent.edit_undo(P, third.revision).unwrap();
    let events = app.poll_watches();
    let n = revision(&events[0]);
    assert_eq!((events.len(), n.revision, n.previous_revision, n.own, n.can_redo, &n.state_hash), (1, undone.revision, 2, false, true, &second.state_hash));

    // An import makes no revision and has a notice of its own; importing the same file again changes nothing.
    let b = agent.media_import(P, "b.wav").unwrap();
    let events = app.poll_watches();
    assert_eq!(events, [WatchEvent::Media(tomada::MediaNotice { project: P.into(), added: vec![b.clone()], removed: vec![] })]);
    agent.media_import(P, "b.wav").unwrap();
    assert!(app.poll_watches().is_empty());

    // The history says who made each revision, where it was recorded.
    let authors: Vec<Option<String>> = app.history_list(P).unwrap().into_iter().map(|r| r.author).collect();
    assert_eq!(authors, [None, Some("the agent".into()), None, Some("the agent".into()), Some("the agent".into())]);
    app.project_replay(P).unwrap();

    // A watch follows one branch: an edit on another is not reported, and watching again moves the watch.
    agent.branch_create(P, "alt", 1).unwrap();
    let alt = agent.edit_apply_on(P, "alt", 1, &[clip("other", &b.hash, 3, 0)], None, None).unwrap();
    assert!(app.poll_watches().is_empty());
    assert_eq!(app.project_watch(P, Some("alt")).unwrap().revision, alt.revision);
    assert_eq!(app.watches().len(), 1);
    assert_eq!(app.project_watch(P, Some("nowhere")).unwrap_err().code, Code::NotFound);

    // Stopping is quiet, and a second stop says there was nothing.
    assert!(app.project_unwatch(P).unwrap().was_watching);
    assert!(!app.project_unwatch(P).unwrap().was_watching);
    agent.edit_apply_on(P, "alt", alt.revision, &[clip("more", &a, 4, 0)], None, None).unwrap();
    assert!(app.poll_watches().is_empty());

    // A watched file that goes away ends its watch, once: not at once, as another may be put in its place.
    app.project_watch(P, None).unwrap();
    std::fs::remove_file(root.0.join(P)).unwrap();
    assert!(app.poll_watches().is_empty());
    let deadline = Instant::now() + Duration::from_secs(20);
    let events = loop {
        let events = app.poll_watches();
        if !events.is_empty() || Instant::now() > deadline {
            break events;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(matches!(&events[..], [WatchEvent::Ended(e)] if e.project == P), "{events:?}");
    assert!(app.poll_watches().is_empty() && app.watches().is_empty());
}

#[test]
fn a_diff_is_what_a_view_has_to_change() {
    let root = Root::new("diff");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    let a = ws.media_import(P, "a.wav").unwrap().hash;
    let one = ws.edit_apply(P, 0, &[clip("keep", &a, 0, 0), clip("move", &a, 1, 0), clip("drop", &a, 5, 0)], None, None).unwrap();
    let two = ws
        .edit_apply(
            P,
            1,
            &[
                op(json!({ "op": "move_clip", "id": "move", "start": 2 })),
                op(json!({ "op": "remove_clip", "id": "drop" })),
                clip("new", &a, 2, 0),
                op(json!({ "op": "set_track", "track": 1, "role": "music" })),
                Op::SetClipGain { clip: "move".into(), gain_db: -6.0 },
            ],
            None,
            None,
        )
        .unwrap();
    let clips = |ws: &mut Workspace, revision| ws.project_status(P, Some(revision)).unwrap().state.timeline.unwrap().clips;
    let at = |all: &[tomada::Clip], id: &str| all.iter().find(|c| c.id == id).unwrap().clone();
    let (before, after) = (clips(&mut ws, 1), clips(&mut ws, 2));

    let forward = ws.timeline_diff(P, 1, 2).unwrap();
    assert_eq!((forward.from, forward.to, &forward.state_hash, forward.reset), (1, 2, &two.state_hash, false));
    assert_eq!(forward.clips.added, [at(&after, "new")]);
    assert_eq!(forward.clips.changed, [at(&after, "move")], "a whole clip, as it is now");
    assert_eq!(forward.clips.removed, ["drop"]);
    assert_eq!(forward.audio_tracks.changed.iter().map(|t| t.track).collect::<Vec<_>>(), [1]);
    assert_eq!((forward.tracks.video_top, forward.tracks.audio_top, forward.sections.len()), (None, Some(2), 0));

    // Backward is the same question the other way round.
    let back = ws.timeline_diff(P, 2, 1).unwrap();
    assert_eq!((&back.state_hash, back.clips.added.clone(), back.clips.changed.clone(), back.clips.removed.clone()), (&one.state_hash, vec![at(&before, "drop")], vec![at(&before, "move")], vec!["new".to_string()]));
    assert_eq!((back.audio_tracks.changed.len(), back.audio_tracks.removed.clone(), back.tracks.audio_top), (0, vec![1], Some(5)));

    // Applying a diff to what a view holds gives the state it names: across an undo, and across branches.
    let undone = ws.edit_undo(P, 2).unwrap();
    ws.branch_create(P, "alt", 1).unwrap();
    let alt = ws.edit_apply_on(P, "alt", 1, &[op(json!({ "op": "trim_clip", "id": "keep", "edge": "end", "to": "1/2" }))], None, None).unwrap();
    for (from, to) in [(0, 2), (2, undone.revision), (2, alt.revision), (alt.revision, 0), (1, 1)] {
        let d = ws.timeline_diff(P, from, to).unwrap();
        let mut view = clips(&mut ws, from);
        view.retain(|c| !d.clips.removed.contains(&c.id) && !d.clips.changed.iter().any(|n| n.id == c.id));
        view.extend(d.clips.changed.iter().chain(&d.clips.added).cloned());
        let mut want = clips(&mut ws, to);
        view.sort_by(|x, y| x.id.cmp(&y.id));
        want.sort_by(|x, y| x.id.cmp(&y.id));
        assert_eq!(view, want, "{from} to {to}");
        assert_eq!(d.state_hash, ws.project_status(P, Some(to)).unwrap().state_hash);
    }
    let same = ws.timeline_diff(P, 1, 1).unwrap();
    assert!(same.clips.added.is_empty() && same.clips.changed.is_empty() && same.clips.removed.is_empty());

    // A revision the file does not hold: start again from project_status. An unknown target is an error.
    let reset = ws.timeline_diff(P, 99, 2).unwrap();
    assert!(reset.reset && reset.to == 2 && reset.state_hash == two.state_hash && reset.clips.added.is_empty());
    assert_eq!(ws.timeline_diff(P, 1, 99).unwrap_err().code, Code::NotFound);
}

// ------------------------------------------------------------------ two servers

struct Mcp {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
    /// Notifications that arrived while a reply was awaited.
    notes: Vec<Value>,
}

impl Mcp {
    fn start(root: &Path, client: &str) -> Mcp {
        let mut child =
            Command::new(env!("CARGO_BIN_EXE_tomada-mcp")).arg("--root").arg(root).args(["--no-cache", "--no-app"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("start tomada-mcp");
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut mcp = Mcp { child, stdin, stdout, next_id: 1, notes: Vec::new() };
        let init = mcp.request("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": client, "version": "0" } }));
        assert_eq!(init["result"]["serverInfo"]["contract"], tomada::CONTRACT_VERSION);
        mcp.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        mcp
    }
    fn send(&mut self, msg: &Value) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{msg}").unwrap();
        stdin.flush().unwrap();
    }
    fn line(&mut self) -> Value {
        let mut line = String::new();
        assert!(self.stdout.read_line(&mut line).unwrap() > 0, "the server closed its output");
        serde_json::from_str(&line).expect("one JSON message per line")
    }
    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            let message = self.line();
            if message.get("id").is_none() {
                self.notes.push(message);
                continue;
            }
            assert_eq!(message["id"], id);
            return message;
        }
    }
    fn call(&mut self, tool: &str, args: Value) -> Value {
        let reply = self.request("tools/call", json!({ "name": tool, "arguments": args }));
        assert_eq!(reply["result"]["isError"], false, "{tool} failed: {reply}");
        reply["result"]["structuredContent"].clone()
    }
    /// The next notification, waiting for it if none has come yet.
    fn note(&mut self) -> Value {
        if self.notes.is_empty() {
            let message = self.line();
            assert!(message.get("id").is_none(), "{message}");
            self.notes.push(message);
        }
        self.notes.remove(0)
    }
    fn stop(mut self) {
        drop(self.stdin.take());
        assert!(self.child.wait().unwrap().success());
    }
}

/// The app's server watches; an agent's server edits the same file. The app
/// is told at once, asks for the diff, and its own edits come back marked.
#[test]
fn an_app_is_told_when_an_agent_edits() {
    let root = Root::new("servers");
    let (mut app, mut agent) = (Mcp::start(&root.0, "Tomada desktop"), Mcp::start(&root.0, "an agent"));
    let names: Vec<String> = app.request("tools/list", json!({}))["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    // For apps, which call them by name: they are not in the list an agent reads.
    assert!(!names.is_empty() && ["project_watch", "project_unwatch", "timeline_diff"].iter().all(|t| !names.iter().any(|n| n == t)));

    app.call("project_create", json!({ "project": P, "width": 64, "height": 36, "frame_rate": 30 }));
    let watching = app.call("project_watch", json!({ "project": P }));
    assert_eq!((watching["revision"].as_i64(), watching["branch"].as_str()), (Some(0), Some("main")));

    // The agent imports and places a clip; the app hears of both without asking.
    let media = agent.call("media_import", json!({ "project": P, "path": "a.wav" }));
    let imported = app.note();
    assert_eq!((imported["method"].as_str(), &imported["params"]["added"][0]["hash"]), (Some("notifications/tomada/media"), &media["hash"]));
    let sent = Instant::now();
    let commit = agent.call("edit_apply", json!({ "project": P, "expected_revision": 0, "label": "Place the voice",
        "ops": [{ "op": "add_clip", "id": "voice", "media": media["hash"], "stream": "audio", "track": 0, "start": 0, "duration": 1 }] }));
    let told = app.note();
    let waited = sent.elapsed();
    assert_eq!(told["method"], "notifications/tomada/revision");
    let n = &told["params"];
    assert_eq!((n["project"].as_str(), n["revision"].as_i64(), n["previous_revision"].as_i64(), &n["state_hash"]), (Some(P), Some(1), Some(0), &commit["state_hash"]));
    assert_eq!((n["own"].as_bool(), n["author"].as_str(), n["can_undo"].as_bool(), n["undo_label"].as_str()), (Some(false), Some("an agent"), Some(true), Some("Place the voice")));
    assert!(waited < Duration::from_secs(2), "told after {waited:?}");

    // The diff from what the app has to what it was told about is the one clip.
    let diff = app.call("timeline_diff", json!({ "project": P, "from_revision": 0, "to_revision": 1 }));
    assert_eq!((diff["clips"]["added"][0]["id"].as_str(), &diff["state_hash"], diff.get("reset")), (Some("voice"), &commit["state_hash"], None));

    // The app's own edit is reported the same way, marked as its own, and the reply still arrives.
    let own = app.call("edit_apply", json!({ "project": P, "expected_revision": 1, "ops": [{ "op": "set_clip_gain", "clip": "voice", "gain_db": -3 }] }));
    let echo = app.note();
    assert_eq!((echo["params"]["revision"].clone(), echo["params"]["own"].as_bool(), echo["params"]["author"].as_str()), (own["revision"].clone(), Some(true), Some("Tomada desktop")));

    // The history names both.
    let history = agent.call("history_list", json!({ "project": P }));
    let authors: Vec<Option<&str>> = history["revisions"].as_array().unwrap_or_else(|| history.as_array().unwrap()).iter().map(|r| r["author"].as_str()).collect();
    assert_eq!(authors, [None, Some("an agent"), Some("Tomada desktop")]);

    // After unwatch the app hears nothing more: the next thing on its line is the reply it asks for.
    assert_eq!(app.call("project_unwatch", json!({ "project": P }))["was_watching"], true);
    agent.call("edit_undo", json!({ "project": P, "expected_revision": 2, "from": 2 }));
    std::thread::sleep(Duration::from_millis(300));
    app.call("cache_status", json!({}));
    assert!(app.notes.is_empty(), "{:?}", app.notes);
    app.stop();
    agent.stop();
}

/// Commits in a burst from another thread while a watch looks as fast as it
/// can: the watch never ends, reports in order, and lands on the last tip.
#[test]
fn a_burst_of_commits_never_ends_a_watch() {
    let root = Root::new("burst");
    let mut app = Workspace::without_cache(&root.0).unwrap();
    app.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    let a = app.media_import(P, "a.wav").unwrap().hash;
    app.project_watch(P, None).unwrap();
    const COMMITS: i64 = 60;
    let dir = root.0.clone();
    let writer = std::thread::spawn(move || {
        let mut agent = Workspace::without_cache(&dir).unwrap();
        for n in 0..COMMITS {
            agent.edit_apply(P, n, &[clip(&format!("c{n}"), &a, 0, n)], None, None).unwrap();
        }
    });
    let (mut last, mut seen) = (0, 0);
    let deadline = Instant::now() + Duration::from_secs(120);
    while last < COMMITS && Instant::now() < deadline {
        for event in app.poll_watches() {
            let n = revision(&event);
            assert_eq!(n.previous_revision, last, "in order, none skipped between notices");
            assert!(n.revision > last);
            (last, seen) = (n.revision, seen + 1);
        }
    }
    writer.join().unwrap();
    assert_eq!(last, COMMITS, "after {seen} notices");
    assert_eq!(app.watches().len(), 1);
}

/// With nothing watched the server's watcher parks. A new watch wakes it,
/// and a wake that comes before the wait is kept, so none is lost.
#[test]
fn a_new_watch_wakes_a_parked_watcher() {
    let root = Root::new("wake");
    let mut app = Workspace::without_cache(&root.0).unwrap();
    app.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    let watches = app.watches();
    // A wake with no one waiting is kept for the next wait.
    watches.wake();
    let start = Instant::now();
    assert!(watches.wait(Duration::from_secs(5)) && start.elapsed() < Duration::from_secs(1));
    // Parked on an empty list, woken by registration.
    let (tx, rx) = std::sync::mpsc::channel();
    let parked = watches.clone();
    std::thread::spawn(move || tx.send(parked.wait(tomada::watch::INTERVAL)).unwrap());
    std::thread::sleep(Duration::from_millis(200));
    assert!(rx.try_recv().is_err(), "an empty list waits for a wake, not for the interval");
    app.project_watch(P, None).unwrap();
    assert_eq!(rx.recv_timeout(Duration::from_secs(2)), Ok(true), "the new watch woke it");
    // While something is watched a wait is the interval.
    let start = Instant::now();
    assert!(!watches.wait(tomada::watch::INTERVAL));
    assert!(start.elapsed() >= tomada::watch::INTERVAL);
}

/// An outside edit races a fresh server's project_watch. Whichever lands
/// first, no commit is lost: either the watch begins at it, or a notice of it
/// follows, and soon, because registration woke the parked watcher.
#[test]
fn an_edit_racing_a_new_watch_is_never_lost() {
    let root = Root::new("race");
    let mut agent = Mcp::start(&root.0, "an agent");
    agent.call("project_create", json!({ "project": P, "width": 64, "height": 36, "frame_rate": 30 }));
    let media = agent.call("media_import", json!({ "project": P, "path": "a.wav" }))["hash"].clone();
    let mut tip = 0;
    for trial in 0..8i64 {
        let mut app = Mcp::start(&root.0, "Tomada desktop");
        let (watching, (committed, sent)) = std::thread::scope(|s| {
            let editor = s.spawn(|| {
                std::thread::sleep(Duration::from_millis((trial % 4) as u64 * 3));
                let made = agent.call("edit_apply", json!({ "project": P, "expected_revision": tip,
                    "ops": [{ "op": "add_clip", "id": format!("c{trial}"), "media": media, "stream": "audio", "track": 0, "start": trial, "duration": 1 }] }));
                (made["revision"].as_i64().unwrap(), Instant::now())
            });
            let watching = app.call("project_watch", json!({ "project": P }));
            (watching, editor.join().unwrap())
        });
        let began = watching["revision"].as_i64().unwrap();
        if began < committed {
            assert_eq!(began, tip);
            let told = app.note();
            let waited = sent.elapsed();
            assert_eq!((told["method"].as_str(), told["params"]["revision"].as_i64()), (Some("notifications/tomada/revision"), Some(committed)), "trial {trial}");
            assert!(waited < Duration::from_secs(1), "trial {trial}: told after {waited:?}");
        } else {
            assert_eq!(began, committed, "trial {trial}");
            app.call("cache_status", json!({}));
            assert!(app.notes.is_empty(), "trial {trial}: a commit before the watch is not reported: {:?}", app.notes);
        }
        tip = committed;
        app.stop();
    }
    // The wake reaches the server's watcher: on a fresh, parked server the
    // first notice after project_watch takes one look, not the old quarter
    // second of idle sleep. The pause before watching steps through that
    // quarter second, so one trial lands where an idle sleep had just begun.
    // Worst of five, with room for a busy machine.
    let mut worst = Duration::ZERO;
    for trial in 0..5i64 {
        let mut app = Mcp::start(&root.0, "Tomada desktop");
        std::thread::sleep(Duration::from_millis(100 + 50 * trial as u64));
        app.call("project_watch", json!({ "project": P }));
        let made = agent.call("edit_apply", json!({ "project": P, "expected_revision": tip,
            "ops": [{ "op": "add_clip", "id": format!("d{trial}"), "media": media, "stream": "audio", "track": 1, "start": trial, "duration": 1 }] }));
        let sent = Instant::now();
        let told = app.note();
        worst = worst.max(sent.elapsed());
        tip = made["revision"].as_i64().unwrap();
        assert_eq!(told["params"]["revision"].as_i64(), Some(tip));
        app.stop();
    }
    assert!(worst < Duration::from_millis(150), "first notice after {worst:?}");
    agent.stop();
}

/// Only the OS callback can wake this workspace after registration. There
/// is no polling thread here and the writer owns a separate watch list.
#[test]
fn an_outside_commit_wakes_the_watcher_without_polling() {
    let root = Root::new("filesystem-wake");
    let mut app = Workspace::without_cache(&root.0).unwrap();
    let mut writer = Workspace::without_cache(&root.0).unwrap();
    app.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    app.project_watch(P, None).unwrap();
    let watches = app.watches();
    assert!(watches.wait(Duration::ZERO), "consume the registration wake");
    assert!(watches.poll().is_empty());
    // A Mac also tells of what happened in the folder shortly before: one look more, and nothing to say.
    while cfg!(target_os = "macos") && watches.wait(Duration::from_millis(500)) {
        assert!(watches.poll().is_empty());
    }

    std::fs::write(root.0.join("other.toma"), b"unrelated").unwrap();
    assert!(!watches.wait(tomada::watch::INTERVAL), "unrelated files cannot wake this watch");

    let edit = Op::SetProjectName { name: Some("New title".into()) };
    let made = writer.edit_apply(P, 0, &[edit], None, None).unwrap();
    assert!(watches.wait(Duration::from_secs(3)), "expected a filesystem wake, not a timeout");
    let events = watches.poll();
    assert_eq!(events.len(), 1);
    let note = revision(&events[0]);
    assert_eq!((note.revision, note.own), (made.revision, false));
    assert!(watches.poll().is_empty());
}

/// A film made anew under another name and renamed over the one that is watched.
#[test]
fn a_film_can_be_replaced_while_it_is_watched() {
    let root = Root::new("replaced");
    let mut app = Workspace::without_cache(&root.0).unwrap();
    app.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    let a = app.media_import(P, "a.wav").unwrap().hash;
    app.edit_apply(P, 0, &[clip("old", &a, 0, 0)], None, None).unwrap();
    app.project_watch(P, None).unwrap();
    app.poll_watches();
    let mut agent = Workspace::without_cache(&root.0).unwrap();
    let anew = |agent: &mut Workspace, id: &str, steps: i64| {
        let name = format!("{id}.toma");
        agent.project_create_timeline(&name, 64, 36, Time::int(30), None).unwrap();
        let b = agent.media_import(&name, "b.wav").unwrap().hash;
        for n in 0..steps {
            agent.edit_apply(&name, n, &[clip(&format!("{id}{n}"), &b, 0, n)], None, None).unwrap();
        }
        root.0.join(name)
    };
    let next = |app: &mut Workspace| {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            if let Some(e) = app.poll_watches().into_iter().next() {
                return revision(&e).clone();
            }
            assert!(Instant::now() < deadline, "nothing was told");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let film = root.0.join(P);

    // As many steps as the old one has: only what is in it tells them apart.
    let made = anew(&mut agent, "one", 1);
    std::fs::rename(&made, &film).expect("a watched film can be renamed over");
    // An edit that was meant for the old one, before anyone has told of the new one, and after.
    let meant = [op(json!({ "op": "set_clip_gain", "clip": "one0", "gain_db": -3 }))];
    let refused = |app: &mut Workspace| {
        let e = app.edit_apply(P, 1, &meant, None, None).unwrap_err();
        assert_eq!((e.code, e.head_revision), (Code::StaleRevision, None), "{e:?}");
    };
    refused(&mut app);
    let n = next(&mut app);
    assert_eq!((n.replaced, n.revision, n.previous_revision, n.own), (true, 1, 1, false));
    refused(&mut app);
    assert!(app.poll_watches().is_empty());
    // Read, it is a film like any other, and goes on being watched.
    assert_eq!(app.project_status(P, None).unwrap().state_hash, n.state_hash);
    app.edit_apply(P, 1, &meant, None, None).unwrap();
    let n = next(&mut app);
    assert_eq!((n.replaced, n.revision, n.own), (false, 2, true));

    // One with fewer steps, copied into the file in two halves: told of once it is whole.
    let made = std::fs::read(anew(&mut agent, "two", 1)).unwrap();
    std::fs::write(&film, &made[..made.len() / 2]).unwrap();
    for _ in 0..10 {
        assert!(app.poll_watches().is_empty(), "half a film was told of");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::fs::write(&film, &made).unwrap();
    let n = next(&mut app);
    assert_eq!((n.replaced, n.revision, n.previous_revision), (true, 1, 2));

    // Taken away first, and another put there a little later.
    let made = anew(&mut agent, "three", 3);
    std::fs::remove_file(&film).unwrap();
    assert!(app.poll_watches().is_empty());
    std::thread::sleep(Duration::from_millis(500));
    std::fs::rename(&made, &film).unwrap();
    let n = next(&mut app);
    assert_eq!((n.replaced, n.revision, app.watches().len()), (true, 3, 1));

    // The same film, gone on with elsewhere and put back, is no other: its new steps are told as ever.
    app.project_status(P, None).unwrap();
    std::fs::copy(&film, root.0.join("copy.toma")).unwrap();
    let b = agent.media_import("copy.toma", "b.wav").unwrap().hash;
    agent.edit_apply("copy.toma", 3, &[clip("more", &b, 0, 9)], None, None).unwrap();
    std::fs::rename(root.0.join("copy.toma"), &film).unwrap();
    let n = next(&mut app);
    assert_eq!((n.replaced, n.revision, n.previous_revision), (false, 4, 3));
}
