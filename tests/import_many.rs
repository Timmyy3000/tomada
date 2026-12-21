//! `media_import_many`: many files in one call, several read at once, each
//! imported or refused on its own, the same media as one `media_import`
//! each; progress per file, and a cancel that keeps nothing. Needs ffmpeg.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::{json, Value};
use tomada::{Code, Job, Time, Workspace};

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-many-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = Root(dir.canonicalize().unwrap());
        for i in 0..6 {
            let status = Command::new("ffmpeg")
                .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", &format!("testsrc2=size=160x90:rate=30:duration={}", 1 + i % 3)])
                .args(["-f", "lavfi", "-i", &format!("sine=frequency={}:sample_rate=48000:duration=3", 300 + 50 * i)])
                .args(["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"])
                .arg(root.0.join(format!("clip{i}.mp4")))
                .status()
                .expect("run ffmpeg");
            assert!(status.success());
        }
        std::fs::copy(root.0.join("clip0.mp4"), root.0.join("same.mp4")).unwrap();
        std::fs::write(root.0.join("notes.txt"), "not media").unwrap();
        std::fs::write(root.0.join("broken.mp4"), "not an mp4 either").unwrap();
        root
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn paths() -> Vec<String> {
    let mut paths: Vec<String> = (0..6).map(|i| format!("clip{i}.mp4")).collect();
    paths.splice(2..2, ["missing.mp4".to_string(), "notes.txt".to_string(), "broken.mp4".to_string(), "same.mp4".to_string()]);
    paths
}

#[test]
fn each_path_is_imported_or_refused_on_its_own() {
    let root = Root::new("sdk");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline("many.toma", 320, 180, Time::int(30), None).unwrap();
    ws.project_create_timeline("one.toma", 320, 180, Time::int(30), None).unwrap();

    let paths = paths();
    let done = ws.media_import_many("many.toma", &paths).unwrap();
    assert_eq!((done.imported, done.failed, done.results.len()), (7, 3, 10));
    assert!(done.jobs >= 1);
    for (path, result) in paths.iter().zip(&done.results) {
        assert_eq!(&result.path, path, "in the order given");
        match path.as_str() {
            "missing.mp4" => assert_eq!(result.error.as_ref().unwrap().code, Code::NotFound),
            "notes.txt" => assert_eq!(result.error.as_ref().unwrap().code, Code::InvalidRequest),
            "broken.mp4" => assert_eq!(result.error.as_ref().unwrap().code, Code::Media),
            _ => {
                // The same media one media_import gives.
                let one = ws.media_import("one.toma", path).unwrap();
                assert_eq!(result.media.as_ref(), Some(&one), "{path}");
                assert!(result.error.is_none());
            }
        }
    }
    assert_eq!(done.results[5].media.as_ref().unwrap().hash, done.results[0].media.as_ref().unwrap().hash, "a copy is the same content");
    let status = ws.project_status("many.toma", None).unwrap();
    assert_eq!(status.media.len(), 6);
    assert_eq!(status.revision, 0, "not an edit");

    // Too many or none.
    assert_eq!(ws.media_import_many("many.toma", &[]).unwrap_err().code, Code::InvalidRequest);
    assert_eq!(ws.media_import_many("many.toma", &vec!["clip0.mp4".to_string(); 501]).unwrap_err().code, Code::InvalidRequest);
}

#[test]
fn a_cancel_keeps_nothing() {
    let root = Root::new("cancel");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline("c.toma", 320, 180, Time::int(30), None).unwrap();
    let job = Job::new();
    let handle = job.clone();
    ws.set_job(job.on_progress(move |f, doing| {
        assert_eq!(doing, "reading media");
        if f > 0.0 {
            handle.cancel();
        }
    }));
    let paths: Vec<String> = (0..6).map(|i| format!("clip{i}.mp4")).collect();
    assert_eq!(ws.media_import_many("c.toma", &paths).unwrap_err().code, Code::Cancelled);
    ws.set_job(Job::new());
    assert!(ws.project_status("c.toma", None).unwrap().media.is_empty(), "nothing stored");
    assert_eq!(ws.media_import_many("c.toma", &paths).unwrap().imported, 6);
}

fn line(out: &mut BufReader<std::process::ChildStdout>) -> Value {
    let mut line = String::new();
    assert!(out.read_line(&mut line).unwrap() > 0, "the server closed its output");
    serde_json::from_str(&line).unwrap()
}

#[test]
fn over_mcp_with_progress_and_a_set_number_of_jobs() {
    let root = Root::new("mcp");
    let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp"))
        .arg("--root")
        .arg(&root.0)
        .args(["--no-cache", "--no-app"])
        .env("TOMADA_IMPORT_JOBS", "3")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut send = |msg: Value| {
        writeln!(stdin, "{msg}").unwrap();
        stdin.flush().unwrap();
    };
    send(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "0" } } }));
    line(&mut out);
    send(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "project_create", "arguments": { "project": "m.toma", "width": 320, "height": 180, "frame_rate": 30 } } }));
    line(&mut out);
    send(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "media_import_many", "arguments": { "project": "m.toma", "paths": paths() }, "_meta": { "progressToken": "imp" } } }));
    let mut progress = Vec::new();
    let reply = loop {
        let m = line(&mut out);
        if m.get("id").is_some() {
            break m;
        }
        assert_eq!(m["params"]["message"], "reading media", "{m}");
        progress.push(m["params"]["progress"].as_f64().unwrap());
    };
    assert!(progress.windows(2).all(|w| w[0] < w[1]) && progress.last() == Some(&100.0), "{progress:?}");
    let got = &reply["result"]["structuredContent"];
    assert_eq!((got["imported"].as_u64(), got["failed"].as_u64(), got["jobs"].as_u64()), (Some(7), Some(3), Some(3)), "{got}");
    assert_eq!(got["results"][3]["error"]["code"], "invalid_request");
    drop(send);
    drop(stdin);
    assert!(child.wait().unwrap().success());
}

#[test]
fn importing_an_unchanged_file_again_reads_nothing() {
    let root = Root::new("again");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline("a.toma", 320, 180, Time::int(30), None).unwrap();
    let first = ws.media_import("a.toma", "clip1.mp4").unwrap();
    let many: Vec<String> = ["clip1.mp4", "clip2.mp4"].map(String::from).to_vec();
    ws.media_import_many("a.toma", &many).unwrap();

    // A new process knows nothing of the file but the project's stamp: same size, same time.
    let mut again = Workspace::without_cache(&root.0).unwrap();
    assert_eq!(again.media_import("a.toma", "clip1.mp4").unwrap(), first);
    let both = again.media_import_many("a.toma", &many).unwrap();
    assert_eq!((both.imported, both.results[0].media.as_ref()), (2, Some(&first)));
    assert_eq!(again.media_full_hashes(), 0, "nothing was read whole");

    // A file with a new modified time is read again, and is still the same media.
    let file = std::fs::File::options().append(true).open(root.0.join("clip1.mp4")).unwrap();
    file.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();
    drop(file);
    assert_eq!(again.media_import("a.toma", "clip1.mp4").unwrap(), first);
    assert_eq!(again.media_full_hashes(), 1);
    // A copy at another path is read: a stamp vouches for its own path only.
    std::fs::copy(root.0.join("clip2.mp4"), root.0.join("copy.mp4")).unwrap();
    let copy = again.media_import("a.toma", "copy.mp4").unwrap();
    assert_eq!((copy.path.as_str(), again.media_full_hashes()), ("copy.mp4", 2));
}

/// Rewrite `file` with new content and a new modified time.
fn rewrite(file: &std::path::Path, extra: &[u8]) {
    let mut out = std::fs::File::options().append(true).open(file).unwrap();
    out.write_all(extra).unwrap();
    out.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();
}

/// Import `paths` into `project`, rewriting `changed` once the first file has been read.
fn import_while_rewriting(ws: &mut Workspace, project: &str, paths: &[&str], changed: std::path::PathBuf) -> tomada::MediaImports {
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let once = done.clone();
    ws.set_job(Job::new().on_progress(move |f, _| {
        if f > 0.0 && !once.swap(true, std::sync::atomic::Ordering::SeqCst) {
            rewrite(&changed, b"written while the batch was being read");
        }
    }));
    let paths: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
    let out = ws.media_import_many(project, &paths).unwrap();
    ws.set_job(Job::new());
    assert!(done.load(std::sync::atomic::Ordering::SeqCst));
    out
}

#[test]
fn a_file_changed_while_it_is_imported_is_refused_and_read_again_next_time() {
    let root = Root::new("changed");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline("a.toma", 320, 180, Time::int(30), None).unwrap();
    // Every file is read before any is stored: clip3 changes after it has been read.
    let read = import_while_rewriting(&mut ws, "a.toma", &["clip3.mp4", "clip4.mp4"], root.0.join("clip3.mp4"));
    assert_eq!((read.imported, read.failed), (1, 1));
    let e = read.results[0].error.as_ref().unwrap();
    assert!(e.message.contains("changed while it was being imported"), "{e:?}");
    assert!(ws.project_status("a.toma", None).unwrap().media.iter().all(|m| m.path != "clip3.mp4"), "nothing stored for it");
    // Imported again, it is the new content, read whole.
    let mut again = Workspace::without_cache(&root.0).unwrap();
    let now = again.media_import("a.toma", "clip3.mp4").unwrap();
    assert_eq!(again.media_full_hashes(), 1);
    assert_eq!(now.bytes, std::fs::metadata(root.0.join("clip3.mp4")).unwrap().len());

    // A file this workspace already knows the hash of, rewritten before its turn, is refused too:
    // the known hash is never paired with the new file's index.
    ws.media_import("a.toma", "clip5.mp4").unwrap();
    ws.project_create_timeline("b.toma", 320, 180, Time::int(30), None).unwrap();
    let known = import_while_rewriting(&mut ws, "b.toma", &["clip4.mp4", "clip5.mp4"], root.0.join("clip5.mp4"));
    assert!(known.results[1].error.as_ref().is_some_and(|e| e.message.contains("changed while it was being imported")), "{known:?}");
}

/// SHA-256 of a file, as media_import names it.
fn sha256(file: &std::path::Path) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(std::fs::read(file).unwrap()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Import a file, rewrite it so its new hash sorts before (or after) the
/// old one, import it again, and check that unchanged re-imports return the
/// second media and read nothing. Media are listed by hash, so the two
/// orders are the two ways a "last one wins" lookup could go wrong.
fn second_media_from_one_path(new_sorts_first: bool) {
    let root = Root::new(if new_sorts_first { "rewritten-before" } else { "rewritten-after" });
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline("a.toma", 320, 180, Time::int(30), None).unwrap();
    let file = root.0.join("clip2.mp4");
    let original = std::fs::read(&file).unwrap();
    let first = ws.media_import("a.toma", "clip2.mp4").unwrap();
    // Append bytes until the new content's hash sorts on the side wanted.
    let mut n = 0u32;
    loop {
        let mut bytes = original.clone();
        bytes.extend_from_slice(format!("second content {n}").as_bytes());
        std::fs::write(&file, &bytes).unwrap();
        if (sha256(&file) < first.hash) == new_sorts_first {
            break;
        }
        n += 1;
    }
    let file_handle = std::fs::File::options().append(true).open(&file).unwrap();
    file_handle.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();
    drop(file_handle);
    let second = ws.media_import("a.toma", "clip2.mp4").unwrap();
    assert_eq!(second.hash < first.hash, new_sorts_first, "the precondition: the order wanted");
    assert_eq!(ws.project_status("a.toma", None).unwrap().media.iter().filter(|m| m.path == "clip2.mp4").count(), 2);
    let mut again = Workspace::without_cache(&root.0).unwrap();
    assert_eq!(again.media_import("a.toma", "clip2.mp4").unwrap(), second);
    assert_eq!(again.media_import_many("a.toma", &["clip2.mp4".to_string()]).unwrap().results[0].media.as_ref(), Some(&second));
    assert_eq!(again.media_full_hashes(), 0, "an unchanged file is not read");
}

#[test]
fn of_several_media_from_one_path_the_one_whose_stamp_matches_is_returned_when_it_sorts_first() {
    second_media_from_one_path(true);
}

#[test]
fn of_several_media_from_one_path_the_one_whose_stamp_matches_is_returned_when_it_sorts_last() {
    second_media_from_one_path(false);
}
