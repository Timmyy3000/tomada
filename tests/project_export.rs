//! An editable copy: a project and its original media in one new folder,
//! which works wherever the folder is put. Needs ffmpeg for the media.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use tomada::{Code, Job, MediaCheckStatus, Op, Stream, Time, Workspace};

const P: &str = "work/film.toma";

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-package-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Root(dir.canonicalize().unwrap())
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn clip(file: &Path, source: &str) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let status = Command::new("ffmpeg")
        .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", &format!("{source}=size=160x90:rate=30:duration=1")])
        .args(["-f", "lavfi", "-i", &format!("sine=frequency={}:sample_rate=48000:duration=1", 200 + 40 * source.len())])
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac"])
        .arg(file)
        .status()
        .expect("run ffmpeg");
    assert!(status.success());
}

fn add(id: &str, media: &str, start: i64) -> Op {
    Op::AddClip { id: Some(id.into()), media: media.into(), stream: Stream::Video, track: Some(0), start: Time::int(start), source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None }
}

fn sound(id: &str, media: &str, start: i64) -> Op {
    Op::AddClip { id: Some(id.into()), media: media.into(), stream: Stream::Audio, track: Some(0), start: Time::int(start), source_in: Time::ZERO, duration: Time::ZERO.plus(Time::new(9, 10).unwrap()).unwrap(), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None }
}

/// What the tip of every branch looks and sounds like: a frame near its end, and its whole mix.
fn shown(ws: &mut Workspace, project: &str) -> Vec<(String, String, Vec<u8>, String)> {
    let branches = ws.branch_list(project).unwrap();
    branches
        .into_iter()
        .map(|b| {
            let status = ws.project_status(project, Some(b.tip)).unwrap();
            let frame = if b.name == "alt" { 40 } else { 10 };
            let (_, pixels) = ws.render_frame_pixels(project, Some(b.tip), frame).unwrap();
            let window = ws.render_pcm_window(project, b.tip, if b.name == "alt" { 24_000 } else { 0 }, 40_000, None, None, true).unwrap();
            (b.name, status.state_hash, pixels, serde_json::to_string(&window).unwrap())
        })
        .collect()
}

/// Change where the project file itself says a media is, as a stranger's project might.
fn say(project: &Path, hash: &str, path: &str) {
    let conn = rusqlite::Connection::open(project).unwrap();
    assert_eq!(conn.execute("UPDATE media SET info = json_set(info, '$.path', ?2) WHERE hash = ?1", [hash, path]).unwrap(), 1);
}

/// Two files of one name in different folders, both used: one on `main`,
/// the other on `alt` alone. A third is imported and never used.
fn build(root: &Path) -> (Workspace, [String; 3]) {
    clip(&root.join("a/shot.mp4"), "testsrc2");
    clip(&root.join("b/Shot.mp4"), "smptebars");
    clip(&root.join("c/spare.mp4"), "testsrc");
    std::fs::create_dir_all(root.join("work")).unwrap();
    let mut ws = Workspace::without_cache(root).unwrap();
    ws.project_create_timeline(P, 160, 90, Time::int(30), Some(48000)).unwrap();
    let hashes = ["a/shot.mp4", "b/Shot.mp4", "c/spare.mp4"].map(|p| ws.media_import(P, p).unwrap().hash);
    let first = ws.edit_apply(P, 0, &[add("one", &hashes[0], 0), sound("one-sound", &hashes[0], 0)], None, Some("first")).unwrap().revision;
    ws.branch_create(P, "alt", first).unwrap();
    ws.edit_apply_on(P, "alt", first, &[add("two", &hashes[1], 1), sound("two-sound", &hashes[1], 1)], None, None).unwrap();
    (ws, hashes)
}

fn names(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    out.sort();
    out
}

#[test]
fn a_copy_opens_and_renders_anywhere() {
    let (root, elsewhere) = (Root::new("from"), Root::new("to"));
    let (mut ws, hashes) = build(&root.0);
    let before = ws.project_status(P, None).unwrap();
    let source = shown(&mut ws, P);
    assert_eq!(source.len(), 2);
    let history = ws.history_list(P).unwrap();

    let made = ws.project_export(P, "Handoff").unwrap();
    assert_eq!(names(&root.0.join("Handoff")), ["Handoff.toma", "media"]);
    let lower: std::collections::HashSet<String> = names(&root.0.join("Handoff/media")).iter().map(|n| n.to_lowercase()).collect();
    assert_eq!(lower.len(), 3, "one name in two folders gives two files, in any case");
    assert_eq!((made.media, made.left_out.len(), made.revision), (3, 0, before.head_revision));
    let on_disk: u64 = names(&root.0.join("Handoff/media")).iter().map(|n| std::fs::metadata(root.0.join("Handoff/media").join(n)).unwrap().len()).sum();
    assert_eq!(made.bytes, on_disk + std::fs::metadata(&made.project).unwrap().len());
    assert_eq!(ws.project_status(P, None).unwrap(), before, "the project and its paths are not changed");
    assert_eq!(names(&root.0), ["Handoff", "a", "b", "c", "work"], "no scratch is left");

    // Beside the original project it is found from the same root.
    let inside = ws.project_status("Handoff/Handoff.toma", None).unwrap();
    assert!(inside.media.iter().all(|m| m.path.starts_with("Handoff/media/")), "{:?}", inside.media);

    // Moved to another root, a folder deeper, with the originals gone and an engine that has seen nothing.
    std::fs::create_dir_all(elsewhere.0.join("deep")).unwrap();
    std::fs::rename(root.0.join("Handoff"), elsewhere.0.join("deep/Renamed")).unwrap();
    drop(ws);
    for dir in ["a", "b", "c", "work"] {
        std::fs::remove_dir_all(root.0.join(dir)).unwrap();
    }
    let mut there = Workspace::without_cache(&elsewhere.0).unwrap();
    let q = "deep/Renamed/Handoff.toma";
    let status = there.project_status(q, None).unwrap();
    assert_eq!((&status.state_hash, status.head_revision, &status.branches), (&before.state_hash, before.head_revision, &before.branches));
    assert_eq!(there.history_list(q).unwrap(), history);
    assert!(shown(&mut there, q) == source, "every branch looks and sounds as it did");
    assert_eq!(there.media_full_hashes(), 0, "the copies carry stamps");
    assert!(there.media_verify(q, None).unwrap().media.iter().all(|m| m.status == MediaCheckStatus::Ok));
    // It is a project like any other: edited, undone and copied again.
    let next = there.edit_apply(q, status.head_revision, &[add("three", &hashes[2], 2)], None, None).unwrap().revision;
    there.render_frame_pixels(q, Some(next), 70).unwrap();
    there.edit_undo(q, next).unwrap();
    assert_eq!(there.project_status(q, None).unwrap().state_hash, before.state_hash);
    assert_eq!(there.project_export(q, "Again").unwrap().media, 3);

    // And in a folder of its own as the whole workspace.
    let mut alone = Workspace::without_cache(elsewhere.0.join("deep/Renamed")).unwrap();
    alone.render_frame_pixels("Handoff.toma", None, 0).unwrap();
}

#[test]
fn a_strangers_project_reaches_no_file_outside_the_roots() {
    let (root, secret) = (Root::new("stranger"), Root::new("secret"));
    let (mut ws, hashes) = build(&root.0);
    let made = ws.project_export(P, "Gift").unwrap();
    // The very file it wants, where it has no business being read from.
    std::fs::copy(root.0.join("a/shot.mp4"), secret.0.join("shot.mp4")).unwrap();
    std::fs::copy(root.0.join("a/shot.mp4"), root.0.join("shot.mp4")).unwrap();
    let absolute = secret.0.join("shot.mp4").to_string_lossy().into_owned();
    let up = format!("./../../{}/shot.mp4", secret.0.file_name().unwrap().to_string_lossy());
    let gift = Path::new(&made.project);
    for path in ["./../shot.mp4", "./media/../../shot.mp4", &up, &format!("./{absolute}"), &absolute, "./C:/shot.mp4", "./C:shot.mp4", "C:\\shot.mp4", "./\\\\server\\share\\shot.mp4", "\\\\server\\share\\shot.mp4", ".//server/share/shot.mp4", "./media\\..\\shot.mp4"] {
        say(gift, &hashes[0], path);
        let mut ws = Workspace::without_cache(&root.0).unwrap();
        let e = ws.render_frame_pixels("Gift/Gift.toma", None, 0).unwrap_err();
        assert!(matches!(e.code, Code::NotFound | Code::UnsafePath), "{path}: {e:?}");
        assert!(ws.project_export("Gift/Gift.toma", "Again").is_err(), "{path} is not copied either");
        let checked = ws.media_verify("Gift/Gift.toma", Some(&hashes[..1])).unwrap();
        assert_eq!(checked.media[0].status, MediaCheckStatus::Missing, "{path}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(secret.0.join("shot.mp4"), root.0.join("Gift/media/link.mp4")).unwrap();
        std::os::unix::fs::symlink(&secret.0, root.0.join("Gift/out")).unwrap();
        for path in ["./media/link.mp4", "./out/shot.mp4"] {
            say(gift, &hashes[0], path);
            let mut ws = Workspace::without_cache(&root.0).unwrap();
            assert_eq!(ws.render_frame_pixels("Gift/Gift.toma", None, 0).unwrap_err().code, Code::NotFound, "{path}");
        }
    }
    // An honest path still works, so the refusals above are the path's doing.
    std::fs::copy(root.0.join("a/shot.mp4"), root.0.join("Gift/media/here.mp4")).unwrap();
    say(gift, &hashes[0], "./media/here.mp4");
    Workspace::without_cache(&root.0).unwrap().render_frame_pixels("Gift/Gift.toma", None, 0).unwrap();
}

#[test]
fn an_original_in_use_must_be_there_and_an_unused_one_is_left_out() {
    let root = Root::new("missing");
    let (mut ws, hashes) = build(&root.0);
    std::fs::rename(root.0.join("c/spare.mp4"), root.0.join("c/moved.mp4")).unwrap();
    let made = ws.project_export(P, "Without spare").unwrap();
    assert_eq!((made.media, made.left_out.len()), (2, 1));
    assert_eq!((&made.left_out[0].hash, made.left_out[0].name.as_str()), (&hashes[2], "spare.mp4"));
    // Put where the copy's record says, the file is found again.
    std::fs::copy(root.0.join("c/moved.mp4"), root.0.join("Without spare/media/spare.mp4")).unwrap();
    assert!(ws.media_verify("Without spare/Without spare.toma", None).unwrap().media.iter().all(|m| m.status == MediaCheckStatus::Ok));

    // Used on `alt` alone, but used.
    std::fs::rename(root.0.join("b/Shot.mp4"), root.0.join("b/gone.mp4")).unwrap();
    let e = ws.project_export(P, "No").unwrap_err();
    assert_eq!(e.code, Code::NotFound);
    assert!(e.message.contains("Shot.mp4") && !e.message.contains("spare"), "{}", e.message);
    // Another file in its place is refused the same way.
    std::fs::copy(root.0.join("a/shot.mp4"), root.0.join("b/Shot.mp4")).unwrap();
    assert_eq!(ws.project_export(P, "No").unwrap_err().code, Code::NotFound);
    assert_eq!(names(&root.0), ["Without spare", "a", "b", "c", "work"], "a refusal leaves nothing");
}

#[test]
fn nothing_is_replaced_and_a_cancel_leaves_nothing() {
    let root = Root::new("cancel");
    let (mut ws, _) = build(&root.0);
    std::fs::create_dir(root.0.join("taken")).unwrap();
    assert_eq!(ws.project_export(P, "taken").unwrap_err().code, Code::UnsafePath);
    assert_eq!(ws.project_export(P, "../out").unwrap_err().code, Code::UnsafePath);
    let missing = ws.project_export(P, "no/such/parent").unwrap_err();
    assert!(missing.code == Code::NotFound && missing.message.contains("the folder \"no/such\" does not exist"), "{missing:?}");
    // Outside the roots it stays refused, whether anything is there or not.
    assert_eq!(ws.project_export(P, "../no/such/parent").unwrap_err().code, Code::UnsafePath);
    for name in ["CON", "ends in a dot.", "ab:c"] {
        assert_eq!(ws.project_export(P, name).unwrap_err().code, Code::InvalidRequest, "{name}");
    }
    // On Windows this is a folder on drive A, outside the roots; elsewhere a name Windows refuses.
    assert!(matches!(ws.project_export(P, "a:b").unwrap_err().code, Code::InvalidRequest | Code::UnsafePath));
    // What a killed export left is cleared by the next; one whose process still runs is not touched.
    std::fs::create_dir_all(root.0.join(".dead.1-0.copy.tmp/media")).unwrap();
    std::fs::write(root.0.join(".dead.1-0.copy.lock"), b"").unwrap();
    std::fs::create_dir(root.0.join(".live.2-0.copy.tmp")).unwrap();
    let live = std::fs::File::create(root.0.join(".live.2-0.copy.lock")).unwrap();
    live.lock().unwrap();

    let seen = Arc::new(Mutex::new(Vec::new()));
    let holder: Arc<Mutex<Option<Job>>> = Arc::default();
    let (log, own) = (seen.clone(), holder.clone());
    let job = Job::new().on_progress(move |at, doing| {
        log.lock().unwrap().push((at, doing.to_string()));
        if doing == "copying media" {
            if let Some(job) = &*own.lock().unwrap() {
                job.cancel();
            }
        }
    });
    *holder.lock().unwrap() = Some(job.clone());
    ws.set_job(job);
    assert_eq!(ws.project_export(P, "stopped").unwrap_err().code, Code::Cancelled);
    assert!(seen.lock().unwrap().iter().any(|(_, d)| d == "copying media"));
    assert_eq!(names(&root.0), [".live.2-0.copy.lock", ".live.2-0.copy.tmp", "a", "b", "c", "taken", "work"]);

    holder.lock().unwrap().take();
    ws.set_job(Job::new());
    ws.project_export(P, "done").unwrap();
}

/// Every file under `dir`.
fn files(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).flat_map(|p| if p.is_dir() { files(&p) } else { vec![p] }).collect()
}

#[test]
fn media_from_another_folder_comes_along_without_its_old_path() {
    let (root, footage) = (Root::new("cards"), Root::new("private-card"));
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.add_root(&footage.0).unwrap();
    ws.project_create_timeline("film.toma", 160, 90, Time::int(30), Some(48000)).unwrap();
    // Enough records, with paths as long as Windows makes them, that SQLite
    // splits its pages. One clip under many hashes: bytes after the end of
    // an MP4's last box change nothing in it.
    let original = footage.0.join("original.mp4");
    clip(&original, "testsrc2");
    let bytes = std::fs::read(&original).unwrap();
    let mut hashes = Vec::new();
    for n in 0..40u32 {
        let file = footage.0.join(format!("a rather long folder name for day {n} {}", "of many ".repeat(9).trim())).join(format!("take{n}.mp4"));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let free = [&12u32.to_be_bytes()[..], b"free", &n.to_be_bytes()].concat();
        std::fs::write(&file, [&bytes[..], &free].concat()).unwrap();
        hashes.push(ws.media_import("film.toma", file.to_str().unwrap()).unwrap().hash);
    }
    ws.edit_apply("film.toma", 0, &[add("one", &hashes[0], 0)], None, None).unwrap();
    let made = ws.project_export("film.toma", "Copy").unwrap();
    assert_eq!((made.media, names(&root.0.join("Copy"))), (40, vec!["Copy.toma".to_string(), "media".to_string()]), "no draft, journal or other file");

    // The folder as the engine writes it (`\\?\\` and all on Windows), as JSON
    // escapes it, and its parts, in both encodings SQLite and Windows use.
    let folder = footage.0.to_string_lossy().into_owned();
    let escaped = serde_json::to_string(&folder).unwrap().trim_matches('"').to_string();
    let plain = folder.trim_start_matches(r"\\?\").to_string();
    let user = std::env::temp_dir().canonicalize().unwrap().to_string_lossy().into_owned();
    let mut texts = vec![folder, escaped, plain, r"\\?\".into(), r"\\\\?\\".into(), "private-card".into(), "a rather long folder name".into(), "of many".into()];
    if user.len() > 8 {
        texts.push(user);
    }
    let holds = |file: &Path, text: &str| {
        let bytes = std::fs::read(file).unwrap().to_ascii_lowercase();
        let (narrow, wide) = (text.to_ascii_lowercase().into_bytes(), text.to_ascii_lowercase().encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>());
        [narrow, wide].iter().any(|t| bytes.windows(t.len()).any(|w| w == &t[..]))
    };
    assert!(holds(&root.0.join("film.toma"), "private-card"), "the project itself keeps its paths");
    for file in files(&root.0.join("Copy")) {
        for text in &texts {
            assert!(!holds(&file, text), "{} still holds {text:?}, if only in unused space", file.display());
        }
    }
    let mut alone = Workspace::without_cache(&root.0).unwrap();
    alone.render_frame_pixels("Copy/Copy.toma", None, 0).unwrap();
    alone.project_replay("Copy/Copy.toma").unwrap();
}

#[test]
fn a_cancel_while_media_are_hashed_is_answered_as_one() {
    let root = Root::new("unstamped");
    let (mut ws, _) = build(&root.0);
    // As a project from before stamps: its media are read whole at their first use.
    rusqlite::Connection::open(root.0.join(P)).unwrap().execute("DELETE FROM media_stamps", []).unwrap();
    drop(ws);
    ws = Workspace::without_cache(&root.0).unwrap();
    let job = Job::new();
    job.cancel();
    ws.set_job(job);
    assert_eq!(ws.timeline_export(P, "cut.otio", None, false, false).unwrap_err().code, Code::Cancelled);
    assert_eq!(ws.project_export(P, "Copy").unwrap_err().code, Code::Cancelled);
    assert_eq!(names(&root.0), ["a", "b", "c", "work"]);
    ws.set_job(Job::new());
    assert!(ws.timeline_export(P, "cut.otio", None, false, false).unwrap().report.dropped.iter().all(|n| !n.note.contains("will not resolve")));
}
