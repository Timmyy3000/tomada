//! The speech meter must hear the same track processing as the actual mix.
//! Synthetic stereo sources, imported through FFmpeg.
use serde_json::{json, Value};
use std::path::PathBuf;
use tomada::{audio, MixOptions, Op, SpeechStatus, Time, Workspace};

const P: &str = "mix.toma";
const RATE: u32 = 16000;
struct Root(PathBuf);
impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn setup(name: &str, seconds: u32, levels: impl Fn(f64) -> [f32; 2]) -> (Root, Workspace) {
    let dir = std::env::temp_dir().join(format!("tomada-speech-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let root = Root(dir.canonicalize().unwrap());
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(RATE)).unwrap();
    let mut ops = vec![];
    for (track, id) in ["talk", "bed"].iter().enumerate() {
        let samples: Vec<_> = (0..seconds * RATE)
            .flat_map(|i| {
                let t = i as f64 / RATE as f64;
                let sample = (t * 400. * std::f64::consts::TAU).sin() as f32 * levels(t)[track];
                // Both tracks are audible despite their mono sum being zero.
                [sample, -sample]
            })
            .collect();
        let file = format!("{id}.wav");
        std::fs::write(root.0.join(&file), audio::wav(&samples, RATE)).unwrap();
        let media = ws.media_import(P, &file).unwrap().hash;
        ops.push(json!({"op":"add_clip","id":id,"media":media,"stream":"audio","track":track,"start":0,"source_in":0,"duration":seconds}));
    }
    edit(&mut ws, 0, ops);
    (root, ws)
}

fn edit(ws: &mut Workspace, rev: i64, ops: Vec<Value>) {
    let ops: Vec<Op> = ops.into_iter().map(|op| serde_json::from_value(op).unwrap()).collect();
    ws.edit_apply(P, rev, &ops, None, None).unwrap();
}
fn label(ws: &mut Workspace) {
    edit(
        ws,
        1,
        vec![
            json!({"op":"set_track","track":0,"role":"voiceover"}),
            json!({"op":"set_track","track":1,"role":"music"}),
        ],
    );
}

#[test]
fn mcp_reports_the_range_and_rechecks_after_ducking() {
    let (_root, mut ws) = setup("mcp", 5, |t| [0.1, if (2.0..4.0).contains(&t) { 0.2 } else { 0.02 }]);
    let missing = ws.audio_measure_speech(P, &MixOptions::default()).unwrap().speech.unwrap();
    assert_eq!(missing.status, SpeechStatus::Unknown);
    assert!(missing.note.contains("0, 1"));
    label(&mut ws);
    let measure = |ws: &mut Workspace, args: Value| {
        let response = tomada::mcp::handle(
            ws,
            &json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"audio_measure","arguments":args}}),
        )
        .unwrap();
        assert_eq!(response["result"]["isError"], false, "{response}");
        response["result"]["structuredContent"].clone()
    };
    let plain = measure(&mut ws, json!({"project":P}));
    let mut checked = measure(&mut ws, json!({"project":P,"speech":true}));
    let s = checked.as_object_mut().unwrap().remove("speech").unwrap();
    assert_eq!(plain, checked);
    assert_eq!(s["status"], "review");
    assert_eq!(s["minimum_margin_lu"], -6.02);
    assert_eq!(s["passages"].as_array().unwrap().len(), 1);
    let at = &s["passages"][0];
    assert_eq!(at["active_voice"], json!(["talk"]));
    assert_eq!(at["active_background"], json!(["bed"]));
    assert_eq!(at["start"], "19/10");
    assert_eq!(at["end"], "41/10");
    let range = measure(&mut ws, json!({"project":P,"speech":true,"start":"5/2","end":3,"master_gain_db":-3}));
    assert_eq!(range["speech"]["passages"][0]["start"], "5/2");
    assert_eq!(range["speech"]["minimum_margin_lu"], -6.02);
    edit(&mut ws, 2, vec![json!({"op":"set_duck","track":1,"by":["voiceover"],"depth_db":-12})]);
    let fixed = measure(&mut ws, json!({"project":P,"speech":true}));
    assert_eq!(fixed["speech"]["status"], "measured");
    assert_eq!(fixed["speech"]["minimum_margin_lu"], 5.98);
    assert_eq!(measure(&mut ws, json!({"project":P,"speech":true,"revision":2}))["speech"], s);
}

#[test]
fn no_verdict_for_muted_missing_or_too_short() {
    let (_root, mut ws) = setup("unknown", 2, |_| [0.12, 0.2]);
    label(&mut ws);
    let check = |ws: &mut Workspace, options: MixOptions| {
        let report = ws.audio_measure_speech(P, &options).unwrap().speech.unwrap();
        assert_eq!(report.status, SpeechStatus::Unknown);
        assert_eq!(report.compared, 0);
        assert!(report.passages.is_empty());
        report
    };
    let single = check(
        &mut ws,
        MixOptions {
            tracks: Some(vec![0]),
            ..Default::default()
        },
    );
    assert_eq!(single.selected_tracks, Some(vec![0]));
    check(
        &mut ws,
        MixOptions {
            end: Time::new(1, 4),
            ..Default::default()
        },
    );
    edit(&mut ws, 2, vec![json!({"op":"set_track","track":0,"gain_db":-120})]);
    let low = check(&mut ws, MixOptions::default());
    assert_eq!(low.low_voice_windows, low.windows);
    edit(&mut ws, 3, vec![json!({"op":"set_track","track":0,"muted":true})]);
    check(&mut ws, MixOptions::default());
}

#[test]
fn sparse_voice_spans_mixer_blocks_and_excludes_room_tone() {
    // The block boundary is at 65.536 seconds at this rate.
    let (_root, mut ws) = setup("long", 68, |t| [if (65.0..66.0).contains(&t) { 0.1 } else { 0.0002 }, 0.04]);
    label(&mut ws);
    edit(&mut ws, 2, vec![json!({"op":"set_gain","clip":"talk","start":65,"end":66,"gain_db":-20})]);
    let s = ws.audio_measure_speech(P, &MixOptions::default()).unwrap().speech.unwrap();
    assert_eq!(s.passages.len(), 1, "{s:?}");
    let p = &s.passages[0];
    assert!(
        p.start >= Time::int(64) && p.start < Time::int(65) && p.end > Time::int(66) && p.end < Time::int(67),
        "{p:?}"
    );
    assert!((p.margin_lu + 12.04).abs() < 0.1);
    let quiet = ws
        .audio_measure_speech(
            P,
            &MixOptions {
                end: Some(Time::int(2)),
                ..Default::default()
            },
        )
        .unwrap()
        .speech
        .unwrap();
    assert_eq!(quiet.status, SpeechStatus::Unknown);
}

#[test]
fn one_clap_does_not_hide_quiet_speech_and_boosted_sources_count() {
    let (_root, mut ws) = setup("clap", 4, |t| {
        [
            if t < 0.1 {
                0.95
            } else if t < 2.0 {
                0.025
            } else {
                0.002
            },
            0.05,
        ]
    });
    label(&mut ws);
    let s = ws.audio_measure_speech(P, &MixOptions::default()).unwrap().speech.unwrap();
    assert_eq!(s.status, SpeechStatus::Review);
    assert!(s.passages[0].end >= Time::int(2));
    let part = MixOptions {
        start: Some(Time::int(2)),
        ..Default::default()
    };
    assert_eq!(ws.audio_measure_speech(P, &part).unwrap().speech.unwrap().status, SpeechStatus::Unknown);
    edit(&mut ws, 2, vec![json!({"op":"set_track","track":0,"gain_db":20})]);
    let boosted = ws.audio_measure_speech(P, &part).unwrap().speech.unwrap();
    assert_eq!(boosted.status, SpeechStatus::Review);
    assert!((boosted.minimum_margin_lu.unwrap() + 7.96).abs() < 0.02);
}
