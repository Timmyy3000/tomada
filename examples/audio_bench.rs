//! Time the sound path through the SDK, in process, and print JSON.
//!
//! The question it answers: in a 90-second mix of eight tracks, how long from
//! changing the level of one word to having that stretch of the mix on disk?
//! Loudness of the whole programme is timed on its own.
//!
//! ```text
//! audio_bench fixture <dir>
//! audio_bench run <root> [--media <dir>] [--edits 40] [--history 10,100,500] [--full-reps 5]
//! audio_bench once <root> --what preview|full|measure|normalize|normalize_preview --expected <head> [--index k]
//! audio_bench history <root> --expected <head> [--history 10,100,500]
//! audio_bench micro <root>
//! ```
//!
//! - `fixture` writes eight synthetic 91-second sources with FFmpeg: stereo
//!   and mono, WAV, FLAC, AAC, MP3 and Vorbis, all 48 kHz. Nothing is
//!   downloaded and the same commands give the same sound.
//! - `run` makes a new root (it must not exist), builds the project and times
//!   every stage. `--media` copies the sources `fixture` wrote elsewhere
//!   instead of making them again. Each time is given twice: by the clock,
//!   and as processor time of this thread (`cpu`), which a busy machine does
//!   not stretch. The stages that share work between threads also give the
//!   processor time of the whole process (`process_cpu`, in steps of 10 ms). The times are for this machine and this build only.
//! - `once` does one thing in a process of its own against a root that `run`
//!   left behind: what a call costs first thing after a restart, with the
//!   decoded sound already on disk, and how much memory the process needed.
//! - `history` grows the history of such a root to each length and times ten
//!   edits at each. `run` does the same at its end; pass `--history 0` to
//!   `run` to leave it out and time restarts on a short history first.
//! - `micro` times the parts on their own (history replay, the peak and
//!   loudness measurement, hashing, the decoder) to say where a stage's time goes.
//!
//! The eight clips are `voice guest music room bed fx pad amb`, one per track,
//! each 90 s from 0. A "word" is 350 ms of `voice`; word `i` starts at
//! `2 + 2 i` seconds. A preview is the word with 100 ms on each side.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use serde_json::{json, Value};
use tomada::{MixOptions, Op, Stream, Time, Workspace};

const P: &str = "bench.toma";
const SECONDS: i64 = 90;
const WORDS: u64 = 40;
const WORD_MS: i64 = 350;
const MARGIN_MS: i64 = 100;

/// File stem and clip id, channels, encoder arguments, extension, FFmpeg source.
const SOURCES: &[(&str, u32, &[&str], &str, &str)] = &[
    ("voice", 2, &["-c:a", "pcm_s16le"], "wav", "aevalsrc=0.35*sin(2*PI*(170+35*sin(2*PI*0.9*t))*t)*(0.6+0.4*sin(2*PI*3.1*t))|0.3*sin(2*PI*(220+50*sin(2*PI*1.3*t))*t)*(0.6+0.4*sin(2*PI*2.3*t)):s=48000:d=91"),
    ("guest", 1, &["-c:a", "pcm_s24le"], "wav", "aevalsrc=0.3*sin(2*PI*(140+25*sin(2*PI*0.7*t))*t)*(0.5+0.5*sin(2*PI*2.7*t)):s=48000:d=91"),
    ("music", 2, &["-c:a", "flac"], "flac", "aevalsrc=0.12*sin(2*PI*220*t)+0.08*sin(2*PI*277.18*t)*sin(2*PI*0.11*t)|0.12*sin(2*PI*329.63*t)+0.08*sin(2*PI*440*t)*cos(2*PI*0.13*t):s=48000:d=91"),
    ("room", 1, &["-c:a", "flac"], "flac", "anoisesrc=color=pink:amplitude=0.05:seed=11:sample_rate=48000:duration=91"),
    ("bed", 2, &["-c:a", "aac", "-b:a", "128k"], "m4a", "aevalsrc=0.1*sin(2*PI*(90+10*sin(2*PI*0.05*t))*t)|0.1*sin(2*PI*(95+10*sin(2*PI*0.07*t))*t):s=48000:d=91"),
    ("fx", 1, &["-c:a", "libmp3lame", "-b:a", "96k"], "mp3", "aevalsrc=0.15*sin(2*PI*(600+400*sin(2*PI*0.31*t))*t)*(0.5+0.5*sin(2*PI*1.9*t)):s=48000:d=91"),
    ("pad", 2, &["-c:a", "libvorbis", "-q:a", "4"], "ogg", "aevalsrc=0.08*sin(2*PI*523.25*t)*(0.5+0.5*sin(2*PI*0.21*t))|0.08*sin(2*PI*659.25*t)*(0.5+0.5*cos(2*PI*0.17*t)):s=48000:d=91"),
    ("amb", 2, &["-c:a", "pcm_f32le"], "wav", "anoisesrc=color=brown:amplitude=0.06:seed=5:sample_rate=48000:duration=91"),
];

type Res<T> = Result<T, tomada::Error>;

fn fail(message: impl std::fmt::Display) -> ! {
    eprintln!("audio_bench: {message}");
    std::process::exit(1);
}

fn encode(dir: &Path, name: &str, channels: u32, codec: &[&str], extension: &str, source: &str) -> bool {
    let program = std::env::var("TOMADA_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
    Command::new(&program)
        .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", source, "-ac", &channels.to_string(), "-ar", "48000"])
        .args(codec)
        .args(["-map_metadata", "-1", "-fflags", "+bitexact", "-flags:a", "+bitexact"])
        .arg(dir.join(format!("{name}.{extension}")))
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap_or_else(|e| fail(format!("cannot run {program}: {e}")))
        .success()
}

/// Write the eight sources. A build of FFmpeg without one of the lossy
/// encoders gets FLAC for that track instead, and the result says so.
fn fixture(dir: &Path) -> Vec<Value> {
    std::fs::create_dir_all(dir).unwrap_or_else(|e| fail(format!("{}: {e}", dir.display())));
    let mut made = Vec::new();
    for (track, (name, channels, codec, extension, source)) in SOURCES.iter().enumerate() {
        let (file, fallback) = if encode(dir, name, *channels, codec, extension, source) {
            (format!("{name}.{extension}"), false)
        } else if encode(dir, name, *channels, &["-c:a", "flac"], "flac", source) {
            let _ = std::fs::remove_file(dir.join(format!("{name}.{extension}")));
            (format!("{name}.flac"), true)
        } else {
            fail(format!("ffmpeg could not write {name}"));
        };
        made.push(json!({ "clip": name, "track": track, "file": file, "channels": channels, "wanted": extension, "fell_back_to_flac": fallback }));
    }
    made
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

fn round(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn stats(values: &[f64]) -> Value {
    if values.is_empty() {
        return Value::Null;
    }
    let mut v = values.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    let median = if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 };
    // Nearest rank.
    let p95 = v[((0.95 * n as f64).ceil() as usize).clamp(1, n) - 1];
    json!({ "n": n, "min": round(v[0]), "median": round(median), "p95": round(p95), "max": round(v[n - 1]), "mean": round(v.iter().sum::<f64>() / n as f64) })
}

/// Peak resident memory of this process so far, in kB.
fn peak_rss_kb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status.lines().find_map(|l| l.strip_prefix("VmHWM:")).and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
}

/// Milliseconds this thread has spent running on a processor, from the
/// scheduler's own count. Waiting for a processor or for a disk is not in it,
/// so on a busy machine it says what the work costs where wall time cannot.
/// Zero where `/proc` has no such file.
fn cpu_ms() -> f64 {
    let read = || std::fs::read_to_string("/proc/thread-self/schedstat").ok()?.split_whitespace().next()?.parse::<f64>().ok();
    read().map_or(0.0, |ns| ns / 1e6)
}

/// Milliseconds every thread of this process has run, in steps of 10 ms.
/// For the stages that share work between threads; too coarse for a preview.
fn process_cpu_ms() -> f64 {
    let read = || {
        let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
        let mut fields = stat.rsplit_once(')')?.1.split_whitespace().skip(11);
        Some((fields.next()?.parse::<f64>().ok()? + fields.next()?.parse::<f64>().ok()?) * 10.0)
    };
    read().unwrap_or(0.0)
}

fn load_average() -> Option<f64> {
    std::fs::read_to_string("/proc/loadavg").ok()?.split_whitespace().next()?.parse().ok()
}

thread_local! {
    /// Processor time of each repetition of the newest `timed` call.
    static LAST_CPU: std::cell::RefCell<Vec<f64>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The same for every thread of the process.
    static LAST_PROCESS_CPU: std::cell::RefCell<Vec<f64>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn last_cpu() -> Value {
    LAST_CPU.with(|c| stats(&c.borrow()))
}

fn last_process_cpu() -> Value {
    LAST_PROCESS_CPU.with(|c| stats(&c.borrow()))
}

fn millis(v: i64) -> Time {
    Time::new(v, 1000).unwrap()
}

struct Bench {
    ws: Workspace,
    head: i64,
    /// Makes every level different from the one before it, so no edit is a no-op.
    counter: u64,
}

struct Edit {
    edit_ms: f64,
    render_ms: f64,
    edit_cpu: f64,
    render_cpu: f64,
    reused: i64,
    decoded: i64,
    samples: i64,
}

impl Bench {
    fn next_db(&mut self) -> f64 {
        self.counter += 1;
        ((-18.0 + (self.counter % 15_000) as f64 * 0.001) * 1000.0).round() / 1000.0
    }

    fn word(i: u64) -> (i64, i64) {
        let start = 2000 + (i % WORDS) as i64 * 2000;
        (start, start + WORD_MS)
    }

    fn preview_options(i: u64) -> MixOptions {
        let (start, end) = Bench::word(i);
        MixOptions { start: Some(millis(start - MARGIN_MS)), end: Some(millis(end + MARGIN_MS)), overwrite: true, ..MixOptions::default() }
    }

    /// Set the level of word `i`, then mix the word and its margins.
    fn edit_word(&mut self, i: u64) -> Res<Edit> {
        let (start, end) = Bench::word(i);
        let id = format!("word-{}", i % WORDS);
        // A level the word already has is refused as a no-op; take the next one.
        let (gain_db, commit, edit_ms, edit_cpu) = loop {
            let gain_db = self.next_db();
            let op = Op::SetGain { clip: "voice".into(), id: Some(id.clone()), start: Some(millis(start)), end: Some(millis(end)), offset: None, duration: None, gain_db, ramp: millis(5) };
            let (t, c) = (Instant::now(), cpu_ms());
            match self.ws.edit_apply(P, self.head, &[op], None, None) {
                Ok(commit) => break (gain_db, commit, ms(t), cpu_ms() - c),
                Err(e) if e.message.contains("changes nothing") => continue,
                Err(e) => return Err(e),
            }
        };
        self.head = commit.revision;
        let (t, c) = (Instant::now(), cpu_ms());
        let render = self.ws.render_audio(P, "preview.wav", &Bench::preview_options(i))?;
        let (render_ms, render_cpu) = (ms(t), cpu_ms() - c);
        let seen = render.gains.iter().any(|g| g.id == id && g.gain_db == gain_db);
        if render.revision != self.head || !seen {
            fail(format!("the preview of word {i} does not show the edit: {:?}", render.gains));
        }
        Ok(Edit { edit_ms, render_ms, edit_cpu, render_cpu, reused: render.sources.reused, decoded: render.sources.decoded, samples: render.end_sample - render.first_sample })
    }

    /// An edit that leaves the state the same size: one level on `amb`, set again.
    fn pad(&mut self) -> Res<f64> {
        let gain_db = self.next_db();
        let op = Op::SetGain { clip: "amb".into(), id: Some("pad".into()), start: Some(millis(85_000)), end: Some(millis(85_200)), offset: None, duration: None, gain_db, ramp: Time::ZERO };
        let t = Instant::now();
        self.head = self.ws.edit_apply(P, self.head, &[op], None, None)?.revision;
        Ok(ms(t))
    }

    fn edits(&mut self, from: u64, count: u64) -> Res<Value> {
        let first_revision = self.head;
        let mut all = Vec::new();
        for i in from..from + count {
            all.push(self.edit_word(i)?);
        }
        let pick = |f: fn(&Edit) -> f64| all.iter().map(f).collect::<Vec<f64>>();
        Ok(json!({
            "edit_apply_ms": stats(&pick(|e| e.edit_ms)),
            "render_audio_ms": stats(&pick(|e| e.render_ms)),
            "total_ms": stats(&pick(|e| e.edit_ms + e.render_ms)),
            "edit_apply_cpu_ms": stats(&pick(|e| e.edit_cpu)),
            "render_audio_cpu_ms": stats(&pick(|e| e.render_cpu)),
            "total_cpu_ms": stats(&pick(|e| e.edit_cpu + e.render_cpu)),
            "every_preview_from_cache": all.iter().all(|e| e.decoded == 0 && e.reused > 0),
            "clips_reused_per_preview": all.iter().map(|e| e.reused).max(),
            "clips_decoded_in_all": all.iter().map(|e| e.decoded).sum::<i64>(),
            "preview_samples": all.first().map(|e| e.samples),
            "revisions": [first_revision, self.head],
        }))
    }
}

fn timed<T>(reps: usize, mut f: impl FnMut() -> Res<T>) -> Res<(Vec<f64>, T)> {
    let (mut times, mut cpu, mut process) = (Vec::new(), Vec::new(), Vec::new());
    let mut last = None;
    for _ in 0..reps.max(1) {
        let (t, c, p) = (Instant::now(), cpu_ms(), process_cpu_ms());
        let value = f()?;
        times.push(ms(t));
        cpu.push(cpu_ms() - c);
        process.push(process_cpu_ms() - p);
        last = Some(value);
    }
    LAST_CPU.with(|c| *c.borrow_mut() = cpu);
    LAST_PROCESS_CPU.with(|c| *c.borrow_mut() = process);
    Ok((times, last.unwrap()))
}

fn ok<T>(value: T) -> Res<T> {
    Ok(value)
}

fn whole() -> MixOptions {
    MixOptions { overwrite: true, ..MixOptions::default() }
}

/// The sources of another root, copied instead of made again.
fn copied(from: &Path, root: &Path) -> Vec<Value> {
    std::fs::create_dir_all(root).unwrap_or_else(|e| fail(format!("{}: {e}", root.display())));
    let mut made = Vec::new();
    for (track, (name, channels, _, extension, _)) in SOURCES.iter().enumerate() {
        let Some(file) = [*extension, "flac"].iter().map(|e| format!("{name}.{e}")).find(|f| from.join(f).is_file()) else { fail(format!("{} has no {name}", from.display())) };
        std::fs::copy(from.join(&file), root.join(&file)).unwrap_or_else(|e| fail(format!("copying {file}: {e}")));
        made.push(json!({ "clip": name, "track": track, "file": file, "channels": channels, "wanted": extension, "fell_back_to_flac": !file.ends_with(extension) }));
    }
    made
}

fn run(root: &Path, media_from: Option<&Path>, edits: u64, history: &[i64], full_reps: usize) -> Res<Value> {
    if root.exists() {
        fail(format!("{} already exists; `run` wants a new root", root.display()));
    }
    let load = load_average();
    let t = Instant::now();
    let files = match media_from {
        Some(from) => copied(from, root),
        None => fixture(root),
    };
    let fixture_ms = ms(t);
    let mut ws = Workspace::new(root)?;
    ws.project_create_timeline(P, 320, 180, Time::int(30), Some(48000))?;

    let (mut media, mut ops) = (Vec::new(), Vec::new());
    for f in &files {
        let (clip, file) = (f["clip"].as_str().unwrap(), f["file"].as_str().unwrap());
        let t = Instant::now();
        let info = ws.media_import(P, file)?;
        let import_ms = ms(t);
        let audio = info.audio.as_ref().unwrap_or_else(|| fail(format!("{file} has no sound")));
        media.push(json!({ "clip": clip, "track": f["track"], "file": file, "codec": audio.codec, "channels": audio.channels, "sample_rate": audio.sample_rate, "samples": audio.samples, "bytes": info.bytes, "import_ms": round(import_ms), "fell_back_to_flac": f["fell_back_to_flac"] }));
        ops.push(Op::AddClip { id: Some(clip.into()), media: info.hash.clone(), stream: Stream::Audio, track: Some(f["track"].as_u64().unwrap() as u32), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(SECONDS), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None });
    }
    let head = ws.edit_apply(P, 0, &ops, None, Some("eight tracks"))?.revision;
    let mut b = Bench { ws, head, counter: 0 };

    // Empty cache: every source is decoded. This is also the first mix of the process.
    b.ws.cache_clear();
    let (cold_ms, cold) = timed(1, || b.ws.render_audio(P, "full.wav", &whole()))?;
    let after_cold = b.ws.cache_status();
    let (warm_ms, warm) = timed(full_reps, || b.ws.render_audio(P, "full.wav", &whole()))?;
    let (warm_cpu, warm_process) = (last_cpu(), last_process_cpu());
    if warm.audio_sha256 != cold.audio_sha256 {
        fail("the warm mix is not the cold mix");
    }
    let (clean_ms, clean) = timed(2, || b.ws.render_audio(P, "clean.wav", &MixOptions { clean: true, ..whole() }))?;
    if clean.audio_sha256 != cold.audio_sha256 {
        fail("the clean mix is not the cached mix");
    }

    // The number that matters.
    let preview = b.edits(0, edits)?;

    // Loudness, on its own.
    let (measure_ms, measured) = timed(full_reps, || b.ws.audio_measure(P, &MixOptions::default()))?;
    let (measure_cpu, measure_process) = (last_cpu(), last_process_cpu());
    let (measure_preview_ms, _) = timed(full_reps, || b.ws.audio_measure(P, &MixOptions { overwrite: false, ..Bench::preview_options(0) }))?;
    let target = MixOptions { loudness_target: Some(-16.0), ..whole() };
    let (normalize_ms, normalized) = timed(full_reps.min(3), || b.ws.render_audio(P, "normalized.wav", &target))?;
    let (normalize_cpu, normalize_process) = (last_cpu(), last_process_cpu());
    // A short range at a loudness target still measures the whole programme.
    let short = MixOptions { loudness_target: Some(-16.0), ..Bench::preview_options(0) };
    let (normalize_preview_ms, _) = timed(full_reps.min(3), || b.ws.render_audio(P, "normalized-preview.wav", &short))?;

    let scaling = grow(&mut b, root, history)?;
    let (final_ms, last) = timed(1, || b.ws.render_audio(P, "full.wav", &whole()))?;
    let cache = b.ws.cache_status();

    Ok(json!({
        "form": "sdk",
        "profile": if cfg!(debug_assertions) { "dev" } else { "release" },
        "root": root.canonicalize().map(|p| p.display().to_string()).unwrap_or_default(),
        "programme": { "seconds": SECONDS, "tracks": files.len(), "audio_rate": 48000, "samples": cold.end_sample - cold.first_sample },
        "fixture_ms": round(fixture_ms),
        "media": media,
        "full_mix": {
            "empty_cache_ms": round(cold_ms[0]),
            "empty_cache_sources": cold.sources,
            "cache_after": { "audio_entries": after_cold.audio_entries, "audio_bytes": after_cold.audio_bytes },
            "warm_ms": stats(&warm_ms),
            "warm_cpu_ms": warm_cpu,
            "warm_process_cpu_ms": warm_process,
            "warm_sources": warm.sources,
            "no_cache_ms": stats(&clean_ms),
            "no_cache_sources": clean.sources,
        },
        "edit_to_preview": preview,
        "loudness": {
            "audio_measure_whole_ms": stats(&measure_ms),
            "audio_measure_whole_cpu_ms": measure_cpu,
            "audio_measure_whole_process_cpu_ms": measure_process,
            "audio_measure_whole": measured.levels,
            "audio_measure_preview_range_ms": stats(&measure_preview_ms),
            "render_audio_whole_with_loudness_target_ms": stats(&normalize_ms),
            "render_audio_whole_with_loudness_target_cpu_ms": normalize_cpu,
            "render_audio_whole_with_loudness_target_process_cpu_ms": normalize_process,
            "normalization": normalized.normalization,
            "render_audio_preview_range_with_loudness_target_ms": stats(&normalize_preview_ms),
        },
        "history": scaling,
        "full_mix_at_end": { "ms": round(final_ms[0]), "gains": last.gains.len(), "revisions": b.head },
        "cache_at_end": { "entries": cache.entries, "bytes": cache.bytes, "audio_entries": cache.audio_entries, "audio_bytes": cache.audio_bytes, "hits": cache.hits, "misses": cache.misses, "stored": cache.stored, "rejected": cache.rejected },
        "head": b.head,
        "peak_rss_kb_whole_run": peak_rss_kb(),
        "load_average_1m": [load, load_average()],
    }))
}

/// History: `edit_apply` and every render rebuild the state from the first
/// revision. Time ten edits now, then again once the history has grown to
/// each of `lengths` revisions.
fn grow(b: &mut Bench, root: &Path, lengths: &[i64]) -> Res<Vec<Value>> {
    let mut scaling = Vec::new();
    let conn = tomada::store::open(&root.join(P))?;
    let mut all = vec![b.head];
    all.extend(lengths.iter().copied().filter(|n| *n > b.head));
    for (k, length) in all.into_iter().enumerate() {
        let mut pad_ms = Vec::new();
        while b.head < length {
            pad_ms.push(b.pad()?);
        }
        let revisions = b.head;
        let (replay_ms, replayed) = timed(5, || tomada::store::replay(&conn, None))?;
        let replay_cpu = last_cpu();
        let (load_ms, _) = timed(5, || tomada::store::revisions(&conn))?;
        let (hash_ms, _) = timed(200, || ok(tomada::state::state_hash(&replayed.1)))?;
        let (status_ms, _) = timed(3, || b.ws.project_status(P, None))?;
        let mut row = b.edits(1000 + k as u64 * 10, 10)?;
        row["revisions_before"] = json!(revisions);
        row["state_json_bytes"] = json!(serde_json::to_vec(&replayed.1).map(|v| v.len()).unwrap_or(0));
        row["replay_ms"] = stats(&replay_ms);
        row["replay_cpu_ms"] = replay_cpu;
        row["of_which_reading_and_parsing_revisions_ms"] = stats(&load_ms);
        row["one_state_hash_ms"] = stats(&hash_ms);
        row["project_status_ms"] = stats(&status_ms);
        row["last_padding_edit_ms"] = json!(pad_ms.last().map(|v| round(*v)));
        scaling.push(row);
    }
    Ok(scaling)
}

/// One thing in a new process. The head is passed in, so nothing is read
/// before the clock starts.
fn once(root: &Path, what: &str, expected: i64, index: u64) -> Res<Value> {
    let t = Instant::now();
    let ws = Workspace::new(root)?;
    let open_ms = ms(t);
    let mut b = Bench { ws, head: expected, counter: 700 + index * 7 + std::process::id() as u64 % 5 };
    let (t, c, p) = (Instant::now(), cpu_ms(), process_cpu_ms());
    let mut out = match what {
        "preview" => {
            let e = b.edit_word(index)?;
            json!({ "edit_apply_ms": round(e.edit_ms), "render_audio_ms": round(e.render_ms), "edit_apply_cpu_ms": round(e.edit_cpu), "render_audio_cpu_ms": round(e.render_cpu), "sources": { "reused": e.reused, "decoded": e.decoded } })
        }
        "full" => json!({ "sources": b.ws.render_audio(P, "once.wav", &whole())?.sources }),
        "measure" => json!({ "sources": b.ws.audio_measure(P, &MixOptions::default())?.sources }),
        "normalize" => json!({ "sources": b.ws.render_audio(P, "once.wav", &MixOptions { loudness_target: Some(-16.0), ..whole() })?.sources }),
        "normalize_preview" => json!({ "sources": b.ws.render_audio(P, "once.wav", &MixOptions { loudness_target: Some(-16.0), ..Bench::preview_options(index) })?.sources }),
        _ => fail("--what is one of preview, full, measure, normalize, normalize_preview"),
    };
    out["what"] = json!(what);
    out["total_ms"] = json!(round(ms(t)));
    out["total_cpu_ms"] = json!(round(cpu_ms() - c));
    out["total_process_cpu_ms"] = json!(round(process_cpu_ms() - p));
    out["workspace_open_ms"] = json!(round(open_ms));
    out["head"] = json!(b.head);
    out["peak_rss_kb"] = json!(peak_rss_kb());
    Ok(out)
}

/// The parts on their own, against a root `run` left behind.
fn micro(root: &Path) -> Res<Value> {
    let io = |e: std::io::Error| tomada::Error::new(tomada::Code::Io, e.to_string());
    let bytes = std::fs::read(root.join("full.wav")).map_err(io)?;
    let pcm: Vec<f32> = bytes[tomada::audio::WAV_HEADER..].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    let t3 = |f: &mut dyn FnMut()| -> Value {
        let (times, _) = timed(3, || {
            f();
            ok(())
        })
        .unwrap();
        stats(&times)
    };
    let mut out = json!({ "profile": if cfg!(debug_assertions) { "dev" } else { "release" }, "pcm_floats": pcm.len() });
    out["peaks_ms"] = t3(&mut || {
        std::hint::black_box(tomada::audio::peaks(&pcm));
    });
    out["integrated_lufs_ms"] = t3(&mut || {
        std::hint::black_box(tomada::audio::integrated_lufs(&pcm, 48000));
    });
    out["levels_ms"] = t3(&mut || {
        std::hint::black_box(tomada::audio::levels(&pcm, 48000));
    });
    out["wav_bytes_ms"] = t3(&mut || {
        std::hint::black_box(tomada::audio::wav(&pcm, 48000));
    });
    out["sha256_of_the_wav_ms"] = t3(&mut || {
        std::hint::black_box(tomada::state::sha256_hex(&bytes));
    });
    out["write_the_wav_ms"] = t3(&mut || std::fs::write(root.join("micro.tmp"), &bytes).unwrap());
    let _ = std::fs::remove_file(root.join("micro.tmp"));
    // A preview's worth of the same.
    let short = &pcm[..(WORD_MS + 2 * MARGIN_MS) as usize * 48 * 2];
    out["preview_range_levels_ms"] = t3(&mut || {
        std::hint::black_box(tomada::audio::levels(short, 48000));
    });

    out["ffmpeg_version_spawn_ms"] = t3(&mut || drop(tomada::media::identity()));

    // Decoded sound as the cache keeps it: read one piece and check its hash.
    let mut pieces = Vec::new();
    if let Ok(shards) = std::fs::read_dir(root.join(".tomada-cache")) {
        for shard in shards.flatten().filter(|s| s.path().is_dir()) {
            pieces.extend(std::fs::read_dir(shard.path()).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "sound")));
        }
    }
    pieces.sort();
    let mut piece_ms = Vec::new();
    for path in pieces.iter().take(64) {
        let t = Instant::now();
        let body = std::fs::read(path).map_err(io)?;
        let hash = tomada::state::sha256_hex(&body[80.min(body.len())..]);
        let floats: Vec<f32> = body[80.min(body.len())..].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        std::hint::black_box((hash, floats));
        piece_ms.push(ms(t));
    }
    out["cache_pieces_on_disk"] = json!(pieces.len());
    out["read_and_check_one_cache_piece_ms"] = stats(&piece_ms);
    out["cache_piece_bytes"] = json!(pieces.first().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len()));

    // The decoder: the whole source, and a preview's worth 60 s in.
    let mut decoders = Vec::new();
    for (name, channels, _, _, _) in SOURCES {
        let Some(file) = std::fs::read_dir(root).map_err(io)?.flatten().map(|f| f.path()).find(|p| p.file_stem().is_some_and(|s| s == *name) && p.extension().is_some_and(|e| e != "toma")) else { continue };
        let (all, _) = timed(2, || tomada::media::decode_audio(&file, *channels, 0, SECONDS * 48000))?;
        let (part, _) = timed(3, || tomada::media::decode_audio(&file, *channels, 60 * 48000, 60 * 48000 + 26_400))?;
        let (first, _) = timed(3, || tomada::media::decode_audio(&file, *channels, 0, 26_400))?;
        let source = std::fs::read(&file).map_err(io)?;
        let (hash, _) = timed(3, || ok(tomada::state::sha256_hex(&source)))?;
        decoders.push(json!({ "file": file.file_name().unwrap().to_string_lossy(), "bytes": source.len(), "decode_90_s_ms": stats(&all), "decode_550_ms_at_60_s_ms": stats(&part), "decode_550_ms_at_0_s_ms": stats(&first), "sha256_of_the_file_ms": stats(&hash) }));
    }
    out["sources"] = json!(decoders);

    let conn = tomada::store::open(&root.join(P))?;
    let (open_ms, _) = timed(5, || tomada::store::open(&root.join(P)))?;
    let (replay_ms, replayed) = timed(5, || tomada::store::replay(&conn, None))?;
    let (load_ms, all) = timed(5, || tomada::store::revisions(&conn))?;
    let (hash_ms, _) = timed(200, || ok(tomada::state::state_hash(&replayed.1)))?;
    out["history"] = json!({
        "revisions": all.len(),
        "state_json_bytes": serde_json::to_vec(&replayed.1).map(|v| v.len()).unwrap_or(0),
        "open_project_ms": stats(&open_ms),
        "replay_ms": stats(&replay_ms),
        "of_which_reading_and_parsing_revisions_ms": stats(&load_ms),
        "one_state_hash_ms": stats(&hash_ms),
    });
    out["peak_rss_kb"] = json!(peak_rss_kb());
    Ok(out)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = || -> ! {
        eprintln!("usage: audio_bench fixture <dir>\n       audio_bench run <root> [--media <dir>] [--edits 40] [--history 10,100,500] [--full-reps 5]\n       audio_bench once <root> --what preview|full|measure|normalize|normalize_preview --expected <head> [--index k]\n       audio_bench history <root> --expected <head> [--history 10,100,500]\n       audio_bench micro <root>");
        std::process::exit(2);
    };
    let (Some(command), Some(dir)) = (args.first(), args.get(1)) else { usage() };
    let option = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let number = |name: &str, default: u64| option(name).map_or(default, |v| v.parse().unwrap_or_else(|_| usage()));
    let dir = PathBuf::from(dir);
    let result = match command.as_str() {
        "fixture" => Ok(json!({ "media": fixture(&dir) })),
        "run" => {
            let history: Vec<i64> = option("--history").unwrap_or_else(|| "10,100,500".into()).split(',').filter(|s| !s.is_empty()).map(|s| s.parse().unwrap_or_else(|_| usage())).collect();
            run(&dir, option("--media").map(PathBuf::from).as_deref(), number("--edits", 40), &history, number("--full-reps", 5) as usize)
        }
        "once" => once(&dir, &option("--what").unwrap_or_else(|| usage()), option("--expected").and_then(|v| v.parse().ok()).unwrap_or_else(|| usage()), number("--index", 0)),
        "history" => {
            let history: Vec<i64> = option("--history").unwrap_or_else(|| "10,100,500".into()).split(',').filter(|s| !s.is_empty()).map(|s| s.parse().unwrap_or_else(|_| usage())).collect();
            let expected = option("--expected").and_then(|v| v.parse().ok()).unwrap_or_else(|| usage());
            Workspace::new(&dir).and_then(|ws| {
                let mut b = Bench { ws, head: expected, counter: 900 };
                let rows = grow(&mut b, &dir, &history)?;
                Ok(json!({ "history": rows, "head": b.head, "peak_rss_kb": peak_rss_kb() }))
            })
        }
        "micro" => micro(&dir),
        _ => usage(),
    };
    match result {
        Ok(value) => println!("{}", serde_json::to_string_pretty(&value).unwrap()),
        Err(e) => fail(e),
    }
}
