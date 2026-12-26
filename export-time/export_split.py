"""Where the time goes in an export: the same made-up film, exported by one or more Tomada engines.

    python export_split.py --quick                          the installed Tomada, under ten minutes
    python export_split.py --engine NAME=PATH --real        more cases, with real footage from NASA (public domain)

It needs Python 3.8 or later and nothing besides. It makes its own small videos in a temporary
folder and deletes them at the end; it opens no project of yours and sends nothing anywhere
(--real downloads the footage). Close other programs first, and leave the computer alone while it runs.
The report is printed, and written to export-split.json beside this script.
"""
import argparse, glob, json, os, platform, queue, re, shutil, subprocess, sys, tempfile, threading, time

EXE = ".exe" if os.name == "nt" else ""
W, H, FPS = 1920, 1080, 30
NASA = "https://images-assets.nasa.gov/video/"
REAL = [  # 1080p30 H.264, cut from public-domain b-roll
    (NASA + "KSC-20220816-MH-CSH01-0001-Artemis_I_Rollout_for_Launch_BROLL-3311906/KSC-20220816-MH-CSH01-0001-Artemis_I_Rollout_for_Launch_BROLL-3311906~large.mp4", 60),
    (NASA + "KSC-20210427-MH-GEB01-0001-Artemis_I_Core_Stage_Arrival_at_KSC-3272982/KSC-20210427-MH-GEB01-0001-Artemis_I_Core_Stage_Arrival_at_KSC-3272982~large.mp4", 90),
    (NASA + "KSC-20210301-MH-FMX01-0002-ArtemisI-Forward-Assembly-Lift-and-Mate-3270288/KSC-20210301-MH-FMX01-0002-ArtemisI-Forward-Assembly-Lift-and-Mate-3270288~large.mp4", 60),
]
try:
    import psutil  # only for the share of the processor each program takes
except ImportError:
    psutil = None

def say(*a): print(*a, flush=True)
def run(cmd, **k): return subprocess.run(cmd, check=True, **k)
def frac(ms): return f"{int(ms)}/1000"

# ---------------------------------------------------------------- the engine

class Engine:
    """tomada-mcp over its standard input and output, with its own clock switched on."""
    def __init__(s, path, root, ffmpeg, flags=(), **more):
        env = {**os.environ, "TOMADA_TIMING": "1", **more, "TOMADA_FFMPEG": ffmpeg, "TOMADA_FFPROBE": os.path.join(os.path.dirname(ffmpeg), "ffprobe" + EXE) if os.path.dirname(ffmpeg) else "ffprobe"}
        s.p = subprocess.Popen([path, "--no-app", "--root", root, *flags], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env)
        s.n, s.said, s.marks, s.lines, s.note = 0, [], [], queue.Queue(), ""
        threading.Thread(target=lambda: [s.said.append(l.decode("utf-8", "replace")) for l in s.p.stderr], daemon=True).start()
        threading.Thread(target=s.read, daemon=True).start()
    def read(s):
        for l in s.p.stdout: s.lines.put((time.perf_counter(), l))
        s.lines.put((0, None))
    def __call__(s, tool, **args):
        s.n += 1; s.marks = []
        msg = {"jsonrpc": "2.0", "id": s.n, "method": "tools/call", "params": {"name": tool, "arguments": args, "_meta": {"progressToken": s.n}}}
        s.p.stdin.write((json.dumps(msg) + "\n").encode()); s.p.stdin.flush()
        while True:
            at, l = s.lines.get()
            if l is None: raise SystemExit("the engine ended: " + "".join(s.said[-5:]))
            r = json.loads(l)
            if r.get("method") == "notifications/progress": s.marks.append((at, r["params"].get("progress"), r["params"].get("message", ""))); continue
            if r.get("id") != s.n: continue
            if "error" in r: raise SystemExit(f"{tool}: {r['error']}")
            r = r["result"]
            if r.get("isError"): raise SystemExit(f"{tool}: {r['content'][0]['text'][:600]}")
            return r["structuredContent"]
    def close(s): s.p.stdin.close(); s.p.wait(20)

class Load:
    """How many cores the engine and each kind of program it starts keep busy. Needs psutil."""
    def __init__(s, pid): s.pid, s.stop, s.seen = pid, False, {}; s.t = threading.Thread(target=s.watch, daemon=True); s.began = time.perf_counter(); s.t.start()
    def watch(s):
        if not psutil: return
        me = psutil.Process(s.pid); first = sum(me.cpu_times()[:2])
        kinds = {}
        while not s.stop:
            try:
                s.seen[("engine", s.pid)] = sum(me.cpu_times()[:2]) - first
                for c in me.children():
                    try:
                        if c.pid not in kinds: kinds[c.pid] = "encoder" if any(a in ("libx264", "ffv1") for a in c.cmdline()) else "decoders"
                        s.seen[(kinds[c.pid], c.pid)] = sum(c.cpu_times()[:2])
                    except psutil.Error: pass
            except psutil.Error: return
            time.sleep(0.1)
    def end(s):
        s.stop = True; s.t.join(); took = time.perf_counter() - s.began; out = {}
        for (kind, _), cpu in s.seen.items(): out[kind] = out.get(kind, 0) + cpu
        return {k: round(v / took, 2) for k, v in out.items()}

# ---------------------------------------------------------------- the film

def footage(dir, ffmpeg, real, four):
    ff = [ffmpeg, "-hide_banner", "-nostdin", "-v", "error", "-y"]
    made = [f"shot{n}.mp4" for n in range(3)]
    for n, f in enumerate(made):
        f = os.path.join(dir, f)
        if real:
            url, at = REAL[n]
            run(ff + ["-ss", str(at), "-i", url, "-t", "22", "-map", "0:v:0", "-c", "copy", f])
        else:  # something that moves in every part of the picture, with a little grain, as a camera gives
            run(ff + ["-f", "lavfi", "-i", f"testsrc2=s={W}x{H}:r={FPS}:d=20", "-vf", f"hflip={'enable=1' if n == 1 else 'enable=0'},gblur=sigma={n * 2}:steps=1,noise=alls=6:allf=t,format=yuv420p",
                      "-c:v", "libx264", "-preset", "ultrafast", "-b:v", "12M", "-maxrate", "16M", "-bufsize", "16M", "-g", "60", f])
    if four:
        for n in range(3): run(ff + ["-i", os.path.join(dir, made[n]), "-t", "20", "-vf", "scale=3840:2160", "-c:v", "libx264", "-preset", "ultrafast", "-b:v", "40M", "-g", "60", os.path.join(dir, f"four{n}.mp4")])
    run(ff + ["-f", "lavfi", "-i", "sine=f=180:r=48000:d=100", "-af", "tremolo=f=4:d=0.9,volume=0.5", "-ac", "2", "-c:a", "aac", "-b:a", "160k", os.path.join(dir, "voice.m4a")])
    run(ff + ["-f", "lavfi", "-i", "sine=f=330:r=44100:d=100", "-af", "tremolo=f=0.5:d=0.4,volume=0.3", "-ac", "2", "-c:a", "aac", "-b:a", "192k", os.path.join(dir, "music.m4a")])

def film(e, name, seconds, zooms=True, captions=True, layers=True, shots="shot"):
    """A cut every two seconds, a slow zoom on each clip, captions as people speak, six titles, voice and ducked music."""
    e("project_create", project=name, width=W, height=H, frame_rate=FPS)
    media = [e("media_import", project=name, path=f"{shots}{n}.mp4")["hash"] for n in range(3)]
    voice, music = (e("media_import", project=name, path=f)["hash"] for f in ("voice.m4a", "music.m4a"))
    ops, room = [], 17
    for i in range(seconds // 2):
        ops.append({"op": "add_clip", "id": f"c{i}", "media": media[i % 3], "stream": "video", "track": 0, "start": i * 2, "source_in": i * 7 % room, "duration": 2})
        if zooms: ops.append({"op": "set_keyframes", "clip": f"c{i}", "property": "scale", "keys": [{"at": 0, "value": 1 if i % 2 else 1.12}, {"at": 2, "value": 1.12 if i % 2 else 1, "ease": "smooth"}]})
    ops += [{"op": "add_clip", "id": "voice", "media": voice, "stream": "audio", "track": 0, "start": 0, "duration": seconds}, {"op": "add_clip", "id": "music", "media": music, "stream": "audio", "track": 1, "start": 0, "duration": seconds},
            {"op": "set_track", "stream": "audio", "track": 0, "role": "voiceover"}, {"op": "set_duck", "track": 1, "by": ["voiceover"], "depth_db": -12}]
    if captions:
        says = ["So this is the part", "that nobody tells you about", "when you start a channel", "and it took me two years", "to work it out."]
        ops += [{"op": "add_cue", "start": frac(n * 1500 + 100), "end": frac(n * 1500 + 1500), "text": says[n % 5]} for n in range(seconds * 1000 // 1500)]
    if layers:
        for n in range(6):
            at, id = n * seconds // 6, f"t{n}"
            ops.append({"op": "add_text", "id": id, "text": f"Chapter {n + 1}: the numbers", "font": "DM Sans 700", "size_px": 90, "x": 120, "y": 200, "start": at, "duration": max(seconds // 6 - 1, 2)})
            ops.append({"op": "set_keyframes", "layer": id, "property": "opacity", "keys": [{"at": 0, "value": 0}, {"at": "1/2", "value": 1, "ease": "ease_out"}]})
            ops.append({"op": "set_keyframes", "layer": id, "property": "position", "keys": [{"at": 0, "value": {"x": 60, "y": 200}}, {"at": 1, "value": {"x": 120, "y": 200}, "ease": "back"}]})
    e("edit_apply", project=name, expected_revision=0, ops=ops)

# ---------------------------------------------------------------- one export, and its split

# What the thread that draws does itself, and what it stands still for. The rest runs beside it.
HOLDS = {"decode: wait for a source frame": "decoding", "decode: read a source frame": "decoding", "gpu: wait for the frame": "the card", "encode: hand the frame on": "encoder", "encode: wait for the encoder to finish": "encoder", "cache: hand a frame over": "cache"}

ONE = "waits for the card, and copies the frame out"

def split(said, wall, marks, began, frames, patched):
    stages = {}
    for line in said:
        for name, ms, count in re.findall(r"(?:: |\| )([a-z]+: [^|]*?) ([\d.]+) ms x(\d+)", line.split("frames", 1)[-1]):
            a = stages.setdefault(name, [0.0, 0]); a[0] += float(ms) / 1000; a[1] += int(count)
    own = {k: v[0] for k, v in stages.items() if not k.startswith(("beside:", "card:", "cache:")) or k in HOLDS}
    drawing = next((at for at, _, what in marks if what == "drawing frames"), None)
    before = drawing - began if drawing else 0
    prepare = sum(v for k, v in own.items() if k.startswith("prepare"))
    out = {"wall": wall, "fps": frames / wall, "sound and start": max(before - prepare, 0), "prepare": prepare}
    for k, v in own.items():
        if k.startswith("prepare"): continue
        # The clock of a released engine counts part of the first as the second: only the sum is right.
        name = ONE if not patched and k in ("gpu: wait for the frame", "cpu: copy the frame out as RGB") else "waits for " + HOLDS[k] if k in HOLDS else "draws: " + k
        out[name] = out.get(name, 0) + v
    out["not named"] = wall - sum(v for k, v in out.items() if k not in ("wall", "fps"))
    out["beside"] = {k: round(v[0], 2) for k, v in stages.items() if k.startswith(("beside:", "cache:")) and k not in HOLDS}
    out["card"] = {k: round(v[0], 2) for k, v in stages.items() if k.startswith("card:")}
    return {k: round(v, 2) if isinstance(v, float) else v for k, v in out.items()}

PATCHED = False  # the engines of `patch.py`

def export(e, name, label, output="out.mp4", seconds=None, keep_cache=False, **more):
    label = e.note + label
    if not keep_cache: e("cache_clear")
    if seconds: more.update(start=0, end=seconds)
    del e.said[:]; load = Load(e.p.pid); began = time.perf_counter()
    r = e("render_range", project=name, output=output, overwrite=True, **more)
    wall = time.perf_counter() - began; cores = load.end(); time.sleep(0.2)
    frames = r["end_frame"] - r["first_frame"]
    out = {"case": label, "frames_sha256": r["frames_sha256"], "frames": frames, **split(e.said, wall, e.marks, began, frames, PATCHED), "cores": cores, "adapter": (r.get("adapter") or {}).get("name"), "reuse": {k: r["reuse"][k] for k in ("reused", "rendered", "direct")}}
    show(out); return out

def show(r):
    n = r["frames"]
    say(f"\n{r['case']}: {n} frames in {r['wall']:.1f} s, {r['fps']:.1f} a second" + (f"; cores busy: {r['cores']}" if r["cores"] else ""))
    for k, v in r.items():
        if isinstance(v, float) and k not in ("wall", "fps") and v >= 0.05: say(f"   {k:<44}{v:8.1f} s {1000 * v / n:7.1f} ms a frame {100 * v / r['wall']:5.0f} %")
    for kind in ("beside", "card"):
        if r[kind]: say(f"   {kind}, at the same time: " + ", ".join(f"{k.split(': ')[1]} {1000 * v / n:.1f}" for k, v in r[kind].items()) + " ms a frame")

# ---------------------------------------------------------------- who makes the colours

def colours(path, root, ffmpeg, seconds, four):
    """The same film with the colours made by the card and by FFmpeg: how long each takes, and that no frame differs."""
    say("\nThe card makes the colours of videos, or FFmpeg does:")
    out, films = {}, ["full"] + (["4k"] if four else [])
    for who, value in (("the card", ""), ("FFmpeg", "0"), ("the card, again", ""), ("FFmpeg, again", "0")):
        e = Engine(os.path.abspath(path), root, ffmpeg, TOMADA_PLANES=value); e.note = f"colours by {who}, "
        for name in films:
            if not os.path.exists(os.path.join(root, f"colours-{name}.toma")): film(e, f"colours-{name}.toma", 90, shots="four" if name == "4k" else "shot")
            export(e, f"colours-{name}.toma", "warming up", seconds=2, clean=True)
            del e.said[:]
            r = e("render_range", project=f"colours-{name}.toma", output="colours.mkv", overwrite=True, start=0, end=seconds, clean=True); time.sleep(0.2)
            told = "".join(e.said)
            by_card = "start a decoder for the card" in told
            out.setdefault(name, []).append({"who": who, "frames": r["frames_sha256"], "card did it": by_card, "adapter": (r.get("adapter") or {}).get("name"),
                                             "refused": [l.strip() for l in e.said if "does not make the colours" in l or "goes on converting" in l]})
            out[name].append(export(e, f"colours-{name}.toma", f"{name}, .mp4", seconds=seconds, clean=True))
        e.close()
    for name, rows in out.items():
        sums = {r["frames"] for r in rows if isinstance(r["frames"], str)}
        say(f"   {name}: " + ("every frame the same" if len(sums) == 1 else "FRAMES DIFFER") + "; " + ", ".join(f"{r['who']}: {'on the card' if r['card did it'] else 'by FFmpeg'}{' ' + r['refused'][0] if r['refused'] else ''}" for r in rows if "who" in r))
    return out

# ---------------------------------------------------------------- each stage with the computer to itself

SCALE = "scale=out_color_matrix=bt709:out_range=tv:flags=bicubic+accurate_rnd+full_chroma_inp,format=yuv420p"

def feed(cmd, frames, times):
    """Raw frames down a pipe, as the engine hands them over. Seconds until the program has ended, or why it failed."""
    p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE); began = time.perf_counter()
    try:
        for n in range(times): p.stdin.write(frames[n % len(frames)])
        p.stdin.close()
    except OSError: pass
    said = p.stderr.read().decode("utf-8", "replace"); p.wait()
    return time.perf_counter() - began if p.returncode == 0 else said.strip().splitlines()[-1][:120] if said.strip() else "failed"

def alone(dir, ffmpeg, lossless, count, times):
    """`lossless`: an export as .mkv, whose frames are the very ones the encoder was given."""
    ff = [ffmpeg, "-hide_banner", "-nostdin", "-v", "error"]
    out = {}
    def told(name, took, n=times):
        out[name] = round(1000 * took / n, 2) if isinstance(took, float) else took
        say(f"   {name:<58}" + (f"{1000 * took / n:7.1f} ms a frame, {n / took:6.0f} a second" if isinstance(took, float) else took))
    say(f"\nEach alone, {times} frames of 1080p:")
    for f, what in (("shot0.mp4", "decode 1080p H.264 to RGB"), ("four0.mp4", "decode 4K H.264 to RGB")):
        if not os.path.exists(os.path.join(dir, f)): continue
        n = min(times, 300); p = subprocess.Popen(ff + ["-i", os.path.join(dir, f), "-map", "0:v:0", "-vf", "scale=flags=accurate_rnd+full_chroma_int+bitexact,format=rgb24", "-frames:v", str(n), "-f", "rawvideo", "-"], stdout=subprocess.PIPE)
        began = time.perf_counter()
        while p.stdout.read(1 << 22): pass
        p.wait(); told(what, time.perf_counter() - began, n)
    size, frames = W * H * 3, []
    p = subprocess.Popen(ff + ["-i", lossless, "-map", "0:v:0", "-frames:v", str(count), "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], stdout=subprocess.PIPE)
    while len(frames) < count:
        b = p.stdout.read(size)
        if len(b) < size: break
        frames.append(b)
    p.kill(); p.wait()
    import hashlib
    began = time.perf_counter()
    for f in frames: hashlib.sha256(f).digest()
    told("SHA-256 of a frame", time.perf_counter() - began, len(frames))
    raw = ["-y", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{W}x{H}", "-framerate", str(FPS), "-i", "-"]
    x264 = ["-c:v", "libx264", "-preset", "veryfast", "-crf", "18"]
    end = lambda name: ["-f", "mp4", os.path.join(dir, name)]
    told("take the frames and drop them", feed(ff + raw + ["-c:v", "copy", "-f", "null", "-"], frames, times))
    told("RGB to YUV as for .mp4, no encoding", feed(ff + raw + ["-vf", SCALE, "-f", "null", "-"], frames, times))
    told("the same with the scaler's plain settings", feed(ff + raw + ["-vf", "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p", "-f", "null", "-"], frames, times))
    told("all of the .mp4 encoder: RGB to YUV and x264 veryfast", feed(ff + raw + ["-vf", SCALE] + x264 + end("e.mp4"), frames, times))
    told("the same, x264 ultrafast", feed(ff + raw + ["-vf", SCALE, "-c:v", "libx264", "-preset", "ultrafast", "-crf", "18"] + end("e.mp4"), frames, times))
    told("the .mkv encoder: FFV1", feed(ff + raw + ["-c:v", "ffv1", "-level", "3", "-pix_fmt", "bgr0", "-f", "matroska", os.path.join(dir, "e.mkv")], frames, times))
    p = subprocess.Popen(ff + ["-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{W}x{H}", "-i", "-", "-vf", SCALE, "-f", "rawvideo", "-"], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    yuv = []; t = threading.Thread(target=lambda: [yuv.append(b) for b in iter(lambda: p.stdout.read(W * H * 3 // 2), b"")]); t.start()
    for f in frames: p.stdin.write(f)
    p.stdin.close(); t.join(); p.wait()
    ready = ["-y", "-f", "rawvideo", "-pix_fmt", "yuv420p", "-s", f"{W}x{H}", "-framerate", str(FPS), "-i", "-"]
    told("x264 veryfast alone, given YUV", feed(ff + ready + x264 + end("e.mp4"), yuv, times))
    for codec in ("h264_nvenc", "h264_qsv", "h264_amf", "h264_videotoolbox"):
        took = feed(ff + ready + ["-c:v", codec, "-b:v", "16M"] + end("e.mp4"), yuv, times)
        if isinstance(took, float):
            told(f"{codec} on the graphics card, given YUV", took)
            told(f"{codec}, with RGB to YUV before it", feed(ff + raw + ["-vf", SCALE, "-c:v", codec, "-b:v", "16M"] + end("e.mp4"), frames, times))
        else: out[codec] = "not here"
    return out

# ----------------------------------------------------------------

def installed():
    home = os.path.join(os.environ.get("LOCALAPPDATA", ""), "Tomada")
    return [p for p in glob.glob(os.path.join(home, "tomada-mcp*" + EXE)) if os.path.isfile(p)] or [p for p in [shutil.which("tomada-mcp")] if p]

def main():
    global PATCHED
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("--engine", action="append", default=[], help="NAME=PATH of a tomada-mcp; twice to compare two"); a.add_argument("--ffmpeg")
    a.add_argument("--quick", action="store_true"); a.add_argument("--real", action="store_true"); a.add_argument("--patched", action="store_true", help="the engines are built with patch.py: also try a card that takes no time"); a.add_argument("--cases", help="only cases with one of these words, by comma")
    a.add_argument("--seconds", type=int, default=90); a.add_argument("--part", type=int, default=20, help="seconds of the film for the cases beside the whole one")
    a.add_argument("--out", default=os.path.join(os.path.dirname(os.path.abspath(__file__)), "export-split.json"))
    a = a.parse_args(); PATCHED = a.patched; began = time.perf_counter()
    engines = [(p.split("=", 1) if "=" in p else ["engine", p]) for p in (a.engine or installed())]
    if not engines: raise SystemExit("no Tomada found: give --engine PATH of tomada-mcp" + EXE)
    beside = os.path.join(os.path.dirname(os.path.abspath(engines[0][1])), "ffmpeg" + EXE)
    ffmpeg = a.ffmpeg or (beside if os.path.exists(beside) else shutil.which("ffmpeg"))
    if not ffmpeg: raise SystemExit("no ffmpeg found: give --ffmpeg PATH")
    report = {"machine": {"system": platform.platform(), "processor": platform.processor(), "cores": os.cpu_count()}, "runs": {}}
    say(report["machine"], ffmpeg)
    root = tempfile.mkdtemp(prefix="tomada-export-split-")
    try:
        footage(root, ffmpeg, a.real, not a.quick)
        only = lambda label: not a.cases or any(w in label for w in a.cases.split(","))
        for name, path in engines:
            say(f"\n================ {name}")
            e = Engine(os.path.abspath(path), root, ffmpeg); rows = report["runs"][name] = []; P = lambda n: f"{name}-{n}.toma"
            film(e, P("full"), a.seconds)
            if a.quick:
                # Ten seconds say how fast this computer is, and so how much there is time for.
                part = 10; first = export(e, P("full"), "warming up, .mp4", seconds=part)
                part = max(5, min(40, int(75 * first["fps"] / FPS)))
                rows.append(export(e, P("full"), ".mp4", seconds=part))
                rows.append(export(e, P("full"), ".mp4 without the frame cache", seconds=part, clean=True))
                rows.append(export(e, P("full"), ".mkv, lossless", output="lossless.mkv", seconds=part))
            else:
                film(e, P("no-captions"), a.seconds, captions=False); film(e, P("no-zooms"), a.seconds, zooms=False); film(e, P("no-layers"), a.seconds, layers=False)
                film(e, P("cuts"), a.seconds, zooms=False, captions=False, layers=False); film(e, P("4k"), a.seconds, shots="four")
                part = a.part; export(e, P("full"), "warming up, not counted", seconds=3)
                cases = [("full", ".mp4", {}), ("full", ".mp4, exported again", {"keep_cache": True}), ("full", ".mp4 without the frame cache", {"clean": True}), ("full", ".mkv, lossless", {"output": "lossless.mkv"}),
                         ("no-captions", "without captions", {}), ("no-zooms", "without zooms", {}), ("no-layers", "without layers", {}), ("cuts", "cuts alone", {}), ("4k", "4K footage", {}), ("full", ".mp4, a second time", {})]
                for film_name, label, more in cases:
                    if only(label): rows.append(export(e, P(film_name), label, seconds=part, **more))
                if only("whole film"): rows.append(export(e, P("full"), f"whole film, {a.seconds} s, .mp4"))
            e.close()
            report.setdefault("colours", {})[name] = colours(path, root, ffmpeg, 10 if a.quick else a.part, not a.quick)
            # As fast as it goes when nobody asks for the time.
            q = Engine(os.path.abspath(path), root, ffmpeg, TOMADA_TIMING="0"); q.note = "unwatched, "
            rows.append(export(q, P("full"), ".mp4", seconds=part)); q.close()
            if a.patched and not a.quick and os.path.exists(os.path.join(root, "lossless.mkv")):
                raw = os.path.join(root, "stand-in.rgb")
                if not os.path.exists(raw): run([ffmpeg, "-v", "error", "-i", os.path.join(root, "lossless.mkv"), "-map", "0:v:0", "-frames:v", "120", "-f", "rawvideo", "-pix_fmt", "rgb24", raw])
                q = Engine(os.path.abspath(path), root, ffmpeg, TOMADA_STAND_IN=raw); q.note = "a card that takes no time, "
                export(q, P("full"), "warming up, not counted", seconds=3)
                for film_name, label, more in cases:
                    if only(label) and "MKV" not in label: rows.append(export(q, P(film_name), label, seconds=part, **{**more, **({"output": "other.mkv"} if "output" in more else {})}))
                if only("whole film"): rows.append(export(q, P("full"), f"whole film, {a.seconds} s, .mp4"))
                q.close()
        lossless = os.path.join(root, "lossless.mkv")
        if os.path.exists(lossless): report["alone"] = alone(root, ffmpeg, lossless, 60 if a.quick else 120, 300 if a.quick else 600)
    finally:
        shutil.rmtree(root, ignore_errors=True)
        with open(a.out, "w", encoding="utf-8") as f: json.dump(report, f, indent=1)
    say(f"\n{time.perf_counter() - began:.0f} s in all; the numbers are in {a.out}")

if __name__ == "__main__": main()
