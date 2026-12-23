//! Sources at other sample rates: each is resampled to the timeline's rate
//! where it is decoded, lands on the timeline's samples like any clip, and
//! is the same bits however it is asked for.
//!
//! The expected mix is made here from the sources as FFmpeg decodes them at
//! their own rates, put through the engine's resampler by hand. How good the
//! resampler is, and that its bits are pinned, is checked beside it in
//! `src/resample.rs`; this file also holds one tone against its formula.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Value};
use tomada::resample::{self, Resampler};
use tomada::{audio, CacheConfig, Clip, Code, MixOptions, Op, RenderMode, Stream, Time, Workspace};

const P: &str = "rates.toma";
const SECONDS: i64 = 3;

/// Name, rate, channels, FFmpeg source and how it is stored.
const SOURCES: [(&str, u32, u32, &str, &[&str]); 7] = [
    ("cd.wav", 44_100, 2, "aevalsrc=0.25*sin(2*PI*997*t)|0.2*sin(2*PI*(1499+40*sin(2*PI*0.7*t))*t):s=44100:d=3", &["-c:a", "pcm_f32le"]),
    ("high.flac", 96_000, 1, "aevalsrc=0.2*sin(2*PI*(300+3000*t)*t):s=96000:d=3", &["-c:a", "flac", "-sample_fmt", "s16", "-ac", "1"]),
    ("phone.wav", 8_000, 1, "aevalsrc=0.2*sin(2*PI*(200+90*sin(2*PI*1.1*t))*t):s=8000:d=3", &["-c:a", "pcm_s16le", "-ac", "1"]),
    ("master.wav", 192_000, 2, "anoisesrc=color=pink:seed=11:amplitude=0.1:sample_rate=192000:duration=3", &["-c:a", "pcm_s24le", "-ac", "2"]),
    ("odd.wav", 22_050, 2, "aevalsrc=0.15*sin(2*PI*441*t)|0.15*sin(2*PI*663*t):s=22050:d=3", &["-c:a", "pcm_f32le"]),
    ("native.wav", 48_000, 2, "aevalsrc=0.2*sin(2*PI*(170+35*sin(2*PI*0.9*t))*t)|0.1*sin(2*PI*331*t):s=48000:d=3", &["-c:a", "pcm_f32le"]),
    ("native44.wav", 44_100, 1, "aevalsrc=0.2*sin(2*PI*523*t):s=44100:d=3", &["-c:a", "pcm_f32le", "-ac", "1"]),
];

fn t(n: i64, d: i64) -> Time {
    Time::new(n, d).unwrap()
}

/// The clips: id, source, track, start, source in-point, duration. Starts
/// and in-points fall between samples of both rates.
fn clips() -> Vec<(&'static str, usize, u32, Time, Time, Time)> {
    vec![
        ("cd", 0, 0, Time::ZERO, Time::ZERO, Time::int(SECONDS)),
        ("high", 1, 1, t(1, 7), t(2, 3), t(2, 1)),
        ("phone", 2, 2, t(10, 9), Time::ZERO, t(17, 10)),
        ("master", 3, 3, t(1, 3), t(1, 11), t(5, 2)),
        ("odd", 4, 4, Time::ZERO, t(1, 2), t(5, 2)),
        ("native", 5, 5, t(1, 13), t(1, 17), t(5, 2)),
    ]
}

fn ceil(time: Time, rate: i64) -> i64 {
    let (n, d) = (time.num() as i128 * rate as i128, time.den() as i128);
    (n.div_euclid(d) + (n.rem_euclid(d) != 0) as i128) as i64
}

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-rates-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (file, _, _, source, codec) in SOURCES {
            make(&dir.join(file), source, codec);
        }
        Root(dir.canonicalize().unwrap())
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn make(file: &Path, source: &str, codec: &[&str]) {
    let status = Command::new("ffmpeg")
        .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", source])
        .args(codec)
        .args(["-map_metadata", "-1", "-fflags", "+bitexact", "-flags:a", "+bitexact"])
        .arg(file)
        .status()
        .expect("run ffmpeg");
    assert!(status.success(), "ffmpeg failed writing {}", file.display());
}

/// A source as FFmpeg decodes it at its own rate: interleaved stereo
/// floats, a mono source copied to both sides.
fn decode(file: &Path, channels: u32) -> Vec<f32> {
    let out = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-i"]).arg(file).args(["-map", "0:a:0", "-f", "f32le", "-"]).output().expect("run ffmpeg");
    assert!(out.status.success());
    let flat = out.stdout.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if channels == 1 {
        flat.flat_map(|v| [v, v]).collect()
    } else {
        flat.collect()
    }
}

fn samples(file: &str) -> Vec<f32> {
    let bytes = std::fs::read(file).unwrap();
    bytes[audio::WAV_HEADER..].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

fn same(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

/// The mix at `rate` from the decoded sources alone: every source at another
/// rate resampled whole, then each clip copied to its samples and summed in
/// clip order. `only` keeps one track.
fn expected(root: &Path, rate: u32, only: Option<u32>) -> Vec<f32> {
    let total = (SECONDS * rate as i64) as usize;
    let (mut out, mut written) = (vec![0f32; total * 2], vec![false; total]);
    for (_, source, track, start, source_in, duration) in clips() {
        if only.is_some_and(|t| t != track) {
            continue;
        }
        let (file, source_rate, channels, ..) = SOURCES[source];
        let mut pcm = decode(&root.join(file), channels);
        if source_rate != rate {
            pcm = Resampler::new(source_rate, rate).run(&pcm, 0, 0, SECONDS * rate as i64);
        }
        let (first, end) = (ceil(start, rate as i64), ceil(start.plus(duration).unwrap(), rate as i64));
        let shift = source_in.minus(start).unwrap();
        let offset = (shift.num() as i128 * rate as i128).div_euclid(shift.den() as i128) as i64;
        for n in first..end {
            let at = (n + offset) as usize * 2;
            let frame = [pcm.get(at).copied().unwrap_or(0.0), pcm.get(at + 1).copied().unwrap_or(0.0)];
            let o = n as usize;
            if written[o] {
                out[o * 2] += frame[0];
                out[o * 2 + 1] += frame[1];
            } else {
                (out[o * 2], out[o * 2 + 1], written[o]) = (frame[0], frame[1], true);
            }
        }
    }
    out
}

fn add(id: &str, media: &str, track: u32, start: Time, source_in: Time, duration: Time) -> Op {
    Op::AddClip { id: Some(id.into()), media: media.into(), stream: Stream::Audio, track: Some(track), start, source_in, duration, gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None }
}

fn build(ws: &mut Workspace, rate: u32) -> Vec<String> {
    ws.project_create_timeline(P, 320, 180, Time::int(30), Some(rate)).unwrap();
    let hashes: Vec<String> = SOURCES.iter().map(|(file, ..)| ws.media_import(P, file).unwrap().hash).collect();
    let ops: Vec<Op> = clips().into_iter().map(|(id, source, track, start, source_in, duration)| add(id, &hashes[source], track, start, source_in, duration)).collect();
    ws.edit_apply(P, 0, &ops, None, Some("six rates")).unwrap();
    hashes
}

fn clip(ws: &mut Workspace, id: &str) -> Clip {
    ws.project_status(P, None).unwrap().state.timeline.unwrap().clips.into_iter().find(|c| c.id == id).unwrap()
}

fn render(ws: &mut Workspace, options: MixOptions) -> (tomada::AudioRender, Vec<f32>) {
    let made = ws.render_audio(P, "mix.wav", &MixOptions { overwrite: true, ..options }).unwrap();
    let pcm = samples(&made.path);
    (made, pcm)
}

#[test]
fn every_rate_lands_on_the_timeline_and_is_the_same_bits_every_way() {
    let root = Root::new("mix");
    let cache = CacheConfig { dir: Some(root.path().join("cache")), ..CacheConfig::default() };
    let mut ws = Workspace::with_cache(root.path(), cache.clone()).unwrap();
    build(&mut ws, 48_000);
    let want = expected(root.path(), 48_000, None);

    // Decoded fresh, read back from the cache, and with no cache at all.
    let (first, pcm) = render(&mut ws, MixOptions::default());
    assert_eq!((first.audio_rate, first.end_sample), (48_000, SECONDS * 48_000));
    assert!(same(&pcm, &want), "the mix is each source resampled and copied to its samples");
    assert_eq!((first.sources.reused, first.sources.decoded), (0, 6));
    let (again, pcm) = render(&mut ws, MixOptions::default());
    assert!(same(&pcm, &want));
    assert_eq!((again.sources.mode, again.sources.reused, again.sources.decoded), (RenderMode::Incremental, 6, 0), "resampled sound is kept like any decoded sound");
    assert_eq!(again.audio_sha256, first.audio_sha256);
    let (clean, pcm) = render(&mut ws, MixOptions { clean: true, ..MixOptions::default() });
    assert!(same(&pcm, &want) && clean.audio_sha256 == first.audio_sha256);
    let mut other = Workspace::with_cache(root.path(), cache).unwrap();
    assert_eq!(render(&mut other, MixOptions::default()).0.sources.decoded, 0, "another process finds the resampled sound in the cache");
    let mut bare = Workspace::without_cache(root.path()).unwrap();
    assert!(same(&render(&mut bare, MixOptions::default()).1, &want));

    // A range is the same samples of the whole, from a cold cache too.
    let (from, to) = (t(7, 5), t(11, 6));
    let (a, b) = (ceil(from, 48_000) as usize * 2, ceil(to, 48_000) as usize * 2);
    assert!(same(&render(&mut bare, MixOptions { start: Some(from), end: Some(to), ..MixOptions::default() }).1, &want[a..b]));
    assert!(same(&render(&mut ws, MixOptions { start: Some(from), end: Some(to), ..MixOptions::default() }).1, &want[a..b]));

    // The clip at the timeline's rate is still its source, bit for bit, and says nothing about a resampler.
    let native = decode(&root.path().join("native.wav"), 2);
    let (made, pcm) = render(&mut ws, MixOptions { tracks: Some(vec![5]), ..MixOptions::default() });
    let span = made.audio.iter().find(|s| s.clip == "native").unwrap();
    let (a, s) = (span.first_sample as usize * 2, span.source_first_sample as usize * 2);
    let n = (span.end_sample - span.first_sample) as usize * 2;
    assert!(same(&pcm[a..a + n], &native[s..s + n]));
    assert_eq!(clip(&mut ws, "native").resampler, None);
    for id in ["cd", "high", "phone", "master", "odd"] {
        assert_eq!(clip(&mut ws, id).resampler.as_deref(), Some(resample::ID), "{id} says how it is resampled");
    }

    // The 997 Hz tone from 44.1 kHz against its formula at 48 kHz, away from the ends.
    let (_, pcm) = render(&mut ws, MixOptions { tracks: Some(vec![0]), ..MixOptions::default() });
    let worst = (4_800..139_200).map(|n| (pcm[n * 2] as f64 - 0.25 * (2.0 * std::f64::consts::PI * 997.0 * n as f64 / 48_000.0).sin()).abs()).fold(0.0, f64::max);
    assert!(20.0 * worst.log10() < -100.0, "the resampled tone is {:.1} dB from the tone itself", 20.0 * worst.log10());
}

#[test]
fn the_timeline_can_be_at_any_rate() {
    let root = Root::new("down");
    let mut ws = Workspace::without_cache(root.path()).unwrap();
    let hashes = build(&mut ws, 44_100);
    let (made, pcm) = render(&mut ws, MixOptions::default());
    assert_eq!(made.audio_rate, 44_100);
    assert!(same(&pcm, &expected(root.path(), 44_100, None)));
    assert_eq!(clip(&mut ws, "cd").resampler, None, "44.1 kHz on a 44.1 kHz timeline is a copy");
    assert_eq!(clip(&mut ws, "native").resampler.as_deref(), Some(resample::ID));

    // A second 44.1 kHz source, mono, is a copy of its samples.
    ws.edit_apply(P, 1, &[add("solo", &hashes[6], 9, Time::ZERO, Time::ZERO, Time::int(2))], None, None).unwrap();
    let (_, pcm) = render(&mut ws, MixOptions { tracks: Some(vec![9]), end: Some(Time::int(2)), ..MixOptions::default() });
    assert!(same(&pcm, &decode(&root.path().join("native44.wav"), 1)[..2 * 2 * 44_100]));
}

#[test]
fn a_resampled_clip_is_edited_and_replayed_like_any_other() {
    let root = Root::new("edits");
    let mut ws = Workspace::without_cache(root.path()).unwrap();
    build(&mut ws, 48_000);
    let (before, whole) = render(&mut ws, MixOptions::default());
    let was = clip(&mut ws, "cd");

    // A cut changes no sample; both halves say how they are resampled.
    ws.edit_apply(P, 1, &[Op::SplitClip { id: "cd".into(), at: Some(t(10, 7)), frame: None, new_id: Some("cd-2".into()), source_in: None, alone: false, links: None }], None, None).unwrap();
    assert_eq!((clip(&mut ws, "cd").resampler, clip(&mut ws, "cd-2").resampler), (was.resampler.clone(), was.resampler.clone()));
    assert!(same(&render(&mut ws, MixOptions::default()).1, &whole));
    ws.edit_undo(P, 2).unwrap();

    // Removing and undoing puts the same clip back; so does a trim and its undo.
    ws.edit_apply(P, 3, &[Op::RemoveClip { id: "cd".into(), alone: false }], None, None).unwrap();
    assert_eq!(ws.edit_undo(P, 4).unwrap().state_hash, before.state_hash);
    assert_eq!(clip(&mut ws, "cd"), was);
    ws.edit_apply(P, 5, &[Op::TrimClip { id: "cd".into(), edge: tomada::Edge::End, to: Some(Time::int(2)), delta_frames: None, restore: None, shortens: false, source_in: None, alone: false }], None, None).unwrap();
    assert_eq!(clip(&mut ws, "cd").resampler, was.resampler);
    assert_eq!(ws.edit_undo(P, 6).unwrap().state_hash, before.state_hash);
    assert!(same(&render(&mut ws, MixOptions::default()).1, &whole));

    // Every revision replays to the hash it was committed with, without the media index.
    let replay = ws.project_replay(P).unwrap();
    assert_eq!(replay.revisions_verified, 8);

    // The stored operation carries the resampler, so a replay needs no file to know it.
    let history = ws.history_list(P).unwrap();
    let stored = serde_json::to_value(&history[1].ops).unwrap();
    assert_eq!(stored[0]["resampler"], json!(resample::ID));
    assert!(stored[5].get("resampler").is_none(), "a clip at the timeline's rate stores none: {}", stored[5]);
}

#[test]
fn what_cannot_be_placed_is_refused_with_the_reason() {
    let root = Root::new("refused");
    make(&root.path().join("surround.wav"), "aevalsrc=0.1*sin(2*PI*220*t)|0.1*sin(2*PI*330*t)|0.1*sin(2*PI*440*t)|0.1*sin(2*PI*55*t)|0.1*sin(2*PI*550*t)|0.1*sin(2*PI*660*t):s=48000:c=5.1:d=1", &["-c:a", "pcm_s16le"]);
    make(&root.path().join("slow.wav"), "aevalsrc=0.1*sin(2*PI*220*t):s=4000:d=1", &["-c:a", "pcm_s16le", "-ac", "1"]);
    let mut ws = Workspace::without_cache(root.path()).unwrap();
    ws.project_create_timeline(P, 320, 180, Time::int(30), None).unwrap();
    let import = |ws: &mut Workspace, file: &str| ws.media_import(P, file).unwrap();
    let (surround, slow, cd, native) = (import(&mut ws, "surround.wav"), import(&mut ws, "slow.wav"), import(&mut ws, "cd.wav"), import(&mut ws, "native.wav"));
    assert_eq!(surround.audio.as_ref().map(|a| (a.channels, a.sample_rate)), Some((6, 48_000)), "the import says what the file holds");
    assert_eq!(cd.audio.as_ref().map(|a| (a.channels, a.sample_rate, a.samples)), Some((2, 44_100, 3 * 44_100)));

    let mut refused = |op: Op, says: &[&str]| {
        let e = ws.edit_apply(P, 0, &[op], None, None).unwrap_err();
        assert_eq!(e.code, Code::InvalidOp, "{}", e.message);
        assert!(says.iter().all(|s| e.message.contains(s)), "{} should say {says:?}", e.message);
    };
    let one = Time::int(1);
    refused(add("a", &surround.hash, 0, Time::ZERO, Time::ZERO, one), &["6 audio channels", "mono and stereo", "no downmix"]);
    refused(add("a", &slow.hash, 0, Time::ZERO, Time::ZERO, one), &["4000 Hz", "48000 Hz", "between 8000 and 192000 Hz"]);
    refused(Op::AddClip { id: None, media: cd.hash.clone(), stream: Stream::Audio, track: Some(0), start: Time::ZERO, source_in: Time::ZERO, duration: one, gains: vec![], resampler: Some("other 9".into()), framing: None, still: false, clear: false, sound: None, link: None }, &["\"other 9\"", resample::ID]);
    refused(
        Op::AddClip { id: None, media: native.hash.clone(), stream: Stream::Audio, track: Some(0), start: Time::ZERO, source_in: Time::ZERO, duration: one, gains: vec![], resampler: Some(resample::ID.into()), framing: None, still: false, clear: false, sound: None, link: None },
        &["nothing about it is resampled"],
    );
    // The end of the source is still the end, to the sample of its own rate.
    refused(add("a", &cd.hash, 0, Time::ZERO, t(1, 44_100), Time::int(3)), &["ends at 3 s"]);
    assert_eq!(ws.project_status(P, None).unwrap().revision, 0);
}

#[test]
fn resampling_through_the_mcp_server() {
    let root = Root::new("mcp");
    let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp")).arg("--root").arg(root.path()).arg("--no-cache").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("start tomada-mcp");
    let (mut stdin, mut stdout) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
    let mut id = 0;
    let mut request = |method: &str, params: Value| -> Value {
        id += 1;
        writeln!(stdin, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    };
    request("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "rates", "version": "0" } }));
    let mut call = |tool: &str, args: Value| -> (Value, bool) {
        let reply = request("tools/call", json!({ "name": tool, "arguments": args }));
        (reply["result"]["structuredContent"].clone(), reply["result"]["isError"].as_bool().unwrap())
    };
    let (_, failed) = call("project_create", json!({ "project": P, "width": 320, "height": 180, "frame_rate": "30" }));
    assert!(!failed);
    let (media, _) = call("media_import", json!({ "project": P, "path": "cd.wav" }));
    assert_eq!(media["audio"]["sample_rate"], 44_100);
    let (commit, failed) = call("edit_apply", json!({ "project": P, "expected_revision": 0, "ops": [{ "op": "add_clip", "id": "cd", "media": media["hash"], "stream": "audio", "start": "0", "duration": "3" }] }));
    assert!(!failed, "{commit}");
    let (status, _) = call("project_status", json!({ "project": P, "detail": "full" }));
    assert_eq!(status["state"]["timeline"]["clips"][0]["resampler"], json!(resample::ID));
    let (made, failed) = call("render_audio", json!({ "project": P, "output": "mcp.wav" }));
    assert!(!failed, "{made}");

    // The same project through the SDK gives the same sound.
    let mut ws = Workspace::without_cache(root.path()).unwrap();
    let (sdk, pcm) = render(&mut ws, MixOptions::default());
    assert_eq!(made["audio_sha256"], json!(sdk.audio_sha256));
    assert!(same(&pcm, &expected(root.path(), 48_000, Some(0))));
    let _ = child.kill();
}

#[test]
fn one_cache_keeps_each_rate_of_a_file_apart() {
    let root = Root::new("shared");
    let cache = CacheConfig { dir: Some(root.path().join("cache")), ..CacheConfig::default() };
    let mut ws = Workspace::with_cache(root.path(), cache).unwrap();
    // The same file on three timelines: a copy at 44.1 kHz, resampled at 48 and at 96 kHz.
    let mix = |ws: &mut Workspace, rate: u32| {
        let project = format!("at-{rate}.toma");
        if ws.project_status(&project, None).is_err() {
            ws.project_create_timeline(&project, 320, 180, Time::int(30), Some(rate)).unwrap();
            let hash = ws.media_import(&project, "cd.wav").unwrap().hash;
            ws.edit_apply(&project, 0, &[add("cd", &hash, 0, Time::ZERO, Time::ZERO, Time::int(SECONDS))], None, None).unwrap();
        }
        let made = ws.render_audio(&project, "shared.wav", &MixOptions { overwrite: true, ..MixOptions::default() }).unwrap();
        (made.sources.decoded, samples(&made.path))
    };
    let source = decode(&root.path().join("cd.wav"), 2);
    let want = |rate: u32| if rate == 44_100 { source.clone() } else { Resampler::new(44_100, rate).run(&source, 0, 0, SECONDS * rate as i64) };
    for rate in [44_100, 48_000, 96_000] {
        let (decoded, pcm) = mix(&mut ws, rate);
        assert_eq!(decoded, 1, "{rate} Hz is not read from what another rate left in the cache");
        assert!(same(&pcm, &want(rate)), "{rate} Hz");
    }
    for rate in [44_100, 48_000, 96_000] {
        let (decoded, pcm) = mix(&mut ws, rate);
        assert_eq!(decoded, 0, "{rate} Hz is read back from the cache");
        assert!(same(&pcm, &want(rate)), "{rate} Hz from the cache");
    }
}
