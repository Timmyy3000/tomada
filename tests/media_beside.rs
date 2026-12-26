//! Media in the project's folder or below it is stored from that folder, so
//! that the two are found wherever they are. Needs ffmpeg for the media.

use std::path::{Path, PathBuf};
use std::process::Command;

use tomada::{Code, Op, Stream, Time, Workspace};

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-beside-{}-{name}", std::process::id()));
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
        .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", &format!("{source}=size=64x36:rate=30:duration=1")])
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"])
        .arg(file)
        .status()
        .expect("run ffmpeg");
    assert!(status.success());
}

fn add(id: &str, media: &str, start: i64) -> Op {
    Op::AddClip { id: Some(id.into()), media: media.into(), stream: Stream::Video, track: Some(0), start: Time::int(start), source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None }
}

/// The path of a media as the project file itself holds it.
fn stored(project: &Path, hash: &str) -> String {
    let conn = rusqlite::Connection::open(project).unwrap();
    conn.query_row("SELECT json_extract(info, '$.path') FROM media WHERE hash = ?1", [hash], |r| r.get(0)).unwrap()
}

fn say(project: &Path, hash: &str, path: &str) {
    let conn = rusqlite::Connection::open(project).unwrap();
    assert_eq!(conn.execute("UPDATE media SET info = json_set(info, '$.path', ?2) WHERE hash = ?1", [hash, path]).unwrap(), 1);
}

fn frames(ws: &mut Workspace, project: &str) -> Vec<Vec<u8>> {
    [5, 35].map(|n| ws.render_frame_pixels(project, None, n).unwrap().1).to_vec()
}

const P: &str = "work/film.toma";

#[test]
fn a_project_finds_the_media_beside_it_from_any_root_and_after_a_move() {
    let root = Root::new("any");
    clip(&root.0.join("work/a.mp4"), "testsrc2");
    clip(&root.0.join("work/clips/b ü.mp4"), "smptebars");
    clip(&root.0.join("far.mp4"), "testsrc");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    let a = ws.media_import(P, "work/a.mp4").unwrap();
    let many = ws.media_import_many(P, &["work/clips/b ü.mp4".into(), "far.mp4".into()]).unwrap();
    let [b, far] = [0, 1].map(|i| many.results[i].media.clone().unwrap());
    let file = root.0.join(P);
    assert_eq!([&a, &b, &far].map(|m| stored(&file, &m.hash)), ["./a.mp4", "./clips/b ü.mp4", "far.mp4"], "one from further up counts from the root");
    // Every reply names them from the root, as before.
    let named = |ws: &mut Workspace, project: &str| {
        let mut paths: Vec<String> = ws.project_status(project, None).unwrap().media.into_iter().map(|m| m.path).collect();
        paths.sort();
        paths
    };
    assert_eq!([&a, &b, &far].map(|m| m.path.as_str()), ["work/a.mp4", "work/clips/b ü.mp4", "far.mp4"]);
    assert_eq!(named(&mut ws, P), ["far.mp4", "work/a.mp4", "work/clips/b ü.mp4"]);
    ws.edit_apply(P, 0, &[add("one", &a.hash, 0), add("two", &b.hash, 1)], None, None).unwrap();
    let before = frames(&mut ws, P);

    // The project's own folder as the workspace, which is how the app opens it.
    let mut own = Workspace::without_cache(root.0.join("work")).unwrap();
    assert!(frames(&mut own, "film.toma") == before);
    // The same file by the other spelling is the same media, and nothing is read or written for it.
    let held = std::fs::read(&file).unwrap();
    assert_eq!(own.media_import("film.toma", "a.mp4").unwrap().path, "a.mp4");
    assert_eq!(ws.media_import(P, file.with_file_name("a.mp4").to_str().unwrap()).unwrap(), a);
    assert_eq!(own.project_status("film.toma", None).unwrap().media.len(), 3);
    assert!(std::fs::read(&file).unwrap() == held);

    // A folder further, and under another name.
    drop((ws, own));
    std::fs::create_dir_all(root.0.join("deep/er")).unwrap();
    std::fs::rename(root.0.join("work"), root.0.join("deep/er/moved")).unwrap();
    for (at, project) in [("", "deep/er/moved/film.toma"), ("deep", "er/moved/film.toma"), ("deep/er/moved", "film.toma")] {
        let mut ws = Workspace::without_cache(root.0.join(at)).unwrap();
        assert!(frames(&mut ws, project) == before, "{at:?}");
    }
    // In a root that is not the first, whose files are named in full.
    let other = Root::new("other");
    let mut ws = Workspace::without_cache(&other.0).unwrap();
    ws.add_root(&root.0).unwrap();
    let whole = root.0.join("deep/er/moved/film.toma");
    assert!(frames(&mut ws, whole.to_str().unwrap()) == before);
    assert_eq!(ws.media_import(whole.to_str().unwrap(), whole.with_file_name("a.mp4").to_str().unwrap()).unwrap().path, whole.with_file_name("a.mp4").to_str().unwrap());
}

#[test]
fn a_project_from_before_is_not_rewritten_and_takes_new_media_the_new_way() {
    let root = Root::new("before");
    clip(&root.0.join("work/a.mp4"), "testsrc2");
    clip(&root.0.join("work/b.mp4"), "smptebars");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    let a = ws.media_import(P, "work/a.mp4").unwrap();
    ws.edit_apply(P, 0, &[add("one", &a.hash, 0)], None, None).unwrap();
    let file = root.0.join(P);
    // As every engine up to now stored it.
    say(&file, &a.hash, "work/a.mp4");
    let held = std::fs::read(&file).unwrap();
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.render_frame_pixels(P, None, 5).unwrap();
    assert_eq!(ws.media_import(P, "work/a.mp4").unwrap(), a, "known by its older spelling");
    assert_eq!(ws.media_import_many(P, &["work/a.mp4".into()]).unwrap().imported, 1);
    assert!(std::fs::read(&file).unwrap() == held, "opening it and importing what it holds writes nothing");

    let b = ws.media_import(P, "work/b.mp4").unwrap();
    assert_eq!([&a, &b].map(|m| stored(&file, &m.hash)), ["work/a.mp4", "./b.mp4"]);
    ws.edit_apply(P, 1, &[add("two", &b.hash, 1)], None, None).unwrap();
    frames(&mut ws, P);
}

#[cfg(unix)]
#[test]
fn a_link_beside_the_project_leads_nowhere_new() {
    use std::os::unix::fs::symlink;
    let (root, secret) = (Root::new("links"), Root::new("secret"));
    clip(&secret.0.join("s.mp4"), "testsrc2");
    clip(&root.0.join("shared/in.mp4"), "smptebars");
    std::fs::create_dir_all(root.0.join("work")).unwrap();
    symlink(&secret.0, root.0.join("work/out")).unwrap();
    symlink(secret.0.join("s.mp4"), root.0.join("work/s.mp4")).unwrap();
    symlink(root.0.join("shared"), root.0.join("work/near")).unwrap();
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    for out in ["work/out/s.mp4", "work/s.mp4"] {
        assert_eq!(ws.media_import(P, out).unwrap_err().code, Code::UnsafePath, "{out}");
    }
    // A link inside the roots: the file is where it really is, which is not beside the project.
    let near = ws.media_import(P, "work/near/in.mp4").unwrap();
    let file = root.0.join(P);
    assert_eq!((near.path.as_str(), stored(&file, &near.hash).as_str()), ("shared/in.mp4", "shared/in.mp4"));

    // A file stored beside the project and later swapped for a link out of the roots.
    clip(&root.0.join("work/a.mp4"), "testsrc");
    let a = ws.media_import(P, "work/a.mp4").unwrap();
    ws.edit_apply(P, 0, &[add("one", &a.hash, 0)], None, None).unwrap();
    std::fs::rename(root.0.join("work/a.mp4"), secret.0.join("a.mp4")).unwrap();
    symlink(secret.0.join("a.mp4"), root.0.join("work/a.mp4")).unwrap();
    for (at, project) in [("", P), ("work", "film.toma")] {
        let mut ws = Workspace::without_cache(root.0.join(at)).unwrap();
        assert_eq!(ws.render_frame_pixels(project, None, 5).unwrap_err().code, Code::NotFound, "{at:?}");
    }

    // A name that a stored path may not have is stored as before.
    clip(&root.0.join("work/odd:name.mp4"), "smptehdbars");
    let odd = ws.media_import(P, "work/odd:name.mp4").unwrap();
    assert_eq!(stored(&file, &odd.hash), "work/odd:name.mp4");
}

/// A film changed by hand cannot list one file and play another: the record of a media says the
/// hash it is found under, wherever it is read.
#[test]
fn a_record_under_another_hash_is_refused_everywhere() {
    let root = Root::new("two-hashes");
    let project = root.0.join("film.toma");
    clip(&root.0.join("a.mp4"), "testsrc2");
    let mut ws = Workspace::new(&root.0).unwrap();
    ws.project_create_timeline("film.toma", 64, 36, Time::int(30), None).unwrap();
    let hash = ws.media_import("film.toma", "a.mp4").unwrap().hash;
    let head = ws.edit_apply("film.toma", 0, &[add("a", &hash, 0)], None, None).unwrap().revision;
    ws.project_status("film.toma", None).unwrap();
    let conn = rusqlite::Connection::open(&project).unwrap();
    let other = "ab".repeat(32);
    assert_eq!(conn.execute("UPDATE media SET info = json_set(info, '$.hash', ?1, '$.path', '/etc/hostname')", [&other]).unwrap(), 1);
    // By an engine that has read it before, and by one that has not.
    for mut ws in [ws, Workspace::without_cache(&root.0).unwrap()] {
        let said = [
            ws.project_status("film.toma", None).err(),
            ws.render_frame_pixels("film.toma", None, 0).err(),
            ws.media_verify("film.toma", None).err(),
            ws.edit_apply("film.toma", head, &[add("b", &hash, 1)], None, None).err(),
        ];
        for (i, e) in said.into_iter().enumerate() {
            let e = e.unwrap_or_else(|| panic!("{i} was answered"));
            assert!(e.code == Code::Corrupt && e.message.contains(&other), "{i}: {e:?}");
        }
    }
    conn.execute("UPDATE media SET info = json_set(info, '$.hash', ?1, '$.path', 'a.mp4')", [&hash]).unwrap();
    Workspace::without_cache(&root.0).unwrap().render_frame_pixels("film.toma", None, 0).unwrap();
}
