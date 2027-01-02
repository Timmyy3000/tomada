//! Checks of the workspace's roots and of `app_session`: a server may be
//! given several folders, takes its default from the desktop app's record of
//! its project folders, and finds the projects a running app has open.
//!
//! The app's side is played here by writing the files it writes: `roots.json`
//! and `sessions/<pid>.json` in a per-user folder made for the test.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, SystemTime};

use serde_json::{json, Value};
use tomada::{session, Code, Op, Time, Workspace};

#[path = "../examples/make_media.rs"]
mod make_media;

/// A fresh folder. Removed on drop.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("tomada-app-session-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir.canonicalize().unwrap())
    }
    fn path(&self) -> &Path {
        &self.0
    }
    fn file(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_string()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Write the record a running app keeps, as the app does: beside, then renamed.
fn write_session(home: &Path, pid: u32, projects: Value) -> PathBuf {
    let dir = home.join("sessions");
    std::fs::create_dir_all(&dir).unwrap();
    let record = json!({ "version": 1, "pid": pid, "app_version": "0.9.0", "started": "2026-12-20T10:00:00Z", "updated": "2026-12-20T10:00:30Z",
        "projects": projects, "something_newer": { "ignored": true } });
    let (temp, file) = (dir.join(format!("{pid}.json.tmp")), dir.join(format!("{pid}.json")));
    std::fs::write(&temp, record.to_string()).unwrap();
    std::fs::rename(&temp, &file).unwrap();
    file
}

fn age(file: &Path, seconds: u64) {
    let handle = std::fs::File::options().write(true).open(file).unwrap();
    handle.set_modified(SystemTime::now() - Duration::from_secs(seconds)).unwrap();
}

#[test]
fn a_path_may_be_in_any_root_and_nowhere_else() {
    let (first, second, outside) = (Dir::new("first"), Dir::new("second"), Dir::new("outside"));
    let mut ws = Workspace::without_cache(first.path()).unwrap();
    let refused = ws.project_create(&second.file("b.toma"), 64, 36).unwrap_err();
    assert!(refused.code == Code::UnsafePath && refused.message.contains("outside the workspace root"), "{refused:?}");

    ws.add_root(second.path()).unwrap();
    ws.project_create("a.toma", 64, 36).unwrap();
    ws.project_create(&second.file("b.toma"), 64, 36).unwrap();
    assert!(first.path().join("a.toma").is_file() && second.path().join("b.toma").is_file(), "a relative path starts at the first root");
    assert_eq!(ws.project_status(&second.file("b.toma"), None).unwrap().revision, 0);
    assert_eq!(ws.app_session().roots, [first.path().to_str().unwrap(), second.path().to_str().unwrap()]);
    assert!(!ws.app_session().following);

    // A render of a project in one root may land in another, and nowhere else.
    ws.render_png(&second.file("b.toma"), "b.png", None, false).unwrap();
    assert!(first.path().join("b.png").is_file());
    assert_eq!(ws.render_png("a.toma", &outside.file("a.png"), None, false).unwrap_err().code, Code::UnsafePath);
    assert_eq!(ws.project_status(&outside.file("c.toma"), None).unwrap_err().code, Code::UnsafePath);
    // A project is still not an output, whichever root holds it and by whatever name.
    std::fs::hard_link(second.path().join("b.toma"), second.path().join("alias.png")).unwrap();
    let kept = ws.render_png(&second.file("b.toma"), &second.file("alias.png"), None, true).unwrap_err();
    assert!(kept.code == Code::UnsafePath && kept.message.contains("never replaces it"), "{kept:?}");
    // A root that is not a folder is refused when it is added.
    assert_eq!(ws.add_root(first.path().join("missing")).unwrap_err().code, Code::NotFound);

    // A link out of a root is followed and refused, as it is with one root.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(outside.path(), second.path().join("door")).unwrap();
        assert_eq!(ws.project_create(&second.file("door/x.toma"), 64, 36).unwrap_err().code, Code::UnsafePath);
    }
}

/// Media in a root other than the first is linked by its full path, found
/// again from it, and protected from outputs like any other source. Needs ffmpeg.
#[test]
fn media_in_another_root_is_linked_and_protected() {
    let (first, second) = (Dir::new("media-first"), Dir::new("media-second"));
    make_media::plate(second.path(), 64, 36, 1);
    make_media::plate(first.path(), 64, 36, 1);
    let far = second.file("plate.mp4");
    let mut ws = Workspace::without_cache(first.path()).unwrap();
    ws.add_root(second.path()).unwrap();
    ws.project_create_timeline("p.toma", 64, 36, Time::int(30), None).unwrap();
    assert_eq!(ws.media_import("p.toma", "plate.mp4").unwrap().path, "plate.mp4", "inside the first root the short form is stored");
    let linked = ws.media_import("p.toma", &far).unwrap();
    assert_eq!(linked.path, far, "elsewhere the path is stored whole and untouched");
    assert_eq!(ws.project_status("p.toma", None).unwrap().media[0].path, far);

    // It is found again from what was stored: a clip of it renders.
    let clip: Op = serde_json::from_value(json!({ "op": "add_clip", "id": "far", "media": linked.hash, "stream": "video", "track": 0, "start": 0, "duration": "1/2" })).unwrap();
    ws.edit_apply("p.toma", 0, &[clip], None, None).unwrap();
    assert_eq!(ws.render_range("p.toma", "half.mkv", None, None, None, false, false).unwrap().end_frame, 15);

    // No output replaces it, by its own name or through a link beside it.
    let over = ws.render_range("p.toma", &far, None, None, None, true, false).unwrap_err();
    assert!(over.code == Code::UnsafePath && over.message.contains("never replaces it"), "{over:?}");
    std::fs::hard_link(&far, second.path().join("other.mp4")).unwrap();
    let linked_over = ws.render_range("p.toma", &second.file("other.mp4"), None, None, None, true, false).unwrap_err();
    assert!(linked_over.code == Code::UnsafePath && linked_over.message.contains("never replaces it"), "{linked_over:?}");

    // A workspace without that root says the media is not there, and does not guess.
    let mut alone = Workspace::without_cache(first.path()).unwrap();
    let lost = alone.render_range("p.toma", "alone.mkv", None, None, None, false, false).unwrap_err();
    assert!(lost.code == Code::NotFound && lost.message.contains("plate.mp4"), "{lost:?}");
}

#[test]
fn the_app_s_open_projects_are_found_and_reachable() {
    let (root, home, elsewhere) = (Dir::new("root"), Dir::new("home"), Dir::new("elsewhere"));
    let open = elsewhere.file("film.toma");
    Workspace::without_cache(elsewhere.path()).unwrap().project_create("film.toma", 64, 36).unwrap();
    Workspace::without_cache(root.path()).unwrap().project_create("near.toma", 64, 36).unwrap();

    let mut ws = Workspace::without_cache(root.path()).unwrap();
    ws.follow_app(home.path());
    let quiet = ws.app_session();
    assert!(quiet.following && quiet.apps.is_empty() && quiet.roots == [root.path().to_str().unwrap()], "{quiet:?}");
    assert_eq!(ws.project_status(&open, None).unwrap_err().code, Code::UnsafePath, "not open in any app yet");

    // The app opens two projects: one elsewhere, one inside the root.
    let record = write_session(home.path(), 4242, json!([
        { "path": open, "branch": "main", "revision": 0 },
        { "path": root.file("near.toma"), "revision": 0 },
        { "path": "relative.toma" },
        { "path": elsewhere.file("gone.toma") },
        { "path": if cfg!(windows) { "C:\\top.toma" } else { "/top.toma" } }
    ]));
    let seen = ws.app_session();
    assert_eq!(seen.roots, [root.path().to_str().unwrap(), elsewhere.path().to_str().unwrap()]);
    assert_eq!(seen.home.as_deref(), home.path().to_str());
    let app = &seen.apps[0];
    assert_eq!((app.pid, app.app_version.as_deref(), app.updated.as_deref(), app.projects.len()), (Some(4242), Some("0.9.0"), Some("2026-12-20T10:00:30Z"), 4), "a relative path is not a project");
    assert!(app.projects[3].revision.is_none() && app.projects[3].note.as_deref().is_some_and(|n| n.contains("outside the workspace root")), "the top of a disk is never a root: {:?}", app.projects[3]);
    let film = &app.projects[0];
    assert_eq!((film.path.as_str(), film.project.as_str(), film.branch.as_deref(), film.shown_revision, film.revision, &film.note), (open.as_str(), open.as_str(), Some("main"), Some(0), Some(0), &None));
    let near = &app.projects[1];
    assert_eq!((near.project.as_str(), near.branch.as_deref(), near.revision), ("near.toma", None, Some(0)), "inside the first root the short name is given");
    let gone = &app.projects[2];
    assert!(gone.revision.is_none() && gone.note.is_some(), "{gone:?}");

    // The value it gives is what every other call takes, and an edit made
    // with it shows as the file's revision while the app still shows the old one.
    ws.edit_apply(&film.project, film.revision.unwrap(), &[Op::SetBackground { asset: None }], None, None).unwrap();
    let after = ws.app_session();
    assert_eq!((after.apps[0].projects[0].shown_revision, after.apps[0].projects[0].revision), (Some(0), Some(1)));
    ws.render_png(&film.project, &elsewhere.file("film.png"), None, false).unwrap();

    // What the person wrote on it in the app's Review is named once it is there.
    assert_eq!(after.apps[0].projects[0].review, None);
    let notes = format!("{open}.review");
    std::fs::create_dir(&notes).unwrap();
    std::fs::write(std::path::Path::new(&notes).join("notes.json"), "{}").unwrap();
    let named = ws.app_session().apps[0].projects[0].review.clone().unwrap();
    assert!(named.starts_with(&notes) && named.ends_with("notes.json"), "{named}");

    // A second app is listed beside the first; a record that is not JSON is passed over.
    write_session(home.path(), 99, json!([]));
    std::fs::write(home.path().join("sessions/7.json"), "{ not json").unwrap();
    std::fs::write(home.path().join("sessions/notes.txt"), "{}").unwrap();
    assert_eq!(ws.app_session().apps.iter().map(|a| a.pid).collect::<Vec<_>>(), [Some(4242), Some(99)]);

    // An app that stopped writing is not running: its project is out of reach again.
    age(&record, session::STALE_SECONDS + 30);
    let stale = ws.app_session();
    assert_eq!((stale.apps.len(), stale.roots.len()), (1, 1), "{stale:?}");
    assert_eq!(ws.project_status(&open, None).unwrap_err().code, Code::UnsafePath);
    age(&record, session::STALE_SECONDS - 30);
    assert_eq!(ws.project_status(&open, None).unwrap().revision, 1);

    // Closed in the app, by a record without it or by no record at all.
    write_session(home.path(), 4242, json!([]));
    assert_eq!(ws.project_status(&open, None).unwrap_err().code, Code::UnsafePath);
    write_session(home.path(), 4242, json!([{ "path": open }]));
    assert!(ws.project_status(&open, None).is_ok());
    std::fs::remove_file(&record).unwrap();
    assert_eq!(ws.project_status(&open, None).unwrap_err().code, Code::UnsafePath);
}

#[test]
fn the_app_s_project_folders_are_read_from_its_record() {
    let (home, one, two) = (Dir::new("folders-home"), Dir::new("folders-one"), Dir::new("folders-two"));
    assert!(session::roots(home.path()).is_empty(), "no record, no folders");
    let missing = one.path().join("missing");
    std::fs::write(home.path().join("roots.json"), json!({ "version": 1, "roots": [one.path(), missing, "relative", two.path()], "later": 1 }).to_string()).unwrap();
    assert_eq!(session::roots(home.path()), [one.path(), two.path()]);
    std::fs::write(home.path().join("roots.json"), "[").unwrap();
    assert!(session::roots(home.path()).is_empty());
}

// ------------------------------------------------------------------ the agent story

struct Mcp {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
    instructions: String,
}

impl Mcp {
    fn start(home: &Path, cwd: &Path, flags: &[&str]) -> Mcp {
        let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp"))
            .args(flags)
            .env("TOMADA_HOME", home)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start tomada-mcp");
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut mcp = Mcp { child, stdin, stdout, next_id: 1, instructions: String::new() };
        let init = mcp.request("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "app-session", "version": "0" } }));
        assert_eq!(init["result"]["serverInfo"]["contract"], tomada::CONTRACT_VERSION);
        mcp.instructions = init["result"]["instructions"].as_str().unwrap().to_string();
        mcp.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        mcp
    }
    fn send(&mut self, msg: &Value) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{msg}").unwrap();
        stdin.flush().unwrap();
    }
    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).expect("one JSON reply per line");
        assert_eq!(reply["id"], id);
        reply
    }
    fn result(&mut self, tool: &str, args: Value) -> Value {
        let reply = self.request("tools/call", json!({ "name": tool, "arguments": args }));
        assert!(reply["result"].is_object(), "{tool}: {reply}");
        reply["result"].clone()
    }
    fn call(&mut self, tool: &str, args: Value) -> Value {
        let result = self.result(tool, args);
        assert_eq!(result["isError"], false, "{tool} failed: {}", result["structuredContent"]);
        result["structuredContent"].clone()
    }
    fn stop(mut self) {
        drop(self.stdin.take());
        assert!(self.child.wait().unwrap().success());
    }
}

/// An agent whose server was started with no arguments is asked to edit "the
/// project I have open": it asks the server, gets the project, and edits it.
#[test]
fn an_agent_edits_the_project_the_user_has_open() {
    let (home, projects, other, cwd) = (Dir::new("agent-home"), Dir::new("agent-projects"), Dir::new("agent-other"), Dir::new("agent-cwd"));
    std::fs::write(home.path().join("roots.json"), json!({ "version": 1, "roots": [projects.path()] }).to_string()).unwrap();
    Workspace::without_cache(other.path()).unwrap().project_create("open.toma", 64, 36).unwrap();
    write_session(home.path(), 31, json!([{ "path": other.file("open.toma"), "branch": "main", "revision": 0 }]));

    let mut mcp = Mcp::start(home.path(), cwd.path(), &["--no-cache"]);
    assert!(mcp.instructions.contains("app_session is only for the project they have open"));
    let listed = mcp.request("tools/list", json!({}));
    let tools = listed["result"]["tools"].as_array().unwrap();
    let listed = tools.iter().find(|t| t["name"] == "app_session").unwrap();
    assert_eq!(listed["inputSchema"]["required"].as_array().map(Vec::len), Some(0));

    let session = mcp.call("app_session", json!({}));
    assert_eq!(session["roots"], json!([projects.path(), other.path()]), "the app's folder is the default root, not the directory the server started in");
    assert_eq!(session["following"], true);
    let open = session["apps"][0]["projects"][0].clone();
    assert_eq!((open["revision"].as_i64(), open["shown_revision"].as_i64()), (Some(0), Some(0)));
    let commit = mcp.call("edit_apply", json!({ "project": open["project"], "expected_revision": open["revision"], "ops": [{ "op": "set_background", "asset": null }] }));
    assert_eq!(commit["revision"], 1);
    assert_eq!(mcp.call("app_session", json!({}))["apps"][0]["projects"][0]["revision"], 1);
    // A new project with a plain name lands in the app's folder.
    mcp.call("project_create", json!({ "project": "new.toma", "width": 64, "height": 36 }));
    assert!(projects.path().join("new.toma").is_file() && !cwd.path().join("new.toma").exists());
    // The tool takes no arguments.
    assert_eq!(mcp.result("app_session", json!({ "project": "x" }))["isError"], true);
    mcp.stop();

    // Roots given on the command line replace the app's folders; its open projects still count.
    let mut mcp = Mcp::start(home.path(), cwd.path(), &["--no-cache", "--root", cwd.path().to_str().unwrap(), "--root", projects.path().to_str().unwrap()]);
    assert_eq!(mcp.call("app_session", json!({}))["roots"], json!([cwd.path(), projects.path(), other.path()]));
    assert_eq!(mcp.call("project_status", json!({ "project": projects.file("new.toma") }))["revision"], 0);
    assert_eq!(mcp.result("project_status", json!({ "project": "new.toma" }))["structuredContent"]["error"]["code"], "not_found", "a plain name starts at the first root");
    mcp.stop();
}

/// `--no-app` keeps a server to the roots it was given.
#[test]
fn a_server_told_not_to_follow_the_app_does_not() {
    let (home, projects, other, cwd) = (Dir::new("alone-home"), Dir::new("alone-projects"), Dir::new("alone-other"), Dir::new("alone-cwd"));
    std::fs::write(home.path().join("roots.json"), json!({ "version": 1, "roots": [projects.path()] }).to_string()).unwrap();
    Workspace::without_cache(other.path()).unwrap().project_create("open.toma", 64, 36).unwrap();
    write_session(home.path(), 31, json!([{ "path": other.file("open.toma") }]));

    let mut mcp = Mcp::start(home.path(), cwd.path(), &["--no-cache", "--no-app"]);
    let session = mcp.call("app_session", json!({}));
    assert_eq!((session["roots"].clone(), session["following"].as_bool(), session["apps"].as_array().map(Vec::len), session.get("home")), (json!([cwd.path()]), Some(false), Some(0), None));
    let refused = mcp.result("project_status", json!({ "project": other.file("open.toma") }));
    assert_eq!((refused["isError"].as_bool(), refused["structuredContent"]["error"]["code"].as_str()), (Some(true), Some("unsafe_path")));
    mcp.stop();
}

/// One file outside the roots, allowed by itself: read, and nothing else.
/// Needs ffmpeg.
#[test]
fn a_single_file_can_be_read_and_nothing_beside_it() {
    let (root, downloads, list_dir) = (Dir::new("file-root"), Dir::new("file-downloads"), Dir::new("file-list"));
    make_media::plate(downloads.path(), 64, 36, 1);
    for name in ["other.mp4", "secret.mp4"] {
        std::fs::copy(downloads.path().join("plate.mp4"), downloads.path().join(name)).unwrap();
    }
    let (clip, other) = (downloads.file("plate.mp4"), downloads.file("other.mp4"));
    let mut ws = Workspace::without_cache(root.path()).unwrap();
    ws.project_create_timeline("p.toma", 64, 36, Time::int(30), None).unwrap();
    let refused = |e: tomada::Error| assert!(e.code == Code::UnsafePath && e.message.contains("outside the workspace root"), "{e:?}");
    refused(ws.media_import("p.toma", &clip).unwrap_err());

    ws.add_file(&clip).unwrap();
    assert_eq!(ws.app_session().files, std::slice::from_ref(&clip));
    assert_eq!(ws.app_session().roots, [root.path().to_str().unwrap()], "its folder is no root");
    let media = ws.media_import("p.toma", &clip).unwrap();
    assert_eq!(media.path, clip, "it is linked by its full path");
    let add: Vec<Op> = serde_json::from_value(json!([{ "op": "add_clip", "id": "a", "media": media.hash, "stream": "video", "start": 0, "duration": 1 }])).unwrap();
    let revision = ws.edit_apply("p.toma", 0, &add, None, None).unwrap().revision;
    let drawn = ws.render_frame_pixels("p.toma", Some(revision), 3).unwrap().1;

    // Nothing beside it, by any spelling; nothing written there; and it is never replaced.
    refused(ws.media_import("p.toma", &other).unwrap_err());
    refused(ws.media_import("p.toma", &format!("{}/../{}/other.mp4", downloads.path().display(), downloads.path().file_name().unwrap().to_str().unwrap())).unwrap_err());
    assert_eq!(ws.media_import("p.toma", &format!("{}/./plate.mp4", downloads.path().display())).unwrap().hash, media.hash, "the same file spelled otherwise");
    let before = std::fs::read(&clip).unwrap();
    for out in [clip.as_str(), &downloads.file("new.mp4")] {
        assert_eq!(ws.render_range("p.toma", out, None, None, None, true, false).unwrap_err().code, Code::UnsafePath, "{out}");
    }
    assert!(std::fs::read(&clip).unwrap() == before && !downloads.path().join("new.mp4").exists());
    assert_eq!(ws.add_file(downloads.path()).unwrap_err().code, Code::NotFound, "a folder is not a file");
    assert_eq!(ws.add_file(downloads.path().join("missing.mp4")).unwrap_err().code, Code::NotFound);
    assert!(ws.media_import("p.toma", downloads.path().to_str().unwrap()).is_err());

    // A project is written to, so allowing its file opens nothing.
    let far = Dir::new("file-project");
    Workspace::without_cache(far.path()).unwrap().project_create("far.toma", 64, 36).unwrap();
    ws.add_file(far.path().join("far.toma")).unwrap();
    assert_eq!(ws.project_status(&far.file("far.toma"), None).unwrap_err().code, Code::UnsafePath);
    // Assets are read the same way.
    std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/mark.svg"), far.path().join("mark.svg")).unwrap();
    refused(ws.asset_import("p.toma", &far.file("mark.svg"), tomada::AssetKind::Svg).unwrap_err());
    ws.add_file(far.path().join("mark.svg")).unwrap();
    ws.asset_import("p.toma", &far.file("mark.svg"), tomada::AssetKind::Svg).unwrap();

    // A list is read at every call: what it stops naming is refused at once, also where a project links it.
    let list = list_dir.path().join("files.json");
    let mut ws = Workspace::without_cache(root.path()).unwrap();
    ws.follow_file_list(&list);
    let gone = ws.render_frame_pixels("p.toma", Some(revision), 3).unwrap_err();
    assert_eq!(gone.code, Code::NotFound, "{gone}");
    std::fs::write(&list, json!({ "version": 1, "files": [clip, "relative.mp4", downloads.file("missing.mp4")] }).to_string()).unwrap();
    assert!(ws.render_frame_pixels("p.toma", Some(revision), 3).unwrap().1 == drawn);
    assert_eq!(ws.app_session().files, std::slice::from_ref(&clip));
    std::fs::write(&list, "{ not json").unwrap();
    assert_eq!(ws.render_frame_pixels("p.toma", Some(revision), 3).unwrap_err().code, Code::NotFound);

    // Links are judged by where they lead.
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        std::fs::write(&list, json!({ "files": [clip] }).to_string()).unwrap();
        // To the allowed file: read as it from inside the root. From outside, the link is a
        // path like any other there: refused by its text, before it is looked at.
        symlink(&clip, root.path().join("in.mp4")).unwrap();
        symlink(&clip, downloads.path().join("beside.mp4")).unwrap();
        assert_eq!(ws.media_import("p.toma", "in.mp4").unwrap().path, clip);
        refused(ws.media_import("p.toma", &downloads.file("beside.mp4")).unwrap_err());
        // To another file: refused, by whatever name, also the allowed one's own.
        symlink(downloads.path().join("secret.mp4"), root.path().join("trick.mp4")).unwrap();
        assert_eq!(ws.media_import("p.toma", "trick.mp4").unwrap_err().code, Code::UnsafePath);
        std::fs::rename(&clip, downloads.path().join("moved.mp4")).unwrap();
        symlink(downloads.path().join("secret.mp4"), &clip).unwrap();
        assert!(ws.app_session().files.is_empty(), "a link in the place of the file named is passed over");
        assert_eq!(ws.media_import("p.toma", &clip).unwrap_err().code, Code::UnsafePath);
        // And with a file allowed at the start: what it led to then is what may be read.
        let mut ws = Workspace::without_cache(root.path()).unwrap();
        ws.add_file(&clip).unwrap();
        assert_eq!(ws.app_session().files, [downloads.file("secret.mp4")]);
        std::fs::remove_file(&clip).unwrap();
        symlink(&other, &clip).unwrap();
        assert_eq!(ws.media_import("p.toma", &clip).unwrap_err().code, Code::UnsafePath, "the link was turned to another file since");
    }
}

/// The same through the app's record and the real server's arguments.
#[test]
fn a_server_reads_the_files_the_app_and_its_caller_allow() {
    let (root, home, downloads) = (Dir::new("serve-root"), Dir::new("serve-home"), Dir::new("serve-downloads"));
    make_media::plate(downloads.path(), 64, 36, 1);
    let clip = downloads.file("plate.mp4");
    let write = |files: Value| {
        std::fs::create_dir_all(home.path().join("sessions")).unwrap();
        std::fs::write(home.path().join("sessions/7.json"), json!({ "version": 1, "projects": [], "files": files }).to_string()).unwrap();
    };
    let mut ws = Workspace::without_cache(root.path()).unwrap();
    ws.project_create_timeline("p.toma", 64, 36, Time::int(30), None).unwrap();
    ws.follow_app(home.path());
    assert_eq!(ws.media_import("p.toma", &clip).unwrap_err().code, Code::UnsafePath);
    write(json!([clip]));
    ws.media_import("p.toma", &clip).unwrap();
    age(&home.path().join("sessions/7.json"), session::STALE_SECONDS + 5);
    assert!(ws.app_session().files.is_empty(), "the record of an app that is gone allows nothing");

    let import = |extra: &[&str]| -> Value {
        let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp"))
            .args(["--root", root.path().to_str().unwrap(), "--no-app", "--no-cache"])
            .args(extra)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "media_import", "arguments": { "project": "p.toma", "path": clip } } });
        writeln!(child.stdin.take().unwrap(), "{call}").unwrap();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
        child.wait().unwrap();
        serde_json::from_str::<Value>(&line).unwrap()["result"].clone()
    };
    let list = home.file("list.json");
    std::fs::write(&list, json!({ "version": 1, "files": [clip] }).to_string()).unwrap();
    assert_eq!(import(&[])["structuredContent"]["error"]["code"], "unsafe_path");
    assert_eq!(import(&["--file", &clip])["isError"], false);
    assert_eq!(import(&["--file-list", &list])["isError"], false);
}

/// A mono 16-bit WAV of `n` samples at 48 kHz, all of `level`: a file unlike any of another level.
fn wav(level: i16, n: u32) -> Vec<u8> {
    let bytes = n * 2;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    out.extend_from_slice(&48_000u32.to_le_bytes());
    out.extend_from_slice(&96_000u32.to_le_bytes());
    out.extend_from_slice(b"\x02\0\x10\0data");
    out.extend_from_slice(&bytes.to_le_bytes());
    (0..n).for_each(|_| out.extend_from_slice(&level.to_le_bytes()));
    out
}

/// What was decoded of a file is no more to be had than the file. Needs ffmpeg.
#[test]
fn what_is_kept_of_a_withdrawn_file_is_not_used() {
    let (root, far, lists) = (Dir::new("kept-root"), Dir::new("kept-far"), Dir::new("kept-list"));
    std::fs::write(far.path().join("tone.wav"), wav(9000, 48_000)).unwrap();
    std::fs::write(root.path().join("near.wav"), wav(7000, 48_000)).unwrap();
    let (tone, list) = (far.file("tone.wav"), lists.path().join("files.json"));
    let allow = |files: Value| std::fs::write(&list, json!({ "files": files }).to_string()).unwrap();
    allow(json!([tone]));
    let mut ws = Workspace::with_cache(root.path(), tomada::CacheConfig::default()).unwrap();
    ws.follow_file_list(&list);
    ws.project_create_timeline("p.toma", 64, 36, Time::int(30), None).unwrap();
    let (far_sound, near) = (ws.media_import("p.toma", &tone).unwrap().hash, ws.media_import("p.toma", "near.wav").unwrap().hash);
    let ops: Vec<Op> = serde_json::from_value(json!([
        { "op": "add_clip", "id": "far", "media": far_sound, "stream": "audio", "track": 0, "start": 0, "duration": "1/2" },
        { "op": "add_clip", "id": "near", "media": near, "stream": "audio", "track": 0, "start": "1/2", "duration": "1/2" } ]))
    .unwrap();
    let head = ws.edit_apply("p.toma", 0, &ops, None, None).unwrap().revision;
    let window = |ws: &mut Workspace, from: i64| ws.render_pcm_window("p.toma", head, from, 1000, None, None, false);
    let (heard, beside) = (window(&mut ws, 0).unwrap().pcm, window(&mut ws, 24_000).unwrap().pcm);
    ws.media_peaks("p.toma", &far_sound, None, None, Some(4), None).unwrap();
    assert!(window(&mut ws, 0).unwrap().pcm == heard && ws.sound_decoders_started() == 2, "from the cache");

    allow(json!([]));
    for restarted in [false, true] {
        if restarted {
            ws = Workspace::with_cache(root.path(), tomada::CacheConfig::default()).unwrap();
            ws.follow_file_list(&list);
        }
        for e in [
            window(&mut ws, 0).unwrap_err(),
            ws.media_peaks("p.toma", &far_sound, None, None, Some(4), None).unwrap_err(),
            ws.media_silences("p.toma", &far_sound, None, None, None, None).unwrap_err(),
            ws.audio_prewarm("p.toma", head, 0, 1000, None).unwrap_err(),
            ws.audio_measure("p.toma", &tomada::MixOptions::default()).unwrap_err(),
        ] {
            assert!(e.code == Code::NotFound && e.message.contains("tone.wav") && e.message.contains("may not read"), "{e}");
        }
        assert!(window(&mut ws, 24_000).unwrap().pcm == beside, "a part without it plays on");
    }
    allow(json!([tone]));
    assert!(window(&mut ws, 0).unwrap().pcm == heard);
    // A file in the roots that is gone is another matter: what was decoded of it is still its sound.
    std::fs::remove_file(root.path().join("near.wav")).unwrap();
    assert!(window(&mut ws, 24_000).unwrap().pcm == beside);
}

/// Three hundred files allowed one by one cost a call about what their folder does.
#[test]
fn many_single_files_are_as_quick_as_their_folder() {
    let (root, far, lists) = (Dir::new("many-root"), Dir::new("many-far"), Dir::new("many-list"));
    let files: Vec<String> = (0..300)
        .map(|i| {
            let file = far.path().join(format!("{i}.wav"));
            std::fs::write(&file, wav(i as i16 + 1, 480)).unwrap();
            file.to_str().unwrap().to_string()
        })
        .collect();
    let list = lists.path().join("files.json");
    std::fs::write(&list, json!({ "files": files }).to_string()).unwrap();
    std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/mark.svg"), root.path().join("mark.svg")).unwrap();
    let mut listed = Workspace::without_cache(root.path()).unwrap();
    listed.follow_file_list(&list);
    listed.project_create("p.toma", 64, 36).unwrap();
    let imported = listed.media_import_many("p.toma", &files).unwrap();
    assert_eq!(imported.imported, 300);
    let svg = listed.asset_import("p.toma", "mark.svg", tomada::AssetKind::Svg).unwrap().hash;
    let ops: Vec<Op> = serde_json::from_value(json!([{ "op": "add_vector", "svg": svg, "x": 0, "y": 0 }])).unwrap();
    listed.edit_apply("p.toma", 0, &ops, None, None).unwrap();
    let mut folder = Workspace::without_cache(root.path()).unwrap();
    folder.add_root(far.path()).unwrap();

    let still = |ws: &mut Workspace| {
        // The first starts the graphics adapter; the best of the rest is the call itself.
        (0..5)
            .map(|_| {
                let began = std::time::Instant::now();
                ws.render_png("p.toma", "still.png", None, true).unwrap();
                began.elapsed()
            })
            .min()
            .unwrap()
    };
    let (by_folder, by_list) = (still(&mut folder), still(&mut listed));
    eprintln!("300 linked files: {by_folder:?} by folder, {by_list:?} by list");
    assert!(by_list < by_folder * 2 + Duration::from_millis(60), "{by_list:?} by list, {by_folder:?} by folder");
}

/// A file allowed by itself opens nothing it names: a playlist called a video
/// is refused, whatever it points to. The kinds are in tests/media_formats.rs.
#[test]
fn a_single_file_that_is_a_playlist_opens_nothing() {
    let (root, far) = (Dir::new("list-root"), Dir::new("list-far"));
    make_media::plate(far.path(), 64, 36, 1);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = format!("http://{}/plate.mp4", listener.local_addr().unwrap());
    let mut ws = Workspace::without_cache(root.path()).unwrap();
    ws.project_create_timeline("p.toma", 64, 36, Time::int(30), None).unwrap();
    for (i, of) in ["plate.mp4".to_string(), far.file("plate.mp4"), address].iter().enumerate() {
        let concat = format!("ffconcat version 1.0\nfile '{of}'\n");
        let hls = format!("#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1.0,\n{of}\n#EXT-X-ENDLIST\n");
        let dash = format!(
            "<?xml version=\"1.0\"?>\n<MPD xmlns=\"urn:mpeg:dash:schema:mpd:2011\" profiles=\"urn:mpeg:dash:profile:isoff-on-demand:2011\" type=\"static\" mediaPresentationDuration=\"PT1S\" minBufferTime=\"PT1S\"><Period><AdaptationSet mimeType=\"video/mp4\"><Representation id=\"1\" bandwidth=\"1000\" width=\"64\" height=\"36\" codecs=\"avc1.42c00a\"><BaseURL>{of}</BaseURL></Representation></AdaptationSet></Period></MPD>\n"
        );
        for (kind, text) in [("concat", concat), ("hls", hls), ("dash", dash)] {
            let file = far.path().join(format!("{kind}-{i}.mp4"));
            std::fs::write(&file, text).unwrap();
            ws.add_file(&file).unwrap();
            let e = ws.media_import("p.toma", file.to_str().unwrap()).unwrap_err();
            assert!(e.code == Code::Media && e.message.contains("never playlists"), "{kind} of {of}: {e}");
        }
    }
    assert!(listener.accept().is_err(), "no address was asked");
}
