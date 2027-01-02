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
    Op::AddClip { id: Some(id.into()), media, stream: Stream::Audio, track: Some(track), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(12), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None }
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
    let move_it = Op::MoveClip { id: "voice".into(), start: Some(Time::int(3)), delta_frames: None, track: None, alone: false };
    let edits = [move_it, Op::SetClipGain { clip: "voice".into(), gain_db: -6.0 }, Op::SetMasterGain { gain_db: -2.0 }, Op::RemoveClip { id: "music".into(), alone: false }];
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

/// Files of our own and where they go: name, samples, track, start.
fn placed(name: &str, rate: u32, sounds: &[(&str, Vec<f32>, u32, Time)]) -> (Root, Workspace) {
    let root = Root::new(name);
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(rate)).unwrap();
    let ops: Vec<Op> = sounds
        .iter()
        .map(|(id, pcm, track, start)| {
            std::fs::write(root.0.join(format!("{id}.wav")), audio::wav(pcm, rate)).unwrap();
            let media = ws.media_import(P, &format!("{id}.wav")).unwrap().hash;
            let duration = Time::new(pcm.len() as i64 / 2, rate as i64).unwrap();
            Op::AddClip { id: Some((*id).into()), media, stream: Stream::Audio, track: Some(*track), start: *start, source_in: Time::ZERO, duration, gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None }
        })
        .collect();
    ws.edit_apply(P, 0, &ops, None, None).unwrap();
    (root, ws)
}

fn loud(target: f64) -> MixOptions {
    MixOptions { loudness_target: Some(target), limiter: true, ..MixOptions::default() }
}

#[test]
fn a_sample_that_is_no_number_is_refused_and_its_clip_named() {
    for (name, bad) in [("inf", f32::INFINITY), ("nan", f32::NAN), ("minus", f32::NEG_INFINITY)] {
        let mut broken = music();
        broken[48000 * 2 * 3 + 1] = bad;
        let (_root, mut ws) = placed(name, RATE, &[("voice", voice(), 0, Time::ZERO), ("broken", broken, 1, Time::int(2))]);
        for options in [loud(-30.0), MixOptions { limiter: false, ..loud(-30.0) }] {
            let e = ws.render_audio(P, "no.wav", &options).unwrap_err();
            assert!(e.message.contains("clip \"broken\" on audio track 1") && e.message.contains("at 5 s (3 s into the clip)"), "{e:?}");
            assert!(!_root.0.join("no.wav").exists());
        }
        assert!(ws.audio_measure(P, &MixOptions::default()).unwrap_err().message.contains("broken"));
        // Where it is not heard it is in no one's way.
        ws.audio_measure(P, &MixOptions { tracks: Some(vec![0]), ..MixOptions::default() }).unwrap();
        assert!(mix(&mut ws, MixOptions { tracks: Some(vec![0]), ..loud(-18.0) }).0.normalization.unwrap().limiter.unwrap().reached);
    }
}

#[test]
fn peaks_at_both_ends_and_two_sides_that_differ() {
    let mut pcm: Vec<f32> = voice().chunks_exact(2).zip(music().chunks_exact(2)).flat_map(|(v, m)| [v[0] * 0.5, m[0] * 2.0]).collect();
    let last = pcm.len() - 1;
    (pcm[0], pcm[last]) = (0.95, -0.9);
    let (_root, mut ws) = placed("ends-sides", RATE, &[("two", pcm.clone(), 0, Time::ZERO)]);
    let (made, out) = mix(&mut ws, loud(-14.0));
    let n = made.normalization.unwrap();
    let l = n.limiter.unwrap();
    assert!(l.reached, "{l:?}");
    assert!(audio::levels(&out, RATE).true_peak_dbtp.unwrap() <= -1.0 + 1e-9);
    // One level for both sides at every sample, so the picture between them stays.
    let of = |i: usize| (pcm[i].abs() > 1e-3).then(|| out[i] as f64 / pcm[i] as f64);
    assert!((0..pcm.len() / 2).filter_map(|i| Some((of(i * 2)?, of(i * 2 + 1)?))).all(|(a, b)| (a - b).abs() < 1e-4 * a));
    assert!(out[0].abs() < 0.9 && out[last].abs() < 0.9);
}

#[test]
fn a_film_of_four_tenths_of_a_second() {
    let mut pcm = voice()[24000 * 2..(24000 + 19200) * 2].to_vec();
    pcm[9000] = 0.95;
    let (_root, mut ws) = placed("short", RATE, &[("blip", pcm, 0, Time::ZERO)]);
    let film = ws.render_range_as(P, "short.mp4", false, &loud(-18.0)).unwrap();
    assert!(film.normalization.unwrap().limiter.unwrap().reached);
    assert!(film.warnings.iter().any(|w| w.contains("before it is encoded")), "{:?}", film.warnings);
    let exact = ws.render_range_as(P, "short.mkv", false, &loud(-18.0)).unwrap();
    assert!(!exact.warnings.iter().any(|w| w.contains("before it is encoded")));
}

/// Made-up hissing attacks, like an "s" or a clap, five a second. On CI, with FFmpeg 8.0.1, the film's true peak was 2.3,
/// 2.4 and 2.0 dB over the mix's for these seeds at 192 kbit/s with the encoder's noise substitution on. Without it and
/// at 256 kbit/s it is 0.8 dB over for the first and no higher for the others. Which seeds show it hangs on FFmpeg's version.
#[test]
fn a_film_has_no_click_that_is_not_in_its_mix() {
    let since = "mod(t,0.2137)";
    let hiss = format!("(1.6*val(0)+0.4*sin(2*PI*228*{since}))*(1-exp(-{since}/0.001))*exp(-{since}/0.035)");
    let rises: Vec<(u32, f64)> = [103, 105, 112]
        .into_iter()
        .map(|seed| {
            let noise = format!("anoisesrc=color=white:seed={seed}:amplitude=1:sample_rate={RATE}:duration=12,highpass=f=4300,highpass=f=4300,lowpass=f=9700,lowpass=f=9700");
            let source = format!("{noise},aeval='{hiss}|0.56*{hiss}',volume=1.1,alimiter=limit=0.7:level=false:attack=1:release=20,adelay=500:all=1");
            let pcm = decoded(&["-f", "lavfi", "-i", &source]);
            let (root, mut ws) = placed(&format!("hiss-{seed}"), RATE, &[("hiss", pcm.clone(), 0, Time::ZERO)]);
            ws.render_range_as(P, "hiss.mp4", false, &MixOptions::default()).unwrap();
            let film = decoded(&["-i", root.0.join("hiss.mp4").to_str().unwrap()]);
            let peak = |pcm: &[f32]| audio::levels(pcm, RATE).true_peak_dbtp.unwrap();
            (seed, peak(&film) - peak(&pcm))
        })
        .collect();
    // AAC always moves a peak a little.
    assert!(rises.iter().all(|(_, rise)| *rise < 1.5), "the film's peak over its mix's, in dB, by seed: {rises:.1?}");
}

/// The sound of an input of FFmpeg's, in stereo.
fn decoded(input: &[&str]) -> Vec<f32> {
    let made = std::process::Command::new("ffmpeg").args(["-v", "error", "-nostdin"]).args(input).args(["-vn", "-ac", "2", "-f", "f32le", "-"]).output().unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    made.stdout.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

#[test]
fn what_is_missing_is_said() {
    let root = Root::new("missing");
    let mut ws = project(&root);
    let said = mix(&mut ws, MixOptions { limiter: false, ..loud(-14.0) }).0.normalization.unwrap();
    let missing = -14.0 - said.result.integrated_lufs.unwrap();
    assert!(said.note.as_ref().unwrap().contains(&format!("{} LU are missing", (missing * 100.0).round() / 100.0)), "{:?}", said.note);
    let l = mix(&mut ws, loud(-6.0)).0.normalization.unwrap();
    assert!(l.note.is_none() && l.limiter.unwrap().note.unwrap().contains(" LU are missing"));
}

#[test]
fn long_lists_are_cut_and_counted() {
    // Twelve pauses of a second between twenty-six beeps, each louder than the one before.
    let beep = |n: usize| sound(1, move |t| 0.02 * (n + 1) as f64 * (2.0 * std::f64::consts::PI * 440.0 * t).sin());
    let ids: Vec<String> = (0..26).map(|n| format!("beep-{n}")).collect();
    let at = |n: i64| Time::int(if n < 13 { 2 * n } else { 12 + n });
    let sounds: Vec<(&str, Vec<f32>, u32, Time)> = ids.iter().enumerate().map(|(n, id)| (id.as_str(), beep(n), 0, at(n as i64))).collect();
    let (_root, mut ws) = placed("lists", RATE, &sounds);
    let m = ws.audio_measure(P, &MixOptions::default()).unwrap();
    assert_eq!((m.clips.len(), m.more_clips, m.quiet.len(), m.more_quiet), (20, 6, 10, 2), "{:?}", m.quiet);
    assert_eq!(m.clips[0].clip, "beep-25");
    assert!(m.quiet.windows(2).all(|w| w[0][1] < w[1][0]));
}

/// Long enough to be kept in a file and mixed in several blocks: finished
/// and measured as it is written, a part of it is that part, and no file is left.
#[test]
fn a_long_programme_goes_through_a_file() {
    let rate = 8000;
    let pi = std::f64::consts::PI;
    let long: Vec<f32> = (0..10 * 60 * rate as usize)
        .flat_map(|n| {
            let t = n as f64 / rate as f64;
            let pop = if n % (100 * rate as usize) == 4000 { 0.8 } else { 0.0 };
            [(0.05 * (2.0 * pi * 300.0 * t).sin() * (0.6 + 0.4 * (2.0 * pi * 0.3 * t).sin()) + pop) as f32; 2]
        })
        .collect();
    let (root, mut ws) = placed("long", rate, &[("long", long, 0, Time::ZERO)]);
    let (made, out) = mix(&mut ws, loud(-20.0));
    let n = made.normalization.clone().unwrap();
    assert!(n.limiter.as_ref().unwrap().reached, "{n:?}");
    let now = audio::levels(&out, rate);
    assert_eq!(now.integrated_lufs, n.result.integrated_lufs);
    assert!(now.true_peak_dbtp.unwrap() <= -1.0 + 1e-9);
    let (part, some) = mix(&mut ws, MixOptions { start: Some(Time::int(500)), end: Some(Time::int(510)), ..loud(-20.0) });
    assert_eq!(bits(&some), bits(&out[part.first_sample as usize * 2..part.end_sample as usize * 2]));
    assert_eq!(ws.audio_measure(P, &MixOptions::default()).unwrap().levels, n.measured);
    assert!(std::fs::read_dir(&root.0).unwrap().all(|f| !f.unwrap().file_name().to_string_lossy().ends_with(".tmp")));
}
