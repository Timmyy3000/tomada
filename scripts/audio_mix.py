#!/usr/bin/env python3
"""Check the M3 sound story against a real tomada-mcp process: change the
level of one word in a 90-second mix of eight tracks, and nothing else moves.

    cargo build --release
    uv run --with numpy python scripts/audio_mix.py \\
        --server target/release/tomada-mcp --root out/audio-mix --evidence out/audio-mix

The root must not exist yet. It receives freshly generated synthetic sources
(numpy and FFmpeg lavfi; nothing is downloaded or checked in), the project
file and the rendered .wav files. `--evidence` receives `audio_mix.json`.
`--self-test` runs only the part that needs no server.

This script shares no code with the engine. It decodes the source files
itself, places every clip with exact fractions, sums the tracks in numpy and
compares that with what `render_audio` wrote, sample by sample. Loudness
(ITU-R BS.1770-4) and true peak (4x) are measured here in numpy and again by
FFmpeg's `ebur128`, and both are compared with `audio_measure`.

The rules it holds the engine to, from the contract:

  - output sample n is the instant n / 48000; a clip or a level change that
    covers `a .. b` seconds covers samples ceil(a * 48000) .. ceil(b * 48000);
  - output sample n of a clip plays the source sample under that instant,
    floor((source_in + n / 48000 - start) * 48000);
  - tracks are summed in 32-bit floats in timeline order (track, start, id),
    and a sample one clip touches is that clip's sample;
  - a level change multiplies the clip's samples by 10^(dB/20), reached over
    `ramp` in a straight line of amplitude inside the interval. The product
    is formed in 64-bit floats and rounded to 32; this script allows one unit
    in the last place of the 32-bit result, because two correct ways to form
    the 64-bit factor can differ in its last bit.

It prints one line per check and exits 1 if any failed.
"""
import argparse, hashlib, json, math, os, pathlib, re, struct, subprocess, sys, time, traceback
from fractions import Fraction as F

import numpy as np

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from demo import Mcp

R = 48000
SECONDS = 90
N = R * SECONDS
P = "mix.toma"
FFMPEG = os.environ.get("TOMADA_FFMPEG") or "ffmpeg"
f32 = np.float32


# ------------------------------------------------------------------ exact time

def ceil(x):
    x = F(x)
    return -((-x.numerator) // x.denominator)


def floor(x):
    x = F(x)
    return x.numerator // x.denominator


def tm(x):
    """A fraction as the contract writes a time."""
    x = F(x)
    return x.numerator if x.denominator == 1 else f"{x.numerator}/{x.denominator}"


def frac(v):
    return F(v) if isinstance(v, int) else F(str(v))


# ------------------------------------------------------------------ wav files, read and written here

def write_wav(path, data, kind):
    """`data` is float64 (frames, channels) in -1..1; `kind` is s16, s24 or f32."""
    frames, channels = data.shape
    if kind == "s16":
        body, tag, bits = np.clip(np.round(data * 32767), -32768, 32767).astype("<i2").tobytes(), 1, 16
    elif kind == "s24":
        v = np.clip(np.round(data * 8388607), -8388608, 8388607).astype("<i4")
        body, tag, bits = v.view(np.uint8).reshape(-1, 4)[:, :3].tobytes(), 1, 24
    else:
        body, tag, bits = data.astype("<f4").tobytes(), 3, 32
    block = channels * bits // 8
    head = b"RIFF" + struct.pack("<I", 36 + len(body)) + b"WAVEfmt " + struct.pack("<IHHIIHH", 16, tag, channels, R, R * block, block, bits) + b"data" + struct.pack("<I", len(body))
    pathlib.Path(path).write_bytes(head + body)


def read_wav(path):
    """Returns (float32 array (frames, channels), rate, byte offset of the samples, format tag, bits)."""
    raw = pathlib.Path(path).read_bytes()
    assert raw[:4] == b"RIFF" and raw[8:12] == b"WAVE", f"{path} is not a RIFF WAVE file"
    at, fmt, data, offset = 12, None, None, None
    while at + 8 <= len(raw):
        name, size = raw[at:at + 4], struct.unpack("<I", raw[at + 4:at + 8])[0]
        if name == b"fmt ":
            fmt = raw[at + 8:at + 8 + size]
        elif name == b"data":
            offset = at + 8
            data = raw[offset:] if size in (0, 0xFFFFFFFF) or offset + size > len(raw) else raw[offset:offset + size]
            break
        at += 8 + size + (size & 1)
    assert fmt is not None and data is not None, f"{path} has no fmt or data chunk"
    tag, channels, rate, _, _, bits = struct.unpack("<HHIIHH", fmt[:16])
    if tag == 0xFFFE:
        tag = struct.unpack("<H", fmt[24:26])[0]
    if tag == 3 and bits == 32:
        v = np.frombuffer(data, "<f4").astype(f32)
    elif tag == 1 and bits == 16:
        v = np.frombuffer(data, "<i2").astype(f32) / f32(32768)
    elif tag == 1 and bits == 24:
        b = np.frombuffer(data, np.uint8).reshape(-1, 3).astype(np.int32)
        v = ((b[:, 0] | (b[:, 1] << 8) | (b[:, 2] << 16)) << 8 >> 8).astype(f32) / f32(8388608)
    else:
        raise AssertionError(f"{path}: format tag {tag} with {bits} bits is not read here")
    return v.reshape(-1, channels), rate, offset, tag, bits


def ffmpeg(*args):
    out = subprocess.run([FFMPEG, "-hide_banner", "-nostdin", "-v", "error", *args], capture_output=True)
    if out.returncode:
        sys.exit(f"ffmpeg failed: {out.stderr.decode().strip()}")
    return out.stdout


def ffmpeg_decode(path, channels):
    return np.frombuffer(ffmpeg("-i", str(path), "-map", "0:a:0", "-f", "f32le", "-"), "<f4").reshape(-1, channels)


def stereo(a):
    return np.repeat(a, 2, axis=1) if a.shape[1] == 1 else a


# ------------------------------------------------------------------ sources

def word_times(rng, seconds):
    """Sample ranges of the "words" of a dialogue source."""
    out, t = [], 0.4
    while t < seconds - 1:
        d = rng.uniform(0.15, 0.45)
        out.append((int(t * R), int((t + d) * R)))
        t += d + rng.uniform(0.06, 0.4)
    return out


def dialogue(seed, seconds, pitch):
    """Bursts of a buzzy, noisy voice with a quiet room under them, so no sample repeats and none is silent."""
    rng = np.random.default_rng(seed)
    out = 0.0012 * rng.standard_normal(seconds * R)
    words = word_times(rng, seconds)
    for a, b in words:
        n = b - a
        t = np.arange(n) / R
        f0 = pitch * rng.uniform(0.8, 1.3) * (1 + 0.06 * np.sin(2 * np.pi * rng.uniform(2, 5) * t))
        phase = 2 * np.pi * np.cumsum(f0) / R
        formant = rng.uniform(4, 9)
        voice = sum(np.sin(h * phase + rng.uniform(0, 6)) / (1 + abs(h - formant)) for h in range(1, 16))
        hiss = np.diff(rng.standard_normal(n + 1))
        edge = min(int(0.012 * R), n // 2)
        env = np.ones(n)
        env[:edge] = 0.5 - 0.5 * np.cos(np.pi * np.arange(edge) / edge)
        env[n - edge:] = env[:edge][::-1]
        out[a:b] += rng.uniform(0.05, 0.08) * env * (voice + 0.25 * hiss)
    return out.reshape(-1, 1), words


def music(seed, seconds):
    rng = np.random.default_rng(seed)
    t = np.arange(seconds * R) / R
    out = np.zeros((len(t), 2))
    for k, semitone in enumerate([0, 3.86, 7.02, 10.9, 12.17, 15.9]):
        f = 110.3 * 2 ** (semitone / 12)
        for ch in range(2):
            lfo = 0.55 + 0.45 * np.sin(2 * np.pi * (0.07 + 0.031 * k + 0.013 * ch) * t + rng.uniform(0, 6))
            out[:, ch] += 0.075 * lfo * (np.sin(2 * np.pi * f * t + rng.uniform(0, 6)) + 0.3 * np.sin(2 * np.pi * 2.003 * f * t))
    return out + 0.0004 * rng.standard_normal(out.shape)


def bass(seed, seconds):
    rng = np.random.default_rng(seed)
    t = np.arange(seconds * R) / R
    beat = (t * 1.73) % 1.0
    tone = np.sin(2 * np.pi * 55.37 * t + 4 * np.exp(-beat * 9)) * np.exp(-beat * 3.1)
    out = np.stack([0.1 * tone, 0.094 * np.roll(tone, 37)], axis=1)
    return out + 0.0003 * rng.standard_normal(out.shape)


def effects(seed, seconds):
    """Chirps with true silence between them. The silence holds both +0.0 and -0.0."""
    rng = np.random.default_rng(seed)
    out = np.zeros((seconds * R, 2))
    env = np.zeros(seconds * R)
    t = 0.3
    while t < seconds - 1.5:
        n = int(rng.uniform(0.2, 0.9) * R)
        a = int(t * R)
        tt = np.arange(n) / R
        sweep = np.sin(2 * np.pi * (rng.uniform(300, 900) * tt + rng.uniform(-600, 1800) * tt * tt))
        shape = np.sin(np.pi * np.arange(n) / n) ** 2
        for ch in range(2):
            out[a:a + n, ch] += rng.uniform(0.05, 0.1) * shape * (sweep + 0.2 * rng.standard_normal(n))
        env[a:a + n] = 1
        t += n / R + rng.uniform(0.2, 1.1)
    carrier = rng.standard_normal(out.shape)
    return np.where(env[:, None] > 0, out, 0.0 * carrier)  # 0.0 * negative is -0.0


def room(seed, seconds):
    return 0.004 * np.random.default_rng(seed).standard_normal((seconds * R, 2))


def make_sources(root):
    """Writes the eight source files and returns {name: (path, channels, words or None)}."""
    made = {}
    a, words = dialogue(11, 100, 118.0)
    write_wav(root / "dialogue-a.wav", a, "s16")
    made["dialogue-a"] = words
    b, _ = dialogue(12, 95, 201.0)
    write_wav(root / "dialogue-b.wav", b, "f32")
    write_wav(root / "music.wav", music(13, 92), "s16")
    write_wav(root / "bass.wav", bass(14, 91), "s24")
    write_wav(root / "effects.wav", effects(15, 60), "f32")
    write_wav(root / "room.wav", room(16, 91), "f32")
    # Two sources come from FFmpeg itself: pink noise and a slowly beating pair of tones.
    exact = ["-map_metadata", "-1", "-fflags", "+bitexact", "-flags:a", "+bitexact"]
    ffmpeg("-f", "lavfi", "-i", f"anoisesrc=color=pink:seed=17:amplitude=0.08:sample_rate={R}:duration=91", "-c:a", "pcm_s16le", *exact, str(root / "pink.wav"))
    tones = f"aevalsrc=0.02*sin(2*PI*440.37*t)*(1+0.4*sin(2*PI*0.37*t))+0.0005*random(0)|0.02*sin(2*PI*659.91*t+1)*(1+0.4*sin(2*PI*0.23*t))+0.0005*random(1):s={R}:d=91"
    ffmpeg("-f", "lavfi", "-i", tones, "-c:a", "pcm_f32le", *exact, str(root / "tones.wav"))
    return made


#: Track, clip id, source, timeline start, source_in, duration. All in seconds, exact.
CLIPS = [
    (0, "a1", "dialogue-a", F(0), F(0), F(28)),
    (0, "a2", "dialogue-a", F(30) + F(1, 96000), F(31) + F(1, 7), F(27) + F(1, 3)),  # starts half a sample late, off the source grid too
    (0, "a3", "dialogue-a", F(60), F(123, 2), F(30)),
    (1, "b1", "dialogue-b", F(5, 7), F(0), F(44)),
    (1, "b2", "dialogue-b", F(46), F(50), F(44)),
    (2, "music", "music", F(0), F(0), F(90)),
    (3, "bass", "bass", F(0), F(1, 1000), F(90)),
    (4, "pink", "pink", F(0), F(1, 3), F(90)),
    (5, "tones", "tones", F(0), F(0), F(90)),
    (6, "fx1", "effects", F(10, 3), F(2), F(29, 7)),
    (6, "fx2", "effects", F(1500001, 96000), F(77, 10), F(3)),
    (6, "fx3", "effects", F(33), F(100, 9), F(5, 2)),
    (6, "fx4", "effects", F(61) + F(1, 44100), F(20), F(22, 5)),
    (6, "fx5", "effects", F(84), F(30), F(6)),
    (7, "room", "room", F(0), F(1, 2), F(90)),
]
WORD_CLIP = "a2"


def placed(clip):
    """Where a clip lands: output samples first .. end, and the source sample played at `first`."""
    _, _, _, start, source_in, duration = clip
    first, end = ceil(start * R), ceil((start + duration) * R)
    return first, end, first + floor((source_in - start) * R)


def pick_word(words):
    """A word of 300 to 450 ms well inside clip a2, and an interval around it whose ends miss the sample grid."""
    _, _, _, start, source_in, duration = next(c for c in CLIPS if c[1] == WORD_CLIP)
    best = None
    for a, b in words:
        t0, t1 = start + F(a, R) - source_in, start + F(b, R) - source_in
        if 0.30 <= (b - a) / R <= 0.45 and t0 > start + 8 and t1 < start + duration - 8:
            best = (t0, t1)
            break
    assert best, "no word of the right length in the clip"
    # Round to microseconds and nudge: the ends are then between samples.
    t0 = F(floor(best[0] * 1000000), 1000000) + F(137, 1000000)
    t1 = F(floor(best[1] * 1000000), 1000000) - F(119, 1000000)
    assert (t0 * R).denominator != 1 and (t1 * R).denominator != 1 and F(3, 10) <= t1 - t0 <= F(45, 100), (t0, t1)
    return t0, t1


def factors(first, end, db, ramp):
    """The factor for each sample first .. end of a level change (64-bit floats)."""
    n = np.arange(first, end, dtype=np.int64)
    weight = np.minimum(np.minimum(n - first + 1, end - n) / (ramp + 1), 1.0)
    target = 10.0 ** (db / 20.0)
    return np.where(weight >= 1.0, target, 1.0 + (target - 1.0) * weight)


def clip_samples(clip, source, gain=None):
    """A clip's output samples as float32 stereo, with an optional (first, end, db, ramp) level change."""
    first, end, source_first = placed(clip)
    out = np.zeros((end - first, 2), f32)
    a, b = max(source_first, 0), min(source_first + end - first, len(source))  # the source is silent before and after itself
    if a < b:
        out[a - source_first:b - source_first] = stereo(source[a:b])
    if gain:
        a, b, db, ramp = gain
        out[a - first:b - first] = (out[a - first:b - first].astype(np.float64) * factors(a, b, db, ramp)[:, None]).astype(f32)
    return first, end, out


def reference(sources, tracks=None, gain=None, order=None, clips=None):
    """The mix of the listed tracks (all when None), summed in float32 in timeline order."""
    out, written = np.zeros((N, 2), f32), np.zeros(N, bool)
    clips = sorted(clips or CLIPS, key=lambda c: (c[0], c[3], c[1])) if order is None else order
    for clip in clips:
        if tracks is not None and clip[0] not in tracks:
            continue
        first, end, pcm = clip_samples(clip, sources[clip[2]], gain if clip[1] == WORD_CLIP else None)
        seen = written[first:end]
        out[first:end] = np.where(seen[:, None], out[first:end] + pcm, pcm)
        written[first:end] = True
    return out


# ------------------------------------------------------------------ measuring, independently of the engine

# ITU-R BS.1770-4, table 1 and table 2: the two filter stages at 48 kHz, as printed.
SHELF = ([1.53512485958697, -2.69169618940638, 1.19839281085285], [1.0, -1.69065929318241, 0.73248077421585])
HIGHPASS = ([1.0, -2.0, 1.0], [1.0, -1.99004745483398, 0.99007225036621])


def fast_length(n):
    """The next length at or above n with only factors 2, 3 and 5."""
    while True:
        m = n
        for p in (2, 3, 5):
            while m % p == 0:
                m //= p
        if m == 1:
            return n
        n += 1


def impulse_response(length):
    """Of both stages in series. The slower pole has radius 0.995, so 16384 taps leave under 1e-30."""
    x = [1.0] + [0.0] * (length - 1)
    for b, a in (SHELF, HIGHPASS):
        y, x1, x2, y1, y2 = [], 0.0, 0.0, 0.0, 0.0
        for v in x:
            w = b[0] * v + b[1] * x1 + b[2] * x2 - a[1] * y1 - a[2] * y2
            x1, x2, y1, y2 = v, x1, w, y1
            y.append(w)
        x = y
    return np.array(x)


_K = None


def k_weighted(channel):
    global _K
    if _K is None:
        _K = impulse_response(16384)
    size = fast_length(len(channel) + len(_K))
    return np.fft.irfft(np.fft.rfft(channel, size) * np.fft.rfft(_K, size), size)[:len(channel)]


def integrated_lufs(pcm, rate=R):
    """BS.1770-4 integrated loudness of float (frames, 2). None when nothing passes the gates."""
    assert rate == 48000, "the printed coefficients are for 48 kHz"
    block, step = rate * 4 // 10, rate // 10
    if len(pcm) < block:
        return None
    total = np.zeros(len(pcm) + 1)
    for ch in range(pcm.shape[1]):
        y = k_weighted(pcm[:, ch].astype(np.float64))
        total[1:] += np.cumsum(y * y)
    starts = np.arange(0, len(pcm) - block + 1, step)
    z = (total[starts + block] - total[starts]) / block  # mean square per 400 ms block, channels summed with weight 1
    loud = lambda v: -0.691 + 10 * np.log10(v)
    z = z[z > 0]
    z = z[loud(z) > -70.0]
    if not len(z):
        return None
    z = z[loud(z) > loud(z.mean()) - 10.0]
    return float(loud(z.mean())) if len(z) else None


def true_peak(pcm, factor=4):
    """The highest level of the band-limited signal through the samples, read at `factor` times the rate
    (exact sinc interpolation by a zero-padded spectrum; silence before and after). As an amplitude."""
    best = 0.0
    for ch in range(pcm.shape[1]):
        x = pcm[:, ch].astype(np.float64)
        size = fast_length(len(x) + 4096)
        spectrum = np.fft.rfft(x, size)
        up = np.fft.irfft(spectrum, size * factor) * factor
        best = max(best, float(np.abs(up).max()))
    return best


def db(amplitude):
    return 20 * math.log10(amplitude) if amplitude > 0 else None


def levels(pcm):
    return {"integrated_lufs": integrated_lufs(pcm), "true_peak_dbtp": db(true_peak(pcm)), "sample_peak_dbfs": db(float(np.abs(pcm).max()))}


def ebur128(path):
    """FFmpeg's own reading of a file: integrated loudness and true peak, to its 0.1 resolution."""
    out = subprocess.run([FFMPEG, "-hide_banner", "-nostdin", "-nostats", "-i", str(path), "-af", "ebur128=peak=true", "-f", "null", "-"], capture_output=True, text=True).stderr
    summary = out[out.rindex("Summary:"):]
    number = lambda pattern: (lambda m: float(m.group(1)) if m and m.group(1) not in ("-inf", "nan") else None)(re.search(pattern, summary))
    return {"integrated_lufs": number(r"I:\s+(\S+) LUFS"), "true_peak_dbtp": number(r"Peak:\s+(\S+) dBFS")}


def tone(frequency, amplitude, seconds, phase=0.0):
    return amplitude * np.sin(2 * np.pi * frequency * np.arange(int(seconds * R)) / R + phase)


# ------------------------------------------------------------------ comparing

def same_bits(a, b):
    return a.shape == b.shape and a.tobytes() == b.tobytes()


def differ(a, b):
    """How two float32 buffers differ: largest difference, samples that differ in value, and in bits."""
    if a.shape != b.shape:
        return {"shape": [list(a.shape), list(b.shape)]}
    value = int(np.count_nonzero(a != b))
    bits = int(np.count_nonzero(a.view(np.uint32) != b.view(np.uint32)))
    worst = float(np.abs(a.astype(np.float64) - b.astype(np.float64)).max()) if a.size else 0.0
    return {"max_abs_diff": worst, "values_differ": value, "bits_differ": bits, "bit_identical": bits == 0}


def within_ulp(got, want):
    """Samples of `got` further than one float32 unit in the last place from `want`."""
    gap = np.abs(got.astype(np.float64) - want.astype(np.float64))
    return int(np.count_nonzero(gap > np.spacing(np.maximum(np.abs(got), np.abs(want)))))


class Checks:
    def __init__(self):
        self.rows = []

    def add(self, name, ok, **detail):
        self.rows.append({"check": name, "pass": bool(ok), **detail})
        return bool(ok)

    def section(self, name, body):
        """Runs a group of checks; an exception in it is one failed check, and the rest still run."""
        try:
            body()
        except ToolError as e:
            self.add(f"{name}: the engine refused a call", False, error=str(e))
        except Exception as e:
            self.add(f"{name}: could not be checked", False, error=f"{type(e).__name__}: {e}", trace=traceback.format_exc(limit=3))

    def table(self):
        width = max(len(r["check"]) for r in self.rows)
        for r in self.rows:
            note = r.get("note") or r.get("error") or ""
            print(f"{'PASS' if r['pass'] else 'FAIL'}  {r['check']:<{width}}  {note}"[:230].rstrip())
        failed = sum(not r["pass"] for r in self.rows)
        print(f"\n{len(self.rows) - failed} passed, {failed} failed")
        return failed


class ToolError(Exception):
    pass


class Engine(Mcp):
    """The demo client, except that a refused tool call is an exception here, not the end of the run."""

    def request(self, method, params):
        self.id += 1
        self.send({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params})
        line = self.proc.stdout.readline()
        if not line:
            raise ToolError(f"{method}: the server closed its output")
        reply = json.loads(line)
        if "error" in reply:
            raise ToolError(f"{method}: {reply['error']}")
        return reply["result"]

    def call(self, tool, **arguments):
        self.calls += 1
        result = self.request("tools/call", {"name": tool, "arguments": arguments})
        if result["isError"]:
            raise ToolError(f"{tool}: {json.dumps(result['structuredContent'])}")
        return result["structuredContent"]

    def refuses(self, tool, **arguments):
        """The error a call is refused with, or None when it is accepted."""
        result = self.request("tools/call", {"name": tool, "arguments": arguments})
        return result["structuredContent"]["error"] if result["isError"] else None


# ------------------------------------------------------------------ the part that needs no engine

def self_checks(c, root, sources, mix, word):
    for name, a in sources.items():
        got = ffmpeg_decode(root / f"{name}.wav", a.shape[1])
        c.add(f"source {name}: this script and FFmpeg decode the same samples", same_bits(a, got), frames=len(a), channels=a.shape[1], **differ(a, got))
    still = {name: round(1 - np.count_nonzero(np.any(a[1:] != a[:-1], axis=1)) / (len(a) - 1), 4) for name, a in sources.items() if name != "effects"}
    c.add("a shift of one sample changes over 98% of the samples of every source but the effects", max(still.values()) < 0.02, fraction_unchanged_by_a_shift=still)
    fx = sources["effects"]
    c.add("the effects source holds -0.0 and +0.0", bool(np.any((fx == 0) & np.signbit(fx)) and np.any((fx == 0) & ~np.signbit(fx))))

    t0, t1 = word
    first, end = ceil(t0 * R), ceil(t1 * R)
    a2 = next(k for k in CLIPS if k[1] == WORD_CLIP)
    cf, ce, pcm = clip_samples(a2, sources["dialogue-a"])
    edge = [float(pcm[n - cf, 0]) for n in (first - 1, first, end - 1, end)]
    c.add("the word's ends are between samples, inside clip a2, on sound", cf < first < end < ce and all(edge) and (t0 * R).denominator > 1 and (t1 * R).denominator > 1,
          start=str(t0), end=str(t1), milliseconds=float((t1 - t0) * 1000), first_sample=first, end_sample=end, samples_at_edges=edge,
          note=f"{float((t1 - t0) * 1000):.3f} ms, samples {first} .. {end}")

    backwards = reference(sources, order=sorted(CLIPS, key=lambda k: (-k[0], k[3])))
    c.add("the order of summation is visible in the reference", not same_bits(mix, backwards), samples_changed_by_reversed_order=differ(mix, backwards)["bits_differ"],
          note=f"summing tracks 7..0 changes {differ(mix, backwards)['bits_differ']} of {mix.size} values")

    # The measuring code against known answers, then against FFmpeg on the whole programme.
    one = np.stack([tone(997, 1.0, 20), np.zeros(20 * R)], axis=1)
    both = np.stack([tone(997, 10 ** (-23 / 20), 20)] * 2, axis=1)
    c.add("numpy loudness: 997 Hz at full scale in one channel reads -3.01 LUFS", abs(integrated_lufs(one) + 3.01) < 0.01, lufs=integrated_lufs(one))
    c.add("numpy loudness: 997 Hz at -23 dBFS in both channels reads -23.0 LUFS", abs(integrated_lufs(both) + 23.0) < 0.01, lufs=integrated_lufs(both))
    quarter = tone(R / 4, 0.5, 2, math.pi / 4) * np.sin(np.pi * np.arange(2 * R) / (2 * R)) ** 2  # faded in and out: an abrupt start overshoots for real
    peak = true_peak(np.stack([quarter, quarter], axis=1))
    c.add("numpy true peak: a sine at a quarter of the rate, sampled 45 degrees off its crests, reads 0.5", abs(peak - 0.5) < 1e-4 and abs(np.abs(quarter).max() - 0.5 * math.sqrt(0.5)) < 1e-4, true_peak=peak, sample_peak=float(np.abs(quarter).max()))

    write_wav(root / "reference-mix.wav", mix.astype(np.float64), "f32")
    mine, theirs = levels(mix), ebur128(root / "reference-mix.wav")
    c.add("numpy and FFmpeg ebur128 agree on the reference mix: loudness within 0.1 LU", abs(mine["integrated_lufs"] - theirs["integrated_lufs"]) <= 0.1, numpy=mine, ffmpeg=theirs,
          note=f"numpy {mine['integrated_lufs']:.3f} LUFS, FFmpeg {theirs['integrated_lufs']}")
    c.add("numpy and FFmpeg ebur128 agree on the reference mix: true peak within 0.2 dB", abs(mine["true_peak_dbtp"] - theirs["true_peak_dbtp"]) <= 0.2,
          note=f"numpy {mine['true_peak_dbtp']:.3f} dBTP, FFmpeg {theirs['true_peak_dbtp']}, highest sample {mine['sample_peak_dbfs']:.3f} dBFS")
    return mine, theirs

# ------------------------------------------------------------------ the engine

def sha(data):
    return hashlib.sha256(data).hexdigest()


def near(got, want, slack):
    return got is not None and want is not None and abs(got - want) <= slack


def engine_checks(c, server, root, sources, mix, word, record):
    t0, t1 = word
    first, end = ceil(t0 * R), ceil(t1 * R)
    a2 = next(k for k in CLIPS if k[1] == WORD_CLIP)
    a2_first, _, a2_pcm = clip_samples(a2, sources["dialogue-a"])
    word_source = a2_pcm[first - a2_first:end - a2_first]  # what the clip plays under the word, before any level change
    bad_files, renders = [], {}
    state = {"mcp": Engine(server, str(root), cache=True)}
    call = lambda tool, **kw: state["mcp"].call(tool, **kw)
    record["server"] = state["mcp"].server

    def render(name, keep=False, **kw):
        """Calls render_audio, reads the file here and checks it is what the result says it is."""
        r = call("render_audio", project=P, output=name, overwrite=True, **kw)
        path = root / name
        raw = path.read_bytes()
        pcm, rate, offset, tag, bits = read_wav(path)
        ok = (rate, offset, tag, bits, pcm.shape[1]) == (R, 58, 3, 32, 2) and len(pcm) == r["end_sample"] - r["first_sample"] and sha(raw[offset:]) == r["audio_sha256"] and sha(raw) == r["file_sha256"] and len(raw) == 58 + pcm.size * 4
        if not ok:
            bad_files.append({"file": name, "rate": rate, "header_bytes": offset, "format_tag": tag, "bits": bits, "channels": pcm.shape[1], "frames": len(pcm)})
        renders[name] = {k: r.get(k) for k in ("revision", "first_sample", "end_sample", "audio_sha256", "file_sha256", "master_gain_db", "sample_peak_dbfs", "tracks", "sources", "gains", "normalization")}
        if not keep:
            path.unlink()
        return r, pcm

    rev, kept = {}, {}

    def build():
        call("project_create", project=P, width=64, height=36, frame_rate=30, audio_rate=R)
        media = {}
        for name, a in sources.items():
            info = call("media_import", project=P, path=f"{name}.wav")
            media[name] = info["hash"]
            audio = info.get("audio") or {}
            c.add(f"import {name}: the engine counts the samples this script decoded", (audio.get("samples"), audio.get("channels"), audio.get("sample_rate")) == (len(a), a.shape[1], R), engine=audio)
        picture = call("media_import", project=P, path="picture.mp4")["hash"]
        ops = [{"op": "add_clip", "id": "picture", "media": picture, "stream": "video", "start": 0, "duration": 1}]
        # Given out of order on purpose: the engine keeps its own order.
        ops += [{"op": "add_clip", "id": i, "media": media[s], "stream": "audio", "track": t, "start": tm(a), "source_in": tm(b), "duration": tm(d)} for t, i, s, a, b, d in reversed(CLIPS)]
        made = call("edit_apply", project=P, expected_revision=0, label="eight tracks", ops=ops)
        rev["base"], rev["base_hash"] = made["revision"], made["state_hash"]
        status = call("project_status", project=P, detail="full")
        order = [k["id"] for k in status["state"]["timeline"]["clips"] if k["stream"] == "audio"]
        c.add("the timeline lists audio clips by track, then start, then id", order == [k[1] for k in sorted(CLIPS, key=lambda k: (k[0], k[3], k[1]))], engine_order=order)
        seen = call("timeline_inspect", project=P)
        c.add("the project is 90 s, 4320000 samples, on 8 audio tracks", frac(seen["duration"]) == SECONDS and seen["samples"] == N and sorted({k["track"] for k in seen["clips"] if k["stream"] == "audio"}) == list(range(8)),
              duration=seen["duration"], samples=seen["samples"])
        timing = {k["id"]: (k["first"], k["end_index"], k["on_grid"]) for k in seen["clips"] if k["stream"] == "audio"}
        want = {k[1]: (placed(k)[0], placed(k)[1], (k[3] * R).denominator == 1 and ((k[3] + k[5]) * R).denominator == 1) for k in CLIPS}
        c.add("every clip covers the samples from the first at or after its start to the first at or after its end", timing == want, differing={i: (timing.get(i), want[i]) for i in want if timing.get(i) != want[i]},
              note=f"a2 covers {want['a2'][0]} .. {want['a2'][1]}; {sum(not v[2] for v in want.values())} of 15 clips are off the sample grid")
        spans = {s["clip"]: s["source_first_sample"] - s["first_sample"] for s in seen["audio"]}
        offsets = {k[1]: placed(k)[2] - placed(k)[0] for k in CLIPS}
        c.add("every clip plays the source sample under each output instant (floor)", spans == offsets, differing={i: (spans.get(i), offsets[i]) for i in offsets if spans.get(i) != offsets[i]})

    def before():
        r, full = render("before.wav", keep=True, revision=rev["base"])
        kept["before"], kept["before_sha"] = full, r["audio_sha256"]
        d = differ(full, mix)
        c.add("before the edit: the engine's mix is the numpy reference", d.get("values_differ") == 0, **d,
              note=f"max abs diff {d.get('max_abs_diff')}, bit-identical {d.get('bit_identical')}" + ("" if d.get("bit_identical") else f" ({d.get('bits_differ')} values differ in bits)"))
        c.add("before the edit: render_audio reports the whole programme at 0 dB with no level changes", (r["first_sample"], r["end_sample"], r["master_gain_db"], r["gains"], r.get("tracks")) == (0, N, 0, [], None),
              first_sample=r["first_sample"], end_sample=r["end_sample"], master_gain_db=r["master_gain_db"])
        tracks, worst = [], {}
        for t in range(8):
            _, alone = render(f"before-track-{t}.wav", revision=rev["base"], tracks=[t])
            tracks.append(alone)
            d = differ(alone, reference(sources, tracks=[t]))
            if d.get("values_differ") != 0 or not d.get("bit_identical"):
                worst[t] = d
        kept["tracks"] = tracks
        c.add("before the edit: each of the 8 tracks rendered alone is the numpy reference of that track", all(d.get("values_differ") == 0 for d in worst.values()), differing=worst,
              note="all bit-identical" if not worst else f"tracks {sorted(worst)} differ")
        total = tracks[0].copy()
        for alone in tracks[1:]:
            total = total + alone
        d = differ(full, total)
        c.add("before the edit: the mix is the 8 track renders added in track order, in float32", d.get("values_differ") == 0, **d, note=f"bit-identical {d.get('bit_identical')}")
        level = -3.5
        r, quieter = render("before-master.wav", revision=rev["base"], master_gain_db=level)
        want = (full.astype(np.float64) * 10.0 ** (level / 20.0)).astype(f32)
        d = differ(quieter, want)
        c.add("a master level of -3.5 dB is the mix times 10^(-3.5/20), within one float32 ulp", within_ulp(quieter, want) == 0 and r["master_gain_db"] == level, **d,
              note=f"{d.get('values_differ')} of {want.size} values differ from the rounded 64-bit product; max abs diff {d.get('max_abs_diff')}")

    def gain_timing(listing, db, ramp):
        g = [g for g in listing if g["id"] == "word"]
        return len(g) == 1 and (g[0]["clip"], g[0]["track"], g[0]["first_sample"], g[0]["end_sample"], frac(g[0]["start"]), frac(g[0]["end"]), g[0]["gain_db"], g[0]["ramp_samples"]) == ("a2", 0, first, end, t0, t1, db, ramp)

    def edited(label, revision, db, ramp, full_name):
        """Everything that must hold for one level change on the word, at `revision`."""
        want_factor = factors(first, end, db, ramp)
        want = (word_source.astype(np.float64) * want_factor[:, None]).astype(f32)
        seen = call("timeline_inspect", project=P, revision=revision)
        c.add(f"{label}: the engine reports samples {first} .. {end} ({end - first}), the first at or after each end of the word", gain_timing(seen.get("gains", []), db, ramp), engine=seen.get("gains"),
              note=f"word {tm(t0)} .. {tm(t1)} s = samples {float(t0 * R):.3f} .. {float(t1 * R):.3f}; ramp {ramp} samples")
        r, full = render(full_name, keep=True, revision=revision)
        kept[full_name] = full
        c.add(f"{label}: render_audio lists the level change", gain_timing(r["gains"], db, ramp), engine=r["gains"])
        others, tracks = {}, []
        for t in range(8):
            _, alone = render(f"edited-track-{t}.wav", revision=revision, tracks=[t])
            tracks.append(alone)
            if t and not same_bits(alone, kept["tracks"][t]):
                others[t] = differ(alone, kept["tracks"][t])
        c.add(f"{label}: the seven other tracks are bit-identical everywhere", not others, differing=others)
        zero, was = tracks[0], kept["tracks"][0]
        outside = same_bits(zero[:first], was[:first]) and same_bits(zero[end:], was[end:])
        c.add(f"{label}: track 0 outside {first} .. {end} is bit-identical to before the edit", outside, before=differ(zero[:first], was[:first]), after=differ(zero[end:], was[end:]))
        inside, d = zero[first:end], differ(zero[first:end], want)
        c.add(f"{label}: track 0 inside is the source times the factor, within one float32 ulp", within_ulp(inside, want) == 0, **d,
              note=f"{d.get('values_differ')} of {want.size} values differ from the rounded 64-bit product; max abs diff {d.get('max_abs_diff')}")
        changed = np.any(inside != was[first:end], axis=1)
        c.add(f"{label}: the boundary is exact: samples {first - 1} and {end} are unchanged, {first} and {end - 1} are changed",
              same_bits(zero[first - 1], was[first - 1]) and same_bits(zero[end], was[end]) and changed[0] and changed[-1],
              unchanged_inside=int(np.count_nonzero(~changed)), note=f"{int(np.count_nonzero(changed))} of {end - first} samples inside changed")
        before_mix = kept["before"]
        c.add(f"{label}: the full mix outside {first} .. {end} is bit-identical to before the edit", same_bits(full[:first], before_mix[:first]) and same_bits(full[end:], before_mix[end:]),
              before=differ(full[:first], before_mix[:first]), after=differ(full[end:], before_mix[end:]))
        total = tracks[0].copy()
        for alone in tracks[1:]:
            total = total + alone
        d = differ(full, total)
        mixed = np.any(full[first:end] != before_mix[first:end], axis=1)
        c.add(f"{label}: the full mix is the 8 track renders added in order, and changed at both ends of the word", d.get("values_differ") == 0 and mixed[0] and mixed[-1], **d,
              note=f"bit-identical {d.get('bit_identical')}; {int(np.count_nonzero(mixed))} of {end - first} mixed samples changed")
        # The shape, read back from the samples without the engine's formula: plateau, and a straight line in each ramp.
        strong = np.abs(word_source[:, 0]) > 0.004
        ratio = np.where(strong, inside[:, 0].astype(np.float64) / np.where(strong, word_source[:, 0], 1), np.nan)
        target = 10.0 ** (db / 20.0)
        plateau = ratio[ramp:len(ratio) - ramp]
        flat = float(np.nanmax(np.abs(plateau - target)))
        detail = {"plateau_factor_error": flat, "samples_read": int(np.count_nonzero(strong))}
        ok = flat < 1e-5
        if ramp:
            k = np.arange(ramp)
            rules = {"(k+1)/(ramp+1)": (k + 1) / (ramp + 1), "k/ramp": k / ramp, "(k+1)/ramp": (k + 1) / ramp, "(k+0.5)/ramp": (k + 0.5) / ramp}
            fit = {name: max(float(np.nanmax(np.abs(ratio[:ramp] - (1 + (target - 1) * w)))), float(np.nanmax(np.abs(ratio[::-1][:ramp] - (1 + (target - 1) * w))))) for name, w in rules.items()}
            steps = np.diff(ratio[:ramp])
            detail.update(ramp_rule_errors=fit, ramp_step_spread=float(np.nanmax(steps) - np.nanmin(steps)))
            ok = ok and fit["(k+1)/(ramp+1)"] < 1e-5 and min(fit, key=fit.get) == "(k+1)/(ramp+1)"
        c.add(f"{label}: read back from the samples, the factor is {target:.6f} on the plateau" + (" and a straight line of amplitude over each ramp" if ramp else ""), ok, **detail)
        return r, full

    def step():
        made = call("edit_apply", project=P, expected_revision=rev["base"], label="the word, 6 dB down",
                    ops=[{"op": "set_gain", "clip": "a2", "id": "word", "start": tm(t0), "end": tm(t1), "gain_db": -6}])
        rev["step"], rev["step_hash"] = made["revision"], made["state_hash"]
        op = made["ops"][0]
        c.add("set_gain is stored on the clip: offset and duration, not timeline times", frac(op.get("offset", -1)) == t0 - a2[3] and frac(op.get("duration", -1)) == t1 - t0 and "start" not in op and "end" not in op, stored=op)
        r, full = edited("step -6 dB", rev["step"], -6, 0, "step.wav")
        kept["step_sha"] = r["audio_sha256"]

    def ranges():
        full = kept["step.wav"]
        a, b = t0 - F(1, 7), t1 + F(1, 9)
        want = (ceil(a * R), ceil(b * R))
        r, part = render("step-range.wav", revision=rev["step"], start=tm(a), end=tm(b))
        got = (r["first_sample"], r["end_sample"])
        c.add("a range render is cut at the first sample at or after each end of the range", got == want, engine=got, expected=want, note=f"asked {tm(a)} .. {tm(b)} s")
        c.add("a range render of the word with margins is the same samples of the full render, bit for bit", same_bits(part, full[got[0]:got[1]]), **differ(part, full[got[0]:got[1]]))
        r1, alone = render("step-range-track-0.wav", revision=rev["step"], start=tm(a), end=tm(b), tracks=[0])
        _, whole = render("step-track-0.wav", revision=rev["step"], tracks=[0])
        c.add("a range render of track 0 alone is the same samples of track 0 rendered whole", same_bits(alone, whole[r1["first_sample"]:r1["end_sample"]]))
        rc, clean = render("step-clean.wav", revision=rev["step"], clean=True)
        rw, warm = render("step-warm.wav", revision=rev["step"])
        rr, clean_part = render("step-range-clean.wav", revision=rev["step"], start=tm(a), end=tm(b), clean=True)
        c.add("a cached (default) render equals a clean render: whole programme and range", same_bits(clean, full) and same_bits(warm, full) and same_bits(clean_part, part) and rc["sources"]["mode"] == "clean" and rw["sources"]["mode"] == "incremental",
              clean=rc["sources"], cached=rw["sources"], clean_range=rr["sources"], note=f"cached render reused {rw['sources']['reused']} clips and decoded {rw['sources']['decoded']}; clean decoded {rc['sources']['decoded']}")

    def restart():
        state["mcp"].close()
        state["mcp"] = Engine(server, str(root), cache=True)
        r, again = render("step-restarted.wav", revision=rev["step"])
        rb, base = render("before-restarted.wav", revision=rev["base"])
        c.add("after a restart of the server both revisions render to the same audio_sha256", r["audio_sha256"] == kept["step_sha"] and rb["audio_sha256"] == kept["before_sha"] and same_bits(again, kept["step.wav"]) and same_bits(base, kept["before"]),
              step=r["audio_sha256"], before=rb["audio_sha256"])
        state["mcp"].close()
        state["mcp"] = Engine(server, str(root), cache=False)
        r, cold = render("step-restarted-no-cache.wav", revision=rev["step"])
        c.add("a new server without the cache renders the same audio_sha256", r["audio_sha256"] == kept["step_sha"])
        state["mcp"].close()
        state["mcp"] = Engine(server, str(root), cache=True)
        replay = call("project_replay", project=P)
        c.add("project_replay rebuilds every revision and ends on the edited state", replay["revisions_verified"] >= rev["step"] and replay["head_revision"] == rev["step"] and replay["state_hash"] == rev["step_hash"], revisions_verified=replay["revisions_verified"])

    def undo():
        u = call("edit_undo", project=P, expected_revision=rev["step"])
        r, back = render("undone.wav", revision=u["revision"])
        c.add("edit_undo returns the PCM of before the edit, bit for bit", same_bits(back, kept["before"]) and u["state_hash"] == rev["base_hash"] and r["audio_sha256"] == kept["before_sha"] and r["gains"] == [], **differ(back, kept["before"]))
        again = call("edit_apply", project=P, expected_revision=u["revision"], ops=[{"op": "set_gain", "clip": "a2", "id": "word", "start": tm(t0), "end": tm(t1), "gain_db": -6}])
        r, redo = render("reapplied.wav", revision=again["revision"])
        c.add("applying the same level change again gives the edited PCM, bit for bit", same_bits(redo, kept["step.wav"]) and again["state_hash"] == rev["step_hash"] and r["audio_sha256"] == kept["step_sha"], **differ(redo, kept["step.wav"]))
        rev["head"] = again["revision"]

    def ramped():
        ramp = F(1, 47)
        made = call("edit_apply", project=P, expected_revision=rev["head"], label="the word, 18 dB down with ramps",
                    ops=[{"op": "set_gain", "clip": "a2", "id": "word", "offset": tm(t0 - a2[3]), "duration": tm(t1 - t0), "gain_db": -18, "ramp": tm(ramp)}])
        rev["head"] = made["revision"]
        edited("ramped -18 dB", made["revision"], -18, floor(ramp * R), "ramped.wav")
        # The level change belongs to the clip: move the clip by a third of a second less half a sample and it follows.
        to = F(30) + F(1, 3)
        moved = call("edit_apply", project=P, expected_revision=rev["head"], ops=[{"op": "move_clip", "id": "a2", "start": tm(to)}])
        m0, m1 = t0 + to - a2[3], t1 + to - a2[3]
        there = (ceil(m0 * R), ceil(m1 * R), -18, floor(ramp * R))
        g = [g for g in call("timeline_inspect", project=P, revision=moved["revision"]).get("gains", []) if g["id"] == "word"]
        _, alone = render("moved-track-0.wav", revision=moved["revision"], tracks=[0])
        want = reference(sources, tracks=[0], gain=there, clips=[k if k[1] != "a2" else (k[0], k[1], k[2], to, k[4], k[5]) for k in CLIPS])
        d = differ(alone, want)
        c.add("a moved clip takes its level change with it: new samples by the same rule, track 0 as the numpy reference", len(g) == 1 and (g[0]["first_sample"], g[0]["end_sample"]) == there[:2] and within_ulp(alone, want) == 0, **d, engine=g,
              note=f"now samples {there[0]} .. {there[1]} ({there[1] - there[0]}; it was {end - first}); {d.get('values_differ')} values differ from the reference")
        back = call("edit_undo", project=P, expected_revision=moved["revision"])
        rev["head"] = back["revision"]
        gone = call("edit_apply", project=P, expected_revision=rev["head"], ops=[{"op": "remove_gain", "clip": "a2", "id": "word"}])
        rev["head"] = gone["revision"]
        r, back = render("removed.wav", revision=gone["revision"])
        c.add("remove_gain returns the PCM of before the edit, bit for bit", same_bits(back, kept["before"]) and gone["state_hash"] == rev["base_hash"], **differ(back, kept["before"]))

    def errors():
        head = rev["head"]
        gain = lambda **kw: {"op": "set_gain", "clip": "a2", "gain_db": -6, **kw}
        cases = {
            "a level change on a video clip": [{"op": "set_gain", "clip": "picture", "offset": 0, "duration": "1/2", "gain_db": -6}],
            "two level changes that overlap": [gain(id="one", start=tm(t0), end=tm(t1)), gain(id="two", start=tm(t1 - F(1, 48000)), end=tm(t1 + 1))],
            "an interval that starts before the clip": [gain(start=tm(a2[3] - F(1, 100)), end=tm(t1))],
            "an interval that ends after the clip": [gain(start=tm(t0), end=tm(a2[3] + a2[5] + F(1, 96000)))],
            "gain_db above 24": [gain(start=tm(t0), end=tm(t1), gain_db=24.5)],
            "gain_db below -120": [gain(start=tm(t0), end=tm(t1), gain_db=-121)],
            "ramps longer than the interval": [gain(start=tm(t0), end=tm(t1), ramp=tm((t1 - t0) / 2 + F(1, 1000000)))],
            "an empty interval": [gain(start=tm(t0), end=tm(t0))],
        }
        for name, ops in cases.items():
            error = state["mcp"].refuses("edit_apply", project=P, expected_revision=head, ops=ops)
            c.add(f"refused: {name}", error is not None and error.get("code") == "invalid_op", error=error, note=(error or {}).get("message", "ACCEPTED"))
            if error is None:
                head = call("project_status", project=P)["head_revision"]
        status = call("project_status", project=P, detail="full")
        c.add("the refused edits left the project where it was", status["head_revision"] == rev["head"] and status["state_hash"] == rev["base_hash"], head_revision=status["head_revision"])
        # Level changes that meet end to start do not overlap: the end of one is not its own.
        ok = state["mcp"].refuses("edit_apply", project=P, expected_revision=status["head_revision"], ops=[gain(id="one", start=tm(t0), end=tm(t1)), gain(id="two", start=tm(t1), end=tm(t1 + 1), gain_db=24), gain(id="low", start=tm(t0 - 1), end=tm(t0), gain_db=-120)])
        c.add("accepted: level changes that meet end to start, at -120 dB and at +24 dB", ok is None, error=ok)

    def loudness():
        before = kept["before"]
        mine, theirs = levels(before), ebur128(root / "before.wav")
        got = call("audio_measure", project=P, revision=rev["base"])
        lv = got["levels"]
        record["programme"] = {"engine": lv, "numpy": mine, "ffmpeg_ebur128": theirs}
        c.add("audio_measure covers the whole programme", (got["first_sample"], got["end_sample"], got["master_gain_db"]) == (0, N, 0))
        c.add("integrated loudness of the 90 s: the engine within 0.05 LU of numpy and 0.15 LU of FFmpeg", near(lv.get("integrated_lufs"), mine["integrated_lufs"], 0.05) and near(lv.get("integrated_lufs"), theirs["integrated_lufs"], 0.15),
              note=f"engine {lv.get('integrated_lufs')}, numpy {mine['integrated_lufs']:.4f}, FFmpeg {theirs['integrated_lufs']} LUFS")
        c.add("true peak of the 90 s: the engine within 0.1 dB of numpy and 0.25 dB of FFmpeg", near(lv.get("true_peak_dbtp"), mine["true_peak_dbtp"], 0.1) and near(lv.get("true_peak_dbtp"), theirs["true_peak_dbtp"], 0.25),
              note=f"engine {lv.get('true_peak_dbtp')}, numpy {mine['true_peak_dbtp']:.4f}, FFmpeg {theirs['true_peak_dbtp']} dBTP")
        c.add("sample peak of the 90 s: the engine equals numpy", near(lv.get("sample_peak_dbfs"), mine["sample_peak_dbfs"], 1e-6), note=f"engine {lv.get('sample_peak_dbfs')}, numpy {mine['sample_peak_dbfs']:.6f} dBFS")
        a, b = 30 * R, 45 * R
        part = call("audio_measure", project=P, revision=rev["base"], start=30, end=45)["levels"]
        mine_part = levels(before[a:b])
        c.add("a 15 s range measures as that range alone: loudness within 0.05 LU, true peak within 0.1 dB", near(part.get("integrated_lufs"), mine_part["integrated_lufs"], 0.05) and near(part.get("true_peak_dbtp"), mine_part["true_peak_dbtp"], 0.1), engine=part, numpy=mine_part)
        down = call("audio_measure", project=P, revision=rev["base"], master_gain_db=-6)["levels"]
        c.add("a master level of -6 dB lowers loudness and both peaks by 6", all(near(down.get(k), lv.get(k, 0) - 6, 0.001) for k in ("integrated_lufs", "true_peak_dbtp", "sample_peak_dbfs")), engine=down)

        slack = 0.1  # between two honest 4x estimates of the same peak
        record["normalized"] = {}
        for target, ceiling, name in ((-14, None, "to-14"), (-23, None, "to-23"), (-8, -3, "to-8-under-3")):
            limit = -1 if ceiling is None else ceiling
            extra = {} if ceiling is None else {"peak_ceiling": ceiling}
            r, out = render(f"normalized-{name}.wav", keep=True, revision=rev["base"], loudness_target=target, **extra)
            n = r.get("normalization") or {}
            after, ff = levels(out), ebur128(root / f"normalized-{name}.wav")
            record["normalized"][name] = {"engine": n, "numpy": after, "ffmpeg_ebur128": ff}
            label = f"normalize to {target} LUFS under {limit} dBTP"
            headroom = limit - (mine["true_peak_dbtp"] + target - mine["integrated_lufs"])  # negative: the ceiling must limit
            limited = n.get("limited_by_ceiling")
            c.add(f"{label}: limited_by_ceiling is {headroom < 0}", limited == (headroom < 0) or abs(headroom) < slack, engine=limited, headroom_db=headroom,
                  note=f"the target needs {target - mine['integrated_lufs']:+.3f} dB, which puts the true peak {abs(headroom):.3f} dB {'over' if headroom < 0 else 'under'} the ceiling")
            if limited:
                c.add(f"{label}: the written file stays under the ceiling and is quieter than the target", after["true_peak_dbtp"] <= limit + slack and ff["true_peak_dbtp"] <= limit + slack and after["integrated_lufs"] < target,
                      note=f"true peak numpy {after['true_peak_dbtp']:.3f}, FFmpeg {ff['true_peak_dbtp']} dBTP; loudness {after['integrated_lufs']:.3f} LUFS")
                c.add(f"{label}: the level is set by the ceiling, not lower than it has to be", after["true_peak_dbtp"] >= limit - 0.25, true_peak_dbtp=after["true_peak_dbtp"])
            else:
                c.add(f"{label}: the written file is within 0.5 LU of the target, by numpy and by FFmpeg, and under the ceiling", near(after["integrated_lufs"], target, 0.5) and near(ff["integrated_lufs"], target, 0.5) and after["true_peak_dbtp"] <= limit + slack,
                      note=f"numpy {after['integrated_lufs']:.3f}, FFmpeg {ff['integrated_lufs']} LUFS; true peak {after['true_peak_dbtp']:.3f} dBTP")
            level = n.get("gain_db")
            want = (before.astype(np.float64) * 10.0 ** ((level or 0) / 20.0)).astype(f32)
            d = differ(out, want)
            c.add(f"{label}: one level for the whole programme: every sample is the 0 dB mix times 10^({level}/20), within one ulp", level is not None and r["master_gain_db"] == level and within_ulp(out, want) == 0, **d,
                  note=f"{d.get('values_differ')} of {want.size} values differ from the rounded 64-bit product")
            m, s = n.get("measured") or {}, n.get("result") or {}
            c.add(f"{label}: the loudness the engine reports before and after is within 0.05 LU of numpy", near(m.get("integrated_lufs"), mine["integrated_lufs"], 0.05) and near(s.get("integrated_lufs"), after["integrated_lufs"], 0.05),
                  note=f"after: engine {s.get('integrated_lufs')}, numpy {after['integrated_lufs']:.4f} LUFS")
            c.add(f"{label}: the true peak the engine reports before and after is within 0.1 dB of numpy", near(m.get("true_peak_dbtp"), mine["true_peak_dbtp"], 0.1) and near(s.get("true_peak_dbtp"), after["true_peak_dbtp"], 0.1),
                  note=f"after: engine {s.get('true_peak_dbtp')}, numpy {after['true_peak_dbtp']:.4f} dBTP")
            rp, part = render(f"normalized-{name}-range.wav", revision=rev["base"], loudness_target=target, start=40, end=42, **extra)
            c.add(f"{label}: a 2 s range gets the level of the whole programme and the same samples", (rp.get("normalization") or {}).get("gain_db") == level and same_bits(part, out[40 * R:42 * R]), range_gain_db=(rp.get("normalization") or {}).get("gain_db"))

    def peaks():
        """Three one-second sources, one per slot, measured by the engine and by exact interpolation at 16x."""
        n = np.arange(R)
        fade = np.sin(np.pi * n / R) ** 2
        m = np.arange(-40, 41)
        burst = np.zeros(R)
        burst[R // 2 - 40:R // 2 + 41] = 0.3 * np.cos(2 * np.pi * 0.4 * (m - 0.5)) * np.exp(-0.5 * ((m - 0.5) / 2.0) ** 2)
        cases = [
            ("a 12 kHz sine sampled 45 degrees off its crests", 0.5 * np.sin(2 * np.pi * n / 4 + np.pi / 4) * fade, 0.1),
            ("a steady 19.2 kHz sine whose crests fall between samples", 0.5 * np.sin(2 * np.pi * 0.4 * n + 0.1 * np.pi + np.pi / 2) * fade, 0.5),
            ("a 19.2 kHz burst whose crest falls between two small samples", burst, 0.5),
        ]
        call("project_create", project="peaks.toma", width=64, height=36, frame_rate=30, audio_rate=R)
        ops = []
        for i, (_, x, _) in enumerate(cases):
            write_wav(root / f"peak-{i}.wav", np.stack([x, x], axis=1), "f32")
            ops.append({"op": "add_clip", "id": f"peak-{i}", "media": call("media_import", project="peaks.toma", path=f"peak-{i}.wav")["hash"], "stream": "audio", "start": i, "duration": 1})
        call("edit_apply", project="peaks.toma", expected_revision=0, ops=ops)
        record["peaks"] = []
        for i, (name, x, slack) in enumerate(cases):
            got = call("audio_measure", project="peaks.toma", start=i, end=i + 1)["levels"]
            pcm = read_wav(root / f"peak-{i}.wav")[0]
            exact, sample = db(true_peak(pcm, 16)), db(float(np.abs(pcm).max()))
            under = None if got.get("true_peak_dbtp") is None else got["true_peak_dbtp"] - exact
            record["peaks"].append({"case": name, "engine": got, "exact_dbtp": exact, "sample_peak_dbfs": sample})
            c.add(f"true peak of {name}: within {slack} dB of exact", under is not None and abs(under) <= slack, engine_minus_exact_db=under,
                  note=f"engine {got.get('true_peak_dbtp')}, exact {exact:.3f} dBTP ({under:+.3f} dB); highest sample {sample:.3f} dBFS")

    for name, body in (("build", build), ("before the edit", before), ("step", step), ("ranges and cache", ranges), ("restart", restart), ("undo", undo), ("ramp", ramped), ("errors", errors), ("loudness", loudness), ("true peak", peaks)):
        c.section(name, body)
    c.add("every .wav is 32-bit float stereo at 48 kHz behind a 58-byte header, with the hashes and length the engine reported", not bad_files and len(renders) > 0, files=len(renders), wrong=bad_files)
    record["renders"] = renders
    record["revisions"] = rev
    try:
        state["mcp"].close()
    except Exception:
        pass


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--server", help="the built tomada-mcp")
    ap.add_argument("--root", required=True, help="workspace directory to create")
    ap.add_argument("--evidence", help="directory that receives audio_mix.json. Default: the root")
    ap.add_argument("--self-test", action="store_true", help="only check this script's own sources, reference and measuring; no server")
    args = ap.parse_args()
    if not args.self_test and not args.server:
        ap.error("--server is needed unless --self-test")
    root = pathlib.Path(args.root)
    root.mkdir(parents=True)  # fails if it exists
    evidence = pathlib.Path(args.evidence) if args.evidence else root
    evidence.mkdir(parents=True, exist_ok=True)
    clock = time.monotonic()

    words = make_sources(root)["dialogue-a"]
    ffmpeg("-f", "lavfi", "-i", "testsrc2=size=64x36:rate=30:duration=1", "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-threads", "1", str(root / "picture.mp4"))
    sources = {name: read_wav(root / f"{name}.wav")[0] for name in dict.fromkeys(k[2] for k in CLIPS)}
    word = pick_word(words)
    mix = reference(sources)
    c = Checks()
    record = {
        "script": "scripts/audio_mix.py", "mode": "self-test" if args.self_test else "engine",
        "ffmpeg": subprocess.run([FFMPEG, "-version"], capture_output=True, text=True).stdout.splitlines()[0], "numpy": np.__version__,
        "sources": {name: {"sha256": sha((root / f"{name}.wav").read_bytes()), "frames": len(a), "channels": a.shape[1]} for name, a in sources.items()},
        "clips": [{"track": t, "id": i, "source": s, "start": str(a), "source_in": str(b), "duration": str(d), "first_sample": placed((t, i, s, a, b, d))[0], "end_sample": placed((t, i, s, a, b, d))[1]} for t, i, s, a, b, d in CLIPS],
        "word": {"clip": WORD_CLIP, "start": str(word[0]), "end": str(word[1]), "first_sample": ceil(word[0] * R), "end_sample": ceil(word[1] * R)},
        "reference_mix_sha256": sha(mix.tobytes()),
    }
    c.section("this script", lambda: record.update(reference_levels=dict(zip(("numpy", "ffmpeg_ebur128"), self_checks(c, root, sources, mix, word)))))
    if not args.self_test:
        engine_checks(c, args.server, root, sources, mix, word, record)
    failed = c.table()
    record.update(checks=c.rows, passed=len(c.rows) - failed, failed=failed, seconds=round(time.monotonic() - clock, 1))
    out = evidence / "audio_mix.json"
    out.write_text(json.dumps(record, indent=1, default=lambda o: o.item() if hasattr(o, "item") else str(o)) + "\n")
    print(f"evidence: {out}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
