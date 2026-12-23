//! A media file is read whole once, at import; a later process checks it by
//! its stamp: size and modified time, then a sampled fingerprint of its
//! first, middle and last megabyte when the time has moved (decision 0044).
//! media_verify reads it whole on demand. Needs ffmpeg.

use std::fs::OpenOptions;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use tomada::{MediaCheckStatus, Op, Stream, Time, Workspace};

const P: &str = "stamps.toma";
const R: i64 = 48000;

struct Root(PathBuf);

impl Root {
    /// Thirty seconds of stereo 16-bit WAV: about 5.8 MB, so the three
    /// sampled megabytes leave most of the file unread.
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-stamps-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "anoisesrc=d=30:c=pink:r=48000:a=0.2:seed=3", "-ac", "2", "-c:a", "pcm_s16le"])
            .arg(dir.join("talk.wav"))
            .status()
            .unwrap();
        assert!(status.success());
        Root(dir.canonicalize().unwrap())
    }

    fn file(&self) -> PathBuf {
        self.0.join("talk.wav")
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn build(root: &Root) -> (String, i64) {
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(R as u32)).unwrap();
    let media = ws.media_import(P, "talk.wav").unwrap().hash;
    assert_eq!(ws.media_full_hashes(), 1, "import reads the file whole");
    let clip = Op::AddClip { id: Some("c".into()), media: media.clone(), stream: Stream::Audio, track: Some(0), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(20), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None };
    (media, ws.edit_apply(P, 0, &[clip], None, None).unwrap().revision)
}

/// A window of sound from a new process, which has to find the file.
fn play(root: &Root, revision: i64) -> (Workspace, tomada::Result<tomada::PcmWindow>) {
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    let w = ws.render_pcm_window(P, revision, R, 4800, None, None, false);
    (ws, w)
}

fn overwrite(file: &Path, at: u64, bytes: &[u8]) {
    let modified = std::fs::metadata(file).unwrap().modified().unwrap();
    let mut f = OpenOptions::new().write(true).open(file).unwrap();
    f.seek(SeekFrom::Start(at)).unwrap();
    f.write_all(bytes).unwrap();
    f.set_modified(modified).unwrap();
}

fn touch(file: &Path, by: Duration) {
    let modified = std::fs::metadata(file).unwrap().modified().unwrap();
    OpenOptions::new().write(true).open(file).unwrap().set_modified(modified + by).unwrap();
}

#[test]
fn a_new_process_finds_imported_media_without_reading_it_whole() {
    let root = Root::new("fresh");
    let (_, revision) = build(&root);
    let (ws, w) = play(&root, revision);
    w.unwrap();
    assert_eq!(ws.media_full_hashes(), 0, "the stamp from import is enough");

    // Touched, same bytes: the fingerprint passes and the new time is kept.
    touch(&root.file(), Duration::from_secs(60));
    let (ws, w) = play(&root, revision);
    w.unwrap();
    assert_eq!((ws.media_full_hashes(), ws.media_fingerprints()), (0, 1), "a moved time is settled by the fingerprint");
    let (ws, w) = play(&root, revision);
    w.unwrap();
    assert_eq!((ws.media_full_hashes(), ws.media_fingerprints()), (0, 0), "the new time was kept, so the stamp matches outright");
}

#[test]
fn a_change_the_stamp_can_see_is_refused() {
    let root = Root::new("changed");
    let (_, revision) = build(&root);
    let size = std::fs::metadata(root.file()).unwrap().len();

    // The middle megabyte, with the time moved as an editor would.
    overwrite(&root.file(), size / 2, &[0x55; 4096]);
    touch(&root.file(), Duration::from_secs(5));
    let (_, w) = play(&root, revision);
    let e = w.unwrap_err();
    assert!(e.message.contains("has changed since it was imported"), "{}", e.message);

    // A different size, whatever the time.
    let root = Root::new("longer");
    let (_, revision) = build(&root);
    OpenOptions::new().append(true).open(root.file()).unwrap().write_all(&[0; 8]).unwrap();
    let e = play(&root, revision).1.unwrap_err();
    assert!(e.message.contains("has changed since it was imported"), "{}", e.message);
}

#[test]
fn media_verify_reads_whole_files_and_catches_what_the_stamp_cannot() {
    let root = Root::new("verify");
    let (media, revision) = build(&root);
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    let ok = ws.media_verify(P, None).unwrap();
    assert_eq!(ok.media.len(), 1);
    assert_eq!((ok.media[0].hash.as_str(), ok.media[0].status), (media.as_str(), MediaCheckStatus::Ok));
    assert_eq!(ws.media_full_hashes(), 1);

    // Between the sampled megabytes, size and time kept: the trade decision 0044 makes.
    overwrite(&root.file(), 1 << 20 | 4096, &[0x55; 4096]);
    play(&root, revision).1.unwrap();
    let found = ws.media_verify(P, Some(&[media.clone()])).unwrap();
    assert_eq!(found.media[0].status, MediaCheckStatus::Changed);
    assert!(found.media[0].found_sha256.as_ref().is_some_and(|h| *h != media));
    // Proven changed, it is refused from then on, here and in a new process.
    let e = ws.render_pcm_window(P, revision, R, 4800, None, None, false).unwrap_err();
    assert!(e.message.contains("has changed since it was imported"), "{}", e.message);
    let e = play(&root, revision).1.unwrap_err();
    assert!(e.message.contains("has changed since it was imported"), "{}", e.message);

    std::fs::remove_file(root.file()).unwrap();
    assert_eq!(ws.media_verify(P, None).unwrap().media[0].status, MediaCheckStatus::Missing);
    assert!(ws.media_verify(P, Some(&["0".repeat(64)])).is_err(), "a hash the project does not have");
}

#[test]
fn a_project_from_before_stamps_hashes_once_then_keeps_one() {
    let root = Root::new("older");
    let (_, revision) = build(&root);
    let conn = rusqlite::Connection::open(root.0.join(P)).unwrap();
    conn.execute_batch("DROP TABLE media_stamps").unwrap();
    drop(conn);
    let (ws, w) = play(&root, revision);
    w.unwrap();
    assert_eq!(ws.media_full_hashes(), 1, "no stamp: the file is read whole once");
    let (ws, w) = play(&root, revision);
    w.unwrap();
    assert_eq!(ws.media_full_hashes(), 0, "and its stamp is kept for next time");
}
