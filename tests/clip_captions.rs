//! The caption track: cue edits and their refusals, undo, captions burned
//! into frames with incremental rendering, and .srt/.vtt sidecar files.
//! Needs ffmpeg.

use std::path::PathBuf;
use std::process::Command;

use tomada::{AssetKind, CacheConfig, CaptionBackground, CaptionPosition, CaptionStyle, Captions, Code, Cue, CueStyle, Op, Stream, Time, Workspace};

const P: &str = "captions.toma";
const W: usize = 320;
const H: usize = 180;

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-captions-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "color=0x204060:size=320x180:rate=30:duration=4", "-vf", "format=rgb24", "-c:v", "ffv1"])
            .arg(dir.join("blue.mkv"))
            .status()
            .expect("run ffmpeg");
        assert!(status.success());
        for font in ["Inter-Bold.otf", "NotoSansArabic-Bold.ttf", "NotoSerif-Bold.ttf"] {
            std::fs::copy(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/fonts").join(font), dir.join(font)).unwrap();
        }
        Root(dir.canonicalize().unwrap())
    }

    fn workspace(&self) -> Workspace {
        Workspace::with_cache(&self.0, CacheConfig { dir: Some(self.0.join("cache")), ..Default::default() }).unwrap()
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

fn cue(id: &str, start: Time, end: Time, text: &str) -> Op {
    Op::AddCue { start, end, text: text.into(), id: Some(id.into()), words: None }
}

/// A 4 s timeline of one dark blue clip; returns its head revision.
fn made(ws: &mut Workspace) -> i64 {
    ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
    let blue = ws.media_import(P, "blue.mkv").unwrap().hash;
    let clip = Op::AddClip { id: Some("v".into()), media: blue, stream: Stream::Video, track: Some(0), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(4), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None };
    ws.edit_apply(P, 0, &[clip], None, None).unwrap().revision
}

fn captions(ws: &mut Workspace) -> Option<Captions> {
    ws.project_status(P, None).unwrap().state.timeline.unwrap().captions
}

fn refused(ws: &mut Workspace, head: i64, ops: &[Op]) -> String {
    let e = ws.edit_apply(P, head, ops, None, None).unwrap_err();
    assert_eq!(e.code, Code::InvalidOp, "{}", e.message);
    e.message
}

fn frame(ws: &mut Workspace, revision: i64, k: i64) -> Vec<u8> {
    let (_, rgb) = ws.render_frame_pixels(P, Some(revision), k).unwrap();
    let (_, clean) = ws.render_frame_pixels_clean(P, Some(revision), k).unwrap();
    assert_eq!(rgb, clean, "frame {k}: the cached frame is the frame drawn from the project alone");
    rgb
}

/// Pixels in rows y0..y1 that are near white: caption text on dark blue.
fn white(rgb: &[u8], y0: usize, y1: usize) -> usize {
    (y0 * W..y1 * W).filter(|i| rgb[i * 3] > 200 && rgb[i * 3 + 1] > 200 && rgb[i * 3 + 2] > 200).count()
}

#[test]
fn cue_edits_keep_a_sorted_track_and_undo_puts_it_back() {
    let root = Root::new("ops");
    let mut ws = root.workspace();
    let head = made(&mut ws);
    // add_cue makes the track in the default style.
    let one = ws.edit_apply(P, head, &[cue("b", Time::int(2), Time::int(3), "Second"), cue("a", Time::ZERO, Time::int(1), "First")], None, None).unwrap();
    let c = captions(&mut ws).unwrap();
    assert_eq!(c.style, CaptionStyle::default());
    assert_eq!(c.cues.iter().map(|q| q.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    // An id is assigned when left out.
    let two = ws.edit_apply(P, one.revision, &[Op::AddCue { start: t(3, 2), end: Time::int(2), text: "Between".into(), id: None, words: None }], None, None).unwrap();
    let ids: Vec<String> = captions(&mut ws).unwrap().cues.into_iter().map(|q| q.id).collect();
    assert_eq!((ids.len(), ids[0].as_str(), ids[2].as_str()), (3, "a", "b"));
    let between = ids[1].clone();

    let three = ws
        .edit_apply(P, two.revision, &[Op::UpdateCue { id: "a".into(), start: None, end: Some(t(1, 2)), text: Some("First\nline".into()), words: None }, Op::RemoveCue { id: between.clone() }], None, None)
        .unwrap();
    let c = captions(&mut ws).unwrap();
    assert_eq!((c.cues.len(), c.cues[0].end, c.cues[0].text.as_str()), (2, t(1, 2), "First\nline"));

    // Style for every cue, then one cue's own.
    let four = ws
        .edit_apply(
            P,
            three.revision,
            &[
                Op::SetCaptionStyle { cue: None, font: None, weight: Some(Some(700)), size: Some(Some(24.0)), position: Some(Some(CaptionPosition::Top)), background: None, color: None, outline_color: None, outline_width: None, clear: vec![], reset: false, look: None, highlight: None },
                Op::SetCaptionStyle { cue: Some("b".into()), font: None, weight: None, size: None, position: None, background: Some(Some(CaptionBackground::Box)), color: None, outline_color: None, outline_width: None, clear: vec![], reset: false, look: None, highlight: None },
            ],
            None,
            None,
        )
        .unwrap();
    let c = captions(&mut ws).unwrap();
    assert_eq!((c.style.weight, c.style.size, c.style.position), (700, 24.0, CaptionPosition::Top));
    assert_eq!(c.cues[1].style, Some(CueStyle { background: Some(CaptionBackground::Box), ..Default::default() }));
    // reset on the cue removes its own style.
    let five = ws.edit_apply(P, four.revision, &[Op::SetCaptionStyle { cue: Some("b".into()), font: None, weight: None, size: None, position: None, background: None, color: None, outline_color: None, outline_width: None, clear: vec![], reset: true, look: None, highlight: None }], None, None).unwrap();
    assert_eq!(captions(&mut ws).unwrap().cues[1].style, None);

    // Undo walks back each step; the project replays to the same state.
    let mut rev = five.revision;
    for want in [&four, &three, &two, &one] {
        rev = ws.edit_undo(P, rev).unwrap().revision;
        assert_eq!(ws.project_status(P, None).unwrap().state_hash, ws.project_status(P, Some(want.revision)).unwrap().state_hash);
    }
    rev = ws.edit_undo(P, rev).unwrap().revision;
    assert_eq!(captions(&mut ws), None);
    let _ = rev;
    let replay = ws.project_replay(P).unwrap();
    assert_eq!(replay.state_hash, ws.project_status(P, None).unwrap().state_hash);

    // A diff names the captions section and nothing else.
    let diff = ws.timeline_diff(P, head, four.revision).unwrap();
    assert_eq!(diff.sections, ["captions"]);
}

#[test]
fn set_captions_assigns_ids_sorts_and_accepts_no_cues() {
    let root = Root::new("set");
    let mut ws = root.workspace();
    let head = made(&mut ws);
    let given = Captions {
        cues: vec![
            Cue { id: String::new(), start: Time::int(2), end: Time::int(3), text: "Later".into(), heard: Some("later".into()), style: None, group: None, words: Vec::new() },
            Cue { id: "first".into(), start: Time::ZERO, end: Time::int(1), text: "First".into(), heard: None, style: None, group: None, words: Vec::new() },
        ],
        source: Some(tomada::CaptionSource { track: 0, stamp: "abc".into() }),
        ..Default::default()
    };
    let one = ws.edit_apply(P, head, &[Op::SetCaptions { captions: Some(given) }], None, None).unwrap();
    let c = captions(&mut ws).unwrap();
    assert_eq!(c.cues[0].id, "first");
    assert!(!c.cues[1].id.is_empty() && c.cues[1].id != "first");
    assert_eq!(c.cues[1].heard.as_deref(), Some("later"));
    assert_eq!(c.source.as_ref().map(|s| s.stamp.as_str()), Some("abc"), "the source is stored as given");
    // The stored op carries the ids, so a replay gives the same track.
    assert_eq!(ws.project_replay(P).unwrap().state_hash, ws.project_status(P, None).unwrap().state_hash);

    let empty = ws.edit_apply(P, one.revision, &[Op::SetCaptions { captions: Some(Captions::default()) }], None, None).unwrap();
    assert_eq!(captions(&mut ws).unwrap().cues, vec![]);
    ws.edit_apply(P, empty.revision, &[Op::SetCaptions { captions: None }], None, None).unwrap();
    assert_eq!(captions(&mut ws), None);
}

#[test]
fn caption_edits_that_break_the_rules_are_refused() {
    let root = Root::new("refuse");
    let mut ws = root.workspace();
    let head = made(&mut ws);
    let head = ws.edit_apply(P, head, &[cue("a", Time::ZERO, Time::int(1), "Hello")], None, None).unwrap().revision;

    assert!(refused(&mut ws, head, &[cue("b", t(1, 2), Time::int(2), "Overlap")]).contains("cannot overlap"));
    assert!(refused(&mut ws, head, &[cue("a", Time::int(2), Time::int(3), "Again")]).contains("already"));
    assert!(refused(&mut ws, head, &[cue("b", Time::int(2), Time::int(3), " \u{3000}\n")]).contains("no text"));
    for text in ["Two\n\nparts", "\nLeading", "Trailing\n", "Gap\n \nline"] {
        assert!(refused(&mut ws, head, &[cue("b", Time::int(2), Time::int(3), text)]).contains("blank line"), "{text:?}");
    }
    assert!(refused(&mut ws, head, &[cue("b", Time::int(2), Time::int(3), "Tab\rhere")]).contains("U+000D"));
    assert!(refused(&mut ws, head, &[cue("b", Time::int(3), Time::int(2), "Backwards")]).contains("not after"));
    assert!(refused(&mut ws, head, &[cue("b", Time::int(2), Time::int(3), &"x".repeat(1001))]).contains("1000"));
    // 1000 scalar values pass, however many bytes they take.
    ws.edit_apply(P, head, &[cue("b", Time::int(2), Time::int(3), &"é".repeat(1000))], None, None).unwrap();
    // And every one of them is drawn, also in a look that lights up the words.
    for look in ["none", "box", "pop"] {
        let head = ws.project_status(P, None).unwrap().revision;
        ws.edit_apply(P, head, &[serde_json::from_value(serde_json::json!({ "op": "set_caption_style", "look": look })).unwrap()], None, None).unwrap_or_else(|e| panic!("{look}: {e}"));
        ws.render_frame_pixels(P, None, 60).unwrap_or_else(|e| panic!("{look}: {e}"));
    }
    let head = ws.project_status(P, None).unwrap().revision;
    // The bundled fonts have Latin, Greek, Cyrillic and Vietnamese, not CJK.
    ws.edit_apply(P, head, &[Op::UpdateCue { id: "a".into(), start: None, end: None, text: Some("Ωμέγα и ёж, Tiếng Việt".into()), words: None }], None, None).unwrap();
    let head = ws.project_status(P, None).unwrap().revision;
    let msg = refused(&mut ws, head, &[Op::UpdateCue { id: "a".into(), start: None, end: None, text: Some("漢字".into()), words: None }]);
    assert!(msg.contains("U+6F22") && msg.contains("U+5B57") && msg.contains("(script: Han)"), "{msg}");
    // A font must be one imported into the project, even with no cue to draw.
    let style = |font: &str| Op::SetCaptionStyle { cue: None, font: Some(Some(font.into())), weight: None, size: None, position: None, background: None, color: None, outline_color: None, outline_width: None, clear: vec![], reset: false, look: None, highlight: None };
    assert!(refused(&mut ws, head, &[style("0000")]).contains("not a font imported"));
    let blue = ws.project_status(P, None).unwrap().state.timeline.unwrap().clips[0].media.clone();
    assert!(refused(&mut ws, head, &[style(&blue)]).contains("not a font imported"));
    let size = Op::SetCaptionStyle { cue: None, font: None, weight: None, size: Some(Some(4.0)), position: None, background: None, color: None, outline_color: None, outline_width: None, clear: vec![], reset: false, look: None, highlight: None };
    assert!(refused(&mut ws, head, &[size]).contains("size"));
    let weight = Op::SetCaptionStyle { cue: None, font: None, weight: Some(Some(650)), position: None, size: None, background: None, color: None, outline_color: None, outline_width: None, clear: vec![], reset: false, look: None, highlight: None };
    assert!(refused(&mut ws, head, &[weight]).contains("weight"));
    assert!(refused(&mut ws, head, &[Op::RemoveCue { id: "zz".into() }]).contains("no cue"));
    assert!(refused(&mut ws, head, &[Op::SetCaptionTrack { hidden: Some(false), locked: None }]).contains("changes nothing"));

    // A locked track refuses every caption op but set_caption_track.
    let locked = ws.edit_apply(P, head, &[Op::SetCaptionTrack { hidden: None, locked: Some(true) }], None, None).unwrap().revision;
    for op in [cue("c", Time::int(3), Time::int(4), "Late"), Op::RemoveCue { id: "a".into() }, Op::SetCaptions { captions: None }] {
        assert!(refused(&mut ws, locked, &[op]).contains("locked"));
    }
    let hidden = ws.edit_apply(P, locked, &[Op::SetCaptionTrack { hidden: Some(true), locked: Some(false) }], None, None).unwrap().revision;
    ws.edit_apply(P, hidden, &[Op::RemoveCue { id: "a".into() }], None, None).unwrap();
}

#[test]
fn captions_burn_into_their_frames_only_and_edits_redraw_only_theirs() {
    let root = Root::new("burn");
    let mut ws = root.workspace();
    let head = made(&mut ws);
    let bare = frame(&mut ws, head, 10);
    assert_eq!(white(&bare, 0, H), 0);
    let small = Op::SetCaptionStyle { cue: None, font: None, weight: None, size: Some(Some(24.0)), position: None, background: None, color: None, outline_color: None, outline_width: None, clear: vec![], reset: false, look: None, highlight: None };
    // Cue a covers frames 0..30, b frames 60..90 (2 s to 3 s).
    let one = ws.edit_apply(P, head, &[cue("a", Time::ZERO, Time::int(1), "Hello there"), cue("b", Time::int(2), Time::int(3), "Later"), small], None, None).unwrap().revision;
    let shown = frame(&mut ws, one, 10);
    // Bottom: text in the lower part of the frame, none in the upper.
    assert!(white(&shown, H / 2, H) > 50, "{}", white(&shown, H / 2, H));
    assert_eq!(white(&shown, 0, H / 2), 0);
    // Between cues and on a cue's end frame nothing is drawn.
    assert_eq!(frame(&mut ws, one, 45), bare);
    assert_eq!(frame(&mut ws, one, 30), bare);
    assert_ne!(frame(&mut ws, one, 60), bare);

    // Top puts it in the upper half; a box darkens round it.
    let top = ws.edit_apply(P, one, &[Op::SetCaptionStyle { cue: Some("a".into()), font: None, weight: None, size: None, position: Some(Some(CaptionPosition::Top)), background: Some(Some(CaptionBackground::Box)), color: None, outline_color: None, outline_width: None, clear: vec![], reset: false, look: None, highlight: None }], None, None).unwrap().revision;
    let boxed = frame(&mut ws, top, 10);
    assert!(white(&boxed, 0, H / 2) > 50);
    assert_eq!(white(&boxed, H / 2, H), 0);
    let dark = (0..W * H / 2).filter(|i| boxed[i * 3 + 2] < 0x60 / 2).count();
    assert!(dark > 200, "the box darkens the picture under it: {dark}");

    // A range render: frames without a caption are direct; an edit of cue b
    // redraws only b's frames.
    let range = ws.render_range(P, "a.mkv", Some(top), None, None, false, false).unwrap();
    assert_eq!(range.reuse.direct, 120 - 60, "{:?}", range.reuse);
    let edited = ws.edit_apply(P, top, &[Op::UpdateCue { id: "b".into(), start: None, end: None, text: Some("Later on".into()), words: None }], None, None).unwrap().revision;
    let again = ws.render_range(P, "b.mkv", Some(edited), None, None, false, false).unwrap();
    assert_eq!(again.reuse.reused_frames.first(), Some(&[0, 30]), "{:?}", again.reuse);
    assert!(again.reuse.rendered > 0 && again.reuse.rendered_frames.iter().all(|r| r[0] >= 60 && r[1] <= 90), "{:?}", again.reuse);
    let compared = serde_json::to_value(ws.render_compare(P, top, edited, None, None).unwrap()).unwrap();
    assert_eq!((&compared["affected_frames"], &compared["unexpected_frames"]), (&serde_json::json!([[60, 90]]), &serde_json::json!([])), "{compared}");
    let verified = ws.render_verify(P, Some(edited), None, None).unwrap();
    assert!(verified.identical);

    // A hidden track draws nothing and keeps its cues.
    let hidden = ws.edit_apply(P, edited, &[Op::SetCaptionTrack { hidden: Some(true), locked: None }], None, None).unwrap().revision;
    assert_eq!(frame(&mut ws, hidden, 10), bare);
    assert_eq!(captions(&mut ws).unwrap().cues.len(), 2);

    // timeline_inspect lists the cues in the range and warns about one past the end.
    let past = ws.edit_apply(P, hidden, &[cue("c", t(7, 2), Time::int(5), "Past the end")], None, None).unwrap().revision;
    let inspected = ws.timeline_inspect(P, Some(past), Some(Time::int(2)), Some(Time::int(4))).unwrap();
    assert_eq!(inspected.cues.iter().map(|c| (c.id.as_str(), c.first_frame, c.end_frame)).collect::<Vec<_>>(), [("b", 60, 90), ("c", 105, 150)]);
    assert!(inspected.warnings.iter().any(|w| w.contains("cue c runs past")), "{:?}", inspected.warnings);
}

#[test]
fn captions_export_writes_srt_and_vtt() {
    let root = Root::new("export");
    let mut ws = root.workspace();
    let head = made(&mut ws);
    assert_eq!(ws.captions_export(P, "none.srt", Some(head), false).unwrap_err().code, Code::InvalidRequest);
    // Cue b starts in the same millisecond cue a ends in: a's end is brought back to it.
    let ops = [cue("a", t(1, 3), t(2, 3), "One & <two>"), cue("b", t(2, 3), Time::int(3725), "Line --> one\nline two"), Op::SetCaptionStyle { cue: None, font: None, weight: Some(Some(700)), size: None, position: None, background: None, color: None, outline_color: None, outline_width: None, clear: vec![], reset: false, look: None, highlight: None }];
    let rev = ws.edit_apply(P, head, &ops, None, None).unwrap().revision;

    let srt = ws.captions_export(P, "out.srt", None, false).unwrap();
    assert_eq!((srt.revision, srt.format.as_str()), (rev, "srt"));
    let text = std::fs::read_to_string(&srt.path).unwrap();
    assert_eq!(text, "1\n00:00:00,333 --> 00:00:00,666\nOne & <two>\n\n2\n00:00:00,666 --> 01:02:05,000\nLine --> one\nline two\n\n");
    assert!(srt.report.dropped.iter().any(|n| n.note.contains("caption styles")), "{:?}", srt.report);

    let vtt = ws.captions_export(P, "out.vtt", None, false).unwrap();
    let text = std::fs::read_to_string(&vtt.path).unwrap();
    assert_eq!(text, "WEBVTT\n\n00:00:00.333 --> 00:00:00.666\nOne &amp; &lt;two>\n\n00:00:00.666 --> 01:02:05.000\nLine --&gt; one\nline two\n\n");

    // An existing file is kept unless overwrite, and then only a subtitle file.
    assert_eq!(ws.captions_export(P, "out.vtt", None, false).unwrap_err().code, Code::UnsafePath);
    ws.captions_export(P, "out.vtt", None, true).unwrap();
    std::fs::write(root.0.join("notes.srt"), "not subtitles").unwrap();
    assert_eq!(ws.captions_export(P, "notes.srt", None, true).unwrap_err().code, Code::UnsafePath);
    assert_eq!(ws.captions_export(P, "out.txt", None, false).unwrap_err().code, Code::InvalidRequest);

    // A cuts-only export says the cues are dropped.
    let otio = serde_json::to_value(ws.timeline_export(P, "cut.otio", None, false, false).unwrap()).unwrap();
    assert!(otio["report"]["dropped"].as_array().unwrap().iter().any(|n| n["item"] == "captions"), "{otio}");
}

#[test]
fn a_cue_draws_with_its_own_font_then_the_tracks_then_the_bundled_ones() {
    let root = Root::new("fonts");
    let mut ws = root.workspace();
    let head = made(&mut ws);
    let inter = ws.asset_import(P, "Inter-Bold.otf", AssetKind::Font).unwrap().hash;
    let arabic = ws.asset_import(P, "NotoSansArabic-Bold.ttf", AssetKind::Font).unwrap().hash;
    let imported = ws.project_status(P, None).unwrap().revision;
    let style = |cue: Option<&str>, font: Option<&str>, reset: bool| Op::SetCaptionStyle { cue: cue.map(Into::into), font: font.map(|f| Some(f.into())), weight: None, size: Some(Some(24.0)), position: None, background: None, color: None, outline_color: None, outline_width: None, clear: vec![], reset, look: None, highlight: None };
    let bare = frame(&mut ws, head, 10);

    // The Arabic drawn with the track's font.
    let made = ws.edit_apply(P, imported, &[cue("a", Time::ZERO, Time::int(1), "Hi"), style(None, Some(&arabic), false), Op::UpdateCue { id: "a".into(), start: None, end: None, text: Some("مرحبا".into()), words: None }], None, None).unwrap().revision;
    let track_font = frame(&mut ws, made, 10);
    assert_ne!(track_font, bare);
    // The cue's own font, tried first, has no Arabic: the track's draws it, the same pixels.
    let own = ws.edit_apply(P, made, &[style(Some("a"), Some(&inter), false)], None, None).unwrap().revision;
    assert_eq!(frame(&mut ws, own, 10), track_font);
    // The chain changed, so the comparison expects the cue's frames to change; none did.
    let compared = serde_json::to_value(ws.render_compare(P, made, own, None, None).unwrap()).unwrap();
    assert_eq!((&compared["affected_frames"], &compared["differing_frames"]), (&serde_json::json!([[0, 30]]), &serde_json::json!([])), "{compared}");
    // Without the track font nothing has the Arabic, so the edit is refused.
    let msg = refused(&mut ws, own, &[style(None, None, true)]);
    assert!(msg.contains("U+0645"), "{msg}");

    // Latin text with no font of its own: a new track font draws it anew, and
    // the comparison expects exactly those frames to change.
    let latin = ws.edit_apply(P, own, &[style(Some("a"), None, true), Op::UpdateCue { id: "a".into(), start: None, end: None, text: Some("Hello".into()), words: None }, style(None, Some(&inter), false)], None, None).unwrap().revision;
    let plain = ws.edit_apply(P, latin, &[style(None, None, true)], None, None).unwrap().revision;
    let compared = serde_json::to_value(ws.render_compare(P, latin, plain, None, None).unwrap()).unwrap();
    assert_eq!((&compared["affected_frames"], &compared["unexpected_frames"]), (&serde_json::json!([[0, 30]]), &serde_json::json!([])), "{compared}");
    assert_ne!(compared["differing_frames"], serde_json::json!([]), "Inter and DM Sans draw Hello differently: {compared}");

    // A cue's own font that has the glyphs draws them, before the bundled
    // fonts and before the track's.
    let (inter_frame, bundled_frame) = (frame(&mut ws, latin, 10), frame(&mut ws, plain, 10));
    let own_inter = ws.edit_apply(P, plain, &[style(Some("a"), Some(&inter), false)], None, None).unwrap().revision;
    assert_eq!(frame(&mut ws, own_inter, 10), inter_frame);
    assert_ne!(inter_frame, bundled_frame);
    let serif = ws.asset_import(P, "NotoSerif-Bold.ttf", AssetKind::Font).unwrap().hash;
    let at = ws.project_status(P, None).unwrap().revision;
    let under_serif = ws.edit_apply(P, at, &[style(None, Some(&serif), false)], None, None).unwrap().revision;
    assert_eq!(frame(&mut ws, under_serif, 10), inter_frame, "the cue's Inter, not the track's Noto Serif");
    let serif_only = ws.edit_apply(P, under_serif, &[style(Some("a"), None, true)], None, None).unwrap().revision;
    assert_ne!(frame(&mut ws, serif_only, 10), inter_frame, "Noto Serif draws Hello differently");
}

#[test]
fn cue_times_are_bounded_and_a_cue_at_the_limit_still_works() {
    let root = Root::new("bounds");
    let mut ws = root.workspace();
    let head = made(&mut ws);
    let far = Time::new(9_000_000_000_000_000_000, 1).unwrap();
    assert!(refused(&mut ws, head, &[cue("a", Time::ZERO, far, "Far")]).contains("at most 1000000 s"));
    assert!(refused(&mut ws, head, &[cue("a", Time::ZERO, t(1, 10_000_000), "Fine")]).contains("denominator"));
    let track = Captions { cues: vec![Cue { id: "a".into(), start: Time::ZERO, end: far, text: "Far".into(), heard: None, style: None, group: None, words: Vec::new() }], ..Default::default() };
    assert!(refused(&mut ws, head, &[Op::SetCaptions { captions: Some(track) }]).contains("at most 1000000 s"));

    // A cue that ends at the limit, and one near the start: renders, inspection and exports work.
    let rev = ws.edit_apply(P, head, &[cue("a", Time::ZERO, Time::int(1), "Near"), cue("b", Time::int(999_999), Time::int(1_000_000), "At the limit")], None, None).unwrap().revision;
    assert!(white(&frame(&mut ws, rev, 10), 0, H) > 50);
    let inspected = ws.timeline_inspect(P, Some(rev), None, None).unwrap();
    assert!(inspected.warnings.iter().any(|w| w.contains("cue b runs past")), "{:?}", inspected.warnings);
    let compared = serde_json::to_value(ws.render_compare(P, head, rev, None, None).unwrap()).unwrap();
    assert_eq!(compared["unexpected_frames"], serde_json::json!([]));
    let srt = ws.captions_export(P, "far.srt", Some(rev), false).unwrap();
    assert!(std::fs::read_to_string(&srt.path).unwrap().contains("277:46:39,000 --> 277:46:40,000"));
}

#[test]
fn greek_cyrillic_and_vietnamese_are_drawn_with_the_bundled_fallback() {
    let root = Root::new("scripts");
    let mut ws = root.workspace();
    let head = made(&mut ws);
    let bare = frame(&mut ws, head, 10);
    let small = Op::SetCaptionStyle { cue: None, font: None, weight: None, size: Some(Some(24.0)), position: None, background: None, color: None, outline_color: None, outline_width: None, clear: vec![], reset: false, look: None, highlight: None };
    // Letters DM Sans lacks, one script per cue, on frames 0, 30 and 60 onward.
    let ops = |g: &str, c: &str, v: &str| [cue("g", Time::ZERO, Time::int(1), g), cue("c", Time::int(1), Time::int(2), c), cue("v", Time::int(2), Time::int(3), v), small.clone()];
    let rev = ws.edit_apply(P, head, &ops("Ωμέγα", "Жёлтый", "ếệ"), None, None).unwrap().revision;
    // The same number of other letters of each script, on a branch from the same start. Missing
    // glyphs would all be the same box, so the two frames would be the same.
    ws.branch_create(P, "other", head).unwrap();
    let other = ws.edit_apply_on(P, "other", head, &ops("Ψψξζχ", "Пушкин", "ặỗ"), None, None).unwrap().revision;
    for (k, script) in [(10, "Greek"), (40, "Cyrillic"), (70, "Vietnamese")] {
        let shown = frame(&mut ws, rev, k);
        assert!(white(&shown, H / 2, H) > 30, "frame {k}: {}", white(&shown, H / 2, H));
        assert_ne!(shown, bare);
        assert_ne!(shown, frame(&mut ws, other, k), "{script}: different letters draw differently, so they are glyphs and not missing-glyph boxes");
    }
}

#[test]
fn a_null_style_field_clears_the_override_and_the_next_level_shows() {
    let root = Root::new("null");
    let mut ws = root.workspace();
    made(&mut ws);
    let inter = ws.asset_import(P, "Inter-Bold.otf", AssetKind::Font).unwrap().hash;
    let serif = ws.asset_import(P, "NotoSerif-Bold.ttf", AssetKind::Font).unwrap().hash;
    let at = ws.project_status(P, None).unwrap().revision;
    // Styles as an agent sends them, nulls included.
    let op = |v: serde_json::Value| -> Op { serde_json::from_value(v).unwrap() };
    let dm_sans = ws.edit_apply(P, at, &[cue("a", Time::ZERO, Time::int(1), "Hello"), op(serde_json::json!({ "op": "set_caption_style", "size": 24 }))], None, None).unwrap().revision;
    let bundled = frame(&mut ws, dm_sans, 10);

    // A track font, then font: null: DM Sans again, pixel for pixel.
    let track_inter = ws.edit_apply(P, dm_sans, &[op(serde_json::json!({ "op": "set_caption_style", "font": inter }))], None, None).unwrap().revision;
    let inter_frame = frame(&mut ws, track_inter, 10);
    assert_ne!(inter_frame, bundled);
    let cleared = ws.edit_apply(P, track_inter, &[op(serde_json::json!({ "op": "set_caption_style", "font": null }))], None, None).unwrap();
    assert_eq!(frame(&mut ws, cleared.revision, 10), bundled);
    // Stored as a clear list, not a null, so an older engine refuses it as newer.
    let stored = serde_json::to_value(&cleared.ops[0]).unwrap();
    assert_eq!(stored, serde_json::json!({ "op": "set_caption_style", "clear": ["font"] }), "{stored}");
    // Other fields go back to their defaults: size 72.
    let size = ws.edit_apply(P, cleared.revision, &[op(serde_json::json!({ "op": "set_caption_style", "size": null }))], None, None).unwrap().revision;
    assert_eq!(captions(&mut ws).unwrap().style.size, 72.0);

    // A cue's font: null inherits the track's font.
    let track = ws.edit_apply(P, size, &[op(serde_json::json!({ "op": "set_caption_style", "font": inter, "size": 24 }))], None, None).unwrap().revision;
    let track_frame = frame(&mut ws, track, 10);
    let own = ws.edit_apply(P, track, &[op(serde_json::json!({ "op": "set_caption_style", "cue": "a", "font": serif }))], None, None).unwrap().revision;
    assert_ne!(frame(&mut ws, own, 10), track_frame);
    let inherits = ws.edit_apply(P, own, &[op(serde_json::json!({ "op": "set_caption_style", "cue": "a", "font": null }))], None, None).unwrap().revision;
    assert_eq!(frame(&mut ws, inherits, 10), track_frame);
    assert_eq!(captions(&mut ws).unwrap().cues[0].style, None, "nothing of its own is left");

    // In set_captions, a cue style's null inherits the track's too. (A cue style
    // with nothing but nulls is no style, which set_captions refuses: leave it out.)
    let whole = op(serde_json::json!({ "op": "set_captions", "captions": { "cues": [{ "id": "a", "start": 0, "end": 1, "text": "Hello", "style": { "font": null, "position": "bottom" } }], "style": { "font": inter, "size": 24 } } }));
    let replaced = ws.edit_apply(P, inherits, &[whole], None, None).unwrap().revision;
    assert_eq!(frame(&mut ws, replaced, 10), track_frame);

    // A field both set and cleared, and an empty op, are refused.
    let both = op(serde_json::json!({ "op": "set_caption_style", "font": inter, "clear": ["font"] }));
    assert!(refused(&mut ws, replaced, &[both]).contains("both sets and clears font"));
    assert!(refused(&mut ws, replaced, &[op(serde_json::json!({ "op": "set_caption_style" }))]).contains("needs a style field"));
}

#[test]
fn the_box_is_rounded_and_padded_on_every_side() {
    let root = Root::new("box");
    let mut ws = root.workspace();
    let head = made(&mut ws);
    let style = |background: &str| -> Op { serde_json::from_value(serde_json::json!({ "op": "set_caption_style", "size": 40, "position": "middle", "background": background })).unwrap() };
    let boxed = ws.edit_apply(P, head, &[cue("a", Time::ZERO, Time::int(1), "Hello"), style("box")], None, None).unwrap().revision;
    let rgb = frame(&mut ws, boxed, 10);
    let bare = frame(&mut ws, head, 10);
    // Rows the box darkens: one line is 1.25 × 40 = 50 px, plus 10 px of padding above and below.
    let darkened: Vec<usize> = (0..H).filter(|y| (0..W).any(|x| rgb[(y * W + x) * 3 + 2] + 30 < bare[(y * W + x) * 3 + 2])).collect();
    let (y0, y1) = (*darkened.first().unwrap(), *darkened.last().unwrap() + 1);
    let expected = 50.0 + 2.0 * 10.0;
    assert!(((y1 - y0) as f64 - expected).abs() <= 2.0, "the box spans rows {y0}..{y1}, not {expected} px");
    // Rounded: the corner pixel itself is left as it was; one radius in, it is dark.
    let x0 = (0..W).find(|x| (y0..y1).any(|y| rgb[(y * W + x) * 3 + 2] + 30 < bare[(y * W + x) * 3 + 2])).unwrap();
    let corner = (y0 * W + x0) * 3 + 2;
    assert!(rgb[corner] + 10 > bare[corner], "the top-left corner is cut");
    let inside = ((y0 + 8) * W + x0 + 8) * 3 + 2;
    assert!(rgb[inside] + 30 < bare[inside], "inside the box is dark");
}

#[test]
fn a_batch_of_cue_edits_is_judged_by_its_result() {
    let root = Root::new("batch");
    let mut ws = root.workspace();
    let head = made(&mut ws);
    let two = ws.edit_apply(P, head, &[cue("a", Time::ZERO, Time::int(1), "First"), cue("b", Time::int(1), Time::int(2), "Second")], None, None).unwrap().revision;
    let was = ws.project_status(P, None).unwrap().state_hash;
    let to = |id: &str, start: Option<Time>, end: Option<Time>| Op::UpdateCue { id: id.into(), start, end, text: None, words: None };

    // One edit whose cues overlap at its end is refused whole, with both cues and all their times.
    let restyled = Op::SetCaptionStyle { cue: None, font: None, weight: None, size: Some(Some(24.0)), position: None, background: None, color: None, outline_color: None, outline_width: None, clear: vec![], reset: false, look: None, highlight: None };
    for ops in [vec![to("a", None, Some(t(3, 2)))], vec![to("a", None, Some(t(3, 2))), restyled]] {
        let said = refused(&mut ws, two, &ops);
        assert!(said.contains("cue \"a\" runs from 0 s to 3/2 s and cue \"b\" from 1 s to 2 s"), "{said}");
        assert!(said.contains("Nothing was committed"), "{said}");
    }
    let track = captions(&mut ws).unwrap();
    let over = Captions { cues: track.cues.iter().cloned().map(|q| Cue { end: q.end.plus(Time::int(1)).unwrap(), ..q }).collect(), ..track };
    assert!(refused(&mut ws, two, &[Op::SetCaptions { captions: Some(over.clone()) }]).contains("cannot overlap"));
    assert_eq!((ws.project_status(P, None).unwrap().state_hash, ws.project_status(P, None).unwrap().revision), (was.clone(), two));

    // The first longer and the second later, in the order in which they overlap on the way.
    let moved = ws.edit_apply(P, two, &[to("a", None, Some(t(3, 2))), to("b", Some(t(3, 2)), Some(Time::int(3)))], None, None).unwrap();
    let cues = |ws: &mut Workspace| captions(ws).unwrap().cues.into_iter().map(|q| (q.id, q.start, q.end)).collect::<Vec<_>>();
    assert_eq!(cues(&mut ws), [("a".into(), Time::ZERO, t(3, 2)), ("b".into(), t(3, 2), Time::int(3))]);
    // The two change places, through one lying wholly on the other. An op left out for changing nothing makes the state again on the way.
    let swapped = ws
        .edit_apply(P, moved.revision, &[to("a", Some(t(3, 2)), Some(Time::int(3))), to("a", None, Some(Time::int(3))), to("b", Some(Time::ZERO), Some(t(3, 2)))], None, None)
        .unwrap();
    assert!(swapped.notes.iter().any(|n| n.contains("ops[1] was left out")), "{:?}", swapped.notes);
    assert_eq!(cues(&mut ws), [("b".into(), Time::ZERO, t(3, 2)), ("a".into(), t(3, 2), Time::int(3))]);
    // A track given with cues over each other, put right by the next op.
    let given = ws.edit_apply(P, swapped.revision, &[Op::SetCaptions { captions: Some(over) }, to("b", Some(Time::int(2)), Some(Time::int(3)))], None, None).unwrap();
    assert_eq!(cues(&mut ws), [("a".into(), Time::ZERO, Time::int(2)), ("b".into(), Time::int(2), Time::int(3))]);

    // Undo and redo go through every step to the very states, also in a process that reads the file anew.
    let states = [was, moved.state_hash, swapped.state_hash, given.state_hash];
    let mut rev = given.revision;
    for want in states[..3].iter().rev() {
        let undone = ws.edit_undo(P, rev).unwrap();
        assert_eq!(undone.state_hash, *want);
        rev = undone.revision;
    }
    drop(ws);
    let mut ws = root.workspace();
    for want in &states[1..] {
        let redone = ws.edit_redo(P, rev).unwrap();
        assert_eq!(redone.state_hash, *want);
        rev = redone.revision;
    }
    assert_eq!(ws.project_replay(P).unwrap().state_hash, states[3]);
}

#[test]
fn several_overlaps_on_the_way_and_a_snapshot_after_them() {
    let root = Root::new("several");
    let mut ws = root.workspace();
    let head = made(&mut ws);
    let to = |id: &str, start: i64, end: i64| Op::UpdateCue { id: id.into(), start: Some(t(start, 2)), end: Some(t(end, 2)), text: None, words: None };
    let four = ["a", "b", "c", "d"].iter().zip(0..).map(|(id, i)| cue(id, t(i, 2), t(i + 1, 2), "Word")).collect::<Vec<_>>();
    let first = ws.edit_apply(P, head, &four, None, None).unwrap();
    // One over two others at the end is refused, by the pair that comes first.
    let said = refused(&mut ws, first.revision, &[to("a", 0, 3)]);
    assert!(said.contains("cue \"a\" runs from 0 s to 3/2 s and cue \"b\" from 1/2 s to 1 s"), "{said}");
    // On the way the first lies over all of them, then each over the next.
    let spread = ws.edit_apply(P, first.revision, &[to("a", 0, 8), to("b", 2, 8), to("c", 4, 8), to("d", 6, 8), to("a", 0, 2), to("b", 2, 4), to("c", 4, 6)], None, None).unwrap();
    let mut rev = spread.revision;
    // Enough edits for a snapshot between that batch and here.
    for i in 0..40 {
        rev = ws.edit_apply(P, rev, &[Op::UpdateCue { id: "a".into(), start: None, end: None, text: Some(format!("Take {i}")), words: None }], None, None).unwrap().revision;
    }
    let last = ws.project_status(P, None).unwrap().state_hash;
    drop(ws);
    let mut ws = root.workspace();
    // Back to before the batch, back past that, and to the batch itself.
    let before = ws.edit_restore(P, rev, first.revision, None).unwrap();
    assert_eq!(before.state_hash, first.state_hash);
    let undone = ws.edit_undo(P, before.revision).unwrap();
    assert_eq!(undone.state_hash, last);
    let there = ws.edit_restore(P, undone.revision, spread.revision, None).unwrap();
    assert_eq!(there.state_hash, spread.state_hash);
    assert_eq!(ws.project_replay(P).unwrap().state_hash, spread.state_hash);
}
