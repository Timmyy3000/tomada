#!/usr/bin/env python3
"""Check clip fades and track roles, mute and solo against a real tomada-mcp
process, in under a minute.

    cargo build --release
    uv run --with numpy python scripts/audio_tracks.py \\
        --server target/release/tomada-mcp --root out/audio-tracks --evidence out/audio-tracks

The root must not exist yet. It receives three generated sources of five
seconds, two project files and the rendered .wav files. `--evidence` receives
`audio_tracks.json`. `--only fades` or `--only tracks` runs one half.

Like scripts/audio_mix.py, whose file reading and comparing it borrows, this
script shares no code with the engine: every expected sample is computed here
in numpy from the sources and exact fractions.

The rules it holds the engine to:

  - a fade of `seconds` is n = floor(seconds * 48000) samples. The clip's
    k-th sample (from 0) is multiplied by (k + 1) / (n + 1) while k < n; the
    end mirrors it. A fade and a level change over one sample become one
    64-bit factor, (fade in * fade out) * level, and the product with the
    sample is rounded to 32 bits once. One unit in the last place is allowed,
    because the factor can be formed in more than one correct order;
  - a track is heard when it is not muted and either no audio track is
    soloed or it is soloed. That holds for every mix, also one narrowed with
    `tracks`. The heard tracks are summed in the order they always were;
  - a role never changes a sample.

It prints one line per check and exits 1 if any failed.
"""
import argparse, hashlib, json, pathlib, subprocess, sys, time
from fractions import Fraction as F

import numpy as np

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from audio_mix import FFMPEG, Checks, Engine, R, ceil, differ, factors, ffmpeg, floor, frac, read_wav, same_bits, stereo, tm, within_ulp, write_wav

f32 = np.float32
SECONDS = 4
N = R * SECONDS
HALF = F(1, 2 * R)  # half a sample

#: Track, id, source, timeline start, source_in, duration: seconds, exact.
CLIPS = [
    (0, "a", "one", HALF, F(1, 7), F(3, 2) + HALF),  # off the grid at both ends
    (0, "b", "one", F(2), F(1, 3), F(2)),
    (1, "c", "two", F(1), F(0), F(5, 2)),
    (2, "d", "three", F(1, 3) + HALF, F(1, 9), F(3)),  # start and end between samples
    (3, "e", "two", F(0), F(1, 2), F(4)),
]


def make_sources(root):
    rng = np.random.default_rng(71)
    t = np.arange(5 * R) / R
    one = np.stack([0.2 * np.sin(2 * np.pi * 311.3 * t), 0.18 * np.sin(2 * np.pi * 207.7 * t + 1)], axis=1) + 0.03 * rng.standard_normal((5 * R, 2))
    two = (0.15 * np.sin(2 * np.pi * (140 + 30 * t) * t) + 0.02 * rng.standard_normal(5 * R)).reshape(-1, 1)
    three = 0.08 * rng.standard_normal((5 * R, 2)) * (0.6 + 0.4 * np.sin(2 * np.pi * 1.7 * t))[:, None]
    write_wav(root / "one.wav", one, "f32")
    write_wav(root / "two.wav", two, "s16")
    write_wav(root / "three.wav", three, "s24")
    ffmpeg("-f", "lavfi", "-i", "testsrc2=size=64x36:rate=30:duration=1", "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-threads", "1", str(root / "picture.mp4"))
    return {name: read_wav(root / f"{name}.wav")[0] for name in ("one", "two", "three")}


class Clip:
    def __init__(self, track, id, source, start, source_in, duration):
        self.track, self.id, self.source, self.start, self.source_in, self.duration = track, id, source, start, source_in, duration
        self.fade_in = self.fade_out = F(0)
        self.gains = []  # (offset, duration, dB, ramp), seconds of the clip

    def span(self):
        return ceil(self.start * R), ceil((self.start + self.duration) * R)

    def fade_samples(self):
        return floor(self.fade_in * R), floor(self.fade_out * R)

    def factor(self):
        first, end = self.span()
        k = np.arange(end - first, dtype=np.int64)
        n_in, n_out = self.fade_samples()
        out = np.where(k < n_in, (k + 1) / (n_in + 1), 1.0) * np.where(k[::-1] < n_out, (k[::-1] + 1) / (n_out + 1), 1.0)
        for offset, duration, level, ramp in self.gains:
            a, b = ceil((self.start + offset) * R), ceil((self.start + offset + duration) * R)
            out[a - first:b - first] = out[a - first:b - first] * factors(a, b, level, floor(ramp * R))
        return out

    def pcm(self, sources):
        first, end = self.span()
        source = sources[self.source]
        at = first + floor((self.source_in - self.start) * R)
        out = np.zeros((end - first, 2), f32)
        a, b = max(at, 0), min(at + end - first, len(source))
        out[a - at:b - at] = stereo(source[a:b])
        factor = self.factor()[:, None]
        return first, end, np.where(factor == 1.0, out, (out.astype(np.float64) * factor).astype(f32))


def fresh():
    return {k[1]: Clip(*k) for k in CLIPS}


def mix(clips, sources, tracks=None):
    """The clips on the given tracks (all when None), summed in float32 by track, start, id."""
    out, written = np.zeros((N, 2), f32), np.zeros(N, bool)
    for clip in sorted(clips.values(), key=lambda k: (k.track, k.start, k.id)):
        if tracks is not None and clip.track not in tracks:
            continue
        first, end, pcm = clip.pcm(sources)
        seen = written[first:end]
        out[first:end] = np.where(seen[:, None], out[first:end] + pcm, pcm)
        written[first:end] = True
    return out


def sha(data):
    return hashlib.sha256(data).hexdigest()


class Session:
    """One project on one server: calls, renders read back here, and the head revision."""

    def __init__(self, server, root, project, c):
        self.server, self.root, self.project, self.c = server, root, project, c
        self.mcp = Engine(server, str(root), cache=True)
        self.head, self.bad_files, self.renders = 0, [], 0

    def call(self, tool, **kw):
        return self.mcp.call(tool, project=self.project, **kw)

    def restart(self):
        self.mcp.close()
        self.mcp = Engine(self.server, str(self.root), cache=True)

    def edit(self, *ops, **kw):
        made = self.call("edit_apply", expected_revision=self.head, ops=list(ops), **kw)
        self.head = made["revision"]
        return made

    def undo(self):
        made = self.call("edit_undo", expected_revision=self.head)
        self.head = made["revision"]
        return made

    def refuses(self, *ops):
        return self.mcp.refuses("edit_apply", project=self.project, expected_revision=self.head, ops=list(ops))

    def render(self, **kw):
        name = f"{pathlib.Path(self.project).stem}-render.wav"
        r = self.call("render_audio", output=name, overwrite=True, **kw)
        raw = (self.root / name).read_bytes()
        pcm, rate, offset, tag, bits = read_wav(self.root / name)
        self.renders += 1
        if (rate, offset, tag, bits, pcm.shape[1]) != (R, 58, 3, 32, 2) or len(pcm) != r["end_sample"] - r["first_sample"] or sha(raw[offset:]) != r["audio_sha256"]:
            self.bad_files.append(kw)
        return r, pcm

    def build(self, sources):
        self.call("project_create", width=64, height=36, frame_rate=30, audio_rate=R)
        media = {name: self.call("media_import", path=f"{name}.wav")["hash"] for name in sources}
        picture = self.call("media_import", path="picture.mp4")["hash"]
        ops = [{"op": "add_clip", "id": "picture", "media": picture, "stream": "video", "start": 0, "duration": 1}]
        ops += [{"op": "add_clip", "id": i, "media": media[s], "stream": "audio", "track": t, "start": tm(a), "source_in": tm(b), "duration": tm(d)} for t, i, s, a, b, d in CLIPS]
        return self.edit(*ops)


def exact(c, name, got, want, **detail):
    """A check that `got` is `want` within one float32 unit in the last place; the note says whether bit for bit."""
    d = differ(got, want)
    ok = got.shape == want.shape and within_ulp(got, want) == 0
    return c.add(name, ok, **d, **detail, note=detail.get("note") or (f"bit-identical {d.get('bit_identical')}" + ("" if d.get("bit_identical") else f"; {d.get('bits_differ')} values differ, max abs diff {d.get('max_abs_diff')}")))


def set_fade(clip, **kw):
    return {"op": "set_fade", "clip": clip, **{k: tm(v) for k, v in kw.items()}}


# ------------------------------------------------------------------ fades

def fade_checks(c, server, root, sources, record):
    s = Session(server, root, "fades.toma", c)
    clips = fresh()
    kept = {}

    def timings(listing):
        return {f["clip"]: (f["track"], f["first_sample"], f["end_sample"], f["fade_in_samples"], f["fade_out_samples"]) for f in listing}

    def expected_timings(inside=None):
        out = {}
        for k in clips.values():
            if (k.fade_in or k.fade_out) and (inside is None or (k.span()[0] < inside[1] and k.span()[1] > inside[0])):
                out[k.id] = (k.track, *k.span(), *k.fade_samples())
        return out

    def whole(label, revision=None, untouched=()):
        """Mix and every track against numpy; fade listings; tracks named in `untouched` against the bare render."""
        r, full = s.render(**({} if revision is None else {"revision": revision}))
        exact(c, f"{label}: the mix is the numpy reference", full, mix(clips, sources))
        worst, alone = {}, {}
        for t in range(4):
            _, alone[t] = s.render(tracks=[t], **({} if revision is None else {"revision": revision}))
            want = mix(clips, sources, tracks=[t])
            if alone[t].shape != want.shape or within_ulp(alone[t], want):
                worst[t] = differ(alone[t], want)
        bits = sum(differ(alone[t], mix(clips, sources, tracks=[t])).get("bits_differ", 1) for t in range(4))
        c.add(f"{label}: each of the 4 tracks alone is the numpy reference of that track", not worst, differing=worst, note=f"bit-identical {bits == 0}")
        total = alone[0].copy()
        for t in range(1, 4):
            total = total + alone[t]
        c.add(f"{label}: the mix is the 4 track renders added in order, bit for bit", same_bits(full, total), **differ(full, total))
        seen = s.call("timeline_inspect", **({} if revision is None else {"revision": revision}))
        c.add(f"{label}: timeline_inspect.fades and render_audio.fades give the samples this script computed", timings(seen.get("fades", [])) == expected_timings() == timings(r.get("fades", [])),
              inspect=seen.get("fades"), render=r.get("fades"), expected=expected_timings())
        for t in untouched:
            c.add(f"{label}: track {t} is bit-identical to the render without fades", same_bits(alone[t], kept["bare"][t]))
        return r, full, alone

    def build():
        made = s.build(sources)
        kept["base"], kept["base_hash"] = made["revision"], made["state_hash"]
        status = s.call("project_status")
        text = json.dumps(status["state"])
        c.add("a project with no fades serialises with no fade fields", "fade" not in text, state_mentions_fade="fade" in text)
        r, full = s.render()
        kept["bare"] = {t: s.render(tracks=[t])[1] for t in range(4)}
        kept["bare_mix"], kept["bare_sha"] = full, r["audio_sha256"]
        exact(c, "without fades: the mix is the numpy reference", full, mix(clips, sources))
        c.add("without fades: render_audio lists no fades", not r.get("fades"), engine=r.get("fades"))

    def crossfade():
        """a fades out on track 0 while c fades in on track 1; a's fade-in is not a whole number of samples."""
        clips["a"].fade_in, clips["a"].fade_out, clips["c"].fade_in = F(1, 7), F(1, 2), F(1, 2)
        made = s.edit(set_fade("a", fade_in=F(1, 7), fade_out=F(1, 2)), set_fade("c", fade_in=F(1, 2)))
        kept["cross"], kept["cross_hash"] = made["revision"], made["state_hash"]
        r, full, alone = whole("crossfade on two tracks", untouched=(2, 3))
        kept["cross_mix"], kept["cross_sha"] = full, r["audio_sha256"]
        first, end = clips["a"].span()
        n_in, n_out = clips["a"].fade_samples()
        was, now = kept["bare"][0], alone[0]
        c.add(f"clip a (off the grid, samples {first} .. {end}): a fade of 1/7 s is {n_in} samples; between the fades nothing changed, bit for bit",
              n_in == 6857 and same_bits(now[first + n_in:end - n_out], was[first + n_in:end - n_out]) and same_bits(now[end:], was[end:]) and same_bits(now[:first], was[:first]))
        k = np.abs(was[first:end, 0]) > 0.01
        ratio = np.where(k, now[first:end, 0].astype(np.float64) / np.where(k, was[first:end, 0], 1), np.nan)
        edge = [float(ratio[0] * (n_in + 1)), float(ratio[n_in - 1] * (n_in + 1) / n_in), float(ratio[-1] * (n_out + 1)), float(ratio[-n_out] * (n_out + 1) / n_out)]
        steps = np.diff(ratio[:n_in])
        c.add("read back from the samples: the first sample is at 1/(n+1), the n-th at n/(n+1), sample n at full level, the end mirrored",
              all(np.isnan(v) or abs(v - 1) < 1e-4 for v in edge) and float(np.nanmax(np.abs(steps - 1 / (n_in + 1)))) < 1e-5 and now[first + n_in, 0] == was[first + n_in, 0] and now[end - n_out - 1, 0] == was[end - n_out - 1, 0],
              edge_ratios=edge)
        # A range shorter than the fades, inside both of them.
        a, b = F(11, 10) + F(1, 7 * R), F(13, 10)
        rr, part = s.render(start=tm(a), end=tm(b))
        cut = (ceil(a * R), ceil(b * R))
        c.add("a range render inside the crossfade is the same samples of the full render, bit for bit, and lists both fades",
              (rr["first_sample"], rr["end_sample"]) == cut and same_bits(part, full[cut[0]:cut[1]]) and timings(rr.get("fades", [])) == expected_timings(cut), engine=rr.get("fades"))
        rr, part = s.render(start=3, end=tm(F(7, 2)))
        c.add("a range render past both fades lists only the clip in range that has one", timings(rr.get("fades", [])) == expected_timings((3 * R, 7 * R // 2)) and same_bits(part, full[3 * R:7 * R // 2]), engine=rr.get("fades"))
        _, clean = s.render(clean=True)
        c.add("a cached render equals a clean render", same_bits(clean, full))

    def partial():
        """Only the fields given change; 0 removes."""
        made = s.edit(set_fade("a", fade_in=F(1, 3)))
        clips["a"].fade_in = F(1, 3)
        stored = made["ops"][0]
        status = {k["id"]: k for k in s.call("project_status")["state"]["timeline"]["clips"]}
        c.add("set_fade with only fade_in leaves fade_out as it was", frac(status["a"].get("fade_in", 0)) == F(1, 3) and frac(status["a"].get("fade_out", 0)) == F(1, 2), state=status["a"], stored=stored)
        made = s.edit(set_fade("a", fade_in=0))
        clips["a"].fade_in = F(0)
        status = {k["id"]: k for k in s.call("project_status")["state"]["timeline"]["clips"]}
        _, alone = s.render(tracks=[0])
        ok = exact(c, "fade_in 0 removes the fade-in and keeps the fade-out", alone, mix(clips, sources, tracks=[0]))
        c.add("a removed fade leaves no field in the state", "fade_in" not in status["a"] and "fade_out" in status["a"], state=status["a"])
        made = s.edit(set_fade("a", fade_in=F(1, 7)))
        clips["a"].fade_in = F(1, 7)
        c.add("setting the fade-in again returns the crossfade state", made["state_hash"] == kept["cross_hash"])
        tiny = s.edit(set_fade("e", fade_in=HALF))
        clips["e"].fade_in = HALF
        _, alone = s.render(tracks=[3])
        seen = timings(s.call("timeline_inspect").get("fades", []))
        c.add("a fade shorter than one sample is stored, is listed with 0 samples and changes no sample", same_bits(alone, kept["bare"][3]) and seen.get("e", (None,) * 5)[3:] == (0, 0), listed=seen.get("e"))
        s.undo()
        clips["e"].fade_in = F(0)

    def meeting():
        """Fades that fill the clip, on a clip off the grid, and a fade under a ramped level change."""
        d, b = clips["d"], clips["b"]
        d.fade_in, d.fade_out = F(1), F(2)
        b.fade_out = F(10001, 30000)  # 16001.6 samples
        b.gains = [(F(3, 2) + F(1, 3 * R), F(2, 5), -9.5, F(1, 50))]  # ramps down inside the fade-out and ends before the clip does
        made = s.edit(set_fade("d", fade_in=d.fade_in, fade_out=d.fade_out), set_fade("b", fade_out=b.fade_out),
                      {"op": "set_gain", "clip": "b", "id": "dip", "offset": tm(b.gains[0][0]), "duration": tm(b.gains[0][1]), "gain_db": -9.5, "ramp": tm(b.gains[0][3])})
        kept["all"], kept["all_hash"] = made["revision"], made["state_hash"]
        first, end = d.span()
        n_in, n_out = d.fade_samples()
        c.add(f"fade_in + fade_out == duration on clip d: {n_in} + {n_out} samples in a clip of {end - first}", n_in + n_out == end - first, note="no sample of the clip is at full level")
        r, full, alone = whole("fades that meet, and a fade under a level change", untouched=(3,))
        kept["all_mix"], kept["all_sha"] = full, r["audio_sha256"]
        # Is it one factor and one rounding? The other way, rounding to 32 bits after the fade and again after the level, gives other samples.
        bf, be, _ = b.pcm(sources)
        bare = Clip(*CLIPS[1])
        _, _, raw = bare.pcm(sources)
        fade_only = Clip(*CLIPS[1]); fade_only.fade_out = b.fade_out
        gain_only = Clip(*CLIPS[1]); gain_only.gains = b.gains
        twice = (((raw.astype(np.float64) * fade_only.factor()[:, None]).astype(f32)).astype(np.float64) * gain_only.factor()[:, None]).astype(f32)
        got = alone[0][bf:be]
        once = b.pcm(sources)[2]
        both = (fade_only.factor() != 1) & (gain_only.factor() != 1)
        d_once, d_twice = int(np.count_nonzero(got[both] != once[both])), int(np.count_nonzero(got[both] != twice[both]))
        c.add("where the fade and the level change overlap, the samples are one 64-bit factor rounded once, not two roundings", d_once == 0 and d_twice > 0, overlap_samples=int(both.sum()),
              note=f"{int(both.sum())} samples under both: {d_once} values differ from one rounding, {d_twice} from two")

    def stable():
        s.restart()
        r, again = s.render()
        replay = s.call("project_replay")
        c.add("after a restart the mix has the same audio_sha256, and project_replay ends on the same state", r["audio_sha256"] == kept["all_sha"] and replay["state_hash"] == kept["all_hash"] and replay["head_revision"] == s.head, revisions_verified=replay.get("revisions_verified"))
        r, old = s.render(revision=kept["cross"])
        c.add("the earlier revision still renders its own crossfade", r["audio_sha256"] == kept["cross_sha"])

    def moving():
        a = clips["a"]
        was = a.start
        a.start = F(1, 4) + F(1, 3 * R)
        s.edit({"op": "move_clip", "id": "a", "start": tm(a.start)})
        _, alone = s.render(tracks=[0])
        seen = timings(s.call("timeline_inspect").get("fades", []))
        ok = seen.get("a") == (0, *a.span(), *a.fade_samples())
        exact(c, "a moved clip takes its fades with it: track 0 is the numpy reference at the new place", alone, mix(clips, sources, tracks=[0]), listed=seen.get("a"))
        c.add("a moved clip's fades are listed at its new samples", ok, listed=seen.get("a"), expected=(0, *a.span(), *a.fade_samples()))
        s.undo()
        a.start = was
        gone = s.edit({"op": "remove_clip", "id": "b"})
        _, without = s.render(tracks=[0])
        held = clips.pop("b")
        exact(c, "with clip b removed, track 0 is clip a alone", without, mix(clips, sources, tracks=[0]))
        clips["b"] = held
        back = s.undo()
        r, full = s.render()
        c.add("undoing remove_clip restores the clip with its fade and its level change: same state hash, same PCM", back["state_hash"] == kept["all_hash"] and r["audio_sha256"] == kept["all_sha"] and same_bits(full, kept["all_mix"]))
        history = s.call("history_list")
        revisions = history["revisions"] if isinstance(history, dict) else history
        undo_ops = next((v["ops"] for v in revisions if v["revision"] == back["revision"]), [])
        restored = undo_ops[0] if undo_ops else {}
        c.add("the stored inverse of remove_clip is restore_clip, holding the fade and the level change", restored.get("op") == "restore_clip" and frac(restored.get("clip", {}).get("fade_out", 0)) == clips["b"].fade_out and len(restored.get("clip", {}).get("gains", [])) == 1, stored=undo_ops)
        replay = s.call("project_replay")
        c.add("project_replay passes over restore_clip", replay["state_hash"] == kept["all_hash"], revisions_verified=replay.get("revisions_verified"))

    def undoing():
        u = s.undo()  # the batch of `meeting`
        r, full = s.render()
        c.add("edit_undo of the second batch of fades returns the crossfade, bit for bit", u["state_hash"] == kept["cross_hash"] and r["audio_sha256"] == kept["cross_sha"] and same_bits(full, kept["cross_mix"]))
        made = s.edit(set_fade("a", fade_in=0, fade_out=0), set_fade("c", fade_in=0))
        r, full = s.render()
        text = json.dumps(s.call("project_status")["state"])
        c.add("removing every fade returns the first state: same hash, same PCM, no fade field", made["state_hash"] == kept["base_hash"] and r["audio_sha256"] == kept["bare_sha"] and "fade" not in text and not r.get("fades"))
        for k in clips.values():
            k.fade_in = k.fade_out = F(0)
            k.gains = []

    def errors():
        a = clips["a"]
        s.edit(set_fade("a", fade_in=F(1, 4)))
        cases = {
            "a fade on a video clip": set_fade("picture", fade_in=F(1, 4)),
            "a negative fade": set_fade("a", fade_out=F(-1, 100)),
            "a fade longer than the clip": set_fade("a", fade_in=a.duration + F(1, 10 * R)),
            "two fades that together are longer than the clip": set_fade("a", fade_out=a.duration - F(1, 4) + F(1, 10 * R)),
            "set_fade with neither field": {"op": "set_fade", "clip": "a"},
            "set_fade that changes nothing": set_fade("a", fade_in=F(1, 4)),
            "set_fade on a clip that does not exist": set_fade("nobody", fade_in=F(1, 4)),
            "restore_clip of a clip that is still there": {"op": "restore_clip", "clip": {"id": "a", "media": "0" * 64, "stream": "audio", "track": 0, "start": "0", "source_in": "0", "duration": "1"}},
        }
        head, state = s.head, s.call("project_status")["state_hash"]
        for name, op in cases.items():
            error = s.refuses(op)
            c.add(f"refused: {name}", error is not None and error.get("code") == "invalid_op", error=error, note=(error or {}).get("message", "ACCEPTED"))
            s.head = s.call("project_status")["head_revision"]
        c.add("the refused edits left the project where it was", s.head == head and s.call("project_status")["state_hash"] == state)
        ok = s.refuses(set_fade("a", fade_out=a.duration - F(1, 4)))
        c.add("accepted: two fades that together are exactly as long as the clip", ok is None, error=ok)

    for name, body in (("build", build), ("crossfade", crossfade), ("partial", partial), ("meeting", meeting), ("restart", stable), ("move and remove", moving), ("undo", undoing), ("refusals", errors)):
        c.section(f"fades, {name}", body)
    c.add("fades: every .wav is 32-bit float stereo behind a 58-byte header with the hash the engine reported", not s.bad_files and s.renders > 0, files=s.renders, wrong=s.bad_files)
    record["fades"] = {"renders": s.renders, "revisions": s.head}
    s.mcp.close()


# ------------------------------------------------------------------ roles, mute and solo

DEFAULT = ("audio", False, False)


def track_checks(c, server, root, sources, record):
    s = Session(server, root, "tracks.toma", c)
    clips = fresh()
    with_clips = sorted({k.track for k in clips.values()})
    settings = {}  # track -> (role, muted, solo); defaults are not kept
    kept, refs = {}, {}

    def get(t):
        return settings.get(t, DEFAULT)

    def put(t, **kw):
        role, muted, solo = get(t)
        settings[t] = (kw.get("role", role), kw.get("muted", muted), kw.get("solo", solo))
        if settings[t] == DEFAULT:
            del settings[t]
        return {"op": "set_track", "track": t, **kw}

    def heard(t):
        return not get(t)[1] and (not any(v[2] for v in settings.values()) or get(t)[2])

    def want_mix(only=None):
        key = tuple(t for t in with_clips if heard(t) and (only is None or t in only))
        if key not in refs:
            refs[key] = mix(clips, sources, tracks=key)
        return refs[key]

    def want_state():
        return [{"track": t, "role": v[0], "muted": v[1], "solo": v[2]} for t, v in sorted(settings.items())]

    def state_of(status):
        return status["state"]["timeline"].get("audio_tracks")

    def stored_ok(status):
        """As the spec stores it: sorted by track, default entries left out, the field left out when empty."""
        got = state_of(status)
        if not settings:
            return got is None
        return isinstance(got, list) and [{"track": g.get("track"), "role": g.get("role", "audio"), "muted": g.get("muted", False), "solo": g.get("solo", False)} for g in got] == want_state()

    def listed_ok(seen):
        want = [{"track": t, "role": get(t)[0], "muted": get(t)[1], "solo": get(t)[2], "heard": heard(t)} for t in sorted(set(with_clips) | set(settings))]
        return seen.get("tracks") == want, want

    def silent(only=None, span=(0, N)):
        return [t for t in with_clips if not heard(t) and (only is None or t in only) and any(k.track == t and k.span()[0] < span[1] and k.span()[1] > span[0] for k in clips.values())]

    def build():
        made = s.build(sources)
        kept["base"], kept["base_hash"] = made["revision"], made["state_hash"]
        status = s.call("project_status")
        c.add("a project with no track settings has no audio_tracks field", "audio_tracks" not in status["state"]["timeline"], timeline_keys=sorted(status["state"]["timeline"]))
        r, full = s.render()
        kept["mix"], kept["sha"] = full, r["audio_sha256"]
        kept["alone"] = {t: s.render(tracks=[t])[1] for t in with_clips}
        exact(c, "no settings: the mix is the numpy reference", full, want_mix())
        c.add("no settings: render_audio has no silent_tracks", "silent_tracks" not in r, engine=r.get("silent_tracks"))
        ok, want = listed_ok(s.call("timeline_inspect"))
        c.add("no settings: timeline_inspect.tracks lists the 4 tracks with clips, role audio, heard", ok, expected=want)

    def roles():
        made = s.edit(put(0, role="dialogue"), put(1, role="voiceover"), put(2, role="music"), put(3, role="effects"))
        r, full = s.render()
        status = s.call("project_status")
        c.add("roles on all 4 tracks change the state and not one sample", made["state_hash"] != kept["base_hash"] and r["audio_sha256"] == kept["sha"] and same_bits(full, kept["mix"]) and "silent_tracks" not in r, **differ(full, kept["mix"]))
        c.add("roles are stored in state.timeline.audio_tracks, sorted by track", stored_ok(status), engine=state_of(status), expected=want_state())
        ok, want = listed_ok(s.call("timeline_inspect"))
        c.add("timeline_inspect.tracks shows the roles", ok, expected=want)
        kept["roles_hash"] = made["state_hash"]
        made = s.edit(put(3, role="audio"), put(9, role="music"))
        status = s.call("project_status")
        r, full = s.render()
        c.add("a role back at its default leaves the list; a role on a track with no clips is kept; still not one sample changed", stored_ok(status) and same_bits(full, kept["mix"]), engine=state_of(status), expected=want_state())
        ok, want = listed_ok(s.call("timeline_inspect"))
        c.add("timeline_inspect.tracks lists a track that has a setting and no clip", ok, expected=want)
        u = s.undo()
        settings[3] = ("effects", False, False)
        del settings[9]
        c.add("undo of a role change restores the roles", u["state_hash"] == kept["roles_hash"] and stored_ok(s.call("project_status")))
        made = s.edit(put(0, role="audio"), put(1, role="audio"), put(2, role="audio"), put(3, role="audio"))
        status = s.call("project_status")
        c.add("every role back at its default: the field is gone and the state hash is the first one", made["state_hash"] == kept["base_hash"] and "audio_tracks" not in status["state"]["timeline"], engine=state_of(status))

    def combinations():
        """Mute and solo on tracks 0, 1 and 2 in all 64 combinations, one field per edit (Gray code); track 3 is never set."""
        fields = [(t, f) for t in (0, 1, 2) for f in ("muted", "solo")]
        wrong = {"mix": [], "silent": [], "listed": [], "stored": [], "narrowed": [], "narrowed_silent": [], "heard_alone": []}
        bits_off, previous = 0, 0
        for i in range(64):
            code = i ^ (i >> 1)
            if i:
                bit = (code ^ previous).bit_length() - 1
                t, f = fields[bit]
                s.edit(put(t, **{f: bool(code >> bit & 1)}))
            previous = code
            name = " ".join(f"{t}:{'M' if get(t)[1] else '-'}{'S' if get(t)[2] else '-'}" for t in (0, 1, 2))
            r, full = s.render()
            want = want_mix()
            if not same_bits(full, want):
                bits_off += 1
                if full.shape != want.shape or within_ulp(full, want):
                    wrong["mix"].append(name)
            if r.get("silent_tracks", []) != silent() or ("silent_tracks" in r) != bool(silent()):
                wrong["silent"].append({name: r.get("silent_tracks")})
            if not listed_ok(s.call("timeline_inspect"))[0]:
                wrong["listed"].append(name)
            if i % 8 == 0 and not stored_ok(s.call("project_status")):
                wrong["stored"].append(name)
            # `tracks` narrows and never un-mutes: two tracks, one of them rotating through all four.
            only = [i % 4, (i // 4 + 1 + i % 4) % 4]
            only = sorted(set(only))
            rn, part = s.render(tracks=only)
            if not same_bits(part, want_mix(only)):
                wrong["narrowed"].append({name: only})
            if rn.get("silent_tracks", []) != silent(only):
                wrong["narrowed_silent"].append({name: [only, rn.get("silent_tracks")]})
            if len(only) == 1 and heard(only[0]) and not same_bits(part, kept["alone"][only[0]]):
                wrong["heard_alone"].append({name: only})
        c.add("64 combinations of mute and solo on 3 tracks: the mix is the numpy sum of the heard tracks, in the same order", not wrong["mix"], wrong=wrong["mix"], note=f"{64 - bits_off} of 64 bit-identical")
        c.add("64 combinations: silent_tracks names the tracks with clips left out, and is absent when there are none", not wrong["silent"], wrong=wrong["silent"][:8])
        c.add("64 combinations: timeline_inspect.tracks gives role, muted, solo and heard for every track", not wrong["listed"], wrong=wrong["listed"][:8])
        c.add("8 of the combinations: audio_tracks holds exactly the tracks that are not at their defaults", not wrong["stored"], wrong=wrong["stored"])
        c.add("64 combinations, narrowed with `tracks`: the sum of the named tracks that are heard; a muted track stays silent", not wrong["narrowed"], wrong=wrong["narrowed"][:8])
        c.add("64 combinations, narrowed: silent_tracks names only the named tracks left out", not wrong["narrowed_silent"], wrong=wrong["narrowed_silent"][:8])
        c.add("a heard track rendered alone is bit-identical to itself before any setting", not wrong["heard_alone"], wrong=wrong["heard_alone"])
        record["tracks"] = {"combinations": 64, "wrong": wrong}
        # The Gray code ends with only track 2 soloed. Clear it.
        s.edit(*[put(t, muted=False, solo=False) if get(t)[1] and get(t)[2] else put(t, muted=False) if get(t)[1] else put(t, solo=False) for t in list(settings)])
        c.add("all settings cleared: the first state hash again", s.call("project_status")["state_hash"] == kept["base_hash"] and not settings)

    def rules():
        made = s.edit(put(1, muted=True, solo=True), put(2, solo=True))
        kept["rule_hash"] = made["state_hash"]
        r, full = s.render()
        c.add("mute wins over solo: track 1 muted and soloed is silent, track 2 soloed is the whole mix", same_bits(full, kept["alone"][2]) and r.get("silent_tracks") == [0, 1, 3], silent_tracks=r.get("silent_tracks"))
        level = s.call("audio_measure")["levels"].get("sample_peak_dbfs")
        want = 20 * np.log10(float(np.abs(kept["alone"][2]).max()))
        c.add("audio_measure hears the same tracks", level is not None and abs(level - want) < 1e-6, engine=level, expected=want)
        rr = s.call("render_range", output="tracks-range.mkv", overwrite=True)
        c.add("render_range hears the same tracks: its audio_sha256 is the hash of the numpy mix", rr["audio_sha256"] == sha(want_mix().tobytes()) and (rr["first_sample"], rr["end_sample"]) == (0, N))
        cmp = s.call("render_compare", a=kept["base"], b=s.head)
        c.add("render_compare hears each revision's own tracks", cmp["a_audio_sha256"] == kept["sha"] and cmp["b_audio_sha256"] == sha(want_mix().tobytes()) and not cmp["audio_identical"])
        r, part = s.render(start=tm(F(1, 10)), end=tm(F(3, 10)))
        c.add("silent_tracks counts only tracks with a clip in the rendered range", r.get("silent_tracks") == silent(span=(4800, 14400)) == [0, 3] and not part.any(), engine=r.get("silent_tracks"),
              note="0.1 .. 0.3 s: clips on tracks 0 and 3 only, both left out; the range is silence")
        r, old = s.render(revision=kept["base"])
        c.add("an earlier revision renders with its own settings: none", r["audio_sha256"] == kept["sha"] and "silent_tracks" not in r)
        u = s.undo()
        settings.clear()
        r, full = s.render()
        c.add("undo restores all three values on both tracks: first state hash, first PCM", u["state_hash"] == kept["base_hash"] and r["audio_sha256"] == kept["sha"])
        s.edit(put(40, solo=True))
        r, full = s.render()
        ok, want = listed_ok(s.call("timeline_inspect"))
        c.add("solo on a track with no clips still counts: every track with clips is silent", not full.any() and r.get("silent_tracks") == with_clips and ok, silent_tracks=r.get("silent_tracks"))
        s.edit(put(40, solo=False), put(1, muted=True, solo=True), put(2, solo=True), put(0, role="dialogue"))
        kept["set_hash"] = s.call("project_status")["state_hash"]
        kept["set_sha"] = s.render()[0]["audio_sha256"]
        s.restart()
        r, full = s.render()
        replay = s.call("project_replay")
        c.add("after a restart: the same audio_sha256, and project_replay ends on the same state", r["audio_sha256"] == kept["set_sha"] and same_bits(full, kept["alone"][2]) and replay["state_hash"] == kept["set_hash"], revisions_verified=replay.get("revisions_verified"))

    def errors():
        cases = {
            "set_track on track 64": {"op": "set_track", "track": 64, "muted": True},
            "an unknown role": {"op": "set_track", "track": 0, "role": "foley"},
            "set_track with no field": {"op": "set_track", "track": 0},
            "set_track that changes nothing (values it already has)": {"op": "set_track", "track": 1, "muted": True, "solo": True},
            "set_track that changes nothing (defaults on an unset track)": {"op": "set_track", "track": 5, "role": "audio", "muted": False},
        }
        head, state = s.head, s.call("project_status")["state_hash"]
        for name, op in cases.items():
            error = s.refuses(op)
            c.add(f"refused: {name}", error is not None and error.get("code") in ("invalid_op", "invalid_request"), error=error, note=(error or {}).get("message", "ACCEPTED"))
            s.head = s.call("project_status")["head_revision"]
        c.add("the refused edits left the project where it was", s.head == head and s.call("project_status")["state_hash"] == state)
        ok = s.refuses({"op": "set_track", "track": 63, "role": "effects"})
        c.add("accepted: a role on track 63", ok is None, error=ok)

    for name, body in (("build", build), ("roles", roles), ("combinations", combinations), ("rules", rules), ("refusals", errors)):
        c.section(f"tracks, {name}", body)
    c.add("tracks: every .wav is 32-bit float stereo behind a 58-byte header with the hash the engine reported", not s.bad_files and s.renders > 0, files=s.renders, wrong=s.bad_files)
    record.setdefault("tracks", {}).update(renders=s.renders, revisions=s.head)
    s.mcp.close()


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--server", required=True, help="the built tomada-mcp")
    ap.add_argument("--root", required=True, help="workspace directory to create")
    ap.add_argument("--evidence", help="directory that receives audio_tracks.json. Default: the root")
    ap.add_argument("--only", choices=["fades", "tracks"], help="run one half")
    args = ap.parse_args()
    root = pathlib.Path(args.root)
    root.mkdir(parents=True)  # fails if it exists
    evidence = pathlib.Path(args.evidence) if args.evidence else root
    evidence.mkdir(parents=True, exist_ok=True)
    clock = time.monotonic()
    sources = make_sources(root)
    c = Checks()
    record = {"script": "scripts/audio_tracks.py", "numpy": np.__version__, "ffmpeg": subprocess.run([FFMPEG, "-version"], capture_output=True, text=True).stdout.splitlines()[0],
              "clips": [{"track": t, "id": i, "source": s, "start": str(a), "source_in": str(b), "duration": str(d)} for t, i, s, a, b, d in CLIPS]}
    if args.only != "tracks":
        fade_checks(c, args.server, root, sources, record)
    if args.only != "fades":
        track_checks(c, args.server, root, sources, record)
    failed = c.table()
    record.update(checks=c.rows, passed=len(c.rows) - failed, failed=failed, seconds=round(time.monotonic() - clock, 1))
    out = evidence / "audio_tracks.json"
    out.write_text(json.dumps(record, indent=1, default=lambda o: o.item() if hasattr(o, "item") else str(o)) + "\n")
    print(f"{record['seconds']} s; evidence: {out}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
