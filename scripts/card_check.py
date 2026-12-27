"""Try a build of the engine on a computer with a graphics card: how long exports take beside an older build, whether
the frames are the same, how much of the card's memory they take, and whether the card makes the colours of videos.

    python scripts/card_check.py --new tomada-mcp.exe --old older/tomada-mcp.exe --ffmpeg ffmpeg.exe --ffprobe ffprobe.exe

About 15 minutes. It makes its own films in a folder of its own (--work) and deletes them, and needs nothing but
Python. Without --old the new engine is held against itself with TOMADA_PLANES=0, where FFmpeg makes the colours.
When exports of one film differ, it looks for the part that does it: the files, a plain clip, a dissolve, a blur...
"""
import argparse
import hashlib
import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
ap.add_argument("--new", required=True)
ap.add_argument("--old")
ap.add_argument("--ffmpeg", default="ffmpeg")
ap.add_argument("--ffprobe", default="ffprobe")
ap.add_argument("--work", help="a folder with 6 GB of room; default the temporary one")
ap.add_argument("--seconds", type=int, default=20, help="of each film")
ap.add_argument("--turns", type=int, default=2)
ap.add_argument("--sizes", default="1920x1080,3840x2160")
ap.add_argument("--closer", action="store_true", help="look for the part that differs, also when all are the same")
a = ap.parse_args()
WORK = Path(tempfile.mkdtemp(prefix="tomada-card-", dir=a.work))
FFMPEG, FFPROBE = shutil.which(a.ffmpeg) or a.ffmpeg, shutil.which(a.ffprobe) or a.ffprobe


def ff(*args):
    return subprocess.run([FFMPEG, "-v", "error", "-y", *map(str, args)], capture_output=True, text=True)


class Engine:
    """One engine, told of nothing on this computer but the folder. What it says beside its answers is kept."""

    def __init__(self, exe, **env):
        home = WORK / "home"
        home.mkdir(exist_ok=True)
        env = {**os.environ, "TOMADA_FFMPEG": FFMPEG, "TOMADA_FFPROBE": FFPROBE, "TOMADA_HOME": str(home), "TOMADA_TELEMETRY": "0", **env}
        self.said, self.n = [], 0
        self.p = subprocess.Popen([exe, "--no-app", "--no-cache", "--root", str(WORK)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env)
        threading.Thread(target=lambda: self.said.extend(l.decode(errors="replace").rstrip() for l in self.p.stderr), daemon=True).start()
        self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "card-check", "version": "0"}})

    def rpc(self, method, params):
        self.n += 1
        self.p.stdin.write((json.dumps({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params}) + "\n").encode())
        self.p.stdin.flush()
        for line in self.p.stdout:
            reply = json.loads(line)
            if reply.get("id") == self.n:
                return reply["result"]
        raise SystemExit("the engine ended:\n" + "\n".join(self.said[-20:]))

    def __call__(self, tool, **args):
        r = self.rpc("tools/call", {"name": tool, "arguments": args})
        if r.get("isError"):
            # An older engine does not know it.
            if "unknown field `minutes`" in r["content"][0]["text"]:
                return self(tool, **{k: v for k, v in args.items() if k != "minutes"})
            raise SystemExit(f"{tool}: {r['content'][0]['text'][:600]}")
        return r["structuredContent"]

    def close(self):
        self.p.stdin.close()
        self.p.wait(60)


class Memory:
    """The most of an NVIDIA card's memory in use while something runs, over what was in use before, in MB."""

    def used(self):
        try:
            out = subprocess.run(["nvidia-smi", "--query-gpu=memory.used", "--format=csv,noheader,nounits"], capture_output=True, text=True, timeout=10).stdout
            return int(out.split()[0])
        except (OSError, ValueError, IndexError, subprocess.TimeoutExpired):
            return None

    def __enter__(self):
        self.before, self.most, self.on = self.used(), 0, True

        def look():
            while self.on and self.before is not None:
                self.most = max(self.most, self.used() or 0)
                time.sleep(0.25)

        self.thread = threading.Thread(target=look)
        self.thread.start()
        return self

    def __exit__(self, *_):
        self.on = False
        self.thread.join()
        self.over = None if self.before is None else max(0, self.most - self.before)


def project(name, size, seconds, ops):
    w, h = map(int, size.split("x"))
    (WORK / name).unlink(missing_ok=True)
    e = Engine(a.new if not a.old else a.old)
    e("project_create", project=name, width=w, height=h, frame_rate=30)
    hashes = [e("media_import", project=name, path=f"{n}-{size}.mp4")["hash"] for n in ("one", "two")]
    e("edit_apply", project=name, expected_revision=0, ops=ops(hashes, w, h, seconds))
    e.close()


def clip(id, media, track, start, seconds, source_in=0):
    return {"op": "add_clip", "id": id, "media": media, "stream": "video", "track": track, "start": start, "source_in": source_in, "duration": seconds}


def whole(m, w, h, s):
    """A film with something of everything that people use."""
    half = s // 2
    text = {"op": "add_text", "id": "t", "text": "Card check", "font": "DM Sans 700", "size_px": h // 8, "x": w // 2, "y": h // 2, "align": "center"}
    moves = {"op": "set_keyframes", "layer": "t", "property": "position", "keys": [{"at": 0, "value": {"x": w // 2, "y": h}}, {"at": s, "value": {"x": w // 2, "y": h // 4}}]}
    return [clip("a", m[0], 0, 0, half), clip("b", m[1], 0, half, s - half, 1),
            {"op": "add_transition", "id": "d", "transition": "dissolve", "from": "a", "to": "b", "before": "1/2", "after": "1/2"},
            {"op": "add_effect", "clip": "b", "id": "g", "effect": "grade"},
            {"op": "add_effect", "clip": "a", "id": "o", "effect": "colour_adjust", "params": {"exposure": 0.2, "temperature": 0.3}},
            clip("c", m[0], 1, 0, s, 1), {"op": "set_transform", "clip": "c", "scale": 0.3, "x": w // 4, "rotation": 6},
            {"op": "add_effect", "clip": "c", "id": "s", "effect": "blur", "radius": 6}, text, moves]


# Each alone, to find what differs.
small = {"op": "set_transform", "clip": "a", "scale": 0.9}
PARTS = {
    "a clip as it is": lambda m, w, h, s: [clip("a", m[0], 0, 0, s)],
    "a clip a little smaller": lambda m, w, h, s: [clip("a", m[0], 0, 0, s), small],
    "a clip turned": lambda m, w, h, s: [clip("a", m[0], 0, 0, s), {**small, "rotation": 7}],
    "a dissolve": lambda m, w, h, s: [clip("a", m[0], 0, 0, 1), clip("b", m[1], 0, 1, s - 1), {"op": "add_transition", "id": "d", "transition": "dissolve", "from": "a", "to": "b", "before": 1, "after": 1}],
    "a blur": lambda m, w, h, s: [clip("a", m[0], 0, 0, s), {"op": "add_effect", "clip": "a", "id": "b", "effect": "blur", "radius": 6}],
    "a look": lambda m, w, h, s: [clip("a", m[0], 0, 0, s), {"op": "add_effect", "clip": "a", "id": "g", "effect": "grade"}],
    "colours adjusted": lambda m, w, h, s: [clip("a", m[0], 0, 0, s), {"op": "add_effect", "clip": "a", "id": "c", "effect": "colour_adjust", "params": {"exposure": 0.3, "temperature": 0.4}}],
    "colours adjusted, smaller": lambda m, w, h, s: [clip("a", m[0], 0, 0, s), small, {"op": "add_effect", "clip": "a", "id": "c", "effect": "colour_adjust", "params": {"exposure": 0.3, "temperature": 0.4}}],
    "a moving title": lambda m, w, h, s: [clip("a", m[0], 0, 0, s)] + whole(m, w, h, s)[-2:],
}


def export(exe, name, out, **env):
    e = Engine(exe, **env)
    with Memory() as memory:
        begun = time.time()
        r = e("render_range", project=name, output=out, overwrite=True, frame_hashes=True, clean=True, minutes=0)
        took = time.time() - begun
    e.close()
    return {"took": took, "frames": r["frame_hashes"], "file": hashlib.sha256((WORK / out).read_bytes()).hexdigest(), "memory": memory.over, "said": e.said}


def differ(x, y):
    return [i for i, (p, q) in enumerate(zip(x["frames"], y["frames"])) if p != q]


def spans(frames):
    out = []
    for f in frames:
        if out and f == out[-1][1] + 1:
            out[-1][1] = f
        else:
            out.append([f, f])
    return ", ".join(f"{x}-{y}" if x != y else str(x) for x, y in out[:12]) + (" ..." if len(out) > 12 else "")


def psnr(one, two):
    """How far two exports are apart, as decoded: the worst frame."""
    said = subprocess.run([FFMPEG, "-v", "info", "-i", str(WORK / one), "-i", str(WORK / two), "-lavfi", "psnr", "-f", "null", "-"], capture_output=True, text=True).stderr
    return next((l.split("PSNR", 1)[1].strip() for l in said.splitlines() if "PSNR" in l), "not measured")


def look_closer(size):
    print(f"  looking for the part that differs at {size}, each three times:")
    for n in ("one", "two"):
        sums = {hashlib.sha256(ff("-i", WORK / f"{n}-{size}.mp4", "-t", 3, "-f", "framemd5", "-").stdout.encode()).hexdigest() for _ in range(3)}
        print(f"    the file {n} by FFmpeg alone: {'the same' if len(sums) == 1 else 'DIFFERS'}")
    for part, ops in PARTS.items():
        project("part.toma", size, 3, ops)
        for way, env in (("card", {}), ("FFmpeg's colours", {"TOMADA_PLANES": "0"})):
            made = [export(a.new, "part.toma", "part.mp4", **env) for _ in range(3)]
            off = sorted({f for m in made[1:] for f in differ(made[0], m)})
            print(f"    {part}, {way}: {'the same' if not off else 'DIFFERS in frames ' + spans(off)}", flush=True)


try:
    print("films in", WORK)
    for size in a.sizes.split(","):
        rate = "45M" if size.startswith("38") else "14M"
        for n, picture in (("one", "testsrc2"), ("two", "mandelbrot")):
            made = ff("-f", "lavfi", "-i", f"{picture}=s={size}:r=30", "-t", a.seconds // 2 + 2 if n == "two" else a.seconds + 2, "-vf", "noise=alls=8:allf=t", "-c:v", "libx264", "-preset", "veryfast", "-b:v", rate, "-g", 60, "-bf", 2, "-pix_fmt", "yuv420p", WORK / f"{n}-{size}.mp4")
            if made.returncode:
                raise SystemExit(f"FFmpeg could not make a film: {made.stderr[-600:]}")
        project("film.toma", size, a.seconds, whole)
        ways = {"new": (a.new, {}), "new, FFmpeg's colours": (a.new, {"TOMADA_PLANES": "0"})}
        if a.old:
            ways["old"] = (a.old, {})
        made = {w: [] for w in ways}
        print(f"\n{size}, {a.seconds} s, {a.turns} times each, in turns", flush=True)
        for turn in range(a.turns):
            for w, (exe, env) in ways.items():
                made[w].append(export(exe, "film.toma", f"{w[:3].strip()}{list(ways).index(w)}-{turn}.mp4", **env))
        for w, runs in made.items():
            memory = [r["memory"] for r in runs if r["memory"] is not None]
            print(f"  {w:24} {statistics.median(r['took'] for r in runs):6.1f} s   ({', '.join(format(r['took'], '.1f') for r in runs)})   card memory {f'{max(memory)} MB more' if memory else 'not measured'}")
        first = made["new"][0]
        cards = {l for runs in made.values() for r in runs for l in r["said"] if "adapter:" in l}
        print("  " + "\n  ".join(sorted(cards)))
        off = False
        for w, runs in made.items():
            for turn, r in enumerate(runs):
                frames = differ(first, r)
                if frames or r["file"] != first["file"]:
                    off = True
                    at = f"{w[:3].strip()}{list(ways).index(w)}-{turn}.mp4"
                    print(f"  {w}, turn {turn + 1}: {len(frames)} of {len(first['frames'])} frames differ from the first ({spans(frames)}); as decoded {psnr('new0-0.mp4', at)}")
        print("  every export has the same frames and the same bytes" if not off else "  NOT all the same")
        # What the engine says of its trial of the card, and whether a decoder then gave planes.
        timed = export(a.new, "film.toma", "timed.mp4", TOMADA_TIMING="1")
        why = [l for l in timed["said"] if "colours of videos" in l]
        used = any("start a decoder for the card" in l for l in timed["said"])
        print(f"  the card's trial: {'passed, and the card made the colours' if used else 'the card did NOT make the colours: ' + ('; '.join(why) or 'it is a processor, or the film is too short or too small to be worth it')}")
        if off or a.closer:
            look_closer(size)
finally:
    shutil.rmtree(WORK, ignore_errors=True)
    print("\nThe films are deleted.")
