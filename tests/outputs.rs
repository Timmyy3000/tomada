//! No output replaces the project or a source file it links, whatever name
//! reaches that file and whatever `overwrite` says. Outputs of their own may
//! still be replaced.

use std::path::{Path, PathBuf};
use std::process::Command;

use tomada::{Code, MixOptions, Op, Request, Stream, Time, Workspace};

const P: &str = "p.toma";

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-outputs-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let ffmpeg = |args: &[&str], file: &str| {
            let status = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).arg(dir.join(file)).status().expect("run ffmpeg");
            assert!(status.success(), "ffmpeg failed writing {file}");
        };
        ffmpeg(&["-f", "lavfi", "-i", "sine=frequency=330:sample_rate=48000:duration=1", "-c:a", "pcm_f32le", "-ac", "2"], "voice.wav");
        ffmpeg(
            &["-f", "lavfi", "-i", "testsrc2=size=64x36:rate=30:duration=1", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=1", "-c:v", "ffv1", "-c:a", "pcm_f32le", "-ac", "2"],
            "shot.mkv",
        );
        Root(dir.canonicalize().unwrap())
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn bytes(file: &Path) -> Vec<u8> {
    std::fs::read(file).unwrap()
}

#[cfg(unix)]
fn symlink(to: &Path, at: &Path) {
    std::os::unix::fs::symlink(to, at).unwrap();
}

#[test]
#[cfg(unix)]
fn no_output_replaces_the_project_or_its_sources() {
    let root = Root::new("kept");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(48000)).unwrap();
    let voice = ws.media_import(P, "voice.wav").unwrap().hash;
    let shot = ws.media_import(P, "shot.mkv").unwrap().hash;
    let clip = |id: &str, media: &str, stream, track| Op::AddClip { id: Some(id.into()), media: media.into(), stream, track: Some(track), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None };
    ws.edit_apply(P, 0, &[clip("picture", &shot, Stream::Video, 0), clip("sound", &shot, Stream::Audio, 0), clip("voice", &voice, Stream::Audio, 1)], None, None).unwrap();

    // Other names for the same files: a symlink, a hard link, a path that wanders.
    symlink(&root.file("voice.wav"), &root.file("link.wav"));
    std::fs::hard_link(root.file("voice.wav"), root.file("sub/hard.wav")).unwrap();
    symlink(&root.file("shot.mkv"), &root.file("link.mkv"));
    std::fs::hard_link(root.file("shot.mkv"), root.file("hard.mkv")).unwrap();
    for name in ["hard.wav", "hard.png", "hard.otio", "hard.mp4"] {
        std::fs::hard_link(root.file(P), root.file(name)).unwrap();
    }
    symlink(&root.file(P), &root.file("link.otio"));
    let kept = [root.file("voice.wav"), root.file("shot.mkv"), root.file(P)];
    let before: Vec<Vec<u8>> = kept.iter().map(|file| bytes(file)).collect();
    let listing = || {
        let mut names: Vec<String> = std::fs::read_dir(&root.0).unwrap().chain(std::fs::read_dir(root.file("sub")).unwrap()).map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    };
    let files = listing();

    let refused = |outcome: tomada::Result<()>, what: &str, says: &str| {
        let error = outcome.expect_err(what);
        assert_eq!(error.code, Code::UnsafePath, "{what}: {error:?}");
        assert!(error.message.contains(says), "{what}: {}", error.message);
    };
    for overwrite in [false, true] {
        let mix = MixOptions { overwrite, ..MixOptions::default() };
        for (output, says) in [
            ("voice.wav", "a source file this project links"),
            ("link.wav", "a source file this project links"),
            ("sub/hard.wav", "a source file this project links"),
            ("sub/../voice.wav", "a source file this project links"),
            ("hard.wav", "the project file"),
        ] {
            refused(ws.render_audio(P, output, &mix).map(|_| ()), output, says);
        }
        for (output, says) in [("shot.mkv", "a source file"), ("link.mkv", "a source file"), ("hard.mkv", "a source file"), ("hard.mp4", "the project file")] {
            refused(ws.render_range(P, output, None, None, None, overwrite, false).map(|_| ()), output, says);
        }
        refused(ws.render_png(P, "hard.png", None, overwrite).map(|_| ()), "hard.png", "the project file");
        refused(ws.render_frame_png(P, "hard.png", None, 0, overwrite).map(|_| ()), "hard.png at a frame", "the project file");
        for output in ["hard.otio", "link.otio"] {
            refused(ws.timeline_export(P, output, None, overwrite, false).map(|_| ()), output, "the project file");
        }
        // The same refusal through the one entry point the MCP service uses.
        let request = Request::RenderAudio { project: P.into(), output: "voice.wav".into(), revision: None, sequence: None, branch: None, start: None, end: None, tracks: None, master_gain_db: None, loudness_target: None, peak_ceiling: None, limiter: false, overwrite, clean: false };
        refused(ws.execute(request).map(|_| ()), "render_audio by request", "a source file this project links");
    }
    // Nothing was written, replaced or left behind, and the project still renders from its sources.
    for (file, was) in kept.iter().zip(&before) {
        assert!(bytes(file) == *was, "{} changed", file.display());
    }
    assert_eq!(listing(), files);
    assert_eq!(ws.project_replay(P).unwrap().head_revision, 1);

    // Outputs of their own are written, and replaced when asked.
    let first = ws.render_audio(P, "mix.wav", &MixOptions::default()).unwrap();
    assert_eq!(ws.render_audio(P, "mix.wav", &MixOptions::default()).unwrap_err().code, Code::UnsafePath, "not replaced unasked");
    let again = ws.render_audio(P, "mix.wav", &MixOptions { overwrite: true, tracks: Some(vec![1]), ..MixOptions::default() }).unwrap();
    assert_ne!(first.audio_sha256, again.audio_sha256);
    ws.render_range(P, "cut.mkv", None, None, None, false, false).unwrap();
    ws.render_range(P, "cut.mkv", None, None, None, true, false).unwrap();
    ws.render_frame_png(P, "frame.png", None, 3, false).unwrap();
    ws.render_frame_png(P, "frame.png", None, 4, true).unwrap();
    ws.timeline_export(P, "cut.otio", None, false, false).unwrap();
    ws.timeline_export(P, "cut.otio", None, true, false).unwrap();
    for (file, was) in kept.iter().zip(&before) {
        assert!(bytes(file) == *was, "{} changed", file.display());
    }

    // A rendered file that is later linked as a source becomes a source: it is kept from then on.
    ws.media_import(P, "cut.mkv").unwrap();
    let was = bytes(&root.file("cut.mkv"));
    refused(ws.render_range(P, "cut.mkv", None, None, None, true, false).map(|_| ()), "cut.mkv once linked", "a source file");
    assert!(bytes(&root.file("cut.mkv")) == was);
}

/// Someone links the file a render is about to replace, while it renders:
/// from then on it is a source, and the finished render does not take its place.
#[test]
fn a_file_imported_while_a_render_runs_is_not_replaced_by_it() {
    let root = Root::new("meanwhile");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(48000)).unwrap();
    let shot = ws.media_import(P, "shot.mkv").unwrap().hash;
    let clip = Op::AddClip { id: Some("picture".into()), media: shot, stream: Stream::Video, track: Some(0), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None };
    ws.edit_apply(P, 0, &[clip], None, None).unwrap();
    ws.render_range(P, "take.mkv", None, None, None, false, false).unwrap();
    let was = bytes(&root.file("take.mkv"));
    let (at, imported) = (root.0.clone(), std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let done = imported.clone();
    ws.set_job(tomada::Job::new().on_progress(move |_, doing| {
        if doing == "drawing frames" && !done.swap(true, std::sync::atomic::Ordering::SeqCst) {
            Workspace::without_cache(&at).unwrap().media_import(P, "take.mkv").unwrap();
        }
    }));
    let error = ws.render_range(P, "take.mkv", None, None, None, true, false).unwrap_err();
    assert!(imported.load(std::sync::atomic::Ordering::SeqCst));
    assert!(error.code == Code::UnsafePath && error.message.contains("a source file this project links"), "{error:?}");
    assert!(bytes(&root.file("take.mkv")) == was);
    // Nothing of the render is left either.
    ws.set_job(tomada::Job::new());
    ws.render_range(P, "other.mkv", None, None, None, false, false).unwrap();
}
