//! Peak levels and quiet stretches of a media file's sound: `media_peaks`
//! and `media_silences`. The fixtures are made by FFmpeg from expressions,
//! so the test knows every sample and works out each millisecond's peak on
//! its own. Needs ffmpeg.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tomada::{CacheConfig, Code, Job, PeaksFormat, Time, Workspace};

const P: &str = "peaks.toma";

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-peaks-{}-{name}", std::process::id()));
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

fn ffmpeg(args: &[&str], out: &Path) {
    let status = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).arg(out).status().expect("run ffmpeg");
    assert!(status.success(), "ffmpeg {args:?}");
}

/// Where the tone of the fixture sounds, in seconds: silence between.
const TONE: [(f64, f64); 3] = [(0.0, 1.0), (1.5, 2.5), (4.5, 5.0)];
const ON: &str = "(lt(t\\,1)+gte(t\\,1.5)*lt(t\\,2.5)+gte(t\\,4.5))";

/// Five seconds of 48 kHz stereo float: a 440 Hz tone at 0.6 on the left
/// and 0.2 on the right where [`TONE`] says, silence elsewhere.
fn tone_wav(dir: &Path) {
    let expr = format!("aevalsrc=exprs=0.6*sin(2*PI*440*t)*{ON}|0.2*sin(2*PI*440*t)*{ON}:s=48000:d=5");
    ffmpeg(&["-f", "lavfi", "-i", &expr, "-c:a", "pcm_f32le"], &dir.join("tone.wav"));
}

/// Each millisecond's peak, worked out from the expression: mono is the
/// mean of 0.6 and 0.2, so 0.4 of the sine.
fn expected() -> Vec<i16> {
    (0..5000)
        .map(|k| {
            let peak = (k * 48..(k + 1) * 48)
                .map(|n| {
                    let t = n as f64 / 48000.0;
                    let on = TONE.iter().any(|(a, b)| t >= *a && t < *b);
                    if on { (0.4 * (2.0 * std::f64::consts::PI * 440.0 * t).sin()).abs() } else { 0.0 }
                })
                .fold(0.0, f64::max);
            (peak * 32767.0).round() as i16
        })
        .collect()
}

fn decode(peaks: &str) -> Vec<i16> {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bytes = Vec::new();
    for chunk in peaks.as_bytes().chunks(4) {
        let mut n = 0u32;
        let mut pad = 0;
        for &c in chunk {
            n <<= 6;
            match alphabet.iter().position(|a| *a == c) {
                Some(v) => n |= v as u32,
                None => pad += 1,
            }
        }
        bytes.extend_from_slice(&n.to_be_bytes()[1..4 - pad]);
    }
    bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect()
}

fn cache_at(root: &Root) -> CacheConfig {
    CacheConfig { dir: Some(root.0.join("cache")), max_bytes: 1 << 30 }
}

#[test]
fn every_millisecond_holds_its_peak_and_a_second_call_reads_the_cache() {
    let root = Root::new("tone");
    tone_wav(&root.0);
    let mut ws = Workspace::with_cache(&root.0, cache_at(&root)).unwrap();
    ws.project_create_timeline(P, 320, 180, Time::int(30), None).unwrap();
    let hash = ws.media_import(P, "tone.wav").unwrap().hash;

    let whole = ws.media_peaks(P, &hash, None, None, None, None).unwrap();
    assert!(whole.has_audio && !whole.cached && whole.note.is_none());
    assert_eq!((whole.sample_rate, whole.channels, whole.source_start), (Some(48000), Some(2), Some(Time::ZERO)));
    assert_eq!((whole.duration_s, whole.start_s, whole.end_s, whole.count, whole.bins_per_second), (5.0, 0.0, 5.0, 5000, 1000));
    let bins = decode(whole.peaks.as_deref().unwrap());
    let want = expected();
    assert_eq!(bins.len(), 5000);
    for (k, (got, want)) in bins.iter().zip(&want).enumerate() {
        // Float rounding of the source's own sine: at most one step apart.
        assert!((got - want).abs() <= 1, "millisecond {k}: {got}, not {want}");
        assert_eq!(*got == 0, *want == 0, "millisecond {k}: silence is exactly 0");
    }

    // Again: from the cache, the same levels; by name too.
    let again = ws.media_peaks(P, "tone.wav", None, None, None, None).unwrap();
    assert!(again.cached && again.peaks == whole.peaks && again.media == hash);
    // A new process reads the cache without reading or fingerprinting the file.
    let mut other = Workspace::with_cache(&root.0, cache_at(&root)).unwrap();
    let read = other.media_peaks(P, &hash, None, None, None, None).unwrap();
    assert!(read.cached && read.peaks == whole.peaks);
    assert_eq!((other.media_full_hashes(), other.media_fingerprints(), other.sound_decoders_started()), (0, 0, 0));

    // cache_clear forgets them, in memory too: the next call decodes.
    ws.cache_clear();
    let cleared = ws.media_peaks(P, &hash, None, None, None, None).unwrap();
    assert!(!cleared.cached && cleared.peaks == whole.peaks);

    // A range is the same levels as that part of the whole.
    let part = ws.media_peaks(P, &hash, Some(1.2), Some(2.6), None, None).unwrap();
    assert_eq!((part.start_s, part.end_s, part.count), (1.2, 2.6, 1400));
    assert_eq!(decode(part.peaks.as_deref().unwrap()), bins[1200..2600]);
    // The end is cut at the end of the sound.
    let tail = ws.media_peaks(P, &hash, Some(4.9995), Some(60.0), None, Some(PeaksFormat::Array)).unwrap();
    assert_eq!((tail.start_s, tail.end_s, tail.values.as_deref()), (4.999, 5.0, Some(&bins[4999..5000])));

    // Columns: the largest of each even share.
    let five = ws.media_peaks(P, &hash, None, None, Some(5), Some(PeaksFormat::Array)).unwrap();
    let shares: Vec<i16> = bins.chunks(1000).map(|c| *c.iter().max().unwrap()).collect();
    assert_eq!(five.values.as_deref(), Some(&shares[..]));
    assert_eq!(shares[3], 0, "3 to 4 s is silent");
    assert!(five.peaks.is_none() && five.seconds_per_value == 1.0 && five.count == 5);
    let outline = ws.media_peaks(P, &hash, Some(1.0), Some(2.0), Some(200), None).unwrap();
    let got = decode(outline.peaks.as_deref().unwrap());
    assert_eq!(got.len(), 200);
    assert_eq!(got, bins[1000..2000].chunks(5).map(|c| *c.iter().max().unwrap()).collect::<Vec<_>>());
    assert_eq!(&got[..100], &[0; 100][..], "1 to 1.5 s is silent");
    // More columns than milliseconds: the milliseconds.
    assert_eq!(ws.media_peaks(P, &hash, Some(0.0), Some(0.01), Some(50), Some(PeaksFormat::Array)).unwrap().values.unwrap(), bins[..10]);

    // Refusals say what to do.
    for (start, end, columns) in [(Some(5.0), None, None), (Some(2.0), Some(1.0), None), (Some(-1.0), None, None), (None, None, Some(0))] {
        let e = ws.media_peaks(P, &hash, start, end, columns, None).unwrap_err();
        assert_eq!(e.code, Code::InvalidRequest, "{start:?} {end:?}: {e:?}");
    }
    let e = ws.media_peaks(P, "nothing.wav", None, None, None, None).unwrap_err();
    assert!(e.code == Code::NotFound && e.message.contains("project_status"), "{e:?}");
}

#[test]
fn quiet_stretches_come_from_the_same_peaks() {
    let root = Root::new("silences");
    tone_wav(&root.0);
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 320, 180, Time::int(30), None).unwrap();
    let hash = ws.media_import(P, "tone.wav").unwrap().hash;

    let found = ws.media_silences(P, &hash, None, None, None, None).unwrap();
    assert!(found.has_audio && !found.cached);
    assert_eq!((found.threshold_db, found.min_duration_s), (-40.0, 0.3));
    let ranges: Vec<(f64, f64)> = found.silences.iter().map(|s| (s.start_s, s.end_s)).collect();
    assert_eq!(ranges, [(1.0, 1.5), (2.5, 4.5)]);
    assert_eq!((found.count, found.total_s, found.longest_s), (2, 2.5, 2.0));
    assert!(found.summary.starts_with("2 quiet stretches") && found.summary.contains("the longest is 2 s, from 2.5 s"), "{}", found.summary);

    // Peaks after silences read what silences made: no second decode, even without a cache.
    assert!(ws.media_peaks(P, &hash, None, None, Some(10), None).unwrap().cached);

    let long = ws.media_silences(P, &hash, None, None, None, Some(0.6)).unwrap();
    assert_eq!(long.silences.iter().map(|s| (s.start_s, s.end_s)).collect::<Vec<_>>(), [(2.5, 4.5)]);
    // A range cuts a stretch at its edge.
    let part = ws.media_silences(P, &hash, Some(3.0), Some(5.0), None, None).unwrap();
    assert_eq!(part.silences.iter().map(|s| (s.start_s, s.end_s)).collect::<Vec<_>>(), [(3.0, 4.5)]);
    assert!(part.cached);
    // -6 dBFS is above the tone's 0.4 (-8 dBFS): the whole file is quiet.
    let all = ws.media_silences(P, &hash, None, None, Some(-6.0), None).unwrap();
    assert_eq!(all.silences.iter().map(|s| (s.start_s, s.end_s)).collect::<Vec<_>>(), [(0.0, 5.0)]);
    assert!(all.summary.starts_with("1 quiet stretch "), "{}", all.summary);
    // Nothing that long.
    let none = ws.media_silences(P, &hash, None, None, None, Some(3.0)).unwrap();
    assert!(none.silences.is_empty() && none.summary.starts_with("No quiet stretch"), "{}", none.summary);

    for (threshold, min) in [(Some(1.0), None), (Some(f64::NAN), None), (None, Some(0.0))] {
        assert_eq!(ws.media_silences(P, &hash, None, None, threshold, min).unwrap_err().code, Code::InvalidRequest);
    }
}

#[test]
fn a_file_without_sound_says_so() {
    let root = Root::new("mute");
    ffmpeg(&["-f", "lavfi", "-i", "testsrc2=size=160x90:rate=30:duration=1", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"], &root.0.join("mute.mp4"));
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 320, 180, Time::int(30), None).unwrap();
    let hash = ws.media_import(P, "mute.mp4").unwrap().hash;
    let peaks = ws.media_peaks(P, &hash, None, None, Some(200), None).unwrap();
    assert!(!peaks.has_audio && peaks.count == 0 && peaks.peaks.is_none());
    assert!(peaks.note.as_deref().unwrap().contains("has no sound"), "{:?}", peaks.note);
    let quiet = ws.media_silences(P, &hash, None, None, None, None).unwrap();
    assert!(!quiet.has_audio && quiet.silences.is_empty() && quiet.summary.contains("has no sound"), "{}", quiet.summary);
}

#[test]
fn a_cancelled_decode_keeps_nothing() {
    let root = Root::new("cancel");
    tone_wav(&root.0);
    let mut ws = Workspace::with_cache(&root.0, cache_at(&root)).unwrap();
    ws.project_create_timeline(P, 320, 180, Time::int(30), None).unwrap();
    let hash = ws.media_import(P, "tone.wav").unwrap().hash;

    let seen: Arc<Mutex<Vec<(f64, String)>>> = Arc::default();
    let into = seen.clone();
    let job = Job::new();
    let handle = job.clone();
    ws.set_job(job.on_progress(move |f, doing| {
        into.lock().unwrap().push((f, doing.to_string()));
        if f >= 0.3 {
            handle.cancel();
        }
    }));
    assert_eq!(ws.media_peaks(P, &hash, None, None, None, None).unwrap_err().code, Code::Cancelled);
    let seen = std::mem::take(&mut *seen.lock().unwrap());
    assert!(seen.iter().all(|(_, d)| d == "reading sound") && seen.windows(2).all(|w| w[0].0 <= w[1].0), "{seen:?}");
    assert!(seen.last().unwrap().0 < 1.0);

    ws.set_job(Job::new());
    let made = ws.media_peaks(P, &hash, None, None, None, None).unwrap();
    assert!(!made.cached, "a cancelled decode stored nothing");
    assert_eq!(decode(made.peaks.as_deref().unwrap()).len(), 5000);
}

struct Mcp {
    child: std::process::Child,
    stdin: Option<std::process::ChildStdin>,
    stdout: BufReader<std::process::ChildStdout>,
}

impl Mcp {
    fn start(root: &Path) -> Mcp {
        let cache = root.join("cache");
        let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp")).arg("--root").arg(root).arg("--cache-dir").arg(cache).arg("--no-app").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let (stdin, stdout) = (child.stdin.take(), BufReader::new(child.stdout.take().unwrap()));
        let mut mcp = Mcp { child, stdin, stdout };
        mcp.send(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "0" } } }));
        assert_eq!(mcp.line()["id"], 0);
        mcp
    }
    fn send(&mut self, msg: Value) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{msg}").unwrap();
        stdin.flush().unwrap();
    }
    fn line(&mut self) -> Value {
        let mut line = String::new();
        assert!(self.stdout.read_line(&mut line).unwrap() > 0, "the server closed its output");
        serde_json::from_str(&line).unwrap()
    }
    fn call(&mut self, id: i64, tool: &str, args: Value, meta: Option<Value>) {
        let mut params = json!({ "name": tool, "arguments": args });
        if let Some(meta) = meta {
            params["_meta"] = meta;
        }
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params }));
    }
    fn until(&mut self, id: i64) -> (Vec<Value>, Value) {
        let mut notes = Vec::new();
        loop {
            let m = self.line();
            if m.get("id").is_none() {
                notes.push(m);
            } else {
                assert_eq!(m["id"], id, "{m}");
                return (notes, m);
            }
        }
    }
    fn stop(mut self) {
        drop(self.stdin.take());
        assert!(self.child.wait().unwrap().success());
    }
}

/// An hour of 8 kHz mono with a two-second pause at the half hour, over
/// MCP: progress, a cancel, the whole hour, then the cache after a restart.
#[test]
fn an_hour_long_file_over_mcp() {
    let root = Root::new("hour");
    ffmpeg(&["-f", "lavfi", "-i", "aevalsrc=exprs=0.5*sin(2*PI*200*t)*not(between(t\\,1800\\,1802)):s=8000:d=3600", "-c:a", "pcm_s16le"], &root.0.join("hour.wav"));
    let mut mcp = Mcp::start(&root.0);
    mcp.call(1, "project_create", json!({ "project": P, "width": 320, "height": 180, "frame_rate": 30 }), None);
    assert_eq!(mcp.until(1).1["result"]["isError"], false);
    mcp.call(2, "media_import", json!({ "project": P, "path": "hour.wav" }), None);
    let (_, reply) = mcp.until(2);
    let hash = reply["result"]["structuredContent"]["hash"].as_str().unwrap().to_string();

    // Cancel once it is under way.
    mcp.call(3, "media_peaks", json!({ "project": P, "media": hash }), Some(json!({ "progressToken": "p3" })));
    loop {
        let m = mcp.line();
        assert!(m.get("id").is_none(), "it finished before it could be cancelled: {m}");
        if m["method"] == "notifications/progress" && m["params"]["progress"].as_f64().unwrap() > 5.0 {
            assert_eq!(m["params"]["message"], "reading sound");
            break;
        }
    }
    mcp.send(json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 3 } }));
    let (_, reply) = mcp.until(3);
    assert_eq!(reply["result"]["structuredContent"]["error"]["code"], "cancelled", "{reply}");

    // The whole hour, as a 200-value outline, with progress to 100.
    mcp.call(4, "media_peaks", json!({ "project": P, "media": hash, "columns": 200, "format": "array" }), Some(json!({ "progressToken": "p4" })));
    let (notes, reply) = mcp.until(4);
    let progress: Vec<f64> = notes.iter().map(|n| n["params"]["progress"].as_f64().unwrap()).collect();
    assert!(progress.windows(2).all(|w| w[0] < w[1]) && progress.last() == Some(&100.0), "{progress:?}");
    let got = &reply["result"]["structuredContent"];
    assert_eq!((got["cached"].as_bool(), got["duration_s"].as_f64(), got["count"].as_u64()), (Some(false), Some(3600.0), Some(200)), "{got}");
    assert!(got["values"].as_array().unwrap().iter().all(|v| v.as_i64().unwrap() > 8000), "every 18 s holds tone");

    // The pause, read from the same peaks; the text form an agent reads has it.
    mcp.call(5, "media_silences", json!({ "project": P, "media": "hour.wav" }), None);
    let (_, reply) = mcp.until(5);
    let got = &reply["result"]["structuredContent"];
    assert_eq!(got["silences"], json!([{ "start_s": 1800.0, "end_s": 1802.0 }]), "{got}");
    assert!(reply["result"]["content"][0]["text"].as_str().unwrap().contains("1 quiet stretch"));
    mcp.stop();

    // After a restart, the cache: the base64 peaks are in structuredContent only.
    let mut mcp = Mcp::start(&root.0);
    mcp.call(6, "media_peaks", json!({ "project": P, "media": hash, "start_s": 1799.5, "end_s": 1802.5 }), None);
    let (_, reply) = mcp.until(6);
    let got = &reply["result"]["structuredContent"];
    assert_eq!((got["cached"].as_bool(), got["count"].as_u64()), (Some(true), Some(3000)), "{got}");
    let levels = decode(got["peaks"].as_str().unwrap());
    assert!(levels[..500].iter().all(|v| *v > 8000) && levels[500..2500].iter().all(|v| *v == 0) && levels[2500..].iter().all(|v| *v > 8000));
    let text = reply["result"]["content"][0]["text"].as_str().unwrap();
    assert!(!text.contains("\"peaks\"") && text.contains("\"count\":3000"), "{text}");
    mcp.stop();
}
