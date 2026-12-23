//! What a media file may be: FFmpeg picks a format from the content, so a file
//! with a video's name can be a playlist of other files and addresses. None of
//! those is followed. Needs ffmpeg with libx264, libvpx, libmp3lame and libvorbis or its own vorbis.

use std::io::Read;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use tomada::{Code, Op, Stream, Time, Workspace};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("tomada-formats-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir.canonicalize().unwrap())
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ffmpeg(args: &[&str], out: &Path) {
    let status = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).arg(out).status().expect("run ffmpeg");
    assert!(status.success(), "{}", out.display());
}

const PICTURE: [&str; 4] = ["-f", "lavfi", "-i", "testsrc2=size=64x36:rate=30:duration=1"];
const SOUND: [&str; 4] = ["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=1"];

fn clip(hash: &str, stream: Stream) -> Op {
    Op::AddClip { id: Some("a".into()), media: hash.into(), stream, track: Some(0), start: Time::ZERO, source_in: Time::ZERO, duration: Time::new(1, 2).unwrap(), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None }
}

/// Every container the engine takes, picture and sound, is still imported, drawn and heard.
#[test]
fn every_accepted_format_still_imports() {
    let root = Dir::new("accepted");
    let both = |more: &[&str]| [&PICTURE[..], &SOUND[..], more].concat().into_iter().map(String::from).collect::<Vec<_>>();
    let sound = |more: &[&str]| [&SOUND[..], more].concat().into_iter().map(String::from).collect::<Vec<_>>();
    let h264 = ["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"];
    let files: Vec<(&str, Vec<String>)> = vec![
        ("a.mp4", both(&h264)),
        ("a.m4v", both(&[&h264[..], &["-f", "mp4"]].concat())),
        ("h264.mov", both(&h264)),
        ("prores.mov", both(&["-c:v", "prores_ks", "-c:a", "pcm_s16le"])),
        ("a.mkv", both(&["-c:v", "ffv1", "-c:a", "flac"])),
        ("a.webm", both(&["-c:v", "libvpx", "-c:a", "libopus"])),
        ("a.wav", sound(&[])),
        // Past 4 GB a WAV is an RF64; the same reader takes it.
        ("rf64.wav", sound(&["-rf64", "always"])),
        ("a.m4a", sound(&["-c:a", "aac"])),
        ("a.mp3", sound(&[])),
        ("a.flac", sound(&[])),
        ("a.aac", sound(&["-c:a", "aac"])),
        ("a.ogg", sound(&["-c:a", "libopus"])),
        // Files renamed on their way: a reader goes by what they hold.
        ("ts.mp4", both(&[&h264[..], &["-f", "mpegts"]].concat())),
        ("avi.mp4", both(&["-c:v", "mpeg4", "-c:a", "libmp3lame", "-shortest", "-f", "avi"])),
        ("avi.mov", both(&["-c:v", "mjpeg", "-c:a", "pcm_s16le", "-shortest", "-f", "avi"])),
        ("aiff.wav", sound(&["-f", "aiff"])),
        ("w64.wav", sound(&["-f", "w64"])),
    ];
    assert!(tomada::media::EXTENSIONS.iter().filter(|e| !tomada::still::EXTENSIONS.contains(e)).all(|e| files.iter().any(|(name, _)| name.ends_with(e))), "one of each");
    for (name, args) in &files {
        ffmpeg(&args.iter().map(String::as_str).collect::<Vec<_>>(), &root.0.join(name));
    }
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    for (i, (name, args)) in files.iter().enumerate() {
        let project = format!("p{i}.toma");
        ws.project_create_timeline(&project, 64, 36, Time::int(30), None).unwrap();
        let info = ws.media_import(&project, name).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(info.video.is_some(), args.iter().any(|a| a.starts_with("testsrc2")), "{name}");
        let heard = ws.edit_apply(&project, 0, &[clip(&info.hash, Stream::Audio)], None, None).unwrap_or_else(|e| panic!("{name}: {e}"));
        ws.render_audio(&project, &format!("{i}.wav.wav"), &tomada::MixOptions { revision: Some(heard.revision), ..Default::default() }).unwrap_or_else(|e| panic!("{name}: {e}"));
        if info.video.is_some() {
            let seen = ws.edit_apply(&project, heard.revision, &[Op::RemoveClip { id: "a".into(), alone: false }, clip(&info.hash, Stream::Video)], None, None).unwrap();
            let rgb = ws.render_frame_pixels(&project, Some(seen.revision), 9).unwrap().1;
            assert!(rgb.iter().any(|v| *v > 100), "{name} is drawn");
        }
    }
}

/// An AVI can carry a subtitle file as a stream, which FFmpeg opens with a reader of its own: once a
/// way to have it follow a playlist. A picture beside it still comes, and nothing the playlist names.
#[test]
fn a_playlist_inside_an_avi_is_not_followed() {
    let root = Dir::new("avi");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let list = format!("#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:1.0,\nhttp://{}/x.ts\n#EXT-X-ENDLIST\n", listener.local_addr().unwrap());
    let chunk = |id: &[u8; 4], body: &[u8]| [&id[..], &(body.len() as u32).to_le_bytes(), body, &[0u8][..body.len() % 2]].concat();
    let words = |of: &[u32]| of.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    // The stream's first packet: GAB2, a zero, kind 2, a name's length and none, kind 4, the file.
    let gab2 = [b"GAB2\0", &2u16.to_le_bytes()[..], &words(&[0]), &4u16.to_le_bytes()[..], &words(&[list.len() as u32]), list.as_bytes()].concat();
    let header = words(&[33_333, 0, 0, 0x10, 1, 0, 1, 0, 64, 36, 0, 0, 0, 0]);
    let stream = [b"txts\0\0\0\0", &words(&[0, 0, 0, 1, 1, 0, 1, 0, 0, 0, 0, 0])[..]].concat();
    let strl = chunk(b"LIST", &[b"strl", &chunk(b"strh", &stream)[..], &chunk(b"strf", &[])].concat());
    let hdrl = chunk(b"LIST", &[b"hdrl", &chunk(b"avih", &header)[..], &strl].concat());
    let movi = chunk(b"LIST", &[b"movi", &chunk(b"00tx", &gab2)[..]].concat());
    std::fs::write(root.0.join("a.mp4"), chunk(b"RIFF", &[b"AVI ", &hdrl[..], &movi].concat())).unwrap();
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline("p.toma", 64, 36, Time::int(30), None).unwrap();
    assert_eq!(ws.media_import("p.toma", "a.mp4").unwrap_err().code, Code::Media, "it has neither picture nor sound");
    listener.set_nonblocking(true).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(listener.accept().is_err(), "no address was asked");
}

/// Playlists named as videos: of a file beside them, of one by its full path, and of an address.
#[test]
fn a_file_that_points_to_others_is_refused_and_not_followed() {
    let (root, outside) = (Dir::new("root"), Dir::new("outside"));
    let h264 = ["-c:v", "libx264", "-pix_fmt", "yuv420p"];
    ffmpeg(&[&PICTURE[..], &h264].concat(), &root.0.join("real.mp4"));
    ffmpeg(&[&PICTURE[..], &h264].concat(), &outside.0.join("secret.mp4"));
    ffmpeg(&[&PICTURE[..], &h264, &["-f", "mpegts"]].concat(), &root.0.join("real.ts"));
    ffmpeg(&[&PICTURE[..], &h264, &["-f", "mpegts"]].concat(), &outside.0.join("secret.ts"));

    // An address that counts who comes.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            counted.fetch_add(1, Ordering::SeqCst);
            let _ = (&stream).read(&mut [0u8; 512]);
        }
    });

    let concat = |of: &str| format!("ffconcat version 1.0\nfile '{of}'\n");
    let hls = |of: &str| format!("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:1.0,\n{of}\n#EXT-X-ENDLIST\n");
    let dash = |of: &str| {
        format!("<?xml version=\"1.0\"?>\n<MPD xmlns=\"urn:mpeg:dash:schema:mpd:2011\" profiles=\"urn:mpeg:dash:profile:isoff-on-demand:2011\" type=\"static\" mediaPresentationDuration=\"PT1S\" minBufferTime=\"PT1S\"><Period><AdaptationSet mimeType=\"video/mp4\"><Representation id=\"1\" bandwidth=\"1000\" width=\"64\" height=\"36\" codecs=\"avc1.42c00a\"><BaseURL>{of}</BaseURL></Representation></AdaptationSet></Period></MPD>\n")
    };
    let far = |name: &str| outside.0.join(name).to_string_lossy().replace('\\', "/");
    let mut lists: Vec<(String, String)> = Vec::new();
    for (place, of) in [("beside", ["real.mp4", "real.ts"].map(String::from)), ("far", ["secret.mp4", "secret.ts"].map(far)), ("network", ["x.mp4", "x.ts"].map(|f| format!("{address}/{f}")))] {
        lists.push((format!("concat-{place}"), concat(&of[0])));
        lists.push((format!("hls-{place}"), hls(&of[1])));
        lists.push((format!("dash-{place}"), dash(&of[0])));
    }
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline("p.toma", 64, 36, Time::int(30), None).unwrap();
    ws.media_import("p.toma", "real.mp4").unwrap();
    // By every name the engine takes, since the name is no guide to the content.
    for (list, text) in &lists {
        for extension in ["mp4", "mkv", "wav", "png", "webp"] {
            let name = format!("{list}.{extension}");
            std::fs::write(root.0.join(&name), text).unwrap();
            let e = ws.media_import("p.toma", &name).expect_err(&name);
            assert_eq!(e.code, Code::Media, "{name}: {e}");
            assert!(e.message.contains("MP4, MOV, M4V, M4A, MKV, WebM, WAV, MP3, FLAC, AAC and OGG"), "{name}: {}", e.message);
        }
    }
    // The readers a render and a peak listing use refuse them as well, for a project that already links one.
    for (list, _) in &lists {
        let file = root.0.join(format!("{list}.mp4"));
        assert!(tomada::media::frame_times(&file).is_err() && tomada::media::packet_times(&file).is_err(), "{list}");
        let mut reader = tomada::media::FrameReader::open(&file, 64, 36, 0, 3, None, None, None).unwrap();
        let named = |e: tomada::Error| assert!(e.message.contains(&format!("{list}.mp4")) && e.message.contains("The engine reads MP4, MOV"), "{list}: {}", e.message);
        named(reader.frame(0).err().unwrap_or_else(|| panic!("{list}: no picture of another file")));
        // Its sound, for a mix and for its peaks.
        named(tomada::media::decode_audio(&file, 2, 0, 100).unwrap_err());
        named(tomada::media::stream_audio(&file, 2, |_| Ok(())).unwrap_err());
    }
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(calls.load(Ordering::SeqCst), 0, "no address was asked");
}
