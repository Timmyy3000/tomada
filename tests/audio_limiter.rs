//! Finishing a mix: a loudness target that a few loud moments stand in the
//! way of, through the SDK and through MCP. The sounds are made here.
//! Needs ffmpeg, to read them and to write a film.

use std::path::PathBuf;

use serde_json::{json, Value};
use tomada::{audio, MixOptions, Op, Stream, Time, Workspace};

const P: &str = "finish.toma";
const RATE: u32 = 48000;

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-limiter-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("voice.wav"), audio::wav(&voice(), RATE)).unwrap();
        std::fs::write(dir.join("music.wav"), audio::wav(&music(), RATE)).unwrap();
        Root(dir.canonicalize().unwrap())
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn sound(seconds: usize, at: impl Fn(f64) -> f64) -> Vec<f32> {
    (0..seconds * RATE as usize).flat_map(|n| [at(n as f64 / RATE as f64) as f32; 2]).collect()
}

/// Syllables, with three short pops far over them: at 2, 5.5 and 9 s.
fn voice() -> Vec<f32> {
    let pi = std::f64::consts::PI;
    sound(12, |t| {
        let word = (0.5 - 0.5 * (2.0 * pi * 3.0 * t).cos()) * if t % 4.0 < 3.2 { 1.0 } else { 0.0 };
        let tone = (2.0 * pi * 140.0 * t).sin() + 0.6 * (2.0 * pi * 280.0 * t + 0.4).sin() + 0.4 * (2.0 * pi * 1130.0 * t).sin();
        let pops = [(2.0, 1.1), (5.5, 0.6), (9.0, 0.8)].map(|(at, high)| if (0.0..0.008).contains(&(t - at)) { high * (pi * (t - at) / 0.008).sin() * (2.0 * pi * 900.0 * t).sin() } else { 0.0 });
        0.09 * word * tone + pops.iter().sum::<f64>()
    })
}

fn music() -> Vec<f32> {
    let pi = std::f64::consts::PI;
    sound(12, |t| 0.03 * ((2.0 * pi * 220.3 * t).sin() + (2.0 * pi * 277.9 * t).sin()))
}

fn place(id: &str, media: String, track: u32) -> Op {
    Op::AddClip { id: Some(id.into()), media, stream: Stream::Audio, track, start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(12), gains: vec![], resampler: None, framing: None, still: false }
}

fn project(root: &Root) -> Workspace {
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(RATE)).unwrap();
    let (voice, music) = (ws.media_import(P, "voice.wav").unwrap().hash, ws.media_import(P, "music.wav").unwrap().hash);
    ws.edit_apply(P, 0, &[place("voice", voice, 0), place("music", music, 1)], None, None).unwrap();
    ws
}

fn mix(ws: &mut Workspace, options: MixOptions) -> (tomada::AudioRender, Vec<f32>) {
    let made = ws.render_audio(P, "out.wav", &MixOptions { overwrite: true, ..options }).unwrap();
    let pcm = std::fs::read(&made.path).unwrap()[audio::WAV_HEADER..].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    (made, pcm)
}

fn bits(pcm: &[f32]) -> Vec<u32> {
    pcm.iter().map(|v| v.to_bits()).collect()
}

#[test]
fn a_mix_with_pops_reaches_its_loudness_only_with_the_limiter() {
    let root = Root::new("sdk");
    let mut ws = project(&root);
    let (_, plain) = mix(&mut ws, MixOptions::default());

    // Without it the ceiling sets one level for all of it, as it always has.
    let target = MixOptions { loudness_target: Some(-14.0), ..MixOptions::default() };
    let (made, level) = mix(&mut ws, target.clone());
    let n = made.normalization.unwrap();
    assert!(n.limited_by_ceiling && n.limiter.is_none());
    assert!(n.result.integrated_lufs.unwrap() < -18.0, "{n:?}");
    let factor = audio::amplitude(n.gain_db);
    assert_eq!(bits(&level), plain.iter().map(|v| audio::scaled(*v, factor).to_bits()).collect::<Vec<_>>());

    // With it only the pops are taken down.
    let limited = MixOptions { limiter: true, ..target };
    let (made, pcm) = mix(&mut ws, limited.clone());
    let n = made.normalization.unwrap();
    let l = n.limiter.unwrap();
    assert!(l.reached && l.note.is_none() && !n.limited_by_ceiling, "{l:?}");
    let heard = audio::levels(&pcm, RATE);
    assert!((heard.integrated_lufs.unwrap() + 14.0).abs() <= 0.1, "{heard:?}");
    assert!(heard.true_peak_dbtp.unwrap() <= -1.0 + 1e-9, "{heard:?}");
    let at: Vec<f64> = l.places.iter().take(3).map(|p| p.at.as_f64()).collect();
    assert!(at.iter().zip([2.0, 9.0, 5.5]).all(|(a, b)| (0.0..0.01).contains(&(a - b))), "{:?}", l.places);
    assert_eq!(l.max_reduction_db, l.places[0].reduction_db);
    // A second after a pop it is the mix at one level, to the bit.
    let factor = audio::amplitude(n.gain_db);
    let calm = 7 * RATE as usize * 2..7 * RATE as usize * 2 + 9600;
    assert!(pcm[calm.clone()].iter().zip(&plain[calm]).all(|(a, b)| (*a as f64 - *b as f64 * factor).abs() < 1e-7));

    // Any range is the same samples as that range of the whole.
    let (part, some) = mix(&mut ws, MixOptions { start: Time::new(197, 100), end: Time::new(1201, 600), ..limited.clone() });
    assert_eq!(bits(&some), bits(&pcm[part.first_sample as usize * 2..part.end_sample as usize * 2]));

    // And a film has the same sound, whole or in part.
    let film = ws.render_range_as(P, "film.mkv", false, &MixOptions { start: Some(Time::int(5)), end: Some(Time::int(6)), ..limited.clone() }).unwrap();
    let (same, _) = mix(&mut ws, MixOptions { start: Some(Time::int(5)), end: Some(Time::int(6)), ..limited });
    assert_eq!(film.audio_sha256, same.audio_sha256);
    assert_eq!(film.normalization, same.normalization);
    let without = ws.render_range(P, "film.mkv", None, Some(Time::int(5)), Some(Time::int(6)), true, false).unwrap();
    assert!(without.normalization.is_none());
    let (fixed, _) = mix(&mut ws, MixOptions { start: Some(Time::int(5)), end: Some(Time::int(6)), ..MixOptions::default() });
    assert_eq!(without.audio_sha256, fixed.audio_sha256);
}

#[test]
fn it_is_off_where_nothing_is_over_and_says_when_it_is_too_much() {
    let root = Root::new("ends");
    let mut ws = project(&root);
    // Quiet enough for level alone: the same samples with it as without.
    let quiet = MixOptions { loudness_target: Some(-30.0), ..MixOptions::default() };
    let (made, with) = mix(&mut ws, MixOptions { limiter: true, ..quiet.clone() });
    let l = made.normalization.unwrap().limiter.unwrap();
    assert!(l.reached && l.places.is_empty() && l.max_reduction_db == 0.0);
    assert_eq!(bits(&with), bits(&mix(&mut ws, quiet).1));

    let loud = MixOptions { loudness_target: Some(-6.0), limiter: true, ..MixOptions::default() };
    let (made, pcm) = mix(&mut ws, loud);
    let n = made.normalization.unwrap();
    let l = n.limiter.unwrap();
    assert!(!l.reached && n.limited_by_ceiling);
    assert!(l.note.as_ref().unwrap().starts_with("-6 LUFS is not reached"), "{l:?}");
    assert!(audio::levels(&pcm, RATE).true_peak_dbtp.unwrap() <= -1.0 + 1e-9);
}

#[test]
fn an_agent_asks_for_it_over_mcp() {
    let root = Root::new("mcp");
    let mut ws = project(&root);
    let mut call = |tool: &str, args: Value| tomada::mcp::handle(&mut ws, &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": args } })).unwrap()["result"].clone();
    let made = call("render_range", json!({ "project": P, "output": "film.mp4", "loudness_target": -14, "limiter": true }));
    let said = &made["structuredContent"]["normalization"];
    assert_eq!(said["limiter"]["reached"], true, "{made}");
    assert_eq!(said["limiter"]["places"][0]["at"].as_str().map(|s| s.starts_with('2') || s.contains('/')), Some(true));
    let alone = call("render_audio", json!({ "project": P, "output": "a.wav", "limiter": true }));
    assert!(alone["content"][0]["text"].as_str().unwrap().contains("limiter needs loudness_target"), "{alone}");
}

/// The two pops and the hum under them, as an agent would look for what is in the way.
#[test]
fn a_measurement_says_when_and_who() {
    let root = Root::new("who");
    let mut ws = project(&root);
    let all = ws.audio_measure(P, &MixOptions::default()).unwrap();
    let first = &all.peaks[0];
    assert!((first.at.as_f64() - 2.004).abs() < 0.003, "{:?}", all.peaks);
    assert!((first.true_peak_dbtp - all.levels.true_peak_dbtp.unwrap()).abs() < 0.006);
    // The hum is more than 20 dB under the pop.
    assert_eq!(first.clips.iter().map(|c| c.clip.as_str()).collect::<Vec<_>>(), ["voice"]);
    assert!(all.peaks.windows(2).all(|w| w[0].true_peak_dbtp >= w[1].true_peak_dbtp));
    assert!(all.quiet.is_empty() && all.more_quiet == 0);
    assert_eq!(all.clips.iter().map(|c| c.clip.as_str()).collect::<Vec<_>>(), ["voice", "music"]);
    assert_eq!((all.clips[0].at, all.clips[0].offset), (first.at, first.at));

    // Moved, quieter and cut: the time is the timeline's, the offset the clip's, the level as heard.
    let move_it = Op::MoveClip { id: "voice".into(), start: Some(Time::int(3)), delta_frames: None, track: None };
    let edits = [move_it, Op::SetClipGain { clip: "voice".into(), gain_db: -6.0 }, Op::SetMasterGain { gain_db: -2.0 }, Op::RemoveClip { id: "music".into() }];
    ws.edit_apply(P, 1, &edits, None, None).unwrap();
    let part = ws.audio_measure(P, &MixOptions { start: Some(Time::int(1)), end: Some(Time::int(7)), ..MixOptions::default() }).unwrap();
    let voice = &part.clips[0];
    assert_eq!((voice.at, voice.offset), (first.at.plus(Time::int(3)).unwrap(), first.at));
    assert!((voice.peak_dbfs - (all.clips[0].peak_dbfs - 8.0)).abs() < 0.02, "{voice:?}");
    assert_eq!((part.quiet[0][0], part.quiet[0][1].as_f64() > 3.0), (Time::int(1), true), "{:?}", part.quiet);

    // The limiter names the clip in each place it took down.
    let made = mix(&mut ws, MixOptions { loudness_target: Some(-14.0), limiter: true, ..MixOptions::default() }).0;
    let places = made.normalization.unwrap().limiter.unwrap().places;
    assert!(!places.is_empty() && places.iter().all(|p| p.clips[0].clip == "voice"));
}
