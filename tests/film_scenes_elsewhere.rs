//! A project from a folder the engine was not started with, as a scene of a film: its footage is copied beside the film,
//! the permission can end afterwards, and a project that somebody forged reaches nothing by it. Needs ffmpeg and a
//! graphics adapter.

use std::path::{Path, PathBuf};
use std::process::Command;

use rusqlite::{params, Connection};
use serde_json::{json, Value};
use tomada::{Code, Job, Request, Workspace};

const FILM: &str = "film.toma";

/// The folder of a film, which is all the engine was started with, and others beside it that it was not.
struct Desk {
    base: PathBuf,
    ws: Workspace,
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn run(ws: &mut Workspace, project: &str, tool: &str, mut args: Value) -> tomada::Result<Value> {
    args["project"] = json!(project);
    ws.execute(serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).expect("a call a client may send"))
}

fn footage(file: &Path, source: &str) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let source = format!("{source}=s=160x90:r=5:d=3");
    let done = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", &source, "-c:v", "libx264", "-pix_fmt", "yuv420p"]).arg(file).status().expect("run ffmpeg");
    assert!(done.success());
}

/// All that is in a folder, with its bytes.
fn all_in(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()) {
        if entry.is_dir() { out.extend(all_in(&entry)) } else { out.push((entry.clone(), std::fs::read(&entry).unwrap())) }
    }
    out.sort();
    out
}

impl Desk {
    fn new(name: &str) -> Desk {
        let base = std::env::temp_dir().join(format!("tomada-elsewhere-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("film")).unwrap();
        let base = base.canonicalize().unwrap();
        let mut d = Desk { ws: Desk::engine(&base), base };
        run(&mut d.ws, FILM, "project_create", json!({ "width": 160, "height": 90, "frame_rate": 5 })).unwrap();
        d.allow(&[]);
        d
    }

    /// An engine as the app starts one.
    fn engine(base: &Path) -> Workspace {
        let mut ws = Workspace::without_cache(base.join("film")).unwrap();
        ws.follow_file_list(base.join("allowed.json"));
        ws
    }

    /// A project in a folder of its own that plays `media/v.mp4` there.
    fn part(&self, folder: &str, source: &str) -> PathBuf {
        let at = self.base.join(folder);
        footage(&at.join("media/v.mp4"), source);
        let mut ws = Workspace::without_cache(&at).unwrap();
        run(&mut ws, "part.toma", "project_create", json!({ "width": 160, "height": 90, "frame_rate": 5 })).unwrap();
        let hash = run(&mut ws, "part.toma", "media_import", json!({ "path": "media/v.mp4" })).unwrap()["hash"].clone();
        run(&mut ws, "part.toma", "edit_apply", json!({ "expected_revision": 0, "ops": [{ "op": "add_clip", "id": "one", "media": hash, "stream": "video", "track": 0, "start": 0, "duration": 3 }] })).unwrap();
        at.join("part.toma")
    }

    /// What the person allows from now on.
    fn allow(&self, files: &[&Path]) {
        std::fs::write(self.base.join("allowed.json"), json!({ "version": 1, "files": files }).to_string()).unwrap();
    }

    fn call(&mut self, tool: &str, args: Value) -> tomada::Result<Value> {
        run(&mut self.ws, FILM, tool, args)
    }

    fn fits(&mut self, part: &Path) -> Value {
        self.call("project_fits", json!({ "file": part })).unwrap()
    }

    fn copy(&mut self, parts: &[&Path]) -> tomada::Result<Value> {
        self.call("footage_copy", json!({ "files": parts }))
    }

    /// Why none of these projects was copied from.
    #[track_caller]
    fn left(&mut self, parts: &[&Path]) -> String {
        let done = self.copy(parts).unwrap();
        assert!(done["copied"] == json!([]) && done["left"].as_array().unwrap().len() == parts.len(), "{done}");
        done["left"][0]["why"].as_str().unwrap().to_string()
    }

    fn tip(&mut self) -> i64 {
        self.call("project_status", json!({})).unwrap()["head_revision"].as_i64().unwrap()
    }

    fn bring(&mut self, id: &str, part: &Path) -> tomada::Result<Value> {
        let on = self.tip();
        self.call("edit_apply", json!({ "expected_revision": on, "ops": [
            { "op": "set_sequence", "id": id, "file": part },
            { "op": "add_clip", "media": format!("sequence:{id}"), "stream": "video", "track": 0, "start": 0, "duration": 3 },
        ] }))
    }

    /// The names beside the film, those in `media/` too.
    fn beside(&self) -> Vec<String> {
        let film = self.base.join("film");
        all_in(&film).into_iter().map(|(p, _)| p.strip_prefix(&film).unwrap().to_string_lossy().replace('\\', "/")).collect()
    }

    fn linked(&self) -> i64 {
        Connection::open(self.base.join("film").join(FILM)).unwrap().query_row("SELECT count(*) FROM media", [], |r| r.get(0)).unwrap()
    }

    /// Nothing came of it: no file beside the film, no folder and no link in it.
    #[track_caller]
    fn untouched(&self, what: &str) {
        assert_eq!((self.beside(), self.linked()), (vec![FILM.to_string()], 0), "{what}");
        assert!(!self.base.join("film/media").exists(), "{what}: the folder was left");
    }
}

/// Write `value` at `field` of what a project says of its footage.
fn forge(part: &Path, field: &str, value: impl Into<Value>) {
    let value = match value.into() {
        Value::String(s) => rusqlite::types::Value::Text(s),
        other => rusqlite::types::Value::Integer(other.as_i64().unwrap()),
    };
    let done = Connection::open(part).unwrap().execute("UPDATE media SET info = json_set(info, ?1, ?2)", params![format!("$.{field}"), value]).unwrap();
    assert_eq!(done, 1);
}

#[test]
fn a_pick_is_copied_and_plays_when_the_permission_has_ended() {
    let mut d = Desk::new("pick");
    let part = d.part("talk", "testsrc2");
    let video = d.base.join("talk/media/v.mp4");
    let before = all_in(&d.base.join("talk"));

    d.allow(&[&part]);
    let fits = d.fits(&part);
    let one = &fits["copies"][0];
    assert_eq!((&fits["why"], &fits["missing"], one["elsewhere"].as_bool(), one["network"].as_bool(), one["allowed"].as_bool()), (&Value::Null, &json!([]), Some(false), Some(false), Some(false)), "{fits}");
    assert_eq!(one["bytes"].as_u64().unwrap(), video.metadata().unwrap().len());
    assert!(fits["room"].as_u64().unwrap() > 0);
    // The path it gives is the one that is allowed then.
    let path = PathBuf::from(one["path"].as_str().unwrap());
    d.untouched("asking copies nothing");

    d.allow(&[&part, &path]);
    assert_eq!(d.fits(&part)["copies"][0]["allowed"], true);
    let copied = d.copy(&[&part]).unwrap();
    assert_eq!((&copied["copied"][0]["path"], &copied["bytes"]), (&json!("media/v.mp4"), &one["bytes"]), "{copied}");
    assert_eq!(d.tip(), 0, "no revision is made");
    let fits = d.fits(&part);
    assert!(fits["copies"].is_null() && fits["why"].is_null(), "{fits}");
    d.bring("talk", &part).unwrap();

    d.allow(&[]);
    let mut alone = Workspace::without_cache(d.base.join("talk")).unwrap();
    d.ws = Desk::engine(&d.base);
    for frame in [0, 7, 14] {
        assert!(d.ws.render_frame_pixels_clean(FILM, None, frame).unwrap().1 == alone.render_frame_pixels_clean("part.toma", None, frame).unwrap().1, "frame {frame}");
    }
    assert!(all_in(&d.base.join("talk")).iter().map(|(p, _)| p).eq(before.iter().map(|(p, _)| p)), "something was left beside the project");
    assert!(d.ws.execute(serde_json::from_value(json!({ "tool": "project_fits", "args": { "project": FILM, "file": part } })).unwrap()).is_err(), "it is still allowed");
}

#[test]
fn the_project_and_its_folder_are_not_written_to() {
    let mut d = Desk::new("unwritten");
    let part = d.part("talk", "testsrc2");
    let before = all_in(&d.base.join("talk"));
    d.allow(&[&part, &d.base.join("talk/media/v.mp4")]);
    d.fits(&part);
    d.copy(&[&part]).unwrap();
    d.bring("talk", &part).unwrap();
    d.call("footage_copy", json!({ "undo": true })).unwrap();
    assert!(all_in(&d.base.join("talk")) == before);
}

#[test]
fn several_picks_are_one_copy_and_a_file_that_is_there_is_used() {
    let mut d = Desk::new("several");
    let (a, b, c) = (d.part("a", "testsrc2"), d.part("b", "smptebars"), d.part("c", "testsrc2"));
    let files: Vec<PathBuf> = ["a", "b", "c"].iter().map(|f| d.base.join(f).join("media/v.mp4")).collect();
    d.allow(&[&a, &b, &c, &files[0], &files[1], &files[2]]);
    // `a` and `c` play the same footage, `b` another of the same name.
    let copied = d.copy(&[&a, &b, &c]).unwrap();
    assert_eq!(d.beside(), [FILM, "media/v 2.mp4", "media/v.mp4"]);
    assert_eq!(copied["copied"].as_array().unwrap().len(), 2, "{copied}");
    let bytes = |f: &PathBuf| f.metadata().unwrap().len();
    assert_eq!(copied["bytes"], bytes(&files[0]) + bytes(&files[1]));

    // Taken back: links and files, and the folder that was made for them.
    let back = d.call("footage_copy", json!({ "undo": true })).unwrap();
    assert_eq!(back["taken_back"].as_array().unwrap().len(), 2, "{back}");
    d.untouched("after undo");

    // The person's own copy is used, and stays when the link goes.
    std::fs::create_dir(d.base.join("film/media")).unwrap();
    std::fs::copy(&files[0], d.base.join("film/media/v.mp4")).unwrap();
    d.copy(&[&a]).unwrap();
    assert_eq!((d.beside(), d.linked()), (vec![FILM.to_string(), "media/v.mp4".into()], 1));
    d.call("footage_copy", json!({ "undo": true })).unwrap();
    assert_eq!((d.beside(), d.linked()), (vec![FILM.to_string(), "media/v.mp4".into()], 0));
}

#[test]
fn what_an_edit_uses_is_not_taken_back() {
    let mut d = Desk::new("used");
    let (a, b) = (d.part("a", "testsrc2"), d.part("b", "smptebars"));
    d.allow(&[&a, &b, &d.base.join("a/media/v.mp4"), &d.base.join("b/media/v.mp4")]);
    d.copy(&[&a, &b]).unwrap();
    d.bring("a", &a).unwrap();
    // Undone it is still a step of the history, which a redo asks for.
    d.call("edit_undo", json!({ "expected_revision": 1 })).unwrap();
    assert_eq!(d.call("footage_copy", json!({ "undo": true })).unwrap()["taken_back"].as_array().unwrap().len(), 1);
    assert_eq!((d.beside(), d.linked()), (vec![FILM.to_string(), "media/v.mp4".into()], 1));
    d.call("edit_redo", json!({ "expected_revision": 2 })).unwrap();
    d.ws.render_frame_pixels_clean(FILM, None, 3).unwrap();
    // Only what this process copied, and only once.
    assert!(d.call("footage_copy", json!({ "undo": true })).unwrap()["taken_back"].is_null());
}

#[test]
fn a_cancel_leaves_nothing() {
    let mut d = Desk::new("cancel");
    let (a, b) = (d.part("a", "testsrc2"), d.part("b", "smptebars"));
    let (va, vb) = (d.base.join("a/media/v.mp4"), d.base.join("b/media/v.mp4"));
    d.allow(&[&a, &b, &va, &vb]);
    let job = Job::new();
    let stop = job.clone();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let told = seen.clone();
    d.ws.set_job(job.on_progress(move |at, doing| {
        told.lock().unwrap().push((at, doing.to_string()));
        stop.cancel();
    }));
    assert_eq!(d.copy(&[&a, &b]).unwrap_err().code, Code::Cancelled);
    d.ws.set_job(Job::new());
    assert!(seen.lock().unwrap().iter().any(|(at, doing)| *at > 0.0 && doing == "copying media"));
    d.untouched("cancelled");

    // No room in the film's folder for what is to go there.
    std::fs::write(d.base.join("film/media"), b"a file").unwrap();
    assert!(d.copy(&[&a]).is_err());
    std::fs::remove_file(d.base.join("film/media")).unwrap();
    d.untouched("a file in the place of the folder");
}

#[test]
fn a_project_with_a_fault_stays_out_and_the_others_come_in() {
    let mut d = Desk::new("partly");
    let (a, b, c) = (d.part("a", "testsrc2"), d.part("b", "smptebars"), d.part("c", "testsrc2"));
    let [va, vb, vc] = ["a", "b", "c"].map(|f| d.base.join(f).join("media/v.mp4"));
    d.allow(&[&a, &b, &c, &va, &vb, &vc]);
    let good = std::fs::read(&va).unwrap();
    // Another file of the same size, which shows only once it was read.
    let mut other = good.clone();
    *other.last_mut().unwrap() ^= 1;
    std::fs::write(&va, &other).unwrap();
    let done = d.copy(&[&a, &b]).unwrap();
    let left = &done["left"][0];
    assert_eq!((left["file"].as_str(), left["name"].as_str(), done["left"].as_array().unwrap().len()), (a.to_str(), Some("v.mp4"), 1), "{done}");
    assert!(left["why"].as_str().unwrap().contains("is not the one the project plays"), "{left}");
    assert_eq!((d.linked(), done["copied"].as_array().unwrap().len()), (1, 1));
    d.bring("b", &b).unwrap();
    d.ws.render_frame_pixels_clean(FILM, None, 3).unwrap();
    d.call("footage_copy", json!({ "undo": true })).unwrap();
    assert_eq!(d.beside().len(), 2, "what the edit uses stays: {:?}", d.beside());

    // `c` plays the same footage as `a`, and its file is as it was: both come in by that one.
    let done = d.copy(&[&a, &c]).unwrap();
    assert!(done["left"].is_null() && done["copied"].as_array().unwrap().len() == 1, "{done}");
    d.call("footage_copy", json!({ "undo": true })).unwrap();
    // Gone, and a project that is none.
    std::fs::remove_file(&va).unwrap();
    std::fs::write(&c, b"no project").unwrap();
    let done = d.copy(&[&a, &c]).unwrap();
    assert_eq!((&done["copied"], done["left"].as_array().unwrap().len()), (&json!([]), 2), "{done}");
    assert_eq!(d.fits(&a)["missing"], json!(["v.mp4"]));
    assert_eq!((d.beside().len(), d.linked()), (2, 1));
}

#[test]
fn what_no_revision_uses_goes_with_the_engine_that_copied_it() {
    let mut d = Desk::new("closed");
    let (a, b) = (d.part("a", "testsrc2"), d.part("b", "smptebars"));
    d.allow(&[&a, &b, &d.base.join("a/media/v.mp4"), &d.base.join("b/media/v.mp4")]);
    let mut beside = Desk::engine(&d.base);
    run(&mut beside, FILM, "footage_copy", json!({ "files": [a, b] })).unwrap();
    d.bring("a", &a).unwrap();
    drop(beside);
    assert_eq!((d.beside(), d.linked()), (vec![FILM.to_string(), "media/v.mp4".into()], 1));
    // One import settles the one before it.
    d.copy(&[&b]).unwrap();
    assert_eq!(d.linked(), 2);
    d.copy(&[&a]).unwrap();
    assert_eq!((d.beside().len(), d.linked()), (2, 1));
}

/// An engine as a program of its own, which can be stopped by force.
struct Program(std::process::Child, std::io::BufReader<std::process::ChildStdout>);

impl Program {
    fn start(d: &Desk) -> Program {
        let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp"))
            .arg("--root").arg(d.base.join("film")).args(["--no-app", "--no-cache", "--file-list"]).arg(d.base.join("allowed.json"))
            .env("TOMADA_HOME", d.base.join("home")).env("TOMADA_GPU_EARLY", "0")
            .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null())
            .spawn().unwrap();
        let out = std::io::BufReader::new(child.stdout.take().unwrap());
        let mut p = Program(child, out);
        p.send("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "0" } }));
        p
    }

    /// Ask, and don't wait for the answer.
    fn ask(&mut self, method: &str, params: Value) {
        use std::io::Write;
        writeln!(self.0.stdin.as_mut().unwrap(), "{}", json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })).unwrap();
    }

    fn send(&mut self, method: &str, params: Value) -> Value {
        use std::io::BufRead;
        self.ask(method, params);
        loop {
            let mut line = String::new();
            assert!(self.1.read_line(&mut line).unwrap() > 0, "the engine ended");
            let said: Value = serde_json::from_str(&line).unwrap();
            if said["id"] == 1 {
                return said["result"].clone();
            }
        }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn an_engine_that_was_stopped_by_force_leaves_its_copies_to_the_next_one() {
    let mut d = Desk::new("killed");
    let (a, b) = (d.part("a", "testsrc2"), d.part("b", "smptebars"));
    d.allow(&[&a, &b, &d.base.join("a/media/v.mp4"), &d.base.join("b/media/v.mp4")]);
    let mut first = Program::start(&d);
    let done = first.send("tools/call", json!({ "name": "footage_copy", "arguments": { "project": FILM, "files": [a, b] } }));
    assert_eq!(done["structuredContent"]["copied"].as_array().unwrap().len(), 2, "{done}");
    d.bring("a", &a).unwrap();
    // Another that starts meanwhile leaves them alone.
    let second = Program::start(&d);
    std::thread::sleep(std::time::Duration::from_millis(1500));
    assert_eq!((d.beside().len(), d.linked()), (3, 2));
    drop(second);
    drop(first);
    assert_eq!((d.beside().len(), d.linked()), (3, 2), "it was stopped by force and could do nothing");
    let _third = Program::start(&d);
    let begun = std::time::Instant::now();
    while d.beside().len() > 2 && begun.elapsed().as_secs() < 20 {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!((d.beside(), d.linked()), (vec![FILM.to_string(), "media/v.mp4".into()], 1));
    d.ws.render_frame_pixels_clean(FILM, None, 3).unwrap();
}

/// Nothing is there by its name yet, and the folder is: one that was made for the copy goes, and one of the person's stays.
#[test]
fn an_engine_that_was_stopped_by_force_while_it_copied_leaves_no_folder() {
    let mut d = Desk::new("halfway");
    let part = d.part("talk", "testsrc2");
    let (video, media) = (d.base.join("talk/media/v.mp4"), d.base.join("film/media"));
    // So large that it is at work for a while. It is never read to its end, so its hash doesn't matter.
    let large = 1_u64 << 30;
    std::fs::File::options().write(true).open(&video).unwrap().set_len(large).unwrap();
    forge(&part, "bytes", large as i64);
    d.allow(&[&part, &video]);
    let until = |what: &str, done: &dyn Fn() -> bool| {
        let begun = std::time::Instant::now();
        while !done() {
            assert!(begun.elapsed().as_secs() < 30, "{what}");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };
    let unfinished = || std::fs::read_dir(&media).is_ok_and(|mut files| files.next().is_some());
    for theirs in [false, true] {
        if theirs {
            std::fs::create_dir(&media).unwrap();
        }
        let mut first = Program::start(&d);
        first.ask("tools/call", json!({ "name": "footage_copy", "arguments": { "project": FILM, "files": [part] } }));
        until("it begins to copy", &unfinished);
        drop(first);
        assert!(unfinished() && !media.join("v.mp4").exists(), "it was stopped while it copied");
        let _next = Program::start(&d);
        until("the unfinished file goes", &|| !unfinished());
        if theirs {
            std::thread::sleep(std::time::Duration::from_millis(2500));
            assert!(media.exists(), "the folder was the person's");
        } else {
            until("the folder goes", &|| !media.exists());
            d.untouched("stopped while it copied");
        }
    }
}

#[test]
fn a_private_file_is_shown_and_not_looked_at() {
    let mut d = Desk::new("private");
    let part = d.part("talk", "testsrc2");
    let private = d.base.join("private/diary.mp4");
    footage(&private, "smptebars");
    d.allow(&[&part]);
    // Written so that it seems to be in the project's folder: the whole path is shown.
    let sep = std::path::MAIN_SEPARATOR;
    forge(&part, "path", format!("{}{sep}media{sep}..{sep}..{sep}private{sep}diary.mp4", d.base.join("talk").display()).replace(r"\\?\", ""));
    let fits = d.fits(&part);
    let one = &fits["copies"][0];
    assert_eq!((one["elsewhere"].as_bool(), one["allowed"].as_bool()), (Some(true), Some(false)), "{fits}");
    let shown = one["path"].as_str().unwrap().to_string();
    assert!(!shown.contains("..") && shown.ends_with("diary.mp4") && !shown.contains("talk"), "{shown}");
    let why = d.left(&[&part]);
    assert!(why.contains("Scene from a project") && why.contains("if you can run commands"), "{why}");
    let refused = d.bring("talk", &part).unwrap_err().message;
    assert!(refused.contains("Scene from a project") && refused.contains("Nothing was committed"), "{refused}");

    // The same answers, whether it is there or not.
    std::fs::rename(&private, d.base.join("private/aside.mp4")).unwrap();
    let mut gone = d.fits(&part);
    gone["room"] = fits["room"].clone();
    assert_eq!(gone, fits);
    assert_eq!(d.bring("talk", &part).unwrap_err().message, refused);
    std::fs::rename(d.base.join("private/aside.mp4"), &private).unwrap();

    // After a yes it has to be the file the project plays.
    d.allow(&[&part, Path::new(&shown)]);
    assert_eq!(d.fits(&part)["missing"], json!(["v.mp4"]));
    forge(&part, "bytes", private.metadata().unwrap().len());
    assert!(d.left(&[&part]).contains("is not the one the project plays"));
    d.untouched("a private file");
}

#[test]
fn what_leads_out_or_is_no_footage_is_not_offered() {
    let mut d = Desk::new("out");
    let part = d.part("talk", "testsrc2");
    let same = d.base.join("other/v.mp4");
    std::fs::create_dir(d.base.join("other")).unwrap();
    std::fs::copy(d.base.join("talk/media/v.mp4"), &same).unwrap();
    std::fs::copy(&same, d.base.join("talk/media/v.exe")).unwrap();
    d.allow(&[&part, &same, &d.base.join("talk/media/v.exe")]);
    for path in ["./../other/v.mp4", "../other/v.mp4", "./media/../../other/v.mp4", "./media/v.exe", "./media", "", "//", r"\\.\pipe\v.mp4", r"\\?\GLOBALROOT\v.mp4"] {
        forge(&part, "path", path);
        let fits = d.fits(&part);
        assert!(fits["copies"].is_null() && fits["missing"] == json!(["v.mp4"]), "{path}: {fits}");
        assert!(d.left(&[&part]).contains("can't be read here") && d.bring("talk", &part).is_err(), "{path}");
        d.untouched(path);
    }
    // A link in the project's folder that leads out of it, as an archive can bring one along.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(d.base.join("other"), d.base.join("talk/linked")).unwrap();
        std::os::unix::fs::symlink(&same, d.base.join("talk/one.mp4")).unwrap();
        for path in ["linked/v.mp4", "one.mp4"] {
            forge(&part, "path", format!("./{path}"));
            for list in [vec![part.clone()], vec![part.clone(), d.base.join("talk").join(path)]] {
                d.allow(&list.iter().map(|p| p.as_path()).collect::<Vec<_>>());
                let fits = d.fits(&part);
                assert!(fits["copies"].is_null() && fits["missing"] == json!(["v.mp4"]), "{path}: {fits}");
                assert!(d.left(&[&part]).contains("can't be read here"), "{path}");
            }
        }
        d.untouched("a link");
    }
}

/// A server's name is enough for Windows to sign in there, so it is shown and not asked for anything.
#[cfg(windows)]
#[test]
fn a_file_on_the_network_stands_by_itself() {
    let mut d = Desk::new("network");
    let part = d.part("talk", "testsrc2");
    d.allow(&[&part]);
    forge(&part, "path", r"\\tomada-no-such-server\share\v.mp4");
    let begun = std::time::Instant::now();
    let fits = d.fits(&part);
    let one = &fits["copies"][0];
    assert_eq!((one["network"].as_bool(), one["elsewhere"].as_bool(), one["allowed"].as_bool()), (Some(true), Some(true), Some(false)), "{fits}");
    assert!(d.left(&[&part]).contains("outside the folders"));
    // Looking for a server that isn't there takes seconds.
    assert!(begun.elapsed().as_secs_f64() < 2.0, "{:?}", begun.elapsed());
}

#[test]
fn a_name_or_a_size_that_is_made_up_does_no_harm() {
    let mut d = Desk::new("name");
    let part = d.part("talk", "testsrc2");
    let video = d.base.join("talk/media/v.mp4");
    d.allow(&[&part, &video]);
    for (name, kept) in [("../../up.mp4", ".._.._up.mp4"), ("start.exe", "v.mp4"), ("CON.mp4", "_CON.mp4"), ("a\nb.mp4", "a_b.mp4")] {
        forge(&part, "name", name);
        d.copy(&[&part]).unwrap();
        assert_eq!(d.beside(), [FILM.to_string(), format!("media/{kept}")], "{name:?}");
        d.call("footage_copy", json!({ "undo": true })).unwrap();
        d.untouched(name);
    }
    // More than any disk holds, of a file that nobody allowed yet.
    let other = d.base.join("other/v.mp4");
    forge(&part, "path", other.to_string_lossy().into_owned());
    forge(&part, "bytes", 1_i64 << 60);
    let why = d.fits(&part)["why"].clone();
    assert!(why.as_str().is_some_and(|w| w.contains("are free there")), "{why}");
}

#[test]
fn a_project_that_changes_after_the_question_gets_no_more_than_was_shown() {
    let mut d = Desk::new("changes");
    let part = d.part("talk", "testsrc2");
    d.allow(&[&part]);
    let shown = PathBuf::from(d.fits(&part)["copies"][0]["path"].as_str().unwrap());
    d.allow(&[&part, &shown]);
    let private = d.base.join("private/v.mp4");
    std::fs::create_dir(d.base.join("private")).unwrap();
    std::fs::copy(&shown, &private).unwrap();
    forge(&part, "path", private.to_string_lossy().into_owned());
    assert!(d.left(&[&part]).contains("outside the folders"));
    d.untouched("another path");
}

#[test]
fn an_old_project_counts_from_its_own_folder() {
    let mut d = Desk::new("old");
    let part = d.part("talk", "testsrc2");
    // The film has a file at the same path, and it is another.
    footage(&d.base.join("film/media/v.mp4"), "smptebars");
    forge(&part, "path", "media/v.mp4");
    d.allow(&[&part]);
    let fits = d.fits(&part);
    let path = PathBuf::from(fits["copies"][0]["path"].as_str().unwrap_or_else(|| panic!("{fits}")));
    assert_eq!(path.canonicalize().unwrap(), d.base.join("talk/media/v.mp4"));
    d.allow(&[&part, &path]);
    d.copy(&[&part]).unwrap();
    assert_eq!(d.beside(), [FILM, "media/v 2.mp4", "media/v.mp4"]);
}

/// The record of an app that has these projects open.
fn open_in_app(home: &Path, projects: &[&Path]) {
    std::fs::create_dir_all(home.join("sessions")).unwrap();
    let projects: Vec<Value> = projects.iter().map(|p| json!({ "path": p })).collect();
    std::fs::write(home.join("sessions/1.json"), json!({ "version": 1, "projects": projects }).to_string()).unwrap();
}

#[test]
fn an_agent_brings_in_what_the_app_has_open_and_keeps_it_when_it_is_closed() {
    let mut d = Desk::new("open");
    let part = d.part("talk", "testsrc2");
    let home = d.base.join("home");
    open_in_app(&home, &[]);
    d.ws = Workspace::without_cache(d.base.join("film")).unwrap();
    d.ws.follow_app(&home);
    // Closed to it, and it hears how it can go on: the same whether there is such a project or not.
    let said = d.bring("talk", &part).unwrap_err();
    assert_eq!(said.code, Code::UnsafePath);
    assert!(["Scene from a project", "if you can run commands", "media_import", "Nothing was committed"].iter().all(|s| said.message.contains(s)), "{}", said.message);
    let none = d.base.join("talk/none.toma");
    assert_eq!(d.bring("talk", &none).unwrap_err().message.replace("none.toma", "part.toma"), said.message);

    open_in_app(&home, &[&part]);
    // An edit that would be refused copies nothing.
    let stale = d.call("edit_apply", json!({ "expected_revision": 7, "ops": [{ "op": "set_sequence", "id": "talk", "file": part }] })).unwrap_err();
    d.untouched(&format!("stale: {}", stale.message));
    let wrong = json!({ "expected_revision": 0, "ops": [{ "op": "set_sequence", "id": "talk", "file": part }, { "op": "remove_clip", "id": "none" }] });
    assert!(d.call("edit_apply", wrong).is_err());
    d.untouched("a batch with a fault");

    let edit = json!({ "expected_revision": 0, "batch_id": "once", "ops": [{ "op": "set_sequence", "id": "talk", "file": part }, { "op": "add_clip", "media": "sequence:talk", "stream": "video", "track": 0, "start": 0, "duration": 3 }] });
    d.call("edit_apply", edit.clone()).unwrap();
    assert_eq!(d.call("edit_apply", edit).unwrap()["retried"], true);
    assert_eq!(d.beside(), [FILM, "media/v.mp4"]);
    open_in_app(&home, &[]);
    std::fs::remove_dir_all(d.base.join("talk")).unwrap();
    d.ws = Workspace::without_cache(d.base.join("film")).unwrap();
    d.ws.render_frame_pixels_clean(FILM, None, 3).unwrap();
}

/// A link that stays in the project's folder, called like footage and with the hash of what it leads to, as an archive
/// can bring one along. Where the app has the project open, the whole folder can be read.
#[cfg(unix)]
#[test]
fn a_link_to_a_file_of_another_type_is_not_copied() {
    let mut d = Desk::new("type");
    let part = d.part("talk", "testsrc2");
    let media = d.base.join("talk/media");
    let home = d.base.join("home");
    open_in_app(&home, &[&part]);
    d.ws = Workspace::without_cache(d.base.join("film")).unwrap();
    d.ws.follow_app(&home);
    for (link, target) in [("two.mp4", "v.exe"), ("three.mp4", "start.command")] {
        std::fs::copy(media.join("v.mp4"), media.join(target)).unwrap();
        std::os::unix::fs::symlink(target, media.join(link)).unwrap();
        forge(&part, "path", format!("./media/{link}"));
        let fits = d.fits(&part);
        assert!(fits["copies"].is_null() && fits["missing"] == json!(["v.mp4"]), "{link}: {fits}");
        assert!(d.left(&[&part]).contains("can't be read here") && d.bring("talk", &part).is_err(), "{link}");
        d.untouched(link);
    }
    // One to footage is copied.
    std::os::unix::fs::symlink("v.mp4", media.join("four.mp4")).unwrap();
    forge(&part, "path", "./media/four.mp4");
    d.bring("talk", &part).unwrap();
    assert_eq!(d.beside(), [FILM, "media/v.mp4"]);
}

#[test]
fn from_a_folder_the_engine_was_started_with_footage_is_linked() {
    let mut d = Desk::new("linked");
    let part = d.part("talk", "testsrc2");
    d.ws.add_root(d.base.join("talk")).unwrap();
    assert!(d.fits(&part)["copies"].is_null());
    d.bring("talk", &part).unwrap();
    assert_eq!((d.beside(), d.linked()), (vec![FILM.to_string()], 1));
    d.ws.render_frame_pixels_clean(FILM, None, 3).unwrap();
}
