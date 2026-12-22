//! Media I/O through the `ffmpeg` and `ffprobe` programs. Tomada decides
//! which source frame and sample belongs at each output position; FFmpeg only
//! decodes, converts to RGB8 or float PCM, and encodes the result.
//!
//! `TOMADA_FFMPEG` and `TOMADA_FFPROBE` name the programs; the defaults are
//! found on `PATH`.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::contract::{AudioInfo, Code, Error, MediaInfo, Result, Time, VideoInfo};

/// Containers `media_import` accepts, by file extension.
pub const EXTENSIONS: &[&str] = &["mp4", "mov", "m4v", "mkv", "webm", "wav", "m4a", "mp3", "flac", "aac", "ogg"];

/// Colour conversion to RGB8 is part of the rendering profile.
fn to_rgb(matrix: Option<&str>) -> String {
    let read_as = matrix.map(|m| format!("in_color_matrix={m}:")).unwrap_or_default();
    format!("scale={read_as}flags=accurate_rnd+full_chroma_int+bitexact,format=rgb24")
}

/// The matrix, in the scaler's words, that a picture of `height` lines is read
/// with when its file says `said` ([`Index::matrix`]). What the file says is
/// passed on rather than left to the decoded frames: FFmpeg's VP8 decoder
/// calls every frame BT.601. A file that does not say is taken as Chromium
/// and Firefox take it. `None`: no YUV, or a matrix only the frames can name.
fn read_as(height: u32, said: Option<&str>) -> Option<&'static str> {
    match said? {
        "unknown" if height >= HD => Some("bt709"),
        "unknown" | "smpte170m" | "bt470bg" => Some("bt601"),
        "bt709" => Some("bt709"),
        "fcc" => Some("fcc"),
        "smpte240m" => Some("smpte240m"),
        "bt2020nc" => Some("bt2020"),
        _ => None,
    }
}

/// From this many lines on, a video that does not say is BT.709; below, BT.601.
pub const HD: u32 = 720;

fn err(msg: impl Into<String>) -> Error {
    Error::new(Code::Media, msg)
}

fn program(var: &str, default: &str) -> String {
    std::env::var(var).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| default.to_string())
}

fn ffmpeg() -> Command {
    let mut c = Command::new(program("TOMADA_FFMPEG", "ffmpeg"));
    c.args(["-hide_banner", "-nostdin", "-v", "error"]);
    c
}

fn spawn(mut c: Command) -> Result<Child> {
    // A desktop app has no console. Without this, Windows opens a console
    // window for every decoder the engine starts.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    let name = c.get_program().to_string_lossy().into_owned();
    c.spawn().map_err(|e| err(format!("cannot run {name:?}: {e}. Install FFmpeg or set TOMADA_FFMPEG and TOMADA_FFPROBE")))
}

/// Run to completion and return stdout, or the program's own error text.
fn output(mut c: Command, what: &str) -> Result<Vec<u8>> {
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let out = spawn(c)?.wait_with_output().map_err(|e| err(format!("{what}: {e}")))?;
    if !out.status.success() {
        return Err(err(format!("{what} failed: {}", String::from_utf8_lossy(&out.stderr).trim())));
    }
    Ok(out.stdout)
}

/// Names the decoder: a hash of everything `ffmpeg -version` prints, which
/// covers its version, its libraries and how it was built. Decoded frames
/// kept for later are only reused by the same decoder.
pub fn identity() -> Result<String> {
    let mut c = Command::new(program("TOMADA_FFMPEG", "ffmpeg"));
    c.arg("-version");
    Ok(crate::state::sha256_hex(&output(c, "ffmpeg -version")?))
}

/// The decoder program as a file: where it is, how large and when it was last
/// written. `None` when it cannot be found by name alone. Cheap, and enough to
/// tell that the program has not been replaced since its identity was read.
pub fn stamp() -> Option<String> {
    let name = program("TOMADA_FFMPEG", "ffmpeg");
    let file = if name.contains(std::path::MAIN_SEPARATOR) {
        std::path::PathBuf::from(&name)
    } else {
        // On Windows the program is found under its name with `.exe`.
        let names = [name.clone(), format!("{name}{}", std::env::consts::EXE_SUFFIX)];
        std::env::split_paths(&std::env::var_os("PATH")?).flat_map(|dir| names.iter().map(move |n| dir.join(n)).collect::<Vec<_>>()).find(|file| file.is_file())?
    };
    let file = std::fs::canonicalize(file).ok()?;
    let meta = std::fs::metadata(&file).ok()?;
    let written = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some(format!("{}\n{}\n{written}", file.display(), meta.len()))
}

/// What the timeline needs to pick a source frame: every video frame's
/// presentation timestamp, in units of `time_base` seconds, in display order.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Index {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_base: Option<Time>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pts: Vec<i64>,
    /// The matrix the file says its colours were made with, in FFmpeg's
    /// words; `unknown` when it does not say. Absent: not looked at, as in a
    /// project from before this was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matrix: Option<String>,
}

/// Whether how `video` is read turns on what its file says of its matrix.
/// Below [`HD`] lines the decoded frames tell as much, except of VP8.
pub fn asks_matrix(video: &VideoInfo) -> bool {
    video.height >= HD || video.codec == "vp8"
}

/// What files say of their videos' matrices, for indexes made before that
/// was kept, in the order given and several at once.
pub fn matrices(files: &[PathBuf]) -> Result<Vec<String>> {
    let (next, said) = (std::sync::atomic::AtomicUsize::new(0), std::sync::Mutex::new(Vec::new()));
    std::thread::scope(|scope| {
        for _ in 0..files.len().min(side_by_side()) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(file) = files.get(i) else { break };
                let one = matrix(file);
                said.lock().unwrap_or_else(|e| e.into_inner()).push((i, one));
            });
        }
    });
    let mut said = said.into_inner().unwrap_or_else(|e| e.into_inner());
    said.sort_by_key(|(i, _)| *i);
    said.into_iter().map(|(_, one)| one).collect()
}

fn matrix(file: &Path) -> Result<String> {
    let mut c = Command::new(program("TOMADA_FFPROBE", "ffprobe"));
    c.args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=color_space", "-of", "json"]).arg(file);
    let said: Value = serde_json::from_slice(&output(c, "ffprobe")?).map_err(|e| err(format!("ffprobe output is unreadable: {e}")))?;
    Ok(matrix_of(&said["streams"][0]))
}

fn matrix_of(stream: &Value) -> String {
    stream["color_space"].as_str().unwrap_or("unknown").to_string()
}

impl Index {
    /// The frame on screen at source time `s`: the last one whose timestamp
    /// is not after `s`. Before the first frame, the first.
    pub fn frame_at(&self, s: Time) -> Result<i64> {
        let tb = self.time_base.ok_or_else(|| Error::new(Code::Corrupt, "media index has no video time base"))?;
        let ticks = s.over(tb)?.floor();
        Ok(self.pts.partition_point(|p| *p <= ticks).max(1) as i64 - 1)
    }

    /// The source time of a frame, by its own timestamp.
    pub fn time_of(&self, frame: i64) -> Result<Time> {
        let tb = self.time_base.ok_or_else(|| Error::new(Code::Corrupt, "media index has no video time base"))?;
        let pts = usize::try_from(frame).ok().and_then(|i| self.pts.get(i)).ok_or_else(|| Error::new(Code::Corrupt, format!("media index has no frame {frame}")))?;
        Time::int(*pts).times(tb)
    }

    /// The frame whose timestamp is nearest to source time `s`, the earlier of two as near.
    pub fn frame_near(&self, s: Time) -> Result<i64> {
        let i = self.frame_at(s)?;
        if i + 1 >= self.pts.len() as i64 {
            return Ok(i);
        }
        let (before, after) = (s.minus(self.time_of(i)?)?, self.time_of(i + 1)?.minus(s)?);
        Ok(if after < before { i + 1 } else { i })
    }
}

fn rational(v: &Value) -> Option<Time> {
    Time::parse(&v.as_str()?.replace(':', "/"))
}

/// Codecs whose every packet the decoder turns into exactly one frame, with
/// the packet's own timestamp, so the video's frame times can be read from
/// its packets without decoding a picture. A codec not listed here, such as
/// VP8 with its hidden frames or MPEG-4 Part 2 with packed B-frames, is
/// decoded to list its frames.
const ONE_FRAME_PER_PACKET: &[&str] = &["h264", "hevc", "prores", "ffv1", "mjpeg", "dnxhd", "png", "qtrle"];

/// Every video frame's timestamp in display order, by decoding the whole
/// stream: what the decoder gives is what is listed. Slow: as long as
/// decoding every picture.
#[doc(hidden)]
pub fn frame_times(file: &Path) -> Result<Vec<i64>> {
    let mut c = Command::new(program("TOMADA_FFPROBE", "ffprobe"));
    c.args(["-v", "error", "-select_streams", "v:0", "-show_entries", "frame=best_effort_timestamp", "-of", "csv=p=0"]).arg(file);
    let listing = String::from_utf8_lossy(&output(c, "ffprobe")?).into_owned();
    let mut pts = Vec::new();
    for line in listing.lines().map(|l| l.trim().trim_end_matches(',')).filter(|l| !l.is_empty()) {
        pts.push(line.parse::<i64>().map_err(|_| err(format!("video frame {} has no timestamp", pts.len())))?);
    }
    Ok(pts)
}

/// Every video frame's timestamp in display order, read from the packets
/// the container holds, without decoding: the timestamps of the packets
/// not marked to be discarded, sorted. `None` when that cannot be trusted
/// to equal [`frame_times`]: a packet without a timestamp, two with the
/// same one, or none at all. A demux pass: about a second for ten minutes of 720p.
#[doc(hidden)]
pub fn packet_times(file: &Path) -> Result<Option<Vec<i64>>> {
    let mut c = Command::new(program("TOMADA_FFPROBE", "ffprobe"));
    c.args(["-v", "error", "-select_streams", "v:0", "-show_entries", "packet=pts,flags", "-of", "csv=p=0"]).arg(file);
    let listing = String::from_utf8_lossy(&output(c, "ffprobe")?).into_owned();
    let mut pts = Vec::new();
    for line in listing.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (time, flags) = line.split_once(',').unwrap_or((line, ""));
        if flags.contains('D') {
            continue;
        }
        match time.parse::<i64>() {
            Ok(t) => pts.push(t),
            Err(_) => return Ok(None),
        }
    }
    pts.sort_unstable();
    if pts.is_empty() || pts.windows(2).any(|w| w[1] == w[0]) {
        return Ok(None);
    }
    Ok(Some(pts))
}

/// An audio stream's sample rate, channels and start time, as ffprobe
/// lists them, or why they cannot be used.
fn audio_fields(s: &Value) -> Result<(u32, u32, Time)> {
    let sample_rate = s["sample_rate"].as_str().and_then(|r| r.parse::<u32>().ok()).filter(|r| *r > 0).ok_or_else(|| err("the audio stream has no sample rate"))?;
    let channels = s["channels"].as_u64().filter(|c| *c > 0 && *c <= u32::MAX as u64).ok_or_else(|| err("the audio stream has no channels"))? as u32;
    let start = match (s["start_pts"].as_i64(), rational(&s["time_base"])) {
        (Some(pts), Some(tb)) => Time::int(pts).times(tb).map_err(|_| err("the audio stream's start time is out of range"))?,
        _ => Time::ZERO,
    };
    Ok((sample_rate, channels, start))
}

/// The decode counting a probe's sound samples, stopped and waited for
/// when dropped before [`Counting::finish`] takes its count.
struct Counting {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    handle: Option<std::thread::JoinHandle<Result<u64>>>,
}

impl Counting {
    /// The count, waiting for it. `None` when none was started.
    fn finish(&mut self) -> Option<Result<u64>> {
        let handle = self.handle.take()?;
        Some(handle.join().unwrap_or_else(|_| Err(err("counting audio samples failed"))))
    }
}

impl Drop for Counting {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            let _ = handle.join();
        }
    }
}

/// Read a file's streams and index its video timestamps. The video's frame
/// times come from its packets when its codec allows (see
/// [`ONE_FRAME_PER_PACKET`]) and from decoding it otherwise; the sound is
/// decoded to count its samples, side by side with the video.
pub fn probe(file: &Path, hash: &str, name: &str, path: &str, bytes: u64) -> Result<(MediaInfo, Index)> {
    let mut c = Command::new(program("TOMADA_FFPROBE", "ffprobe"));
    c.args(["-v", "error", "-show_streams", "-of", "json"]).arg(file);
    let streams: Value = serde_json::from_slice(&output(c, "ffprobe")?).map_err(|e| err(format!("ffprobe output is unreadable: {e}")))?;
    let streams = streams["streams"].as_array().cloned().unwrap_or_default();
    let first = |kind: &str| streams.iter().find(|s| s["codec_type"] == kind && s["disposition"]["attached_pic"] != 1);
    let text = |s: &Value, key: &str| s[key].as_str().unwrap_or("").to_string();
    let mut warnings = Vec::new();
    let mut index = Index::default();

    // The sound's fields are checked before anything is started, and its
    // samples are counted while the video is indexed. The count is stopped
    // and waited for on any early return: no decode outlives the probe.
    let fields = first("audio").map(audio_fields).transpose()?;
    let mut counting = Counting { stop: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)), handle: None };
    if let Some((_, channels, _)) = fields {
        let (file, stop) = (file.to_path_buf(), counting.stop.clone());
        counting.handle = Some(std::thread::spawn(move || count_samples_until(&file, channels, &stop)));
    }
    let video = (|| -> Result<Option<VideoInfo>> { Ok(match first("video") {
        None => None,
        Some(s) => {
            let tb = rational(&s["time_base"]).filter(|t| t.is_positive()).ok_or_else(|| err("the video stream has no time base"))?;
            let from_packets = match ONE_FRAME_PER_PACKET.contains(&s["codec_name"].as_str().unwrap_or("")) && !packets_off() {
                true => packet_times(file)?,
                false => None,
            };
            let pts = match from_packets {
                Some(pts) => pts,
                None => frame_times(file)?,
            };
            if pts.is_empty() {
                return Err(err("the video stream has no frames"));
            }
            if pts.windows(2).any(|w| w[1] <= w[0]) {
                return Err(err("video timestamps do not increase from frame to frame; this file is not supported"));
            }
            let nominal = [&s["r_frame_rate"], &s["avg_frame_rate"]].into_iter().filter_map(rational).find(|r| r.is_positive());
            // The last frame lasts as long as the one before it, or one nominal frame.
            let last = match (pts.len(), nominal) {
                (n, _) if n > 1 => pts[n - 1] - pts[n - 2],
                (_, Some(rate)) => Time::int(1).over(rate)?.over(tb)?.ceil().max(1),
                _ => 1,
            };
            let ticks = |t: i64| Time::int(t).times(tb);
            let size = |key: &str| s[key].as_u64().filter(|v| (1..=8192).contains(v)).map(|v| v as u32).ok_or_else(|| err(format!("video {key} is outside 1..8192")));
            let rotated = s["side_data_list"].as_array().is_some_and(|l| l.iter().any(|d| d["rotation"].as_i64().unwrap_or(0) != 0));
            if rotated {
                warnings.push("the file carries a rotation tag, which is ignored: frames are used as stored".to_string());
            }
            if s["sample_aspect_ratio"].as_str().is_some_and(|a| a != "1:1" && a != "0:1") {
                warnings.push("pixels are not square; the stored pixel grid is used as is".to_string());
            }
            let nominal = nominal.unwrap_or(Time::ZERO);
            let deltas: Vec<i64> = pts.windows(2).map(|w| w[1] - w[0]).collect();
            if deltas.iter().any(|d| *d != deltas[0]) {
                warnings.push("frame times are irregular (variable frame rate); each frame is shown from its own timestamp".to_string());
            }
            let info = VideoInfo {
                width: size("width")?,
                height: size("height")?,
                frames: pts.len() as u64,
                frame_rate: nominal,
                codec: text(s, "codec_name"),
                start: ticks(pts[0])?,
                end: ticks(pts[pts.len() - 1] + last)?,
            };
            index = Index { time_base: Some(tb), pts, matrix: Some(matrix_of(s)) };
            Some(info)
        }
    }) })();
    let video = video?;

    let audio = match (first("audio"), fields) {
        (Some(s), Some((sample_rate, channels, start))) => {
            let samples = counting.finish().unwrap_or_else(|| count_samples(file, channels))?;
            Some(AudioInfo { sample_rate, channels, samples, codec: text(s, "codec_name"), start, end: start.plus(Time::new(samples as i64, sample_rate as i64).unwrap())? })
        }
        _ => None,
    };
    if video.is_none() && audio.is_none() {
        return Err(err("the file has no video or audio stream"));
    }
    Ok((MediaInfo { hash: hash.to_string(), name: name.to_string(), path: path.to_string(), bytes, video, audio, warnings }, index))
}

fn audio_command(file: &Path, filter: Option<String>) -> Command {
    let mut c = ffmpeg();
    c.arg("-i").arg(file).args(["-map", "0:a:0"]);
    if let Some(filter) = filter {
        c.args(["-af", &filter]);
    }
    c.args(["-f", "f32le", "-"]);
    c
}

/// `TOMADA_INDEX=decode` lists every video's frames by decoding it, as
/// before packets were read. For comparing the two.
fn packets_off() -> bool {
    std::env::var("TOMADA_INDEX").is_ok_and(|v| v == "decode")
}

fn count_samples(file: &Path, channels: u32) -> Result<u64> {
    count_samples_until(file, channels, &std::sync::atomic::AtomicBool::new(false))
}

/// [`count_samples`] that stops, ending its FFmpeg process, once `stop` is set.
fn count_samples_until(file: &Path, channels: u32, stop: &std::sync::atomic::AtomicBool) -> Result<u64> {
    let mut c = audio_command(file, None);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = spawn(c)?;
    let mut stdout = child.stdout.take().unwrap();
    let (mut total, mut buf) = (0u64, vec![0u8; 1 << 16]);
    loop {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err("counting audio samples was stopped"));
        }
        match stdout.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => total += n as u64,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(err(format!("decoding audio: {e}")));
            }
        }
    }
    let out = child.wait_with_output().map_err(|e| err(format!("decoding audio: {e}")))?;
    if !out.status.success() {
        return Err(err(format!("decoding audio failed: {}", String::from_utf8_lossy(&out.stderr).trim())));
    }
    Ok(total / (4 * channels as u64))
}

/// Decode a file's whole sound once, at its own rate and with all its
/// channels, handing `each` interleaved floats as they come: whole samples,
/// in order from the first. `each` may stop the decode by failing; the
/// FFmpeg process is then ended and its error returned.
pub fn stream_audio(file: &Path, channels: u32, mut each: impl FnMut(&[f32]) -> Result<()>) -> Result<()> {
    let mut c = audio_command(file, None);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = spawn(c)?;
    let mut stdout = child.stdout.take().unwrap();
    // FFmpeg's messages, read aside so a chatty decoder cannot stall on a full pipe.
    let mut stderr = child.stderr.take().unwrap();
    let errors = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    let per = channels.max(1) as usize * 4;
    let mut buf = vec![0u8; per * 16384];
    let mut floats = Vec::with_capacity(buf.len() / 4);
    let fed = loop {
        let n = match read_full(&mut stdout, &mut buf) {
            Ok(n) => n,
            Err(e) => break Err(err(format!("decoding audio: {e}"))),
        };
        floats.clear();
        floats.extend(buf[..n / per * per].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])));
        if let Err(e) = each(&floats) {
            break Err(e);
        }
        if n < buf.len() {
            break Ok(());
        }
    };
    if fed.is_err() {
        let _ = child.kill();
    }
    drop(stdout);
    let status = child.wait().map_err(|e| err(format!("decoding audio: {e}")));
    let text = errors.join().unwrap_or_default();
    fed?;
    if !status?.success() {
        return Err(err(format!("decoding audio failed: {}", text.trim())));
    }
    Ok(())
}

/// Decode source samples `first .. end` (per channel, zero-based, in decode
/// order) to interleaved stereo floats. Mono is copied to both channels.
/// Samples before the start and past the end of the stream are silence.
pub fn decode_audio(file: &Path, channels: u32, first: i64, end: i64) -> Result<Vec<f32>> {
    if first < 0 {
        let mut out = vec![0.0; (end.min(0) - first).max(0) as usize * 2];
        if end > 0 {
            out.extend(decode_audio(file, channels, 0, end)?);
        }
        return Ok(out);
    }
    let want = (end - first).max(0) as usize;
    let bytes = output(audio_command(file, Some(format!("atrim=start_sample={first}:end_sample={end}"))), "decoding audio")?;
    let mut out = to_stereo(&bytes, channels);
    // Past the end of the stream is silence.
    out.resize(want * 2, 0.0);
    Ok(out)
}

/// How much just-read sound a [`SoundReader`] keeps, in samples per channel,
/// so a request that starts a little before where the last one ended (a
/// resampler's halo, a window that overlaps the last) still reads on.
const SOUND_TAIL: usize = 16384;

/// An FFmpeg process decoding a file's sound from the start, as
/// [`decode_audio`] does, left waiting part-way through: a request for
/// samples further on reads on from it instead of decoding everything
/// before them again. The samples are the same either way, since both count
/// every sample the decoder gives from the start of the stream.
///
/// A compressed stream cannot be entered part-way with the same samples:
/// AAC's noise substitution, for one, draws on a generator whose state
/// depends on everything decoded before. So a read deep into a file costs a
/// decode from the start once, and reading on from there costs only what is new.
pub struct SoundReader {
    child: Child,
    stdout: ChildStdout,
    file: PathBuf,
    channels: u32,
    /// The next sample the decoder gives.
    at: i64,
    /// Interleaved stereo of the samples just before `at`, at most [`SOUND_TAIL`].
    tail: Vec<f32>,
    /// For a decoder started by a seek: how many samples the stream has, so
    /// a seek that lands past the end is an error and not silence.
    samples: Option<i64>,
}

impl SoundReader {
    /// A decoder whose first sample is `first`, at least 0.
    pub fn open(file: &Path, channels: u32, first: i64) -> Result<SoundReader> {
        let mut c = audio_command(file, Some(format!("atrim=start_sample={}", first.max(0))));
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = spawn(c)?;
        let stdout = child.stdout.take().unwrap();
        Ok(SoundReader { child, stdout, file: file.to_path_buf(), channels, at: first.max(0), tail: Vec::new(), samples: None })
    }

    /// The file it decodes.
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// The next sample it gives.
    pub fn at(&self) -> i64 {
        self.at
    }

    /// A decoder whose first sample is `first`, started by seeking to
    /// `preroll` seconds before it rather than decoding from the start of
    /// the file. `offset` is the stream's first sample in its own timestamps
    /// (its start time times the sample rate), so sample `n` is the one
    /// stamped `offset + n`. The decoder settles during the preroll, which
    /// is dropped.
    ///
    /// For PCM, FLAC and MP3 the samples are those of a decode from the
    /// start. For AAC they are too, except where the encoder substituted
    /// noise for a band: the noise drawn there differs, because its
    /// generator depends on everything decoded before.
    pub fn open_seek(file: &Path, channels: u32, first: i64, offset: i64, rate: u32, samples: i64, preroll: f64) -> Result<SoundReader> {
        let at = (offset + first) as f64 / rate as f64 - preroll;
        if at <= 0.0 {
            return SoundReader::open(file, channels, first);
        }
        let mut c = ffmpeg();
        // Timestamps as the file has them, so the trim below counts from the stream's own first sample.
        c.args(["-ss", &format!("{at:.6}"), "-copyts"]).arg("-i").arg(file);
        c.args(["-map", "0:a:0", "-af", &format!("atrim=start_pts={}", offset + first), "-f", "f32le", "-"]);
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = spawn(c)?;
        let stdout = child.stdout.take().unwrap();
        Ok(SoundReader { child, stdout, file: file.to_path_buf(), channels, at: first, tail: Vec::new(), samples: Some(samples) })
    }

    /// True when samples from `first` on can be read from here: they lie
    /// ahead, or in the tail just read.
    pub fn serves(&self, first: i64) -> bool {
        first >= self.at - (self.tail.len() / 2) as i64
    }

    /// Samples `first .. end` as interleaved stereo, exactly as
    /// [`decode_audio`] gives them. `first` must be [served](SoundReader::serves).
    /// Returns whether the decoder has more to give, so is worth keeping.
    pub fn read(&mut self, first: i64, end: i64) -> Result<(Vec<f32>, bool)> {
        let want = (end - first).max(0) as usize;
        let mut out = Vec::with_capacity(want * 2);
        let held = (self.tail.len() / 2) as i64;
        if first < self.at {
            let from = (first - (self.at - held)) as usize;
            let upto = ((end.min(self.at) - (self.at - held)) as usize).max(from);
            out.extend_from_slice(&self.tail[from * 2..upto * 2]);
        }
        let mut skip = (first - self.at).max(0) as usize;
        let mut more = true;
        let per = self.channels.max(1) as usize * 4;
        let mut buf = vec![0u8; per * 8192];
        let mut fresh: Vec<f32> = Vec::new();
        while out.len() < want * 2 || skip > 0 {
            let need = if skip > 0 { skip.min(8192) } else { (want - out.len() / 2).min(8192) };
            let bytes = &mut buf[..need * per];
            match read_full(&mut self.stdout, bytes) {
                Ok(n) if n == bytes.len() => {}
                Ok(n) => {
                    // The end of the stream, or a failure: FFmpeg's exit says which.
                    let status = self.child.wait().map_err(|e| err(format!("decoding audio: {e}")))?;
                    if !status.success() {
                        // Run it the plain way, for FFmpeg's own account of what went wrong.
                        decode_audio(&self.file, self.channels, first, end)?;
                        return Err(err("decoding audio failed"));
                    }
                    more = false;
                    let got = n / per;
                    if let Some(samples) = self.samples.filter(|s| self.at + (got as i64) < *s) {
                        return Err(err(format!("a decode started by a seek ended at sample {} of {samples}", self.at + got as i64)));
                    }
                    let stereo = to_stereo(&bytes[..got * per], self.channels);
                    if skip > 0 {
                        self.remember(&stereo);
                    } else {
                        fresh.extend_from_slice(&stereo);
                        out.extend_from_slice(&stereo);
                    }
                    self.at += got as i64;
                    // Past the end of the stream is silence.
                    out.resize(want * 2, 0.0);
                    break;
                }
                Err(e) => return Err(err(format!("decoding audio: {e}"))),
            }
            let stereo = to_stereo(bytes, self.channels);
            self.at += need as i64;
            if skip > 0 {
                skip -= need;
                self.remember(&stereo);
            } else {
                fresh.extend_from_slice(&stereo);
                out.extend_from_slice(&stereo);
            }
        }
        self.remember(&fresh);
        Ok((out, more))
    }

    fn remember(&mut self, stereo: &[f32]) {
        self.tail.extend_from_slice(stereo);
        let extra = self.tail.len().saturating_sub(SOUND_TAIL * 2);
        self.tail.drain(..extra);
    }
}

impl Drop for SoundReader {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Read until `buf` is full or the stream ends; how much was read.
fn read_full(r: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// Little-endian float samples, one or two channels, to interleaved stereo:
/// mono goes to both sides. A file of more channels cannot be placed.
fn to_stereo(bytes: &[u8], channels: u32) -> Vec<f32> {
    let flat = bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    match channels {
        1 => flat.flat_map(|v| [v, v]).collect(),
        _ => {
            let mut out: Vec<f32> = flat.collect();
            out.truncate(out.len() / 2 * 2);
            out
        }
    }
}

/// Where FFmpeg may start decoding to reach a run of frames, and the
/// timestamps of the run's first and last frame, in the stream's time base.
#[derive(Clone, Debug, PartialEq)]
pub struct Seek {
    /// Seconds, as `-ss` takes them: at or just before the first frame.
    at: String,
    first_pts: i64,
    last_pts: i64,
}

impl Index {
    /// How to reach frames `first ..= last` without decoding from the start
    /// of the file. None for a run that begins the file, for an index
    /// without timestamps, and when `TOMADA_SEEK=0` turns seeking off.
    pub fn seek(&self, first: i64, last: i64) -> Option<Seek> {
        static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if first <= 0 || *OFF.get_or_init(|| std::env::var("TOMADA_SEEK").is_ok_and(|v| v == "0")) {
            return None;
        }
        let tb = self.time_base?;
        let (first_pts, last_pts) = (*self.pts.get(first as usize)?, *self.pts.get(last.max(first) as usize)?);
        // Whole microseconds, rounded down, so the seek never lands after the frame.
        let micros = (first_pts as i128 * tb.num() as i128 * 1_000_000).div_euclid(tb.den() as i128);
        let at = format!("{}{}.{:06}", if micros < 0 { "-" } else { "" }, micros.abs() / 1_000_000, micros.abs() % 1_000_000);
        Some(Seek { at, first_pts, last_pts })
    }
}

/// Name `file` as an input of `c`, and give the filter that passes its
/// frames `first ..= last` and no others.
fn pick(c: &mut Command, file: &Path, first: i64, last: i64, seek: Option<&Seek>) -> String {
    c.arg("-noautorotate");
    let pick = match seek {
        // Timestamps as the file has them, and a seek to one of them, not to an offset from the file's start.
        Some(s) => {
            c.args(["-copyts", "-seek_timestamp", "1", "-noaccurate_seek", "-ss", &s.at]);
            format!("select='st(0\\,max(ld(0)\\,eq(pts\\,{})))*lte(pts\\,{})'", s.first_pts, s.last_pts)
        }
        None => format!("select='between(n\\,{first}\\,{last})'"),
    };
    c.arg("-i").arg(file);
    pick
}

/// One frame wanted of one file, for [`frames_at_once`].
pub struct Wanted {
    pub file: PathBuf,
    pub width: u32,
    pub height: u32,
    pub frame: i64,
    pub seek: Option<Seek>,
    /// What the file says of its colours ([`Index::matrix`]).
    pub matrix: Option<String>,
}

/// Files one FFmpeg reads for [`frames_at_once`], and how many of them run
/// side by side. Starting the program costs far more than decoding a small
/// frame, so files share one.
const SHARED: usize = 8;
const SIDE_BY_SIDE: usize = 8;
/// The most bytes of RGB8 one FFmpeg stacks; a frame larger than that has it to itself.
const STACKED: usize = 32 << 20;

/// How many run side by side here: half the processor's threads at most, as
/// each also has the program's own start to get through.
fn side_by_side() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, SIDE_BY_SIDE)
}

/// One frame of each of many files as opaque RGBA8, in the order asked for:
/// the pixels a [`FrameReader`] gives, without a process for each. Beside the
/// frames themselves it holds at most [`STACKED`] bytes for each process, or
/// one frame where that is more.
pub fn frames_at_once(wanted: &[Wanted]) -> Result<Vec<Vec<u8>>> {
    // Frames of one width are stacked into one picture, exactly as they are.
    let mut widths: std::collections::BTreeMap<u32, Vec<usize>> = Default::default();
    wanted.iter().enumerate().for_each(|(i, w)| widths.entry(w.width).or_default().push(i));
    let size = |i: usize| wanted[i].width as usize * wanted[i].height as usize * 3;
    let mut batches: Vec<Vec<usize>> = Vec::new();
    for of in widths.values() {
        let (mut batch, mut bytes) = (Vec::new(), 0);
        for i in of {
            if !batch.is_empty() && (batch.len() == SHARED || bytes + size(*i) > STACKED) {
                batches.push(std::mem::take(&mut batch));
                bytes = 0;
            }
            batch.push(*i);
            bytes += size(*i);
        }
        batches.push(batch);
    }
    let (next, made) = (std::sync::atomic::AtomicUsize::new(0), std::sync::Mutex::new(vec![None; wanted.len()]));
    std::thread::scope(|scope| {
        for _ in 0..batches.len().min(side_by_side()) {
            scope.spawn(|| {
                while let Some(batch) = batches.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let of: Vec<&Wanted> = batch.iter().map(|i| &wanted[*i]).collect();
                    // Whatever a batch cannot do is read file by file below, which also says what is wrong.
                    let Some(stacked) = stacked(&of) else { continue };
                    let mut rest = &stacked[..];
                    for i in batch {
                        let (frame, after) = rest.split_at(size(*i));
                        let frame = crate::image::rgba_of(frame);
                        made.lock().unwrap_or_else(|e| e.into_inner())[*i] = Some(frame);
                        rest = after;
                    }
                }
            });
        }
    });
    let made = made.into_inner().unwrap_or_else(|e| e.into_inner());
    made.into_iter()
        .zip(wanted)
        .map(|(made, w)| match made {
            Some(frame) => Ok(frame),
            None => FrameReader::open(&w.file, w.width, w.height, w.frame, w.frame, w.seek.as_ref(), w.matrix.as_deref())?.frame(w.frame).map(crate::image::rgba_of),
        })
        .collect()
}

/// The frames wanted of files of one width, one above the other. `None`
/// when they do not come out whole.
fn stacked(wanted: &[&Wanted]) -> Option<Vec<u8>> {
    let mut c = ffmpeg();
    let (mut graph, mut names) = (String::new(), String::new());
    for (i, w) in wanted.iter().enumerate() {
        c.args(["-threads", "1"]);
        let pick = pick(&mut c, &w.file, w.frame, w.frame, w.seek.as_ref());
        // At one time, so that the stack has them all in its first picture.
        graph += &format!("[{i}:v:0]{pick},{},setpts=0[v{i}];", to_rgb(read_as(w.height, w.matrix.as_deref())));
        names += &format!("[v{i}]");
    }
    let stack = if wanted.len() > 1 { format!("vstack=inputs={}", wanted.len()) } else { "null".into() };
    c.args(["-filter_complex_threads", "1", "-filter_complex", &format!("{graph}{names}{stack}[out]")]);
    c.args(["-map", "[out]", "-fps_mode", "passthrough", "-frames:v", "1", "-f", "rawvideo", "-"]);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = spawn(c).ok()?;
    let mut out = Vec::new();
    let read = child.stdout.take()?.read_to_end(&mut out);
    let whole: usize = wanted.iter().map(|w| w.width as usize * w.height as usize * 3).sum();
    (child.wait().ok()?.success() && read.is_ok() && out.len() == whole).then_some(out)
}

/// How far ahead of its position a kept decoder is read forward rather than
/// replaced by a new one that seeks, in frames.
pub const WARM_REACH: i64 = 90;
/// How many frames past a single preview frame a decoder is opened for, so
/// that the frames after it are already on their way.
pub const LOOK_AHEAD: i64 = 240;

/// Decodes a run of source video frames in order as packed RGB8.
pub struct FrameReader {
    child: Arc<Mutex<Child>>,
    /// Set when nobody wants more of it, from whichever thread.
    ended: Arc<AtomicBool>,
    stdout: ChildStdout,
    first: i64,
    /// Index of the frame held in `frame`; `first - 1` before any read.
    at: i64,
    last: i64,
    frame: Vec<u8>,
    /// Set while the decoder was started part-way into the file: what it
    /// takes to start again from the beginning if the seek did not arrive.
    sought: Option<PathBuf>,
    /// The matrix its colours are read with; see [`read_as`].
    matrix: Option<&'static str>,
}

impl FrameReader {
    /// Frames `first ..= last`, zero-based in display order, untouched by
    /// any frame-rate conversion.
    ///
    /// Without `seek`, FFmpeg decodes from the start of the file and counts
    /// frames. With it, FFmpeg starts at the keyframe at or before the first
    /// frame and passes frames by their timestamps, beginning only once it
    /// has seen the first frame's own. They are the same frames either way.
    /// If a seek lands somewhere that never shows that timestamp, nothing is
    /// passed and the reader starts again from the beginning of the file.
    ///
    /// `matrix` is what the file says of its colours ([`Index::matrix`]).
    pub fn open(file: &Path, width: u32, height: u32, first: i64, last: i64, seek: Option<&Seek>, matrix: Option<&str>) -> Result<FrameReader> {
        FrameReader::start(file, width, height, first, last, seek, read_as(height, matrix))
    }

    fn start(file: &Path, width: u32, height: u32, first: i64, last: i64, seek: Option<&Seek>, matrix: Option<&'static str>) -> Result<FrameReader> {
        let mut c = ffmpeg();
        let pick = pick(&mut c, file, first, last, seek);
        // The count matters: without it FFmpeg holds the last selected frame
        // until another arrives, which is the end of the file.
        let count = (last - first + 1).max(1).to_string();
        c.args(["-map", "0:v:0", "-vf", &format!("{pick},{}", to_rgb(matrix)), "-fps_mode", "passthrough", "-frames:v", &count, "-f", "rawvideo", "-"]);
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = spawn(c)?;
        let stdout = child.stdout.take().unwrap();
        Ok(FrameReader { child: Arc::new(Mutex::new(child)), ended: Arc::default(), stdout, first, at: first - 1, last, frame: vec![0; width as usize * height as usize * 3], sought: seek.map(|_| file.to_path_buf()), matrix })
    }

    /// True when `index` can still be reached by reading forward.
    pub fn reaches(&self, index: i64) -> bool {
        index <= self.last && (index > self.at || (index == self.at && self.at >= self.first))
    }

    /// True when this reader, kept from an earlier request, serves a run
    /// `index ..= last` sooner than a new one would: the run lies ahead of
    /// it, within [`WARM_REACH`] frames.
    pub fn serves(&self, index: i64, last: i64) -> bool {
        self.reaches(index) && last <= self.last && index - self.at <= WARM_REACH
    }

    /// How many frames it reads to get to `index`, when it can.
    pub fn away(&self, index: i64) -> Option<i64> {
        self.reaches(index).then_some(index - self.at)
    }

    /// True while frames it was opened for are still unread.
    pub fn unfinished(&self) -> bool {
        self.at < self.last
    }

    pub fn frame(&mut self, index: i64) -> Result<&[u8]> {
        while self.at < index {
            if self.stdout.read_exact(&mut self.frame).is_err() {
                // A seek that did not arrive passes no frame at all. Count from the start instead.
                let file = self.sought.take().filter(|_| self.at == self.first - 1).ok_or_else(|| err(format!("the decoder stopped before source frame {index}")))?;
                // The buffer keeps its size; only the process is new. The old one ends with `new`.
                let mut new = FrameReader::start(&file, 0, 0, self.first, self.last, None, self.matrix)?;
                {
                    let mut child = held(&self.child);
                    if self.ended.load(Ordering::SeqCst) {
                        return Err(err("reading the source frames was ended"));
                    }
                    std::mem::swap(&mut *child, &mut *held(&new.child));
                }
                std::mem::swap(&mut self.stdout, &mut new.stdout);
                continue;
            }
            self.at += 1;
        }
        Ok(&self.frame)
    }
}

impl Drop for FrameReader {
    fn drop(&mut self) {
        let mut child = held(&self.child);
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn held<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// Reads the frames of a run on a thread of its own, ahead of the frame being
/// drawn, and makes of each what the drawing needs.
pub struct Ahead<T> {
    made: Option<std::sync::mpsc::Receiver<Result<(i64, T)>>>,
    held: Option<(i64, T)>,
    /// The frames still to come, last first.
    coming: Vec<i64>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// The reader's process, to end a read that is under way.
    child: Arc<Mutex<Child>>,
    ended: Arc<AtomicBool>,
}

impl<T: Clone + Send + 'static> Ahead<T> {
    /// Read the frames of `run`, in rising order, from `reader`. `make` gets
    /// each frame's RGB8. At most `waiting` made frames wait for their turn,
    /// beside one in the making and the one last asked for.
    pub fn new(mut reader: FrameReader, run: Vec<i64>, waiting: usize, make: impl Fn(i64, &[u8]) -> T + Send + 'static) -> Ahead<T> {
        let (give, made) = std::sync::mpsc::sync_channel(waiting);
        let frames = run.clone();
        let (child, ended) = (reader.child.clone(), reader.ended.clone());
        let thread = std::thread::spawn(move || {
            for frame in frames {
                let clock = crate::timing::start();
                let read = reader.frame(frame);
                let clock = crate::timing::add("beside: read a source frame", clock);
                let one = read.map(|rgb| (frame, make(frame, rgb)));
                crate::timing::add("beside: convert a source frame", clock);
                let failed = one.is_err();
                // Nobody waits for more: the render ended early.
                if give.send(one).is_err() || failed {
                    break;
                }
            }
        });
        Ahead { made: Some(made), held: None, coming: run.into_iter().rev().collect(), thread: Some(thread), child, ended }
    }

    /// True when `frame` is the one last given or still to come.
    pub fn reaches(&self, frame: i64) -> bool {
        self.held.as_ref().is_some_and(|(at, _)| *at == frame) || self.coming.binary_search_by(|f| frame.cmp(f)).is_ok()
    }

    pub fn frame(&mut self, frame: i64) -> Result<T> {
        while self.held.as_ref().is_none_or(|(at, _)| *at < frame) {
            let next = self.made.as_ref().and_then(|made| made.recv().ok());
            self.held = Some(next.ok_or_else(|| err(format!("the decoder stopped before source frame {frame}")))??);
            self.coming.pop();
        }
        match &self.held {
            Some((at, made)) if *at == frame => Ok(made.clone()),
            _ => Err(err(format!("source frame {frame} was not asked for ahead"))),
        }
    }
}

impl<T> Drop for Ahead<T> {
    fn drop(&mut self) {
        // The thread stops at the next frame it would give. A read under way, which may take long or
        // never end, ends with its process. Said first, so that no other is started in its place.
        self.made = None;
        self.ended.store(true, Ordering::SeqCst);
        let _ = held(&self.child).kill();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Matroska with FFV1 and 32-bit float PCM. Decodes to the exact frames and samples.
    Mkv,
    /// MP4 with H.264 and AAC, for viewing.
    Mp4,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Format::Mkv => "mkv",
            Format::Mp4 => "mp4",
        }
    }
}

/// Encodes RGB8 frames written one by one, with a finished PCM file as sound.
pub struct Encoder {
    child: Child,
    stdin: Option<ChildStdin>,
}

impl Encoder {
    pub fn start(output: &Path, format: Format, width: u32, height: u32, frame_rate: Time, pcm: &Path, audio_rate: u32) -> Result<Encoder> {
        let mut c = ffmpeg();
        c.args(["-y", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", &format!("{width}x{height}"), "-framerate", &format!("{}/{}", frame_rate.num(), frame_rate.den()), "-i", "-"]);
        c.args(["-f", "f32le", "-ar", &audio_rate.to_string(), "-ac", "2", "-i"]).arg(pcm);
        c.args(["-map", "0:v:0", "-map", "1:a:0", "-map_metadata", "-1", "-fflags", "+bitexact", "-flags:v", "+bitexact", "-flags:a", "+bitexact"]);
        let matrix = if height >= HD { "bt709" } else { "smpte170m" };
        match format {
            Format::Mkv => c.args(["-c:v", "ffv1", "-level", "3", "-pix_fmt", "bgr0", "-c:a", "pcm_f32le", "-f", "matroska"]),
            // The colours are made with the matrix players expect at this size and the file says so,
            // for players that ask and for those that guess. FFmpeg's own choice is BT.601, unsaid.
            Format::Mp4 => c.args(["-vf", &format!("scale=out_color_matrix={matrix}:out_range=tv:flags=bicubic+accurate_rnd+full_chroma_inp,format=yuv420p,setparams=range=tv:colorspace={matrix}:color_primaries=bt709:color_trc=bt709")])
                .args(["-colorspace", matrix, "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"])
                .args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "18", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart", "-f", "mp4"]),
        };
        c.arg(output).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut child = spawn(c)?;
        let stdin = child.stdin.take();
        Ok(Encoder { child, stdin })
    }

    pub fn frame(&mut self, rgb: &[u8]) -> Result<()> {
        // A failed write means the encoder exited; `finish` reports why.
        let _ = self.stdin.as_mut().unwrap().write_all(rgb);
        Ok(())
    }

    pub fn finish(mut self) -> Result<()> {
        drop(self.stdin.take());
        let mut stderr = String::new();
        if let Some(mut e) = self.child.stderr.take() {
            let _ = e.read_to_string(&mut stderr);
        }
        let status = self.child.wait().map_err(|e| err(format!("encoding: {e}")))?;
        if !status.success() {
            return Err(err(format!("encoding failed: {}", stderr.trim())));
        }
        Ok(())
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        drop(self.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A hash of a file's size and its first, middle and last megabyte: the
/// whole file when it is no longer than three. A few milliseconds, against
/// seconds for a full SHA-256 of a long recording (decision 0044).
pub fn sampled_fingerprint(file: &Path, size: u64) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::{Read, Seek, SeekFrom};
    const MB: u64 = 1 << 20;
    let mut f = std::fs::File::open(file)?;
    let mut hasher = Sha256::new();
    hasher.update(b"tomada sampled fingerprint 1");
    hasher.update(size.to_le_bytes());
    let starts = if size <= 3 * MB { vec![(0, size)] } else { vec![(0, MB), (size / 2 - MB / 2, MB), (size - MB, MB)] };
    let mut buf = Vec::new();
    for (start, len) in starts {
        f.seek(SeekFrom::Start(start))?;
        buf.resize(len as usize, 0);
        f.read_exact(&mut buf)?;
        hasher.update(&buf);
    }
    Ok(crate::state::hex(&hasher.finalize()))
}

#[cfg(test)]
mod probe_tests {
    use super::*;

    #[test]
    fn audio_fields_that_cannot_be_used_are_refused_before_anything_starts() {
        let ok = serde_json::json!({ "sample_rate": "48000", "channels": 2, "start_pts": 1024, "time_base": "1/48000" });
        assert_eq!(audio_fields(&ok).unwrap(), (48000, 2, Time::new(1024, 48000).unwrap()));
        let overflow = serde_json::json!({ "sample_rate": "48000", "channels": 2, "start_pts": i64::MAX, "time_base": "1000/1" });
        assert!(audio_fields(&overflow).unwrap_err().message.contains("start time"));
        for bad in [serde_json::json!({ "channels": 2 }), serde_json::json!({ "sample_rate": "0", "channels": 2 }), serde_json::json!({ "sample_rate": "48000" })] {
            assert!(audio_fields(&bad).is_err(), "{bad}");
        }
    }
}
