//! A player's sound deep in a source starts from a seek (decision 0047).
//! PCM, FLAC and MP3 then give exactly the samples of a decode from the
//! start. AAC can differ where the encoder substituted noise: same spectrum
//! and loudness, different noise, and `exact` says so. The windows of one
//! play run join with no seam, and render_audio stays exact. Needs ffmpeg.

use std::path::{Path, PathBuf};
use std::process::Command;

use tomada::{audio, MixOptions, Op, Stream, Time, Workspace};

const P: &str = "deep.toma";
const R: i64 = 48000;

struct Root(PathBuf);

fn ffmpeg(args: &[&str], out: &Path) {
    let status = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).arg(out).status().expect("run ffmpeg");
    assert!(status.success());
}

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-deep-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sound = ["-f", "lavfi", "-i", "anoisesrc=d=20:c=pink:r=48000:a=0.2:seed=5", "-f", "lavfi", "-i", "sine=f=330:r=48000:d=20", "-filter_complex", "amix=inputs=2"];
        // FFmpeg's AAC encoder substitutes noise in the first seconds of this.
        ffmpeg(&[&sound[..], &["-c:a", "aac", "-ac", "2"]].concat(), &dir.join("noisy.m4a"));
        ffmpeg(&[&sound[..], &["-c:a", "libmp3lame", "-ac", "2"]].concat(), &dir.join("deep.mp3"));
        ffmpeg(&[&sound[..], &["-c:a", "pcm_s16le", "-ac", "2"]].concat(), &dir.join("deep.wav"));
        ffmpeg(&[&sound[..], &["-c:a", "flac", "-ac", "2"]].concat(), &dir.join("deep.flac"));
        Root(dir.canonicalize().unwrap())
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Sixteen seconds of one source on track 0.
fn build(ws: &mut Workspace, file: &str) -> i64 {
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(R as u32)).unwrap();
    let media = ws.media_import(P, file).unwrap().hash;
    let clip = Op::AddClip { id: Some("c".into()), media, stream: Stream::Audio, track: Some(0), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(16), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None };
    ws.edit_apply(P, 0, &[clip], None, None).unwrap().revision
}

fn floats(bytes: &[u8]) -> Vec<f32> {
    bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

fn base64_decode(text: &str) -> Vec<u8> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => panic!("not base64: {c}"),
    };
    let mut out = Vec::new();
    for chunk in text.as_bytes().chunks(4) {
        let pad = chunk.iter().filter(|c| **c == b'=').count();
        let n = chunk.iter().take(4 - pad).enumerate().fold(0u32, |n, (i, c)| n | (value(*c) as u32) << (18 - 6 * i));
        out.extend(&n.to_be_bytes()[1..4 - pad]);
    }
    out
}

/// Windows of one play run from `first`, joined, and whether each was exact.
fn play(ws: &mut Workspace, revision: i64, first: i64, windows: usize) -> (Vec<u8>, Vec<bool>) {
    let (mut joined, mut exact) = (Vec::new(), Vec::new());
    for k in 0..windows {
        let w = ws.render_pcm_window(P, revision, first + k as i64 * 24_000, 24_000, None, None, false).unwrap();
        joined.extend(base64_decode(&w.pcm));
        exact.push(w.exact);
    }
    (joined, exact)
}

/// The same range rendered from the start of every source.
fn reference(ws: &mut Workspace, first: i64, n: i64) -> Vec<u8> {
    let made = ws.render_audio(P, "ref.wav", &MixOptions { start: Some(Time::new(first, R).unwrap()), end: Some(Time::new(first + n, R).unwrap()), clean: true, overwrite: true, ..MixOptions::default() }).unwrap();
    std::fs::read(&made.path).unwrap()[audio::WAV_HEADER..].to_vec()
}

/// Energy in third-octave bands from 50 Hz to 20 kHz, in dB, of the left channel.
fn bands(pcm: &[f32]) -> Vec<f64> {
    const N: usize = 4096;
    let left: Vec<f64> = pcm.chunks_exact(2).map(|s| s[0] as f64).collect();
    let mut power = vec![0.0; N / 2];
    for block in left.chunks_exact(N) {
        let mut re: Vec<f64> = block.iter().enumerate().map(|(i, v)| v * (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / N as f64).cos())).collect();
        let mut im = vec![0.0; N];
        fft(&mut re, &mut im);
        for k in 0..N / 2 {
            power[k] += re[k] * re[k] + im[k] * im[k];
        }
    }
    let mut out = Vec::new();
    let mut low = 50.0f64;
    while low < 20_000.0 {
        let high = low * 2f64.powf(1.0 / 3.0);
        let (a, b) = ((low * N as f64 / R as f64) as usize, ((high * N as f64 / R as f64) as usize).max((low * N as f64 / R as f64) as usize + 1));
        out.push(10.0 * power[a..b.min(N / 2)].iter().sum::<f64>().max(1e-30).log10());
        low = high;
    }
    out
}

fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -2.0 * std::f64::consts::PI / len as f64;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (wr, wi) = ((angle * k as f64).cos(), (angle * k as f64).sin());
                let (a, b) = (start + k, start + k + len / 2);
                let (xr, xi) = (re[b] * wr - im[b] * wi, re[b] * wi + im[b] * wr);
                re[b] = re[a] - xr;
                im[b] = im[a] - xi;
                re[a] += xr;
                im[a] += xi;
            }
        }
        len <<= 1;
    }
}

#[test]
fn deep_pcm_flac_and_mp3_start_from_a_seek_and_are_exact() {
    for file in ["deep.wav", "deep.flac", "deep.mp3"] {
        let root = Root::new(&file.replace('.', "-"));
        let mut ws = Workspace::new(&root.0).unwrap();
        let revision = build(&mut ws, file);
        let first = 12 * R + 77;
        // A start a second past the run, asked right after it, reads on from its decoder.
        let ahead = first + 96_000 + R;
        // The references first, so nothing slow sits between the windows and the kept decoder expires.
        let (want, want_ahead) = (reference(&mut ws, first, 96_000), reference(&mut ws, ahead, 24_000));
        let before = ws.sound_decoders_started();
        let (got, exact) = play(&mut ws, revision, first, 4);
        let w = ws.render_pcm_window(P, revision, ahead, 24_000, None, None, false).unwrap();
        assert_eq!(ws.sound_decoders_started() - before, 1, "{file}: one seek for the whole play run and the skip ahead");
        assert_eq!(ws.play_runs(), 1, "{file}: started from a seek, not from the start");
        assert_eq!(exact, [true; 4], "{file}");
        assert_eq!(got, want, "{file}: the samples of a decode from the start");
        assert!(w.exact, "{file}");
        assert_eq!(base64_decode(&w.pcm), want_ahead, "{file}: exact after the skip");
    }
}

#[test]
fn aac_from_a_seek_differs_only_by_substituted_noise_and_joins_without_a_seam() {
    let root = Root::new("aac");
    let mut ws = Workspace::new(&root.0).unwrap();
    let revision = build(&mut ws, "noisy.m4a");
    // Where the encoder substituted noise, near the start: let the seek start there.
    ws.set_seek_depth(1);
    let first = 3 * R;
    let (got, exact) = play(&mut ws, revision, first, 2);
    assert_eq!(exact, [false, false], "AAC from a seek is never called exact");
    let want = reference(&mut ws, first, 48_000);
    assert_ne!(got, want, "this stretch has substituted noise, so the samples differ");
    let (g, w) = (floats(&got), floats(&want));
    let biggest = g.iter().zip(&w).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
    assert!(biggest < 0.1, "a different noise, not a different sound: {biggest}");
    for (i, (a, b)) in bands(&g).iter().zip(bands(&w)).enumerate() {
        if b > -60.0 {
            assert!((a - b).abs() <= 0.5, "band {i}: {a:.2} dB against {b:.2} dB");
        }
    }
    let (lg, lw) = (audio::integrated_lufs(&g, R as u32).unwrap(), audio::integrated_lufs(&w, R as u32).unwrap());
    assert!((lg - lw).abs() <= 0.1, "loudness {lg:.3} against {lw:.3} LUFS");

    // No seam: the two windows are one seek's samples, the same as one window of both from a new server.
    let mut fresh = Workspace::new(&root.0).unwrap();
    fresh.set_seek_depth(1);
    let whole = fresh.render_pcm_window(P, revision, first, 48_000, None, None, false).unwrap();
    assert_eq!(base64_decode(&whole.pcm), got, "windows of a play run join as one read");

    // Exports are untouched: render_audio of the range, cache on, is the clean one.
    let made = ws.render_audio(P, "export.wav", &MixOptions { start: Some(Time::new(first, R).unwrap()), end: Some(Time::new(first + 48_000, R).unwrap()), overwrite: true, ..MixOptions::default() }).unwrap();
    assert_eq!(std::fs::read(&made.path).unwrap()[audio::WAV_HEADER..], want[..], "render_audio decodes from the start");
}

#[test]
fn prewarming_deep_starts_the_play_run_and_windows_read_from_it() {
    let root = Root::new("warm");
    let mut ws = Workspace::new(&root.0).unwrap();
    let revision = build(&mut ws, "noisy.m4a");
    let first = 10 * R;
    let warmed = ws.audio_prewarm(P, revision, first, 3 * R, None).unwrap();
    assert!(!warmed.exact, "deep AAC is warmed from a seek");
    let started = ws.sound_decoders_started();
    for k in 0..6 {
        let w = ws.render_pcm_window(P, revision, first + k * 24_000, 24_000, None, None, false).unwrap();
        assert_eq!((w.sources.decoded, w.exact), (0, false), "window {k} is read from the warmed play run");
    }
    assert_eq!(ws.sound_decoders_started(), started, "no decoder started for the windows");
    // Shallow sound is still decoded from the start and exact.
    let w = ws.render_pcm_window(P, revision, 2 * R, 24_000, None, None, false).unwrap();
    assert!(w.exact);
    assert_eq!(base64_decode(&w.pcm), reference(&mut ws, 2 * R, 24_000));
}
